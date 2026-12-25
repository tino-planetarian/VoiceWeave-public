//! What became of the requests to the local AI, for the diagnostics. Counts and times only,
//! never text.

use crate::ollama::OllamaError;
use serde::{Deserialize, Serialize};

/// What became of local-model punctuation requests. Counts only, never text.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PunctuationCalls {
    #[serde(default)]
    pub asked: u64,
    /// The answer's marks were used.
    #[serde(default)]
    pub used: u64,
    /// The answer changed too many characters to line up with the text.
    #[serde(default)]
    pub changed: u64,
    /// Not answered in time: the rules were used.
    #[serde(default)]
    pub late: u64,
    /// Any other failure (not reachable, an error, an empty answer).
    #[serde(default)]
    pub failed: u64,
    /// Not sent, not in `asked`: too little of the time limit was left for an answer that
    /// is used only whole (the sentence-end judging, from 0.3.25).
    #[serde(default)]
    pub skipped: u64,
}

impl PunctuationCalls {
    /// Count one request: its result, or None when it did not finish in time.
    pub fn note<T>(&mut self, result: Option<&Result<T, OllamaError>>) {
        self.asked += 1;
        let slot = match result {
            None => &mut self.late,
            Some(Ok(_)) => &mut self.used,
            Some(Err(OllamaError::Changed)) => &mut self.changed,
            Some(Err(OllamaError::Timeout)) => &mut self.late,
            Some(Err(_)) => &mut self.failed,
        };
        *slot += 1;
    }

    pub fn add(&mut self, other: PunctuationCalls) {
        self.asked += other.asked;
        self.used += other.used;
        self.changed += other.changed;
        self.late += other.late;
        self.failed += other.failed;
        self.skipped += other.skipped;
    }
}

/// One step of the local-model punctuation of a recording (from 0.3.24).
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PunctuationStep {
    /// Wall time of the step.
    #[serde(default)]
    pub ms: u64,
    /// Of that, the time Ollama spent loading the model (from its answers; None when no
    /// answer came). A large value means the model was not loaded yet.
    #[serde(default)]
    pub load_ms: Option<u64>,
    #[serde(default)]
    pub calls: PunctuationCalls,
    /// How many 、 and 。 the step added (negative: removed; a 、 the model made a 。
    /// counts as -1 and +1). Counts only, never text (2026-12-14: whether the model added
    /// anything the rules had not).
    #[serde(default)]
    pub commas: i32,
    #[serde(default)]
    pub stops: i32,
}

/// The two steps of the local-model punctuation after a recording: filling stretches
/// without any mark, and judging which commas end a sentence (2026-12-14: the first
/// recording's 5 s could not be put on either).
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PunctuationSteps {
    #[serde(default)]
    pub fill: Option<PunctuationStep>,
    #[serde(default)]
    pub judge: Option<PunctuationStep>,
}
