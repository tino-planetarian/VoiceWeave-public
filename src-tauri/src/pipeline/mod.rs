//! From a key press to the typed text. One task (`run`) takes the commands and the
//! microphone's events in turn; the other threads reach it only through `PipelineSender`.
//!
//! - In: `sender` (the door for the keys, the tray, the lock watcher and the settings
//!   window), `inbox` (their commands and what they do during a wait), `shared`, `session`
//!   and `cancel` (what the other threads see and set).
//! - One recording: `recording` (its mode and settings), `capture` (the microphone's events),
//!   `live` (recognition while speaking, its parts in `streaming`), then `finish`, which goes through `recognition`,
//!   `transcript` with `text` (the rules), `polishing` with `draft` and `compose` (an AI's
//!   draft) and `delivery` (typing it).
//! - Around it: `desk` (progress, endings, diagnostics), `phase` (Esc and the indicator),
//!   `recognizer` and `cloud_first` (this PC's engine, and Groq), `local_ai` (Ollama's
//!   punctuation), `options` (a recording's settings), `save` (a settings change).
//! - `host` is the only way out to the windows, the keyboard, the outside services and the
//!   GPU, so the whole pipeline runs in a test (`flow_tests`) with stand-ins (`fake`).

use tauri::AppHandle;

mod cancel;
mod capture;
mod cloud_first;
mod compose;
mod coordinator;
mod delivery;
mod desk;
mod draft;
#[cfg(test)]
mod fake;
mod finish;
#[cfg(test)]
mod flow_tests;
mod host;
mod inbox;
mod live;
mod local_ai;
mod options;
mod phase;
mod polishing;
mod recognition;
mod recognizer;
mod recording;
mod run;
mod save;
mod sender;
mod session;
mod shared;
mod streaming;
mod text;
mod transcript;
mod watch;

pub(crate) use host::App;
pub use sender::PipelineSender;
pub(crate) use shared::EngineStatus;

/// The answer to a key while a recording is being recognized.
const RECOGNIZING: &str = "認識中です";

/// Starts the pipeline; it ends when every copy of the sender is gone.
pub fn start(app: &AppHandle) -> PipelineSender {
    let (sender, inbox) = PipelineSender::new();
    let shared = sender.shared.clone();
    tauri::async_runtime::spawn(run::run(App::from(app), inbox, shared));
    sender
}
