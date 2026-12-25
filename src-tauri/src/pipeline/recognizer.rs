//! This PC's recognizer: loading the saved model (with the room the local AI leaves it),
//! standing by in the cloud mode, and recognizing a whole recording.

use super::host::App;
use super::inbox::Inbox;
use super::local_ai::{self, LocalAi};
use super::options::Options;
use crate::gpu::GpuMemory;
use crate::pipeline::coordinator::EngineState;
use crate::recognizer::engine::{EngineSlot, WorkerBackend};
use crate::recognizer::models::{self, ModelSelection};
use crate::recognizer::worker::{TranscriptionResult, Worker, WorkerError};
use crate::settings::Settings;
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

/// What the recognizer answered.
pub(super) type Answer = Result<TranscriptionResult, WorkerError>;

/// A whole recording to recognize.
pub(super) struct Speech<'a> {
    pub(super) id: Uuid,
    /// 16 kHz.
    pub(super) samples: &'a [f32],
    pub(super) hints: &'a [String],
    /// The glossary by topic, for the worker's second pass.
    pub(super) topics: &'a [Vec<String>],
    pub(super) english: bool,
}

pub(super) struct Recognizer {
    app: App,
    pub(super) slot: EngineSlot<WorkerBackend>,
    /// It shares the GPU and the memory with the recognizer: only one fits at a time on a
    /// small GPU, so each preparation takes it off first and loads it again after.
    pub(super) local_ai: LocalAi,
}

impl Recognizer {
    /// Err: the recognizer's program is missing.
    pub(super) fn new(app: &App) -> Result<Self, String> {
        let (executable, args, cwd) = app.worker_command()?;
        Ok(Self {
            app: app.clone(),
            slot: EngineSlot::new(WorkerBackend {
                executable,
                args,
                cwd,
                cuda_dir: app.cuda_dir(),
                // Set from the settings before each preparation.
                english_dir: None,
                english_before: None,
            }),
            local_ai: LocalAi::new(app.clone()),
        })
    }

    pub(super) fn worker(&mut self) -> Option<&mut Worker> {
        self.slot.handle_mut()
    }

    pub(super) fn is_loaded(&self) -> bool {
        self.slot.selection().is_some()
    }

    pub(super) fn preset(&self) -> Option<&str> {
        self.slot.selection().map(|model| model.preset.as_str())
    }

    pub(super) fn device(&self) -> Option<&'static str> {
        self.slot.device()
    }

    pub(super) fn on_gpu(&self) -> bool {
        self.device() == Some("cuda")
    }

    pub(super) fn state(&self) -> EngineState {
        if self.is_loaded() {
            EngineState::Ready
        } else {
            EngineState::Unavailable
        }
    }

    /// A model other than Whisper is loaded (Parakeet). It runs on the CPU, so it never waits
    /// for the local AI's use of the GPU, and it cannot take English recordings itself.
    pub(super) fn is_parakeet(&self) -> bool {
        self.preset()
            .is_some_and(|preset| models::engine(preset) != "whisper")
    }

    /// Why an English recording cannot be taken now, told before it is made: after it, the
    /// speech would be lost.
    pub(super) fn no_english(&mut self) -> Option<&'static str> {
        if !self.is_parakeet() {
            return None;
        }
        if self.slot.backend_mut().english_dir.is_none() {
            return Some("Parakeetで英語を使うには英語のモデルが必要です。設定の「基本」タブから導入してください");
        }
        self.worker()
            .is_some_and(|worker| !worker.english_ready())
            .then_some("英語のモデルを準備できませんでした。日本語の録音は使えます。設定の「基本」タブで英語のモデルを入れ直すか、アプリを再起動してください")
    }

    /// Whether it is fit for recognition while speaking.
    pub(super) fn keeps_up_with_speech(&self) -> bool {
        keeps_up(self.preset(), self.device())
    }

    pub(super) async fn clear(&mut self) {
        let _ = self.slot.clear().await;
    }

    /// Picks up a GPU runtime installed since the start.
    pub(super) fn find_gpu_runtime(&mut self) {
        self.slot.backend_mut().cuda_dir = self.app.cuda_dir();
    }

    /// Loads the saved model.
    pub(super) async fn prepare(&mut self) -> Result<(), String> {
        let app = &self.app;
        let settings = app
            .settings()
            .load()
            .map_err(|error| error.to_string())?
            .into_settings();
        let model = verified_model(app, &settings.recognition.preset).await?;
        self.slot.backend_mut().english_dir = english_dir(app, &settings).await;
        // A local model left on the GPU (Ollama keeps one for 30 minutes, also from an
        // earlier run of the app) can leave too little memory for the recognizer, which then
        // falls back to the CPU and is several times slower (seen 2026-10-11). Take the
        // local models off the GPU first; they load again when next used.
        let endpoint = settings.polish.endpoint.clone();
        let local_models = [
            settings.punctuation.model.clone(),
            settings.polish.model.clone(),
        ];
        let _ = tokio::task::spawn_blocking(move || {
            for model in local_models {
                let _ = crate::ollama::unload(&endpoint, &model);
            }
        })
        .await;
        self.slot
            .apply(model, || Ok(()))
            .await
            .map_err(|failure| failure.message)?;
        // With the recognizer loaded and this app's local models off the GPU, what is left
        // is the room recognition has to work in (before the punctuation model loads below).
        if self.on_gpu() {
            let memory = self.app.gpu_memory_now().await;
            if let Some(message) = memory.and_then(crowded_gpu_notice) {
                self.app.notice(message);
            }
        }
        // Load the punctuation model now, after the recognizer, while nobody is speaking: at
        // the first recording it is then ready, and Ollama fits it into the GPU memory the
        // recognizer left (loading it at F8 made the first recordings slow, 2026-10-11).
        // Through the same memory check as a recording: when the PC is short of memory the
        // model stays off, so recovering the recognizer does not bring the shortage back.
        let options = Options::from(settings);
        if let (Some(punctuation), _) = self.local_ai.decide(&options, false) {
            local_ai::warm_up(&options.ollama, &punctuation.model);
        }
        Ok(())
    }

    /// Cloud mode with an NVIDIA GPU: this PC's recognizer stands by to answer at once when
    /// the cloud is slow (cloud_first). One stopped by a cancel or a request cut short is
    /// loaded again while idle (review 2026-12-10, A3-03). Any command stops the loading (the
    /// half-started recognizer is ended) and is handled as usual; the loading is tried again
    /// at the next idle. Returns false when the recognizer cannot stand by on the GPU.
    pub(super) async fn stand_by(&mut self, inbox: &mut Inbox) -> bool {
        let loaded = tokio::select! {
            biased;
            command = inbox.arrival() => {
                if let Some(command) = command {
                    inbox.hold(command);
                }
                None
            }
            result = self.prepare() => Some(result.is_ok()),
        };
        if loaded == Some(true) && self.on_gpu() {
            return true;
        }
        self.clear().await;
        loaded.is_none()
    }

    /// Recognizes the whole recording on this PC (no recognition while speaking, so with the
    /// glossary topics). `prepare`: load the saved model first, also when one is loaded.
    /// Takes longer than the usual path when the model loads, so the limit is generous but
    /// bounded.
    pub(super) async fn recognize(&mut self, speech: &Speech<'_>, prepare: bool) -> Answer {
        if (prepare || !self.is_loaded()) && self.prepare().await.is_err() {
            return Err(WorkerError::Launch);
        }
        let seconds = speech.samples.len() as u64 / 16_000;
        let limit = Duration::from_secs(if self.on_gpu() {
            30 + seconds / 2
        } else {
            60 + seconds * 2
        });
        let worker = self.worker().ok_or(WorkerError::Launch)?;
        worker.set_topics(speech.topics.to_vec());
        let request = async {
            if speech.english {
                worker.transcribe_english(speech.id, speech.samples).await
            } else {
                worker
                    .transcribe_with_hints(speech.id, speech.samples, speech.hints, "")
                    .await
            }
        };
        tokio::time::timeout(limit, request)
            .await
            .unwrap_or(Err(WorkerError::Timeout))
    }
}

/// Whisper on the CPU cannot keep up with speech: a 5 s part took about 6 s on an
/// office-class CPU, the wait after stopping did not shrink, and the CPU was busy all
/// through the recording (VALIDATION 2026-10-17), so recognition while speaking is skipped
/// there whatever the setting. Parakeet is made for the CPU and keeps it.
fn keeps_up(preset: Option<&str>, device: Option<&str>) -> bool {
    !(preset.is_some_and(|preset| models::engine(preset) == "whisper") && device == Some("cpu"))
}

/// The English recognizer's folder to load next to the main one: only when the English
/// shortcut is on, the main recognizer cannot listen in English itself (Parakeet Japanese;
/// Whisper is multilingual and takes the English recordings itself), and Parakeet English
/// is installed. Otherwise None.
/// The model's files are checked against the catalog (size and hash) like the main model,
/// off the async runtime; files that are there but do not match are reported, not loaded.
pub(super) async fn english_dir(app: &App, settings: &Settings) -> Option<PathBuf> {
    if !settings.shortcuts.english_enabled
        || models::engine(&settings.recognition.preset) == "whisper"
    {
        return None;
    }
    let selection = app
        .model_roots()
        .ok()?
        .resolve(models::ENGLISH_PRESET)
        .ok()?;
    let (present, verified) = tokio::task::spawn_blocking(move || {
        let present = models::installed(&selection);
        let verified = present && models::verify(&selection).is_ok();
        (present, verified.then_some(selection.directory))
    })
    .await
    .ok()?;
    if present && verified.is_none() {
        app.notice("英語のモデルのファイルが壊れているか、想定と違う版です。英語の認識は使えません。設定からモデルを入れ直してください");
    }
    verified
}

/// The model of `preset`, with its files checked off the async runtime.
pub(super) async fn verified_model(app: &App, preset: &str) -> Result<ModelSelection, String> {
    let selection = match app.fixed_model() {
        Some(model) => model,
        None => app
            .model_roots()?
            .resolve(preset)
            .map_err(|error| error.message().to_owned())?,
    };
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        app.verify_model(&selection)
            .map_err(|error| error.message().to_owned())?;
        Ok(selection)
    })
    .await
    .map_err(|_| "認識モデルの検査を完了できませんでした".to_owned())?
}

/// A warning when other programs leave the recognizer little GPU memory to work in.
fn crowded_gpu_notice(gpu: GpuMemory) -> Option<&'static str> {
    if gpu.ollama {
        Some("Ollama（ローカルAI）のモデルがGPUのメモリを使っています。認識が遅くなったり失敗したりする場合は、Ollamaを終了してください")
    } else if gpu.free_mb() < crate::gpu::LOW_FREE_MB {
        Some("GPUのメモリの空きが少なくなっています。認識が遅くなったり失敗したりする場合は、GPUを使うほかのソフトを終了するか、標準モデルを選んでください")
    } else {
        None
    }
}

/// A failure not caused by the audio itself: worth restarting the engine for.
pub(super) fn retry_helps(error: &WorkerError) -> bool {
    !matches!(
        error,
        WorkerError::InvalidAudio
            | WorkerError::ModelMissing
            | WorkerError::Remote(
                "INVALID_AUDIO_FORMAT" | "INVALID_AUDIO_LENGTH" | "INVALID_AUDIO_VALUES"
            )
    )
}

/// What to tell the user when recognition failed, from the GPU's memory at that moment.
pub(super) fn failure_notice(gpu: Option<GpuMemory>) -> &'static str {
    match gpu {
        Some(gpu) if gpu.ollama => {
            "認識に失敗しました。Ollama（ローカルAI）がGPUのメモリを使っていたためと思われます。認識エンジンを準備し直して、もう一度認識します"
        }
        Some(gpu) if gpu.free_mb() < crate::gpu::LOW_FREE_MB => {
            "認識に失敗しました。GPUのメモリが足りなかったためと思われます。認識エンジンを準備し直して、もう一度認識します"
        }
        _ => "認識に失敗しました。認識エンジンを準備し直して、もう一度認識します",
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakeApp;
    use super::super::inbox::Command;
    use super::super::sender::PipelineSender;
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn whisper_on_the_cpu_does_not_recognize_while_speaking() {
        assert!(keeps_up(Some("standard"), Some("cuda")));
        assert!(keeps_up(Some("accurate"), Some("cuda")));
        assert!(!keeps_up(Some("standard"), Some("cpu")));
        assert!(!keeps_up(Some("accurate"), Some("cpu")));
        // Parakeet is made for the CPU.
        assert!(keeps_up(Some("parakeet-ja"), Some("cpu")));
        // Nothing loaded yet: the setting alone decides.
        assert!(keeps_up(None, None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_standby_recognizer_off_the_gpu_is_not_kept() {
        let app = App::Fake(Arc::new(FakeApp::new()));
        let mut recognizer = Recognizer::new(&app).expect("fake worker");
        let (_pipeline, mut inbox) = PipelineSender::new();
        // The fake recognizer runs on the CPU: it is not left loaded, and not tried again.
        assert!(!recognizer.stand_by(&mut inbox).await);
        assert!(recognizer.worker().is_none());
        assert!(inbox.nothing_held());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_key_during_the_standby_loading_stops_it_and_is_handled() {
        let fake = Arc::new(FakeApp::new());
        let app = App::Fake(fake.clone());
        let mut recognizer = Recognizer::new(&app).expect("fake worker");
        let (pipeline, mut inbox) = PipelineSender::new();
        fake.hold_prepare(true);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = pipeline.sender.send(Command::Cancel).await;
        });
        let started = Instant::now();
        // Stopped, to be tried again at the next idle; the key waits for the main loop.
        assert!(recognizer.stand_by(&mut inbox).await);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(recognizer.worker().is_none());
        assert!(matches!(inbox.next().await, Some(Command::Cancel)));
    }
}
