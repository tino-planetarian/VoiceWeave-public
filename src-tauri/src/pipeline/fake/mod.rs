//! A stand-in for the app in the pipeline's tests: settings and diagnostics in a
//! temporary folder, a script for the recognizer, the local AI and the outside services,
//! the events and notices it was given, and the text it was asked to type or copy. Nothing
//! reaches a window, the keyboard, the clipboard, the network or a saved key.

mod ollama;

use super::cancel::CancelToken;
use super::draft::DraftError;
use crate::cloud::CloudError;
use crate::desktop::field::Look;
use crate::desktop::input::{CopiedReason, DeliveryOutcome, Target};
use crate::diagnostics::{AttemptReport, CloudDraft, DiagnosticsStore};
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use crate::recognizer::models::ModelSelection;
use crate::settings::{Settings, SettingsStore};
use crate::text::candidates::{CandidateStore, ScreenWordStore};
use ollama::FakeOllama;
pub(super) use ollama::Reply;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// One request to type or copy: the text, and whether a window to type into was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Delivered {
    pub(crate) text: String,
    pub(crate) typed: bool,
}

/// What Groq answers to one recording.
#[derive(Clone, Copy)]
pub(crate) enum CloudAnswer {
    Text(&'static str),
    Fails(CloudError),
    /// No answer until the recording is cancelled (or a long time passed).
    Silent,
}

/// An outside service's draft, with what is reported of the requests.
pub(super) type FakeDraft = (Result<String, DraftError>, Vec<CloudDraft>);

pub(crate) struct FakeApp {
    pub(crate) settings: SettingsStore,
    pub(crate) diagnostics: DiagnosticsStore,
    pub(crate) candidates: CandidateStore,
    pub(crate) screen_words: ScreenWordStore,
    pub(crate) ollama: FakeOllama,
    /// The recognizer: `worker/tests/fake_worker.py pipeline <folder>`.
    pub(crate) worker: (PathBuf, Vec<String>, PathBuf),
    /// A model folder with the files a model needs, holding nothing real.
    pub(crate) model: ModelSelection,
    /// This PC has an NVIDIA GPU, and the recognizer runs on it.
    pub(crate) gpu: AtomicBool,
    /// This PC's memory, as the check before using the local AI sees it.
    pub(crate) memory: Mutex<Option<MemoryState>>,
    /// Another program holds Esc.
    pub(crate) escape_refused: AtomicBool,
    /// Esc was last asked for (true) or given back (false).
    pub(crate) escape_on: AtomicBool,
    /// Windows refuses to take Esc back from this app.
    pub(crate) escape_kept: AtomicBool,
    /// The text on the clipboard that compose mode may refer to.
    pub(crate) copied: Mutex<Option<String>>,
    /// The texts of the windows on the screen.
    pub(crate) screen: Mutex<Vec<String>>,
    /// What the text box shows after the next texts were typed, look by look.
    field: Mutex<VecDeque<Look>>,
    pub(crate) cloud: Mutex<VecDeque<CloudAnswer>>,
    pub(super) drafts: Mutex<VecDeque<FakeDraft>>,
    /// What typing or copying comes to next, in place of success.
    deliveries: Mutex<VecDeque<DeliveryOutcome>>,
    /// The input service has copied a text and waits (keys still held down) to type it.
    typing_held: AtomicBool,
    /// Another program holds the clipboard.
    clipboard_held: AtomicBool,
    indicator: AtomicBool,
    answers: AtomicUsize,
    events: Mutex<Vec<(String, Value)>>,
    delivered: Mutex<Vec<Delivered>>,
    folder: PathBuf,
}

impl FakeApp {
    pub(crate) fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("vw-pipeline-{}", uuid::Uuid::new_v4()));
        let model = folder.join("model");
        std::fs::create_dir_all(&model).expect("test folder");
        std::fs::create_dir_all(folder.join("answers")).expect("test folder");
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
        let fake = Self {
            settings: SettingsStore::new(folder.join("settings.json")),
            diagnostics: DiagnosticsStore::with_history(folder.join("history.json")),
            candidates: CandidateStore::default(),
            screen_words: ScreenWordStore::default(),
            ollama: FakeOllama::start(),
            worker: (
                python,
                vec![
                    "tests/fake_worker.py".into(),
                    "pipeline".into(),
                    folder.to_string_lossy().into_owned(),
                ],
                root.join("worker"),
            ),
            model: ModelSelection {
                preset: "external".into(),
                directory: model,
            },
            gpu: AtomicBool::new(false),
            memory: Mutex::new(None),
            escape_refused: AtomicBool::new(false),
            escape_on: AtomicBool::new(false),
            escape_kept: AtomicBool::new(false),
            copied: Mutex::new(None),
            screen: Mutex::new(Vec::new()),
            field: Mutex::new(VecDeque::new()),
            cloud: Mutex::new(VecDeque::new()),
            drafts: Mutex::new(VecDeque::new()),
            deliveries: Mutex::new(VecDeque::new()),
            typing_held: AtomicBool::new(false),
            clipboard_held: AtomicBool::new(false),
            indicator: AtomicBool::new(false),
            answers: AtomicUsize::new(0),
            events: Mutex::new(Vec::new()),
            delivered: Mutex::new(Vec::new()),
            folder,
        };
        // The local AI is the stand-in, used whatever the memory is like (see
        // `short_of_memory`).
        fake.change_settings(|settings| {
            settings.polish.endpoint = fake.ollama.endpoint();
            settings.punctuation.auto_rules_when_low_memory = false;
        });
        fake
    }

    /// The PC runs short of memory, and the local AI is held back for it.
    pub(crate) fn short_of_memory(&self) {
        *self.memory.lock().expect("fake memory") = Some(MemoryState {
            load_percent: 97,
            available_mb: 500,
            commit_percent: 97,
            commit_free_mb: Some(500),
        });
    }

    pub(crate) fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.load().expect("test settings").into_settings();
        change(&mut settings);
        let revision = settings.revision;
        self.settings
            .save(&settings, revision)
            .expect("valid test settings");
    }

    /// The recognizer's next answers to requests of `kind` ("transcribe", "stream_step" or
    /// "prepare"), in order; see `worker/tests/fake_worker.py`.
    pub(crate) fn recognizer(&self, kind: &str, answers: impl IntoIterator<Item = Value>) {
        for answer in answers {
            let number = self.answers.fetch_add(1, Ordering::AcqRel);
            let file = self
                .folder
                .join("answers")
                .join(format!("{kind}-{number:04}"));
            let unfinished = file.with_extension("tmp");
            std::fs::write(&unfinished, answer.to_string()).expect("test answer");
            std::fs::rename(unfinished, file).expect("test answer");
        }
    }

    /// The recordings the recognizer hears next.
    pub(crate) fn hears(&self, texts: &[&str]) {
        self.recognizer(
            "transcribe",
            texts.iter().map(|text| json!({ "text": text })),
        );
    }

    /// What the recognizer was asked, in order: `kind`, `samples`, `hints`, `context`,
    /// `topics`, `language`. The readiness check after a preparation is left out.
    pub(crate) fn asked(&self, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.folder.join("requests"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|request| request["kind"] == kind)
            .collect()
    }

    /// The recognizer keeps an answer marked `"hold": true` back until `hold_answer(false)`.
    pub(crate) fn hold_answer(&self, hold: bool) {
        self.hold("hold_answer", hold);
    }

    /// The recognizer's preparation waits (a slow model load) until `hold_prepare(false)`.
    pub(crate) fn hold_prepare(&self, hold: bool) {
        self.hold("hold_prepare", hold);
    }

    /// A text to be typed waits, copied already, until `hold_typing(false)` or a cancel.
    pub(crate) fn hold_typing(&self, hold: bool) {
        self.typing_held.store(hold, Ordering::Release);
    }

    /// Nothing can be copied until `hold_clipboard(false)` or a cancel.
    pub(crate) fn hold_clipboard(&self, hold: bool) {
        self.clipboard_held.store(hold, Ordering::Release);
    }

    /// The next text is not typed or copied as asked: this comes of it.
    pub(crate) fn delivery_ends(&self, outcome: DeliveryOutcome) {
        self.deliveries
            .lock()
            .expect("fake delivery")
            .push_back(outcome);
    }

    /// The microphone was let go: noted with whether the recognizer still ran then.
    pub(crate) fn microphone_released(&self) {
        self.record("microphone_released", &self.recognizer_runs());
    }

    fn recognizer_runs(&self) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        let id = std::fs::read_to_string(self.folder.join("recognizer")).unwrap_or_default();
        let Ok(id) = id.parse() else { return false };
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            if process.is_null() {
                return false;
            }
            let runs = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
            CloseHandle(process);
            runs
        }
    }

    fn hold(&self, name: &str, hold: bool) {
        let file = self.folder.join(name);
        if hold {
            std::fs::write(file, b"").expect("hold file");
        } else {
            let _ = std::fs::remove_file(file);
        }
    }

    pub(crate) fn cuda_dir(&self) -> Option<PathBuf> {
        self.gpu
            .load(Ordering::Acquire)
            .then(|| self.folder.clone())
    }

    pub(crate) fn gpu_memory(&self) -> Option<GpuMemory> {
        self.gpu.load(Ordering::Acquire).then_some(GpuMemory {
            used_mb: 3_000,
            total_mb: 6_000,
            ollama: false,
            other_programs: 0,
        })
    }

    pub(crate) fn transcribe_in_cloud(
        &self,
        samples: &[f32],
        hints: &[String],
        english: bool,
        abandoned: &dyn Fn() -> bool,
    ) -> Result<(String, &'static str), CloudError> {
        self.record(
            "asked_groq",
            &json!({"samples": samples.len(), "hints": hints, "english": english}),
        );
        let answer = self.cloud.lock().expect("fake cloud").pop_front();
        match answer {
            Some(CloudAnswer::Text(text)) => Ok((text.to_owned(), "fake-model")),
            Some(CloudAnswer::Fails(error)) => Err(error),
            Some(CloudAnswer::Silent) => {
                for _ in 0..1_000 {
                    if abandoned() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(CloudError::Timeout)
            }
            None => Err(CloudError::Unreachable),
        }
    }

    pub(crate) fn field_shows(&self, looks: &[Look]) {
        *self.field.lock().expect("fake field") = looks.iter().cloned().collect();
    }

    pub(crate) fn look_at_field(&self) -> Option<Look> {
        self.record("field_read", &());
        self.field.lock().expect("fake field").pop_front()
    }

    pub(super) fn write_draft(&self, original: &str) -> FakeDraft {
        self.record("asked_draft", &original);
        self.drafts
            .lock()
            .expect("fake drafts")
            .pop_front()
            .unwrap_or((Err(DraftError::Cloud(CloudError::Unreachable)), Vec::new()))
    }

    pub(crate) fn record<S: serde::Serialize>(&self, event: &str, payload: &S) {
        let payload = serde_json::to_value(payload).unwrap_or(Value::Null);
        self.events
            .lock()
            .expect("fake events")
            .push((event.to_owned(), payload));
    }

    /// The recording indicator was shown or closed; noted only when that changes it.
    pub(crate) fn indicator(&self, shown: bool) {
        if self.indicator.swap(shown, Ordering::AcqRel) != shown {
            self.record("indicator", &shown);
        }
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

    /// What the user sees and gets, in order: the indicator, the notices (`>` one shown
    /// over the indicator's place at once, `>>` one kept until the indicator closes), and
    /// the text typed or copied.
    pub(crate) fn story(&self) -> Vec<String> {
        self.events
            .lock()
            .expect("fake events")
            .iter()
            .filter_map(|(event, payload)| {
                let text = payload.as_str().unwrap_or_default();
                Some(match event.as_str() {
                    "flash" => format!("> {text}"),
                    "flash_outcome" => format!(">> {text}"),
                    "typed" => format!("typed: {text}"),
                    "copied" => format!("copied: {text}"),
                    "indicator" if payload == &json!(true) => "[recording".into(),
                    "indicator" => "closed]".into(),
                    "polishing" => "polishing".into(),
                    "memory_prompt" | "show_main_window" => event.clone(),
                    _ => return None,
                })
            })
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
                "typed" | "copied" => Some(None),
                _ => None,
            })
            .collect()
    }

    /// What came with each `event`, in order.
    pub(crate) fn events(&self, event: &str) -> Vec<Value> {
        self.events
            .lock()
            .expect("fake events")
            .iter()
            .filter(|(name, _)| name == event)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    /// The report of the recording that ended last.
    pub(crate) fn report(&self) -> AttemptReport {
        self.diagnostics
            .snapshot()
            .latest
            .expect("a finished recording")
    }

    pub(crate) fn delivered(&self) -> Vec<Delivered> {
        self.delivered.lock().expect("fake delivery").clone()
    }

    /// Like the input service: a cancellation since the recording stopped wins, then a
    /// window means typing, and no window means copying. A cancellation while a copied text
    /// waits to be typed leaves it on the clipboard.
    pub(crate) fn deliver(
        &self,
        text: &str,
        target: Option<Target>,
        cancel: &CancelToken,
    ) -> DeliveryOutcome {
        if self.clipboard_held.load(Ordering::Acquire) {
            self.record("clipboard_busy", &());
        }
        while self.clipboard_held.load(Ordering::Acquire) && !cancel.cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        if cancel.cancelled() {
            return DeliveryOutcome::Cancelled;
        }
        let scripted = self.deliveries.lock().expect("fake delivery").pop_front();
        if let Some(outcome) = scripted {
            return outcome;
        }
        let typed = target.is_some();
        while typed && self.typing_held.load(Ordering::Acquire) {
            if cancel.cancelled() {
                return DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.record(if typed { "typed" } else { "copied" }, &text);
        self.delivered
            .lock()
            .expect("fake delivery")
            .push(Delivered {
                text: text.to_owned(),
                typed,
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
