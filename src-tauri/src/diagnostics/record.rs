//! What is kept across restarts about a recent error or a slow recording.

use super::codes::{DiagnosticModel, LocalModelKind, StopDuring};
use super::report::{AttemptReport, FailureReport, MemoryHold, StopWaits};
use crate::audio::capture::Microphone;
use crate::audio::levels::PeakDetail;
use crate::cloud::{CloudError, CloudTrace};
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use crate::punctuation::{PunctuationCalls, PunctuationSteps};
use crate::recognizer::worker::{EchoChecks, FallbackReason, RecognitionPath, ReplyChecks};
use serde::{Deserialize, Serialize};

/// From stop to text this long (or longer) counts as slow.
pub const SLOW_MS: u64 = 2_000;

/// A recent error, kept across restarts. `at` is the wall-clock time (Unix seconds).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ErrorRecord {
    pub at: u64,
    /// Recorded before the app was last started (the attempt number is from then).
    #[serde(default)]
    pub earlier_run: bool,
    pub report: FailureReport,
}

/// A recording that took long from stop to text, kept across restarts. Times and fixed
/// codes only: no names from the settings (review 2026-12, N-10).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SlowRecord {
    pub at: u64,
    #[serde(default)]
    pub earlier_run: bool,
    pub attempt: u64,
    pub model: DiagnosticModel,
    pub stop_to_complete_ms: u64,
    pub audio_ms: Option<u64>,
    pub worker_ms: Option<u64>,
    pub path: Option<RecognitionPath>,
    pub fallback_reason: Option<FallbackReason>,
    pub memory: Option<MemoryState>,
    pub gpu: Option<GpuMemory>,
    /// The settings had this recording use a local model (Ollama); whether it ran is not
    /// known here. Records saved before 0.3.17 kept the model's name, which is not read.
    #[serde(default)]
    pub local_ai: bool,
    /// Which of the suggested local models (from 0.3.24).
    #[serde(default)]
    pub local_model_kind: Option<LocalModelKind>,
    /// The parts of the wait besides recognition (review 2026-12, G-17).
    #[serde(default)]
    pub retry_ms: Option<u64>,
    #[serde(default)]
    pub polish_ms: Option<u64>,
    #[serde(default)]
    pub punctuation_ms: Option<u64>,
    /// The local-model punctuation requests of this recording (from 0.3.24).
    #[serde(default)]
    pub punctuation_calls: Option<PunctuationCalls>,
    /// The same requests by step, with times and model loading (from 0.3.24).
    #[serde(default)]
    pub punctuation_steps: Option<PunctuationSteps>,
    /// Cloud mode: why the cloud's text was not used, whether this PC's was, and each
    /// request's steps (times and numbers only), so a slow cloud recording keeps where it
    /// stopped after later recordings (from 0.3.20).
    #[serde(default)]
    pub cloud_fallback: Option<CloudError>,
    #[serde(default)]
    pub local_used: Option<bool>,
    #[serde(default)]
    pub cloud_attempts: Option<Vec<CloudTrace>>,
    /// The recording's loudest moment (from 0.3.27): see `PeakDetail`.
    #[serde(default)]
    pub peak: Option<PeakDetail>,
    /// The local-AI punctuation was held back for low memory (from 0.3.27).
    #[serde(default)]
    pub memory_hold: Option<MemoryHold>,
    /// An outside AI no longer had the drafting model (from 0.3.28).
    #[serde(default)]
    pub draft_model_gone: bool,
    /// The wait for recognition while speaking after the stop, and what it was doing
    /// (from 0.3.28): see `Timings::handoff_ms` and `StopDuring`.
    #[serde(default)]
    pub handoff_ms: Option<u64>,
    #[serde(default)]
    pub stopped_during: Option<StopDuring>,
    #[serde(default)]
    pub stop_waits: Option<StopWaits>,
    /// The longest time between two audio callbacks (ms, from 0.3.28).
    #[serde(default)]
    pub callback_wait_ms: Option<u64>,
    /// Parts recognized again without the earlier text (from 0.3.29).
    #[serde(default)]
    pub echo_checks: Option<EchoChecks>,
    /// Repeated short replies at the end, checked against the audio (from 0.3.31).
    #[serde(default)]
    pub reply_checks: Option<ReplyChecks>,
    /// From 0.3.35.
    #[serde(default)]
    pub microphone: Option<Microphone>,
}

impl ErrorRecord {
    pub(super) fn of(report: FailureReport, at: u64) -> Self {
        Self {
            at,
            earlier_run: false,
            report,
        }
    }
}

impl SlowRecord {
    /// The record of a recording whose text came slowly; None for any other.
    pub(super) fn of(report: &AttemptReport, at: u64) -> Option<Self> {
        let waited = report.timings.stop_to_complete_ms;
        let stop_to_complete_ms = waited.filter(|&ms| report.delivered() && ms >= SLOW_MS)?;
        let timings = &report.timings;
        Some(Self {
            at,
            earlier_run: false,
            attempt: report.attempt,
            model: report.model,
            stop_to_complete_ms,
            audio_ms: timings.audio_duration_ms,
            worker_ms: timings.worker_roundtrip_ms,
            path: report.recognition_path,
            fallback_reason: report.fallback_reason,
            memory: report.memory_start,
            gpu: report.gpu,
            local_ai: report.local_model.is_some(),
            local_model_kind: report.local_model.as_deref().map(LocalModelKind::of),
            retry_ms: timings.retry_ms,
            polish_ms: timings.polish_ms,
            punctuation_ms: timings.punctuation_ms,
            punctuation_calls: report.punctuation_calls,
            punctuation_steps: report.punctuation_steps,
            cloud_fallback: report.cloud_fallback,
            local_used: report.local_used,
            cloud_attempts: report.cloud_attempts.clone(),
            peak: report.peak,
            memory_hold: report.memory_hold,
            draft_model_gone: report
                .cloud_drafts
                .iter()
                .flatten()
                .any(|draft| draft.model_gone),
            handoff_ms: timings.handoff_ms,
            stopped_during: report.stopped_during,
            stop_waits: report.stop_waits,
            callback_wait_ms: report.callback_wait_ms,
            echo_checks: report.echo_checks,
            reply_checks: report.reply_checks,
            microphone: report.microphone,
        })
    }
}
