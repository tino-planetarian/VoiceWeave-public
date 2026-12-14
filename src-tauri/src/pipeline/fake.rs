//! A stand-in for the app in the pipeline's tests: settings and diagnostics in a
//! temporary folder, the events and notices it was given, and the text it was asked to
//! type or copy. Nothing reaches a window, the keyboard or the clipboard.

use crate::candidates::{CandidateStore, ScreenWordStore};
use crate::diagnostics::DiagnosticsStore;
use crate::input::{CopiedReason, DeliveryOutcome, Target};
use crate::models::ModelSelection;
use crate::settings::SettingsStore;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// One request to type or copy: the text, and whether a window to type into was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Delivered {
    pub(crate) text: String,
    pub(crate) typed: bool,
}

pub(crate) struct FakeApp {
    pub(crate) settings: SettingsStore,
    pub(crate) diagnostics: DiagnosticsStore,
    pub(crate) candidates: CandidateStore,
    pub(crate) screen_words: ScreenWordStore,
    /// The recognizer: `worker/tests/fake_worker.py pipeline <hold>`; a preparation waits
    /// while the file `hold_prepare` exists.
    pub(crate) worker: (PathBuf, Vec<String>, PathBuf),
    /// A model folder with the files a model needs, holding nothing real.
    pub(crate) model: ModelSelection,
    /// The lock screen is shown (what `set_screen_locked` tells the real app).
    pub(crate) locked: AtomicBool,
    /// Another program holds Esc.
    pub(crate) escape_refused: AtomicBool,
    /// Esc was last asked for (true) or given back (false).
    pub(crate) escape_on: AtomicBool,
    /// Windows refuses to take Esc back from this app.
    pub(crate) escape_kept: AtomicBool,
    events: Mutex<Vec<(String, serde_json::Value)>>,
    delivered: Mutex<Vec<Delivered>>,
    folder: PathBuf,
}

impl FakeApp {
    pub(crate) fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("vw-pipeline-{}", uuid::Uuid::new_v4()));
        let model = folder.join("model");
        std::fs::create_dir_all(&model).expect("test folder");
        for name in [
            "config.json",
            "model.bin",
            "tokenizer.json",
            "vocabulary.txt",
        ] {
            std::fs::write(model.join(name), b"x").expect("test model file");
        }
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .to_path_buf();
        let python = std::env::var_os("VOICEWEAVE_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(".venv/Scripts/python.exe"));
        Self {
            settings: SettingsStore::new(folder.join("settings.json")),
            diagnostics: DiagnosticsStore::with_history(folder.join("history.json")),
            candidates: CandidateStore::default(),
            screen_words: ScreenWordStore::default(),
            worker: (
                python,
                vec![
                    "tests/fake_worker.py".into(),
                    "pipeline".into(),
                    folder.join("hold_prepare").to_string_lossy().into_owned(),
                ],
                root.join("worker"),
            ),
            model: ModelSelection {
                preset: "external".into(),
                directory: model,
            },
            locked: AtomicBool::new(false),
            escape_refused: AtomicBool::new(false),
            escape_on: AtomicBool::new(false),
            escape_kept: AtomicBool::new(false),
            events: Mutex::new(Vec::new()),
            delivered: Mutex::new(Vec::new()),
            folder,
        }
    }

    pub(crate) fn record<S: serde::Serialize>(&self, event: &str, payload: &S) {
        let payload = serde_json::to_value(payload).unwrap_or(serde_json::Value::Null);
        self.events
            .lock()
            .expect("fake events")
            .push((event.to_owned(), payload));
    }

    /// The notices shown to the user (their fixed wording).
    pub(crate) fn notices(&self) -> Vec<String> {
        self.events
            .lock()
            .expect("fake events")
            .iter()
            .filter(|(event, _)| event == "user_notice")
            .filter_map(|(_, payload)| payload.as_str().map(str::to_owned))
            .collect()
    }

    /// The Esc requests and deliveries, in order: `Some(wanted)` for Esc, `None` for a
    /// delivery.
    pub(crate) fn escape_and_delivery(&self) -> Vec<Option<bool>> {
        self.events
            .lock()
            .expect("fake events")
            .iter()
            .filter_map(|(event, payload)| match event.as_str() {
                "escape" => Some(payload.as_bool()),
                "delivered" => Some(None),
                _ => None,
            })
            .collect()
    }

    /// The recognizer's preparation waits (a slow model load) until `hold(false)`.
    pub(crate) fn hold_prepare(&self, hold: bool) {
        let file = self.folder.join("hold_prepare");
        if hold {
            std::fs::write(file, b"").expect("hold file");
        } else {
            let _ = std::fs::remove_file(file);
        }
    }

    pub(crate) fn delivered(&self) -> Vec<Delivered> {
        self.delivered.lock().expect("fake delivery").clone()
    }

    /// Like the input service: a cancellation since the recording stopped wins, then a
    /// window means typing, and no window means copying.
    pub(crate) fn deliver(
        &self,
        text: &str,
        target: Option<Target>,
        cancellation: &AtomicU64,
        expected_generation: u64,
    ) -> DeliveryOutcome {
        if cancellation.load(Ordering::Acquire) != expected_generation {
            return DeliveryOutcome::Cancelled;
        }
        self.record("delivered", &());
        self.delivered
            .lock()
            .expect("fake delivery")
            .push(Delivered {
                text: text.to_owned(),
                typed: target.is_some(),
            });
        match target {
            Some(_) => DeliveryOutcome::SentUnverified,
            None => DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget),
        }
    }
}

impl Drop for FakeApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
