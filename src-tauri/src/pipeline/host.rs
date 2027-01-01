//! What the pipeline uses of the app around it: settings and diagnostics, events to the
//! windows, the recording indicator, the keys, and typing or copying the text. Everything
//! goes through `App`, so the main loop can run in a test without windows, keystrokes or
//! the clipboard (`App::Fake`).

use crate::cloud::{CloudError, CloudTrace};
use crate::desktop::field::{Field, Look};
use crate::desktop::hotkeys::HotkeyService;
use crate::desktop::input::{DeliveryOutcome, Target};
use crate::desktop::overlay::RecordingOverlay;
use crate::desktop::screen::ScreenRead;
use crate::diagnostics::{CloudDraft, DiagnosticsStore};
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use crate::settings::{PolishSettings, SettingsStore};
use crate::text::candidates::{CandidateStore, ScreenWordStore};
use std::path::PathBuf;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

use super::cancel::CancelToken;
use super::draft::DraftError;

#[derive(Clone)]
pub(crate) enum App {
    Tauri(AppHandle),
    #[cfg(test)]
    Fake(Arc<super::fake::FakeApp>),
}

impl From<&AppHandle> for App {
    fn from(app: &AppHandle) -> Self {
        App::Tauri(app.clone())
    }
}

impl App {
    pub(crate) fn settings(&self) -> &SettingsStore {
        match self {
            App::Tauri(app) => app.state::<SettingsStore>().inner(),
            #[cfg(test)]
            App::Fake(fake) => &fake.settings,
        }
    }

    pub(crate) fn diagnostics(&self) -> &DiagnosticsStore {
        match self {
            App::Tauri(app) => app.state::<DiagnosticsStore>().inner(),
            #[cfg(test)]
            App::Fake(fake) => &fake.diagnostics,
        }
    }

    pub(crate) fn candidates(&self) -> &CandidateStore {
        match self {
            App::Tauri(app) => app.state::<CandidateStore>().inner(),
            #[cfg(test)]
            App::Fake(fake) => &fake.candidates,
        }
    }

    pub(crate) fn screen_words(&self) -> &ScreenWordStore {
        match self {
            App::Tauri(app) => app.state::<ScreenWordStore>().inner(),
            #[cfg(test)]
            App::Fake(fake) => &fake.screen_words,
        }
    }

    /// The shortcut service (Esc while recording); none in a test.
    pub(crate) fn hotkeys(&self) -> Option<&HotkeyService> {
        match self {
            App::Tauri(app) => app.try_state::<HotkeyService>().map(|state| state.inner()),
            #[cfg(test)]
            App::Fake(_) => None,
        }
    }

    /// Takes Esc as the cancel key or gives it back (posted, not awaited). Returns whether
    /// the request was posted; a test records it.
    pub(crate) fn set_escape(&self, wanted: bool) -> bool {
        match self {
            App::Tauri(_) => self
                .hotkeys()
                .is_some_and(|service| service.set_escape(wanted)),
            #[cfg(test)]
            App::Fake(fake) => {
                fake.record("escape", &wanted);
                fake.escape_on.store(wanted, Ordering::Release);
                true
            }
        }
    }

    /// Windows refused Esc (another program holds it).
    pub(crate) fn escape_refused(&self) -> bool {
        match self {
            App::Tauri(_) => self
                .hotkeys()
                .is_some_and(|service| service.escape() == crate::desktop::hotkeys::ESCAPE_REFUSED),
            #[cfg(test)]
            App::Fake(fake) => fake.escape_refused.load(Ordering::Acquire),
        }
    }

    /// Esc is taken as the cancel key. A test: asked for (or not given back) and not held
    /// by another program.
    pub(crate) fn escape_held(&self) -> bool {
        match self {
            App::Tauri(_) => self
                .hotkeys()
                .is_some_and(|service| service.escape() == crate::desktop::hotkeys::ESCAPE_HELD),
            #[cfg(test)]
            App::Fake(fake) => {
                !fake.escape_refused.load(Ordering::Acquire)
                    && (fake.escape_on.load(Ordering::Acquire)
                        || fake.escape_kept.load(Ordering::Acquire))
            }
        }
    }

    pub(crate) fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        match self {
            App::Tauri(app) => {
                let _ = app.emit(event, payload);
            }
            #[cfg(test)]
            App::Fake(fake) => fake.record(event, &payload),
        }
    }

    pub(crate) fn emit_to<S: serde::Serialize + Clone>(
        &self,
        label: &str,
        event: &str,
        payload: S,
    ) {
        match self {
            App::Tauri(app) => {
                let _ = app.emit_to(label, event, payload);
            }
            #[cfg(test)]
            App::Fake(fake) => fake.record(event, &payload),
        }
    }

    /// Tells the user. The settings window is usually closed, so it is also shown briefly on
    /// screen, unless the recording indicator is up.
    pub(super) fn notice(&self, message: &str) {
        self.emit("user_notice", message);
        self.flash(message);
    }

    /// Tells the user a recording's outcome: shown once the indicator closes, never dropped.
    pub(super) fn outcome_notice(&self, message: &str) {
        self.emit("user_notice", message);
        self.flash_outcome(message);
    }

    pub(crate) fn flash(&self, message: &str) {
        match self {
            App::Tauri(app) => crate::desktop::overlay::flash(app, message),
            #[cfg(test)]
            App::Fake(fake) => fake.record("flash", &message),
        }
    }

    pub(crate) fn flash_outcome(&self, message: &str) {
        match self {
            App::Tauri(app) => crate::desktop::overlay::flash_outcome(app, message),
            #[cfg(test)]
            App::Fake(fake) => fake.record("flash_outcome", &message),
        }
    }

    pub(crate) fn transcribing(&self) {
        match self {
            App::Tauri(app) => crate::desktop::overlay::transcribing(app),
            #[cfg(test)]
            App::Fake(fake) => fake.record("transcribing", &()),
        }
    }

    pub(crate) fn polishing(&self) {
        match self {
            App::Tauri(app) => crate::desktop::overlay::polishing(app),
            #[cfg(test)]
            App::Fake(fake) => fake.record("polishing", &()),
        }
    }

    /// Live text above the indicator. Only its arrival is recorded in a test, never the
    /// words.
    pub(crate) fn preview_text(&self, confirmed: &str, guess: &str) {
        match self {
            App::Tauri(app) => crate::desktop::overlay::preview_text(app, confirmed, guess),
            #[cfg(test)]
            App::Fake(fake) => {
                let _ = (confirmed, guess);
                fake.record("preview_text", &());
            }
        }
    }

    /// The settings window, opened when the model is missing.
    pub(crate) fn show_main_window(&self) {
        match self {
            App::Tauri(app) => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            #[cfg(test)]
            App::Fake(fake) => fake.record("show_main_window", &()),
        }
    }

    /// The question about this PC's memory, built off the caller's thread: creating a
    /// window waits for the main thread.
    pub(crate) fn ask_about_memory(&self) {
        match self {
            App::Tauri(app) => {
                let app = app.clone();
                std::thread::spawn(move || {
                    let _ = crate::memory::prompt::show(&app);
                });
            }
            #[cfg(test)]
            App::Fake(fake) => fake.record("memory_prompt", &()),
        }
    }

    /// The recording indicator; a test notes when it is shown and closed.
    pub(crate) fn overlay(&self) -> Overlay {
        match self {
            App::Tauri(app) => Overlay::Window(RecordingOverlay::new(app.clone())),
            #[cfg(test)]
            App::Fake(fake) => Overlay::Fake(fake.clone()),
        }
    }

    pub(crate) fn model_roots(&self) -> Result<crate::recognizer::models::ModelRoots, String> {
        match self {
            App::Tauri(app) => crate::paths::model_roots(app),
            #[cfg(test)]
            App::Fake(_) => Err("no model folders in a test".into()),
        }
    }

    /// The model used in place of the saved one: named for development, or a test's.
    pub(crate) fn fixed_model(&self) -> Option<crate::recognizer::models::ModelSelection> {
        match self {
            App::Tauri(_) => std::env::var_os("VOICEWEAVE_MODEL_DIR").map(|directory| {
                crate::recognizer::models::ModelSelection {
                    preset: "external".into(),
                    directory: directory.into(),
                }
            }),
            #[cfg(test)]
            App::Fake(fake) => Some(fake.model.clone()),
        }
    }

    /// Checks the model's files against the catalog (blocking). A test's model holds nothing
    /// real, whatever its preset.
    pub(crate) fn verify_model(
        &self,
        model: &crate::recognizer::models::ModelSelection,
    ) -> Result<(), crate::recognizer::models::ModelError> {
        match self {
            App::Tauri(_) => crate::recognizer::models::verify(model),
            #[cfg(test)]
            App::Fake(_) => Ok(()),
        }
    }

    pub(crate) fn cuda_dir(&self) -> Option<PathBuf> {
        match self {
            App::Tauri(app) => crate::recognizer::cuda::usable_dir(app),
            #[cfg(test)]
            App::Fake(fake) => fake.cuda_dir(),
        }
    }

    /// The recognizer's program, its arguments and folder.
    pub(crate) fn worker_command(&self) -> Result<(PathBuf, Vec<String>, PathBuf), String> {
        match self {
            App::Tauri(app) => crate::paths::worker_program(app).map(|(exe, args, cwd)| {
                (exe, args.iter().map(|&arg| arg.to_owned()).collect(), cwd)
            }),
            #[cfg(test)]
            App::Fake(fake) => Ok(fake.worker.clone()),
        }
    }

    /// Recognizes a recording on Groq (blocking). A test answers from its script: nothing is
    /// sent, and no saved key is read.
    pub(crate) fn transcribe_in_cloud(
        &self,
        samples: &[f32],
        hints: &[String],
        english: bool,
        traces: &Mutex<Vec<Arc<Mutex<CloudTrace>>>>,
        abandoned: &dyn Fn() -> bool,
    ) -> Result<(String, &'static str), CloudError> {
        match self {
            App::Tauri(_) => crate::cloud::transcribe(samples, hints, english, traces, abandoned),
            #[cfg(test)]
            App::Fake(fake) => fake.transcribe_in_cloud(samples, hints, english, abandoned),
        }
    }

    /// Writes the draft (blocking). A test answers for the outside services from its script;
    /// the local AI is asked in both (a test's settings point to a stand-in for Ollama).
    pub(super) fn write_draft(
        &self,
        polish: &PolishSettings,
        original: &str,
        context: &crate::polish::Context,
        cancel: &CancelToken,
    ) -> (Result<String, DraftError>, Vec<CloudDraft>) {
        match self {
            #[cfg(test)]
            App::Fake(fake) if polish.provider != "local" => fake.write_draft(original),
            _ => super::draft::write_draft(polish, original, context, cancel),
        }
    }

    /// The text the user copied, for compose mode to refer to; never the real clipboard in
    /// a test.
    pub(crate) fn copied_reference(&self) -> Option<String> {
        match self {
            App::Tauri(_) => crate::desktop::input::copied_reference(),
            #[cfg(test)]
            App::Fake(fake) => fake.copied.lock().expect("fake clipboard").clone(),
        }
    }

    /// What the screen shows around `target` (blocking).
    pub(crate) fn read_screen(&self, target: Target, vocabulary: &[String]) -> ScreenRead {
        match self {
            App::Tauri(_) => {
                crate::desktop::screen::collect(target.foreground_handle(), vocabulary)
            }
            #[cfg(test)]
            App::Fake(fake) => {
                let shown = fake.screen.lock().expect("fake screen").clone();
                crate::desktop::screen::summarize(&shown, vocabulary)
            }
        }
    }

    /// The text box typed into, to be read by the calling thread; None: Windows gives none.
    pub(super) fn typed_field(&self, target: Target) -> Option<TypedField> {
        match self {
            App::Tauri(_) => Field::of(target).map(TypedField::Window),
            #[cfg(test)]
            App::Fake(fake) => Some(TypedField::Fake(fake.clone())),
        }
    }

    /// The NVIDIA GPU's memory now, None without one (blocking).
    pub(crate) fn gpu_memory(&self) -> Option<GpuMemory> {
        match self {
            App::Tauri(_) => crate::gpu::snapshot(),
            #[cfg(test)]
            App::Fake(fake) => fake.gpu_memory(),
        }
    }

    /// The same, off the async runtime.
    pub(crate) async fn gpu_memory_now(&self) -> Option<GpuMemory> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || app.gpu_memory())
            .await
            .ok()
            .flatten()
    }

    /// This PC's memory now, None when it cannot be told.
    pub(crate) fn memory_now(&self) -> Option<MemoryState> {
        match self {
            App::Tauri(_) => MemoryState::now(),
            #[cfg(test)]
            App::Fake(fake) => *fake.memory.lock().expect("fake memory"),
        }
    }

    /// What to say when this PC is short of memory, at most every ten minutes; nothing in a
    /// test, whatever the PC running it is like.
    pub(crate) fn memory_advice(&self) -> Option<&'static str> {
        match self {
            App::Tauri(_) => crate::memory::apps::advice_now(),
            #[cfg(test)]
            App::Fake(_) => None,
        }
    }

    /// Types or copies the text (blocking: called off the async runtime). In a test the
    /// text is kept by the fake, and nothing reaches the keyboard or the clipboard.
    pub(crate) fn deliver(
        &self,
        text: &str,
        target: Option<Target>,
        cancel: &CancelToken,
    ) -> DeliveryOutcome {
        match self {
            App::Tauri(_) => crate::desktop::input::deliver(text, target, &|| cancel.cancelled()),
            #[cfg(test)]
            App::Fake(fake) => fake.deliver(text, target, cancel),
        }
    }
}

/// The text box typed into; a test's shows what its script says.
pub(super) enum TypedField {
    Window(Field),
    #[cfg(test)]
    Fake(Arc<super::fake::FakeApp>),
}

impl TypedField {
    /// None: the typed text is not to be seen (yet).
    pub(super) fn look(&mut self, holds: &dyn Fn(&str) -> bool) -> Option<Look> {
        match self {
            TypedField::Window(field) => field.look(holds),
            #[cfg(test)]
            TypedField::Fake(fake) => fake.look_at_field(),
        }
    }
}

/// The recording indicator; a test only notes when it is shown, changed and closed.
pub(crate) enum Overlay {
    Window(RecordingOverlay),
    #[cfg(test)]
    Fake(Arc<super::fake::FakeApp>),
}

impl Overlay {
    pub(crate) fn show(
        &self,
        target: Option<Target>,
        preview: bool,
        cloud: bool,
        english: bool,
    ) -> tauri::Result<()> {
        match self {
            Overlay::Window(overlay) => overlay.show(target, preview, cloud, english),
            #[cfg(test)]
            Overlay::Fake(fake) => {
                fake.indicator(true);
                Ok(())
            }
        }
    }

    pub(crate) fn hide(&self) {
        match self {
            Overlay::Window(overlay) => overlay.hide(),
            #[cfg(test)]
            Overlay::Fake(fake) => fake.indicator(false),
        }
    }

    /// Closes the indicator if it is still up. Unlike `hide`, does nothing otherwise: a
    /// notice shown after the indicator closed stays.
    pub(crate) fn close(&self) {
        match self {
            Overlay::Window(overlay) => {
                if crate::desktop::overlay::indicator_shown() {
                    overlay.hide();
                }
            }
            #[cfg(test)]
            Overlay::Fake(fake) => fake.indicator(false),
        }
    }

    pub(crate) fn transcribing(&self) {
        match self {
            Overlay::Window(overlay) => overlay.transcribing(),
            #[cfg(test)]
            Overlay::Fake(fake) => fake.record("recognizing", &()),
        }
    }

    pub(crate) fn level(&self, level: f32) {
        match self {
            Overlay::Window(overlay) => overlay.level(level),
            #[cfg(test)]
            Overlay::Fake(_) => {}
        }
    }

    pub(crate) fn seconds_left(&self, left: Option<u64>) {
        match self {
            Overlay::Window(overlay) => overlay.seconds_left(left),
            #[cfg(test)]
            Overlay::Fake(_) => {}
        }
    }
}
