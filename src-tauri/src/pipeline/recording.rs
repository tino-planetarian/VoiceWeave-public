//! One recording: how it was started, the settings it works with, and what is gathered
//! while the user speaks.

use super::cancel::CancelToken;
use super::compose::Reference;
use super::desk::Flow;
use super::host::App;
use super::inbox::{KeyPress, RecordKey};
use super::live::Live;
use super::local_ai;
use super::options::Options;
use super::run::Pipeline;
use super::session::StopNote;
use crate::desktop::input::Target;
use crate::desktop::screen::ScreenRead;
use crate::diagnostics::{DiagnosticModel, Outcome, SessionMetrics};
use crate::settings::PolishSettings;
use std::thread::JoinHandle;
use std::time::Duration;
use uuid::Uuid;

/// What is done with the words, decided by the key that started the recording.
pub(super) enum Mode {
    Plain,
    /// Recognized as English after the stop, without the steps for Japanese text.
    English,
    Polish(PolishSettings),
    Compose(PolishSettings, Reference),
}

impl Mode {
    pub(super) fn is_english(&self) -> bool {
        matches!(self, Self::English)
    }

    /// The settings of the AI that writes the draft.
    pub(super) fn polish(&self) -> Option<&PolishSettings> {
        match self {
            Self::Polish(polish) | Self::Compose(polish, _) => Some(polish),
            Self::Plain | Self::English => None,
        }
    }
}

pub(super) struct Recording {
    pub(super) mode: Mode,
    pub(super) options: Options,
    pub(super) cancel: CancelToken,
    /// The local AI punctuates this recording: decided (and the model loaded) when it
    /// starts. Memory found enough again only at the end does not turn it on: the model
    /// was not loaded, and the recording only waited the time limit (2026-12-14).
    pub(super) ai_punctuation: bool,
    pub(super) screen: ScreenWords,
    pub(super) live: Live,
}

/// The input window's words, read while the user speaks (option).
#[derive(Default)]
pub(super) struct ScreenWords {
    job: Option<JoinHandle<ScreenRead>>,
    read: ScreenRead,
}

impl ScreenWords {
    fn of(app: &App, target: Target, options: &Options) -> Self {
        let app = app.clone();
        let mut vocabulary = options.glossary.clone();
        vocabulary.extend(crate::text::dictionary::terms(&options.dictionary));
        Self {
            job: Some(std::thread::spawn(move || {
                app.read_screen(target, &vocabulary)
            })),
            read: ScreenRead::default(),
        }
    }

    /// What has been read so far.
    pub(super) fn read(&self) -> &ScreenRead {
        &self.read
    }

    /// The reading, once, when it has just finished (also after the recording ended).
    pub(super) fn just_read(&mut self) -> Option<&ScreenRead> {
        let job = self.job.take_if(|job| job.is_finished())?;
        self.read = job.join().unwrap_or_default();
        Some(&self.read)
    }
}

/// The GPU's memory is read once the recording runs, not while the microphone starts.
const GPU_READ_AFTER: Duration = Duration::from_millis(1_500);

impl Pipeline {
    /// Starts recording `id` for a key press.
    pub(super) fn begin(&mut self, id: Uuid, press: KeyPress, options: Options) -> Flow {
        self.desk.watch.stop();
        let app = self.desk.app.clone();
        let screen = press
            .target
            .filter(|_| options.screen_context)
            .map(|target| ScreenWords::of(&app, target, &options))
            .unwrap_or_default();
        let mode = self.mode_for(press.key, &options);
        let mut live = Live::default();
        // Load the drafting model while the user speaks; errors surface later.
        if let Some(polish) = mode.polish().filter(|polish| polish.provider == "local") {
            live.wait_for(local_ai::warm_up(&polish.endpoint, &polish.model));
        }
        self.measure(id, &press, &mode, &options);
        let microphone = options.microphone.clone();
        let recording = self.recording.insert(Recording {
            mode,
            options,
            cancel: press.cancel,
            ai_punctuation: false,
            screen,
            live,
        });
        if recording.cancel.cancelled() {
            self.not_started(id, "録音開始前に取り消しました");
            return Flow::Continue(());
        }
        // Locked after the key was pressed: nothing is recorded on the lock screen. A lock
        // from here on finds the recording starting and stops it (review 2026-12-10,
        // C3-01/A3-01). A lock or a wake-up while the key was on its way left copy-only
        // behind, and its stop came before the key: no recording either (review 2026-12-14,
        // A4-03).
        let shared = &self.desk.shared;
        let locked = shared.screen_locked();
        if locked || shared.session.copy_only() {
            let resumed = shared.session.note() == Some(StopNote::Resumed);
            let message = if resumed && !locked {
                "スリープから復帰したため、録音を始めませんでした"
            } else {
                "画面がロックされたため、録音を始めませんでした"
            };
            self.not_started(id, message);
            return Flow::Continue(());
        }
        self.desk.start_microphone(id, microphone)?;
        self.plan_punctuation();
        Flow::Continue(())
    }

    fn not_started(&mut self, id: Uuid, message: &str) {
        self.desk.coordinator.capture_failed(id);
        self.desk.app.notice(message);
        self.desk.finish(id, Outcome::Cancelled);
    }

    /// The key that starts a recording decides its mode; either key stops it.
    fn mode_for(&self, key: RecordKey, options: &Options) -> Mode {
        let app = &self.desk.app;
        match (key, options.polish.clone()) {
            (RecordKey::Plain, _) => Mode::Plain,
            (RecordKey::English, _) => Mode::English,
            (RecordKey::Polish, Some(polish)) => Mode::Polish(polish),
            (RecordKey::Compose, Some(polish)) if polish.compose_enabled => {
                // The text the user copied (an email to answer) is taken now, before
                // anything is pasted.
                let copied = polish
                    .compose_clipboard
                    .then(|| app.copied_reference())
                    .flatten();
                let reference = self.last_composed.reference(
                    copied,
                    &polish.provider,
                    polish.compose_clipboard,
                );
                app.notice(if !reference.previous.is_empty() {
                    "作文モード：直前の文章を直すか、新しく作ります"
                } else if !reference.copied.is_empty() {
                    "作文モード：コピーした文章を参考にして作ります"
                } else {
                    "作文モード：話した依頼から文章を作ります"
                });
                Mode::Compose(polish, reference)
            }
            // Compose off: an ordinary polish recording would surprise.
            (RecordKey::Polish | RecordKey::Compose, _) => {
                app.notice("整形モードは設定でオフのため、通常の音声入力で録音します");
                Mode::Plain
            }
        }
    }

    /// Begins the recording's measurements.
    fn measure(&mut self, id: Uuid, press: &KeyPress, mode: &Mode, options: &Options) {
        self.attempt += 1;
        let model = if options.cloud {
            DiagnosticModel::Cloud
        } else if mode.is_english() && self.recognizer.is_parakeet() {
            DiagnosticModel::ParakeetEn
        } else {
            DiagnosticModel::from_preset(self.recognizer.preset())
        };
        let mut metrics = SessionMetrics::new(id, self.attempt, model, press.at);
        metrics.report.device = self.recognizer.device().map(str::to_owned);
        // The punctuation's is set once the microphone runs.
        metrics.report.local_model = mode
            .polish()
            .filter(|polish| polish.provider == "local")
            .map(|polish| polish.model.clone());
        let app = self.desk.app.clone();
        metrics.gpu_job = Some(std::thread::spawn(move || {
            std::thread::sleep(GPU_READ_AFTER);
            app.gpu_memory()
        }));
        self.desk.measure(metrics);
    }

    /// Whether the local AI punctuates this recording, and its model is loaded for it.
    /// Asked of Ollama only now, with the microphone already recording: a stopped or slow
    /// Ollama no longer delays it, and recordings that use no AI punctuation (English,
    /// polishing) do not ask at all (review 2026-12-17, A5-01/C5-02). Only one model fits
    /// next to the recognizer, so never both this and the drafting one.
    fn plan_punctuation(&mut self) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let (punctuation, hold) = recording.decide_punctuation(&self.recognizer.local_ai, false);
        self.desk.note(|report| {
            report.memory_hold = hold;
            if let Some(punctuation) = &punctuation {
                report.local_model = Some(punctuation.model.clone());
            }
        });
        if let Some(punctuation) = punctuation {
            recording.ai_punctuation = true;
            let job = local_ai::warm_up(&recording.options.ollama, &punctuation.model);
            recording.live.wait_for(job);
        }
    }
}

impl Recording {
    /// The local AI's punctuation for this recording, if it may use it now. Ollama and the
    /// memory are asked only by a recording that could use the AI (one held back by low
    /// memory still counts toward the question to the user), not by English or polishing
    /// ones (review 2026-12-17, C5-02): polishing rewrites the text anyway.
    pub(super) fn decide_punctuation(
        &self,
        local_ai: &local_ai::LocalAi,
        at_end: bool,
    ) -> (
        Option<crate::settings::PunctuationSettings>,
        Option<crate::diagnostics::MemoryHold>,
    ) {
        if matches!(self.mode, Mode::Plain) && self.options.punctuate {
            local_ai.decide(&self.options, at_end)
        } else {
            (None, None)
        }
    }
}
