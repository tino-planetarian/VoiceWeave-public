//! What the pipeline uses of the app around it: settings and diagnostics, events to the
//! windows, the recording indicator, the keys, and typing or copying the text. Everything
//! goes through `App`, so the main loop can run in a test without windows, keystrokes or
//! the clipboard (`App::Fake`).

use crate::candidates::{CandidateStore, ScreenWordStore};
use crate::diagnostics::DiagnosticsStore;
use crate::hotkeys::HotkeyService;
use crate::input::{DeliveryOutcome, Target};
use crate::overlay::RecordingOverlay;
use crate::settings::SettingsStore;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone)]
pub(crate) enum App {
    Tauri(AppHandle),
    #[cfg(test)]
    Fake(std::sync::Arc<super::fake::FakeApp>),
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
                .is_some_and(|service| service.escape() == crate::hotkeys::ESCAPE_REFUSED),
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
                .is_some_and(|service| service.escape() == crate::hotkeys::ESCAPE_HELD),
            #[cfg(test)]
            App::Fake(fake) => {
                !fake.escape_refused.load(Ordering::Acquire)
                    && (fake.escape_on.load(Ordering::Acquire)
                        || fake.escape_kept.load(Ordering::Acquire))
            }
        }
    }

    /// The lock screen (or another secure desktop) is shown: no recording starts. A test
    /// keeps its own, so tests running together do not lock each other.
    pub(crate) fn screen_locked(&self) -> bool {
        match self {
            App::Tauri(_) => super::SCREEN_LOCKED.load(Ordering::Acquire),
            #[cfg(test)]
            App::Fake(fake) => fake.locked.load(Ordering::Acquire),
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

    pub(crate) fn flash(&self, message: &str) {
        match self {
            App::Tauri(app) => crate::overlay::flash(app, message),
            #[cfg(test)]
            App::Fake(fake) => fake.record("flash", &message),
        }
    }

    pub(crate) fn flash_outcome(&self, message: &str) {
        match self {
            App::Tauri(app) => crate::overlay::flash_outcome(app, message),
            #[cfg(test)]
            App::Fake(fake) => fake.record("flash_outcome", &message),
        }
    }

    pub(crate) fn transcribing(&self) {
        match self {
            App::Tauri(app) => crate::overlay::transcribing(app),
            #[cfg(test)]
            App::Fake(fake) => fake.record("transcribing", &()),
        }
    }

    pub(crate) fn polishing(&self) {
        match self {
            App::Tauri(app) => crate::overlay::polishing(app),
            #[cfg(test)]
            App::Fake(fake) => fake.record("polishing", &()),
        }
    }

    /// Live text above the indicator. Only its arrival is recorded in a test, never the
    /// words.
    pub(crate) fn preview_text(&self, confirmed: &str, guess: &str) {
        match self {
            App::Tauri(app) => crate::overlay::preview_text(app, confirmed, guess),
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
                    let _ = crate::memory_prompt::show(&app);
                });
            }
            #[cfg(test)]
            App::Fake(fake) => fake.record("memory_prompt", &()),
        }
    }

    /// The recording indicator; a test has none.
    pub(crate) fn overlay(&self) -> Overlay {
        match self {
            App::Tauri(app) => Overlay(Some(RecordingOverlay::new(app.clone()))),
            #[cfg(test)]
            App::Fake(_) => Overlay(None),
        }
    }

    pub(crate) fn model_roots(&self) -> Result<crate::models::ModelRoots, String> {
        match self {
            App::Tauri(app) => crate::model_roots(app),
            #[cfg(test)]
            App::Fake(_) => Err("no model folders in a test".into()),
        }
    }

    /// The model a test uses in place of the saved one.
    pub(crate) fn fixed_model(&self) -> Option<crate::models::ModelSelection> {
        match self {
            App::Tauri(_) => None,
            #[cfg(test)]
            App::Fake(fake) => Some(fake.model.clone()),
        }
    }

    pub(crate) fn cuda_dir(&self) -> Option<PathBuf> {
        match self {
            App::Tauri(app) => crate::cuda_dir(app),
            #[cfg(test)]
            App::Fake(_) => None,
        }
    }

    /// The recognizer's program, its arguments and folder.
    pub(crate) fn worker_command(&self) -> Result<(PathBuf, Vec<String>, PathBuf), String> {
        match self {
            App::Tauri(app) => crate::worker_command(app).map(|(exe, mut args, cwd)| {
                // The self-check flag is for the settings window's test, not this worker.
                args.pop();
                (exe, args.into_iter().map(str::to_owned).collect(), cwd)
            }),
            #[cfg(test)]
            App::Fake(fake) => Ok(fake.worker.clone()),
        }
    }

    /// Types or copies the text (blocking: called off the async runtime). In a test the
    /// text is kept by the fake, and nothing reaches the keyboard or the clipboard.
    pub(crate) fn deliver(
        &self,
        text: &str,
        target: Option<Target>,
        cancellation: &AtomicU64,
        expected_generation: u64,
    ) -> DeliveryOutcome {
        match self {
            App::Tauri(_) => {
                crate::input::deliver_cancellable(text, target, cancellation, expected_generation)
            }
            #[cfg(test)]
            App::Fake(fake) => fake.deliver(text, target, cancellation, expected_generation),
        }
    }
}

/// The recording indicator, or nothing (a test).
pub(crate) struct Overlay(Option<RecordingOverlay>);

impl Overlay {
    pub(crate) fn show(
        &self,
        target: Option<Target>,
        preview: bool,
        cloud: bool,
        english: bool,
    ) -> tauri::Result<()> {
        match &self.0 {
            Some(overlay) => overlay.show(target, preview, cloud, english),
            None => Ok(()),
        }
    }

    pub(crate) fn hide(&self) {
        if let Some(overlay) = &self.0 {
            overlay.hide();
        }
    }

    /// Closes the indicator if it is still up. Unlike `hide`, does nothing otherwise: a
    /// notice shown after the indicator closed stays.
    pub(crate) fn close(&self) {
        if let Some(overlay) = self
            .0
            .as_ref()
            .filter(|_| crate::overlay::indicator_shown())
        {
            overlay.hide();
        }
    }

    pub(crate) fn transcribing(&self) {
        if let Some(overlay) = &self.0 {
            overlay.transcribing();
        }
    }

    pub(crate) fn level(&self, level: f32) {
        if let Some(overlay) = &self.0 {
            overlay.level(level);
        }
    }

    pub(crate) fn seconds_left(&self, left: Option<u64>) {
        if let Some(overlay) = &self.0 {
            overlay.seconds_left(left);
        }
    }
}
