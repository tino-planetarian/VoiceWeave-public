//! The small file that keeps recent errors, slow recordings and a few counts across
//! restarts.

use super::record::{ErrorRecord, SlowRecord};
use super::stats::{
    CorrectionStats, EchoStats, EscapeStats, GapStats, MicrophoneStats, PunctuationStats,
    ReplyStats,
};
use crate::clock::unix_now;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// Why the kept history may not be complete (review 2026-12, N-09).
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum HistoryProblem {
    /// The file was broken: it was set aside (`diagnostics-history.broken-<time>.json`),
    /// and this run started with an empty history.
    Unreadable,
    /// Broken, and it could not be set aside: left as it is, and nothing is written over
    /// it in this run (review 2026-12-09, C2-07).
    NotSetAside,
    /// From a newer version of the app: left as it is, not written in this run.
    Newer,
    /// Could not be read now (in use, no permission): left as it is, not written in this
    /// run.
    Locked,
    /// The latest records could not be written: they are lost at the next start.
    NotSaved,
}

/// The history file's format. Files without a version (0.3.16) read as version 0, which
/// is the same format.
pub(super) const HISTORY_VERSION: u32 = 1;

/// What the history file holds.
#[derive(Default, Serialize)]
pub(super) struct History {
    pub(super) schema_version: u32,
    pub(super) errors: Vec<ErrorRecord>,
    pub(super) slow: Vec<SlowRecord>,
    pub(super) gaps: GapStats,
    pub(super) microphones: MicrophoneStats,
    pub(super) escape: EscapeStats,
    pub(super) punctuation: PunctuationStats,
    pub(super) echo: EchoStats,
    pub(super) replies: ReplyStats,
    pub(super) corrections: CorrectionStats,
}

/// The file as read: each record on its own, so one a later version changed (a renamed
/// code, say) is skipped instead of losing the whole history (review 2026-12, G-17).
#[derive(Deserialize)]
struct StoredHistory {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    errors: Vec<Value>,
    #[serde(default)]
    slow: Vec<Value>,
    #[serde(default)]
    gaps: Option<Value>,
    #[serde(default)]
    microphones: Option<Value>,
    #[serde(default)]
    escape: Option<Value>,
    #[serde(default)]
    punctuation: Option<Value>,
    #[serde(default)]
    echo: Option<Value>,
    #[serde(default)]
    replies: Option<Value>,
    #[serde(default)]
    corrections: Option<Value>,
}

/// Why a history file was not read.
enum ReadProblem {
    Broken,
    Newer,
    Locked,
}

/// Read the history file. Ok(None): there is none yet. Err: it is there but cannot be used.
fn read(path: &Path) -> Result<Option<History>, ReadProblem> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ReadProblem::Locked),
    };
    let stored: StoredHistory = serde_json::from_slice(&bytes).map_err(|_| ReadProblem::Broken)?;
    if stored.schema_version > HISTORY_VERSION {
        return Err(ReadProblem::Newer);
    }
    fn each<T: DeserializeOwned>(values: Vec<Value>) -> Vec<T> {
        let read = |value| serde_json::from_value(value).ok();
        values.into_iter().filter_map(read).collect()
    }
    fn one<T: DeserializeOwned + Default>(value: Option<Value>) -> T {
        value
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    }
    Ok(Some(History {
        schema_version: HISTORY_VERSION,
        errors: each(stored.errors),
        slow: each(stored.slow),
        gaps: one(stored.gaps),
        microphones: one(stored.microphones),
        escape: one(stored.escape),
        punctuation: one(stored.punctuation),
        echo: one(stored.echo),
        replies: one(stored.replies),
        corrections: one(stored.corrections),
    }))
}

/// The history at `path`, marked as from an earlier run, and why it is not complete if it
/// is not. A missing file is an empty history; a broken one is set aside (as
/// `<name>.broken-<time>.json`, never replacing an earlier one).
pub(super) fn open(path: &Path) -> (History, Option<HistoryProblem>) {
    let problem = match read(path) {
        Ok(history) => {
            let mut history = history.unwrap_or_default();
            history.errors.truncate(HISTORY_LIMIT);
            history.slow.truncate(HISTORY_LIMIT);
            for record in &mut history.errors {
                record.earlier_run = true;
            }
            for record in &mut history.slow {
                record.earlier_run = true;
            }
            return (history, None);
        }
        Err(ReadProblem::Broken) => {
            let aside = path.with_extension(format!("broken-{}.json", unix_now()));
            if !aside.exists() && std::fs::rename(path, &aside).is_ok() {
                HistoryProblem::Unreadable
            } else {
                HistoryProblem::NotSetAside
            }
        }
        Err(ReadProblem::Newer) => HistoryProblem::Newer,
        Err(ReadProblem::Locked) => HistoryProblem::Locked,
    };
    (History::default(), Some(problem))
}

impl HistoryProblem {
    /// The file on disk is still someone's record: nothing may be written over it.
    pub(super) fn keeps_the_file(self) -> bool {
        matches!(self, Self::NotSetAside | Self::Newer | Self::Locked)
    }
}

/// Write through a temporary file, so a crash never leaves half a file.
pub(super) fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// How many recent errors and slow recordings are kept.
pub(super) const HISTORY_LIMIT: usize = 5;

pub(super) fn push_recent<T>(list: &mut Vec<T>, item: T) {
    list.insert(0, item);
    list.truncate(HISTORY_LIMIT);
}
