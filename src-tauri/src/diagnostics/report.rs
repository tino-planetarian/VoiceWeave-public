//! What is told about one recording: how it went (`AttemptReport`) and, when it failed,
//! where (`FailureReport`). Numbers and fixed codes only.

use super::codes::{
    CaptureFault, DiagnosticModel, FailureCode, FailureStage, Outcome, Recovery, StopDuring,
};
use crate::audio::capture::{BackendKind, Microphone};
use crate::audio::levels::{Loudness, PeakDetail};
use crate::cloud::{CloudError, CloudTrace, Timed};
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use crate::polish::PolishResult;
use crate::punctuation::{PunctuationCalls, PunctuationSteps};
use crate::recognizer::worker::{EchoChecks, FallbackReason, RecognitionPath, ReplyChecks};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FailureReport {
    pub attempt: u64,
    pub stage: FailureStage,
    pub code: FailureCode,
    pub backend_kind: Option<BackendKind>,
    /// Where a capture stream failed. Counts and milliseconds only.
    pub fault_position: Option<FaultPosition>,
    /// The PC's memory when it failed, to tell a memory shortage (other programs, a
    /// large local model) from other causes of lost audio.
    pub memory: Option<MemoryState>,
    /// The GPU's memory when recognition failed (recognition failures only).
    pub gpu: Option<GpuMemory>,
    /// Cloud mode: why the cloud failed and each request's steps, when this PC failed too
    /// (from 0.3.20). Times and numbers only.
    #[serde(default)]
    pub cloud_fallback: Option<CloudError>,
    #[serde(default)]
    pub cloud_attempts: Option<Vec<CloudTrace>>,
    /// The recording's loudest moment (from 0.3.27): see `PeakDetail`.
    #[serde(default)]
    pub peak: Option<PeakDetail>,
    /// The local-AI punctuation was held back for low memory (from 0.3.27).
    #[serde(default)]
    pub memory_hold: Option<MemoryHold>,
    /// The recording's microphone (from 0.3.35).
    #[serde(default)]
    pub microphone: Option<Microphone>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FaultPosition {
    /// Data callbacks delivered before the fatal error (0 = before any audio arrived).
    pub callback: usize,
    /// Milliseconds of audio captured before the fatal error.
    pub audio_ms: u64,
    /// All Xruns reported during the recording, including a tolerated start-up one.
    pub xruns: usize,
    /// Fatal errors after the first one (which alone decides the kind). Absent in
    /// records written before 2026-12-11.
    #[serde(default)]
    pub later_faults: usize,
    /// The longest time between two audio callbacks up to the error (ms; from 0.3.28).
    /// Longer than the capture buffer: the thread was held up and WASAPI dropped audio.
    #[serde(default)]
    pub fault_wait_ms: Option<u64>,
}

/// Time after the stop spent on recognition while speaking, by what it was doing. A stop
/// during a doubtful part waits for both: the rest of the quick try and the careful one.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(default)]
pub struct StopWaits {
    pub part_ms: u64,
    pub rescue_ms: u64,
    pub guess_ms: u64,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct Timings {
    pub capture_start_ms: Option<u64>,
    pub audio_duration_ms: Option<u64>,
    pub stop_queue_ms: Option<u64>,
    pub stream_stop_ms: Option<u64>,
    pub conversion_ms: Option<u64>,
    pub worker_roundtrip_ms: Option<u64>,
    pub worker_total_ms: Option<u64>,
    pub worker_frontend_ms: Option<u64>,
    pub worker_decode_ms: Option<u64>,
    /// After a failed recognition: preparing the engine again and recognizing the whole
    /// recording again. Not part of `worker_roundtrip_ms`, which ends at the failure.
    pub retry_ms: Option<u64>,
    pub processing_ms: Option<u64>,
    pub delivery_ms: Option<u64>,
    pub stop_to_complete_ms: Option<u64>,
    /// Waiting for the local model's draft (polishing mode only).
    pub polish_ms: Option<u64>,
    /// Waiting for the local model's punctuation (that option only).
    pub punctuation_ms: Option<u64>,
    /// From the end of the stop to the start of recognizing the rest: time the last part
    /// waited for recognition while speaking to finish (from 0.3.28).
    pub handoff_ms: Option<u64>,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AttemptReport {
    pub attempt: u64,
    pub model: DiagnosticModel,
    pub outcome: Outcome,
    pub timings: Timings,
    pub startup_xruns: Option<usize>,
    pub capture_callbacks: Option<usize>,
    pub input_frames: Option<usize>,
    /// From 0.3.35; None: unknown.
    pub microphone: Option<Microphone>,
    pub recognition_path: Option<RecognitionPath>,
    pub fallback_reason: Option<FallbackReason>,
    /// Hesitations removed (count only), when the user enabled filler removal.
    pub fillers_removed: Option<usize>,
    /// Kanji numbers written as digits and restatements shortened (counts only).
    pub numbers_tidied: Option<usize>,
    pub restatements_fixed: Option<usize>,
    /// Polishing mode only: whether a draft was made, or why the transcript was used.
    pub polish: Option<PolishResult>,
    /// Local-model punctuation: used, or why the rules were used instead.
    pub punctuation: Option<PolishResult>,
    /// Each request for local-model punctuation in this recording (parts while speaking,
    /// the rest, or the whole): how many answers were used and why the others were not.
    pub punctuation_calls: Option<PunctuationCalls>,
    /// The same requests by step, with times and model loading.
    pub punctuation_steps: Option<PunctuationSteps>,
    /// A stock subtitle line ("ご視聴ありがとうございました") was removed from the end.
    pub subtitle_tail_removed: Option<bool>,
    /// A phrase repeated over and over (a decoding loop) was collapsed to one.
    pub repeats_collapsed: Option<bool>,
    /// Paragraph breaks added before topic words (None: not tried).
    pub paragraph_breaks: Option<usize>,
    /// Words read from the input window (that option only), shown so the user can check
    /// what was used; kept in memory only.
    pub screen_terms: Option<Vec<String>>,
    /// Characters of screen text given to the drafting model (polishing with that option).
    pub screen_chars: Option<usize>,
    /// Parts recognized while the user was speaking (None: the usual path).
    pub stream_parts: Option<usize>,
    /// Of those, parts recognized again the careful way after the quick way doubted them.
    pub stream_rescued: Option<usize>,
    /// Why recognition while speaking was given up (a fixed code), if it was.
    pub stream_failure: Option<String>,
    /// Parts (while speaking and the rest) recognized again with the glossary topic's terms.
    pub topic_passes: Option<usize>,
    /// Parts recognized while speaking and the rest: checked for words copied from the
    /// earlier text (None: not recognized while speaking).
    pub echo_checks: Option<EchoChecks>,
    /// Repeated short replies at the end, checked against the audio.
    pub reply_checks: Option<ReplyChecks>,
    /// Compose mode: characters of copied reference text used (0: none). None: not compose.
    pub compose_reference_chars: Option<usize>,
    /// Compose mode: the text composed just before was offered for revision.
    pub compose_revision: Option<bool>,
    /// Cloud drafts of this attempt: service, model and time only (never the text).
    pub cloud_drafts: Option<Vec<CloudDraft>>,
    /// Where the recognizer ran: "cuda" (GPU) or "cpu".
    pub device: Option<String>,
    /// The GPU's memory during the recording (read while the user spoke).
    pub gpu: Option<GpuMemory>,
    /// The PC's memory when recording began and when processing finished: a slow
    /// recognition on a PC short of memory (parts of the model paged out) shows here.
    pub memory_start: Option<MemoryState>,
    pub memory_end: Option<MemoryState>,
    /// The local model (Ollama) this recording used for punctuation or the draft, if any.
    pub local_model: Option<String>,
    /// Recognition failed and the recording was recognized again after restarting the
    /// engine (None: no failure).
    pub recovery: Option<Recovery>,
    /// Live text: guesses of the part still being spoken, shown before it is confirmed.
    pub tentative_previews: Option<usize>,
    /// The slowest of those guesses.
    pub tentative_max_ms: Option<u64>,
    /// What recognition while speaking was doing when the stop came (from 0.3.28).
    pub stopped_during: Option<StopDuring>,
    /// How that wait divides (from 0.3.28).
    pub stop_waits: Option<StopWaits>,
    /// The longest time between two audio callbacks in this recording (ms, from 0.3.28).
    pub callback_wait_ms: Option<u64>,
    /// How loud the recording was (numbers only, never the sound): see `Loudness`.
    pub loudness: Option<Loudness>,
    /// Where the loudest moment was and how often it came near full scale: see `PeakDetail`.
    pub peak: Option<PeakDetail>,
    /// The local-AI punctuation was held back for low memory: see `MemoryHold`.
    pub memory_hold: Option<MemoryHold>,
    /// Cloud recognition failed (why) and this PC recognized the recording instead.
    pub cloud_fallback: Option<CloudError>,
    /// The Groq model that recognized the recording (cloud mode).
    pub cloud_model: Option<String>,
    /// Each cloud recognition request's steps and times (cloud mode), also when this PC's
    /// result was used: where a slow or failed request stopped.
    pub cloud_attempts: Option<Vec<CloudTrace>>,
    /// Cloud mode: this PC recognized the recording too (at once or a few seconds later)
    /// and its result was used (true), or the cloud's was (false). None: this PC was not
    /// asked, or no result was used (both failed, cancelled; review 2026-12-14, C4-09).
    pub local_used: Option<bool>,
    /// The recording stopped at a gap in the audio (an Xrun after the start).
    pub audio_gap: Option<bool>,
    /// The recording failed for another reason than a gap in the middle (review 2026-12,
    /// N-11): counted apart, so start-up trouble is not taken for a gap in speech.
    pub capture_fault: Option<CaptureFault>,
}

/// The local-AI punctuation was held back for low memory, with the amounts the decision
/// used (numbers only; from 0.3.27), so the reason can be read later: the free memory
/// against the room, the model's part still to load and the margin after being short, or
/// the committed memory left (review 2026-12-17, A5-03/C5-08).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MemoryHold {
    /// Decided as the recording ended (false: as it started).
    pub at_end: bool,
    /// Free physical memory then, in MB.
    pub free_mb: u64,
    /// Free memory it needed, in MB.
    pub needed_free_mb: u64,
    /// The model's part counted in that, in MB (0: loaded already, or not known).
    pub model_mb: u64,
    /// Committed memory left then, in MB (None: not known).
    pub commit_free_mb: Option<u64>,
    /// Committed memory left it needed, in MB.
    pub needed_commit_mb: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CloudDraft {
    /// "openai" or "anthropic".
    pub service: String,
    pub model: String,
    pub ms: u64,
    pub ok: bool,
    /// Asked because the chosen service was slow (see `pipeline/draft.rs`) or no
    /// longer has its model.
    #[serde(default)]
    pub fallback: bool,
    /// The service no longer has the model: this version of the app is too old for it.
    #[serde(default)]
    pub model_gone: bool,
}

/// The last recording that gave no text, kept (like the last error) after later
/// attempts, since the user often looks only after several more.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EmptyReport {
    pub attempt: u64,
    pub loudness: Option<Loudness>,
    pub startup_xruns: Option<usize>,
}

impl AttemptReport {
    /// Text was sent or copied.
    pub(super) fn delivered(&self) -> bool {
        matches!(self.outcome, Outcome::SentUnverified | Outcome::CopiedOnly)
    }
}

impl CloudDraft {
    /// Service, model and time (never the text). `fallback`: it was asked in place of the
    /// chosen service.
    pub fn of(draft: &Timed, fallback: bool) -> Self {
        Self {
            service: draft.provider.id().to_owned(),
            model: draft.model.clone(),
            ms: (draft.seconds * 1000.0).round() as u64,
            ok: draft.result.is_ok(),
            fallback,
            model_gone: matches!(draft.result, Err(CloudError::ModelGone)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_written_before_the_peak_detail_still_load() {
        let old: FailureReport = serde_json::from_str(
            r#"{"attempt":3,"stage":"capture_stop","code":"audio_too_short","backend_kind":null,"fault_position":null,"memory":null,"gpu":null}"#,
        )
        .unwrap();
        assert_eq!(old.peak, None);
        assert_eq!(old.memory_hold, None);
    }

    #[test]
    fn a_fault_position_written_before_later_faults_still_loads() {
        let old: FaultPosition =
            serde_json::from_str(r#"{"callback":2,"audio_ms":20,"xruns":3}"#).unwrap();
        assert_eq!(old.later_faults, 0);
    }
}
