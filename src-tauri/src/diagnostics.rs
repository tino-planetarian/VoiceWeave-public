//! Bounded diagnostics, in memory; a few recent errors and slow recordings (numbers and
//! fixed codes only) are also kept in a small file across restarts. This boundary
//! accepts no speech, paths,
//! window metadata, dictionary entries, or arbitrary error messages.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;
use uuid::Uuid;

pub fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticModel {
    Standard,
    Accurate,
    DevTiny,
    External,
    /// Recognized on Groq (the cloud mode).
    Cloud,
    Parakeet,
    /// Recognized by the English shortcut on this PC (Parakeet English).
    ParakeetEn,
    Unknown,
}

impl DiagnosticModel {
    pub fn from_preset(preset: Option<&str>) -> Self {
        match preset {
            Some("standard") => Self::Standard,
            Some("accurate") => Self::Accurate,
            Some("dev-tiny") => Self::DevTiny,
            Some("external") => Self::External,
            Some("parakeet-ja") => Self::Parakeet,
            Some("parakeet-en") => Self::ParakeetEn,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    SentUnverified,
    CopiedOnly,
    Empty,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum FailureStage {
    CaptureStart,
    CaptureStop,
    CaptureStream,
    Overlay,
    Worker,
    Delivery,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    NoInputDevice,
    UnsupportedFormat,
    AudioConfig,
    AudioBuild,
    AudioPlay,
    AudioStream,
    AudioOverflow,
    AudioTooShort,
    AudioConversion,
    AudioDispatch,
    AudioDisconnected,
    OverlayUnavailable,
    WorkerLaunch,
    WorkerTimeout,
    WorkerIo,
    WorkerProtocol,
    WorkerRemote,
    WorkerNotReady,
    WorkerAudioFormat,
    WorkerAudioLength,
    WorkerAudioValues,
    WorkerModelMissing,
    WorkerInvalidAudio,
    WorkerTermination,
    ClipboardUnavailable,
    SendFailed,
    DeliveryTask,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    DeviceBusy,
    DeviceChanged,
    DeviceNotAvailable,
    HostUnavailable,
    InvalidInput,
    PermissionDenied,
    RealtimeDenied,
    ResourceExhausted,
    StreamInvalidated,
    UnsupportedConfig,
    UnsupportedOperation,
    Xrun,
    Other,
}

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
    pub gpu: Option<crate::gpu::GpuMemory>,
    /// Cloud mode: why the cloud failed and each request's steps, when this PC failed too
    /// (from 0.3.20). Times and numbers only.
    #[serde(default)]
    pub cloud_fallback: Option<crate::cloud::CloudError>,
    #[serde(default)]
    pub cloud_attempts: Option<Vec<crate::cloud::CloudTrace>>,
    /// The recording's loudest moment (from 0.3.27): see `PeakDetail`.
    #[serde(default)]
    pub peak: Option<PeakDetail>,
    /// The local-AI punctuation was held back for low memory (from 0.3.27).
    #[serde(default)]
    pub memory_hold: Option<MemoryHold>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MemoryState {
    /// Percent of physical memory in use.
    pub load_percent: u32,
    pub available_mb: u64,
    /// Committed memory (RAM plus page file) in use, in percent of the limit.
    pub commit_percent: u32,
    /// Committed memory still available before the limit, in MB. Absent in records
    /// written before 2026-12-15.
    #[serde(default)]
    pub commit_free_mb: Option<u64>,
}

impl MemoryState {
    pub fn now() -> Option<Self> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 || status.ullTotalPageFile == 0 {
            return None;
        }
        let used_commit = status.ullTotalPageFile - status.ullAvailPageFile;
        Some(Self {
            load_percent: status.dwMemoryLoad,
            available_mb: status.ullAvailPhys / (1024 * 1024),
            commit_percent: (used_commit * 100 / status.ullTotalPageFile) as u32,
            commit_free_mb: Some(status.ullAvailPageFile / (1024 * 1024)),
        })
    }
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

/// What recognition while speaking was busy with when the recording was stopped: the
/// recording's own last part waits for it (the engine does one thing at a time).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum StopDuring {
    /// A part of the speech.
    Part,
    /// A doubtful part, recognized again the careful way.
    Rescue,
    /// A guess of the words being spoken, shown while recording.
    Guess,
}

/// Which recognition path produced the text. Fixed values only.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum RecognitionPath {
    /// Encoder ran on the recorded length only.
    Short,
    /// Normal 30 s window (fast path disabled).
    Full,
    /// Fast path was doubted, so the normal 30 s window decided.
    ShortFallback,
}

impl RecognitionPath {
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value? {
            "short" => Some(Self::Short),
            "full" => Some(Self::Full),
            "short_fallback" => Some(Self::ShortFallback),
            _ => None,
        }
    }
}

/// Why the fast path was not trusted. Fixed values from the worker only.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    Empty,
    TooLong,
    TokenLimit,
    Compression,
    LowConfidence,
    NoSpeech,
    Repeat,
    /// More characters than the speech could hold (a repeated or invented passage).
    TooDense,
    Exception,
}

impl FallbackReason {
    pub fn parse(value: Option<&str>) -> Option<Self> {
        Some(match value? {
            "empty" => Self::Empty,
            "too_long" => Self::TooLong,
            "too_dense" => Self::TooDense,
            "token_limit" => Self::TokenLimit,
            "compression" => Self::Compression,
            "low_confidence" => Self::LowConfidence,
            "no_speech" => Self::NoSpeech,
            "repeat" => Self::Repeat,
            "exception" => Self::Exception,
            _ => return None,
        })
    }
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

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AttemptReport {
    pub attempt: u64,
    pub model: DiagnosticModel,
    pub outcome: Outcome,
    pub timings: Timings,
    pub startup_xruns: Option<usize>,
    pub capture_callbacks: Option<usize>,
    pub input_frames: Option<usize>,
    pub recognition_path: Option<RecognitionPath>,
    pub fallback_reason: Option<FallbackReason>,
    /// Hesitations removed (count only), when the user enabled filler removal.
    pub fillers_removed: Option<usize>,
    /// Kanji numbers written as digits and restatements shortened (counts only).
    pub numbers_tidied: Option<usize>,
    pub restatements_fixed: Option<usize>,
    /// Polishing mode only: whether a draft was made, or why the transcript was used.
    pub polish: Option<crate::polish::PolishResult>,
    /// Local-model punctuation: used, or why the rules were used instead.
    pub punctuation: Option<crate::polish::PolishResult>,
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
    /// Compose mode: characters of copied reference text used (0: none). None: not compose.
    pub compose_reference_chars: Option<usize>,
    /// Compose mode: the text composed just before was offered for revision.
    pub compose_revision: Option<bool>,
    /// Cloud drafts of this attempt: service, model and time only (never the text).
    pub cloud_drafts: Option<Vec<CloudDraft>>,
    /// Where the recognizer ran: "cuda" (GPU) or "cpu".
    pub device: Option<String>,
    /// The GPU's memory during the recording (read while the user spoke).
    pub gpu: Option<crate::gpu::GpuMemory>,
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
    pub cloud_fallback: Option<crate::cloud::CloudError>,
    /// The Groq model that recognized the recording (cloud mode).
    pub cloud_model: Option<String>,
    /// Each cloud recognition request's steps and times (cloud mode), also when this PC's
    /// result was used: where a slow or failed request stopped.
    pub cloud_attempts: Option<Vec<crate::cloud::CloudTrace>>,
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

/// A recording that failed, apart from a gap in the middle. Fixed values only.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum CaptureFault {
    /// More gaps at the start than tolerated: the device was not delivering audio.
    StartupGaps,
    /// Any other stream error (a microphone removed, lost samples, ...).
    Other,
}

/// The loudest moment (dB below full scale, 0 = loudest possible) and the time that
/// sounded like a voice (louder than -45 dB). Tells a silent microphone from speech the
/// recognizer could not read.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct Loudness {
    pub peak_db: i32,
    pub voiced_ms: u64,
    pub audio_ms: u64,
}

/// Loudness of 16 kHz samples, in 20 ms steps.
pub fn loudness(samples: &[f32]) -> Loudness {
    const STEP: usize = 320;
    let voiced_rms = 10_f32.powf(-45.0 / 20.0);
    let peak = samples
        .iter()
        .fold(0_f32, |peak, sample| peak.max(sample.abs()));
    let voiced_steps = samples
        .chunks(STEP)
        .filter(|step| {
            let power = step.iter().map(|sample| sample * sample).sum::<f32>() / step.len() as f32;
            power.sqrt() > voiced_rms
        })
        .count();
    Loudness {
        peak_db: if peak > 0.0 {
            (20.0 * peak.log10()).floor().max(-100.0) as i32
        } else {
            -100
        },
        voiced_ms: voiced_steps as u64 * 20,
        audio_ms: samples.len() as u64 / 16,
    }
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

/// Where the loudest moment of a recording was and how often the microphone's own
/// samples (before resampling) came near full scale, to tell a click from the device
/// (one or a few samples, perhaps at a gap) from breath or a voice (many, in bursts).
/// Numbers only, never the sound (added 2026-12-18 after a recording at 0 dB failed).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PeakDetail {
    /// Milliseconds from the start of the recording to the loudest sample.
    pub peak_at_ms: u64,
    /// The loudest sample before resampling, in dB below full scale.
    pub peak_db: i32,
    /// Samples at -1 dB or louder.
    pub near_full: u32,
    /// Separate moments those samples fall in (apart by 50 ms or more).
    pub near_full_bursts: u32,
    /// Gaps (Xruns) the microphone reported during the recording.
    pub xruns: u32,
    /// The loudest sample was within 0.2 s of a gap.
    pub near_gap: bool,
}

/// Peak details of mono samples at the device's rate. `startup_frames`: the start-up
/// window whose gaps are tolerated; `fault_frame`: where the first fatal gap was.
pub fn peak_detail(
    samples: &[f32],
    rate: u32,
    startup_gaps: usize,
    startup_frames: usize,
    fault_frame: Option<usize>,
    xruns: usize,
) -> PeakDetail {
    const NEAR_FULL: f32 = 0.891; // -1 dB
    let rate = rate.max(1) as usize;
    let apart = rate / 20;
    let near_window = rate / 5;
    let (mut peak, mut peak_at) = (0_f32, 0_usize);
    let (mut near_full, mut bursts, mut last_near) = (0_u32, 0_u32, None::<usize>);
    for (index, sample) in samples.iter().enumerate() {
        let level = sample.abs();
        if level > peak {
            peak = level;
            peak_at = index;
        }
        if level >= NEAR_FULL {
            near_full = near_full.saturating_add(1);
            if last_near.is_none_or(|last| index - last >= apart) {
                bursts = bursts.saturating_add(1);
            }
            last_near = Some(index);
        }
    }
    let near_gap = (startup_gaps > 0 && peak_at <= startup_frames + near_window)
        || fault_frame.is_some_and(|fault| peak_at.abs_diff(fault) <= near_window);
    PeakDetail {
        peak_at_ms: (peak_at as u64).saturating_mul(1000) / rate as u64,
        peak_db: if peak > 0.0 {
            (20.0 * peak.log10()).floor().max(-100.0) as i32
        } else {
            -100
        },
        near_full,
        near_full_bursts: bursts,
        xruns: u32::try_from(xruns).unwrap_or(u32::MAX),
        near_gap,
    }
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

/// What happened after a recognition failure. Fixed values only.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    /// Recognized again from the start after restarting the engine.
    Retried,
    /// That failed too; the text recognized while speaking was copied.
    Salvaged,
    /// That failed too and nothing was recognized while speaking.
    Lost,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CloudDraft {
    /// "openai" or "anthropic".
    pub service: String,
    pub model: String,
    pub ms: u64,
    pub ok: bool,
    /// Asked because the chosen service was slow (see `pipeline::fallback_after`) or no
    /// longer has its model.
    #[serde(default)]
    pub fallback: bool,
    /// The service no longer has the model: this version of the app is too old for it.
    #[serde(default)]
    pub model_gone: bool,
}

/// Per cloud model since start: how often it answered, and how fast.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CloudStats {
    pub service: String,
    pub model: String,
    pub ok: u64,
    pub failed: u64,
    /// Times of successful drafts (the most recent ones only).
    pub time: Option<DurationStats>,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DiagnosticsSnapshot {
    pub revision: u64,
    pub latest: Option<AttemptReport>,
    /// Deliberately retained after later successes, until process exit.
    pub last_error: Option<FailureReport>,
    /// Likewise the last recording that gave no text.
    pub last_empty: Option<EmptyReport>,
    /// Recent errors and slow recordings, newest first, kept across restarts.
    pub recent_errors: Vec<ErrorRecord>,
    pub recent_slow: Vec<SlowRecord>,
    /// Gaps in the audio by how full memory was, kept across restarts: to tell whether
    /// lost audio follows a memory shortage (compare before and after adding memory).
    pub gaps: GapStats,
    /// How giving Esc back before input went, kept across restarts (C3-02).
    pub escape: EscapeStats,
    /// Local-model punctuation requests and what became of them, kept across restarts
    /// (2026-12-13: to see where 。 is lost when the AI is chosen).
    pub punctuation: PunctuationStats,
    /// Words copied from the earlier text, kept across restarts (from 0.3.29).
    pub echo: EchoStats,
    /// Counts and duration statistics since start. No per-attempt records or text.
    pub summary: SessionSummary,
    /// The history file could not be read or written (None: fine).
    pub history_problem: Option<HistoryProblem>,
}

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

/// Why a history file was not read.
enum ReadProblem {
    Broken,
    Newer,
    Locked,
}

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
    pub gpu: Option<crate::gpu::GpuMemory>,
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
    pub cloud_fallback: Option<crate::cloud::CloudError>,
    #[serde(default)]
    pub local_used: Option<bool>,
    #[serde(default)]
    pub cloud_attempts: Option<Vec<crate::cloud::CloudTrace>>,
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
}

/// Parts whose text shared a phrase with the text before it, so they were recognized
/// again without that text: Whisper sometimes copies its context instead of hearing it
/// (the user's report of 2026-12-25). Counts only, never text.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EchoChecks {
    #[serde(default)]
    pub checked: u64,
    /// Of those, parts where the phrase was gone without the context: replaced.
    #[serde(default)]
    pub replaced: u64,
}

impl EchoChecks {
    pub fn add(&mut self, other: EchoChecks) {
        self.checked += other.checked;
        self.replaced += other.replaced;
    }
}

/// EchoChecks summed over recordings, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EchoStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    /// Recordings recognized while speaking.
    #[serde(default)]
    pub recordings: u64,
    #[serde(default)]
    pub checks: EchoChecks,
}

/// How giving Esc back before input went (review 2026-12-10, C3-02). Input still goes
/// ahead either way; these are counted to see whether a failure happens at all.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum EscapeRelease {
    /// Windows confirmed it.
    Released,
    /// The request could not be handed to the shortcut thread.
    NotPosted,
    /// Not given back within the 200 ms wait.
    TimedOut,
    /// Windows refused to release it (UnregisterHotKey failed).
    UnregisterFailed,
}

/// Counts of EscapeRelease, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EscapeStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub released: u64,
    #[serde(default)]
    pub not_posted: u64,
    #[serde(default)]
    pub timed_out: u64,
    #[serde(default)]
    pub unregister_failed: u64,
}

impl EscapeStats {
    fn count(&mut self, result: EscapeRelease, now: u64) {
        if self.since == 0 {
            self.since = now;
        }
        let slot = match result {
            EscapeRelease::Released => &mut self.released,
            EscapeRelease::NotPosted => &mut self.not_posted,
            EscapeRelease::TimedOut => &mut self.timed_out,
            EscapeRelease::UnregisterFailed => &mut self.unregister_failed,
        };
        *slot += 1;
    }
}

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
    pub fn note<T>(&mut self, result: Option<&Result<T, crate::polish::PolishError>>) {
        self.asked += 1;
        let slot = match result {
            None => &mut self.late,
            Some(Ok(_)) => &mut self.used,
            Some(Err(crate::polish::PolishError::Changed)) => &mut self.changed,
            Some(Err(crate::polish::PolishError::Timeout)) => &mut self.late,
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

/// Which local model a recording was set to use, as a fixed code: the name is typed in
/// the settings and is not kept (0.3.17). The two suggested models differ in size, which
/// decides whether the model fits on the GPU next to large-v3 (2026-12-14).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum LocalModelKind {
    Gemma3_4b,
    Qwen25_7b,
    Other,
}

impl LocalModelKind {
    pub fn of(name: &str) -> Self {
        let name = name.trim();
        if name.starts_with("gemma3:4b") {
            Self::Gemma3_4b
        } else if name.starts_with("qwen2.5:7b") {
            Self::Qwen25_7b
        } else {
            Self::Other
        }
    }
}

/// PunctuationCalls summed over recordings, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PunctuationStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    /// Recordings that asked at least once.
    #[serde(default)]
    pub recordings: u64,
    #[serde(default)]
    pub calls: PunctuationCalls,
}

/// Recordings and the gaps in them, for one range of memory use at the start.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GapBand {
    pub recordings: u64,
    /// Recordings with a gap in the first 0.1 s (before speech; only a warning).
    pub start_gaps: u64,
    /// Recordings stopped by a gap in the middle.
    pub mid_gaps: u64,
    /// Recordings that failed with more gaps at the start than tolerated (counted from
    /// 0.3.19; older files read 0).
    #[serde(default)]
    pub start_failures: u64,
    /// Recordings that failed for any other reason of the microphone stream (from 0.3.19).
    #[serde(default)]
    pub other_faults: u64,
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GapStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    pub since: u64,
    /// Memory in use when recording began: under 80 %, 80 to 89 %, 90 % or more.
    pub bands: [GapBand; 3],
    /// When the start-up failures and other faults began to be counted (0.3.19; 0: not
    /// yet). Counts before then do not include them.
    #[serde(default)]
    pub faults_since: u64,
}

impl GapStats {
    fn count(&mut self, report: &AttemptReport, now: u64) {
        let Some(memory) = report.memory_start else {
            return;
        };
        if report.capture_callbacks.is_none() {
            return;
        }
        if self.since == 0 {
            self.since = now;
        }
        if self.faults_since == 0 {
            self.faults_since = now;
        }
        let band = &mut self.bands[match memory.load_percent {
            0..=79 => 0,
            80..=89 => 1,
            _ => 2,
        }];
        band.recordings += 1;
        if report.startup_xruns.unwrap_or(0) > 0 {
            band.start_gaps += 1;
        }
        if report.audio_gap == Some(true) {
            band.mid_gaps += 1;
        }
        match report.capture_fault {
            Some(CaptureFault::StartupGaps) => band.start_failures += 1,
            Some(CaptureFault::Other) => band.other_faults += 1,
            None => {}
        }
    }
}

/// The history file's format. Files without a version (0.3.16) read as version 0, which
/// is the same format.
const HISTORY_VERSION: u32 = 1;

/// What the history file holds.
#[derive(Default, Serialize)]
struct History {
    schema_version: u32,
    errors: Vec<ErrorRecord>,
    slow: Vec<SlowRecord>,
    gaps: GapStats,
    escape: EscapeStats,
    punctuation: PunctuationStats,
    echo: EchoStats,
}

/// The file as read: each record on its own, so one a later version changed (a renamed
/// code, say) is skipped instead of losing the whole history (review 2026-12, G-17).
#[derive(Deserialize)]
struct StoredHistory {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
    #[serde(default)]
    slow: Vec<serde_json::Value>,
    #[serde(default)]
    gaps: Option<serde_json::Value>,
    #[serde(default)]
    escape: Option<serde_json::Value>,
    #[serde(default)]
    punctuation: Option<serde_json::Value>,
    #[serde(default)]
    echo: Option<serde_json::Value>,
}

/// Read the history file. Ok(None): there is none yet. Err: it is there but cannot be used.
fn read_history(path: &std::path::Path) -> Result<Option<History>, ReadProblem> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ReadProblem::Locked),
    };
    let stored: StoredHistory = serde_json::from_slice(&bytes).map_err(|_| ReadProblem::Broken)?;
    if stored.schema_version > HISTORY_VERSION {
        return Err(ReadProblem::Newer);
    }
    fn each<T: serde::de::DeserializeOwned>(values: Vec<serde_json::Value>) -> Vec<T> {
        values
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect()
    }
    Ok(Some(History {
        schema_version: HISTORY_VERSION,
        errors: each(stored.errors),
        slow: each(stored.slow),
        gaps: stored
            .gaps
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        escape: stored
            .escape
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        punctuation: stored
            .punctuation
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        echo: stored
            .echo
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
    }))
}

/// Write through a temporary file, so a crash never leaves half a file.
fn write_history(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// How many recent errors and slow recordings are kept.
const HISTORY_LIMIT: usize = 5;
/// From stop to text this long (or longer) counts as slow.
pub const SLOW_MS: u64 = 2_000;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn push_recent<T>(list: &mut Vec<T>, item: T) {
    list.insert(0, item);
    list.truncate(HISTORY_LIMIT);
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReasonCount {
    pub reason: FallbackReason,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DurationStats {
    /// Number of durations behind the statistics (the most recent ones only).
    pub count: usize,
    pub median_ms: u64,
    pub p90_ms: u64,
    pub max_ms: u64,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SessionSummary {
    pub attempts: u64,
    /// Text was sent or copied.
    pub delivered: u64,
    pub failed: u64,
    /// Recordings that gave no text (not failures, but nothing was typed).
    pub empty: u64,
    pub fast_path: u64,
    pub fallback: u64,
    pub full_path: u64,
    pub fallback_reasons: Vec<ReasonCount>,
    /// Stop-to-complete over recent delivered attempts.
    pub stop_to_complete: Option<DurationStats>,
    /// Cloud polishing per model, for choosing between services.
    pub cloud: Vec<CloudStats>,
}

/// Only this many recent stop-to-complete durations are kept, as bare numbers.
const DURATION_WINDOW: usize = 50;

fn duration_stats(values: &VecDeque<u64>) -> Option<DurationStats> {
    let mut sorted: Vec<u64> = values.iter().copied().collect();
    sorted.sort_unstable();
    let last = *sorted.last()?;
    let at = |fraction: f64| sorted[((sorted.len() - 1) as f64 * fraction).round() as usize];
    Some(DurationStats {
        count: sorted.len(),
        median_ms: at(0.5),
        p90_ms: at(0.9),
        max_ms: last,
    })
}

#[derive(Default)]
struct StoreState {
    snapshot: DiagnosticsSnapshot,
    /// The history file (None: kept in memory only, as in tests).
    history_path: Option<std::path::PathBuf>,
    durations: VecDeque<u64>,
    /// Recent successful draft times per (service, model), in the order first seen.
    cloud_durations: Vec<((String, String), VecDeque<u64>)>,
}

#[derive(Default)]
pub struct DiagnosticsStore {
    state: Mutex<StoreState>,
    /// Held while the file is written, outside the state lock, so a slow disk does not
    /// hold up the settings window or the next recording; the revision last written
    /// keeps an older save from replacing a newer one.
    writer: Mutex<u64>,
}

impl DiagnosticsStore {
    /// A store whose recent errors, slow recordings and gap counts are read from and
    /// written to `path`. A missing file starts empty; a broken one is set aside (as
    /// `<name>.broken-<time>.json`, never replacing an earlier one) and also starts empty,
    /// said on screen. A file that is not set aside (newer, unreadable now, or the move
    /// failed) is never written over in this run (review 2026-12-09, C2-07).
    pub fn with_history(path: std::path::PathBuf) -> Self {
        let (history, problem) = match read_history(&path) {
            Ok(history) => (history.unwrap_or_default(), None),
            Err(ReadProblem::Broken) => {
                let aside = path.with_extension(format!("broken-{}.json", unix_now()));
                let moved = !aside.exists() && std::fs::rename(&path, &aside).is_ok();
                (
                    History::default(),
                    Some(if moved {
                        HistoryProblem::Unreadable
                    } else {
                        HistoryProblem::NotSetAside
                    }),
                )
            }
            Err(ReadProblem::Newer) => (History::default(), Some(HistoryProblem::Newer)),
            Err(ReadProblem::Locked) => (History::default(), Some(HistoryProblem::Locked)),
        };
        let writable = matches!(problem, None | Some(HistoryProblem::Unreadable));
        let mut state = StoreState {
            history_path: writable.then_some(path),
            ..StoreState::default()
        };
        state.snapshot.history_problem = problem;
        let snapshot = &mut state.snapshot;
        snapshot.recent_errors = history.errors;
        snapshot.recent_slow = history.slow;
        snapshot.gaps = history.gaps;
        snapshot.escape = history.escape;
        snapshot.punctuation = history.punctuation;
        snapshot.echo = history.echo;
        for record in &mut snapshot.recent_errors {
            record.earlier_run = true;
        }
        for record in &mut snapshot.recent_slow {
            record.earlier_run = true;
        }
        snapshot.recent_errors.truncate(HISTORY_LIMIT);
        snapshot.recent_slow.truncate(HISTORY_LIMIT);
        Self {
            state: Mutex::new(state),
            writer: Mutex::new(0),
        }
    }

    pub fn snapshot(&self) -> DiagnosticsSnapshot {
        self.state
            .lock()
            .expect("diagnostics lock")
            .snapshot
            .clone()
    }

    /// Write the history taken under the state lock, after it is released. Diagnostics
    /// never stop a recording: a failure is only shown.
    fn save(&self, pending: Option<(u64, std::path::PathBuf, Vec<u8>)>) -> DiagnosticsSnapshot {
        let Some((revision, path, bytes)) = pending else {
            return self.snapshot();
        };
        let written = {
            let mut last = self
                .writer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *last > revision {
                return self.snapshot();
            }
            *last = revision;
            write_history(&path, &bytes).is_ok()
        };
        let mut state = self.state.lock().expect("diagnostics lock");
        let problem = &mut state.snapshot.history_problem;
        if !written {
            *problem = Some(HistoryProblem::NotSaved);
        } else if *problem == Some(HistoryProblem::NotSaved) {
            *problem = None;
        }
        state.snapshot.clone()
    }

    pub fn completed(&self, report: AttemptReport) -> DiagnosticsSnapshot {
        let mut state = self.state.lock().expect("diagnostics lock");
        let delivered = matches!(
            report.outcome,
            Outcome::SentUnverified | Outcome::CopiedOnly
        );
        let summary = &mut state.snapshot.summary;
        summary.attempts += 1;
        if delivered {
            summary.delivered += 1;
        } else if report.outcome == Outcome::Failed {
            summary.failed += 1;
        } else if report.outcome == Outcome::Empty {
            summary.empty += 1;
        }
        match report.recognition_path {
            Some(RecognitionPath::Short) => summary.fast_path += 1,
            Some(RecognitionPath::ShortFallback) => summary.fallback += 1,
            Some(RecognitionPath::Full) => summary.full_path += 1,
            None => {}
        }
        if let Some(reason) = report.fallback_reason {
            match summary
                .fallback_reasons
                .iter_mut()
                .find(|entry| entry.reason == reason)
            {
                Some(entry) => entry.count += 1,
                None => summary
                    .fallback_reasons
                    .push(ReasonCount { reason, count: 1 }),
            }
        }
        if let (true, Some(ms)) = (delivered, report.timings.stop_to_complete_ms) {
            if state.durations.len() == DURATION_WINDOW {
                state.durations.pop_front();
            }
            state.durations.push_back(ms);
        }
        state.snapshot.summary.stop_to_complete = duration_stats(&state.durations);
        for draft in report.cloud_drafts.iter().flatten() {
            let key = (draft.service.clone(), draft.model.clone());
            let index = match state.cloud_durations.iter().position(|(k, _)| *k == key) {
                Some(index) => index,
                None => {
                    state.cloud_durations.push((key.clone(), VecDeque::new()));
                    state.snapshot.summary.cloud.push(CloudStats {
                        service: key.0,
                        model: key.1,
                        ok: 0,
                        failed: 0,
                        time: None,
                    });
                    state.cloud_durations.len() - 1
                }
            };
            let times = &mut state.cloud_durations[index].1;
            if draft.ok {
                if times.len() == DURATION_WINDOW {
                    times.pop_front();
                }
                times.push_back(draft.ms);
            }
            let time = duration_stats(times);
            let stats = &mut state.snapshot.summary.cloud[index];
            if draft.ok {
                stats.ok += 1;
            } else {
                stats.failed += 1;
            }
            stats.time = time;
        }
        if report.outcome == Outcome::Empty {
            state.snapshot.last_empty = Some(EmptyReport {
                attempt: report.attempt,
                loudness: report.loudness,
                startup_xruns: report.startup_xruns,
            });
        }
        let now = unix_now();
        state.snapshot.gaps.count(&report, now);
        if let Some(calls) = report
            .punctuation_calls
            .filter(|calls| calls.asked > 0 || calls.skipped > 0)
        {
            let stats = &mut state.snapshot.punctuation;
            if stats.since == 0 {
                stats.since = now;
            }
            stats.recordings += 1;
            stats.calls.add(calls);
        }
        if let Some(checks) = report.echo_checks {
            let stats = &mut state.snapshot.echo;
            if stats.since == 0 {
                stats.since = now;
            }
            stats.recordings += 1;
            stats.checks.add(checks);
        }
        if let (true, Some(ms)) = (delivered, report.timings.stop_to_complete_ms) {
            if ms >= SLOW_MS {
                push_recent(
                    &mut state.snapshot.recent_slow,
                    SlowRecord {
                        at: now,
                        earlier_run: false,
                        attempt: report.attempt,
                        model: report.model,
                        stop_to_complete_ms: ms,
                        audio_ms: report.timings.audio_duration_ms,
                        worker_ms: report.timings.worker_roundtrip_ms,
                        path: report.recognition_path,
                        fallback_reason: report.fallback_reason,
                        memory: report.memory_start,
                        gpu: report.gpu,
                        local_ai: report.local_model.is_some(),
                        local_model_kind: report.local_model.as_deref().map(LocalModelKind::of),
                        retry_ms: report.timings.retry_ms,
                        polish_ms: report.timings.polish_ms,
                        punctuation_ms: report.timings.punctuation_ms,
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
                        handoff_ms: report.timings.handoff_ms,
                        stopped_during: report.stopped_during,
                        stop_waits: report.stop_waits,
                        callback_wait_ms: report.callback_wait_ms,
                        echo_checks: report.echo_checks,
                    },
                );
            }
        }
        state.snapshot.latest = Some(report);
        state.snapshot.revision += 1;
        let pending = state.pending_save();
        drop(state);
        self.save(pending)
    }

    /// Count how giving Esc back before input went.
    pub fn escape_released(&self, result: EscapeRelease) -> DiagnosticsSnapshot {
        let mut state = self.state.lock().expect("diagnostics lock");
        state.snapshot.escape.count(result, unix_now());
        state.snapshot.revision += 1;
        let pending = state.pending_save();
        drop(state);
        self.save(pending)
    }

    pub fn failed(&self, report: FailureReport) -> DiagnosticsSnapshot {
        let mut state = self.state.lock().expect("diagnostics lock");
        push_recent(
            &mut state.snapshot.recent_errors,
            ErrorRecord {
                at: unix_now(),
                earlier_run: false,
                report: report.clone(),
            },
        );
        state.snapshot.last_error = Some(report);
        state.snapshot.revision += 1;
        let pending = state.pending_save();
        drop(state);
        self.save(pending)
    }
}

impl StoreState {
    /// The history to write now: the revision, the file and its bytes.
    fn pending_save(&self) -> Option<(u64, std::path::PathBuf, Vec<u8>)> {
        let path = self.history_path.clone()?;
        let history = History {
            schema_version: HISTORY_VERSION,
            errors: self.snapshot.recent_errors.clone(),
            slow: self.snapshot.recent_slow.clone(),
            gaps: self.snapshot.gaps,
            escape: self.snapshot.escape,
            punctuation: self.snapshot.punctuation,
            echo: self.snapshot.echo,
        };
        let bytes = serde_json::to_vec_pretty(&history).ok()?;
        Some((self.snapshot.revision, path, bytes))
    }
}

/// Session IDs and monotonic timestamps stay inside Rust and are never exported.
pub struct SessionMetrics {
    pub id: Uuid,
    pub report: AttemptReport,
    began: Instant,
    stopped: Option<Instant>,
    /// Reading the GPU's memory in the background while the user speaks.
    pub gpu_job: Option<std::thread::JoinHandle<Option<crate::gpu::GpuMemory>>>,
}

impl SessionMetrics {
    pub fn new(id: Uuid, attempt: u64, model: DiagnosticModel, began: Instant) -> Self {
        Self {
            id,
            report: AttemptReport {
                attempt,
                model,
                outcome: Outcome::Failed,
                timings: Timings::default(),
                startup_xruns: None,
                capture_callbacks: None,
                input_frames: None,
                recognition_path: None,
                fallback_reason: None,
                fillers_removed: None,
                numbers_tidied: None,
                restatements_fixed: None,
                polish: None,
                punctuation: None,
                punctuation_calls: None,
                punctuation_steps: None,
                subtitle_tail_removed: None,
                repeats_collapsed: None,
                paragraph_breaks: None,
                screen_terms: None,
                screen_chars: None,
                stream_parts: None,
                stream_rescued: None,
                stream_failure: None,
                topic_passes: None,
                echo_checks: None,
                compose_reference_chars: None,
                compose_revision: None,
                cloud_drafts: None,
                device: None,
                gpu: None,
                memory_start: None,
                memory_end: None,
                local_model: None,
                recovery: None,
                tentative_previews: None,
                tentative_max_ms: None,
                stopped_during: None,
                stop_waits: None,
                callback_wait_ms: None,
                loudness: None,
                peak: None,
                memory_hold: None,
                cloud_fallback: None,
                cloud_model: None,
                cloud_attempts: None,
                local_used: None,
                audio_gap: None,
                capture_fault: None,
            },
            gpu_job: None,
            began,
            stopped: None,
        }
    }

    pub fn started(&mut self) {
        self.report.timings.capture_start_ms = Some(elapsed_ms(self.began));
        self.report.memory_start = MemoryState::now();
    }

    pub fn stop_requested(&mut self, at: Instant) {
        // A second press during StartingCapture must keep its original timestamp.
        self.stopped.get_or_insert(at);
    }

    /// Recognition while speaking that began at `began` has just ended: the time of it
    /// after the stop, if the stop has come, is what the last part waited for.
    pub fn waited_after_stop(&mut self, during: StopDuring, began: Instant) {
        let Some(stopped) = self.stopped else { return };
        let ms = elapsed_ms(stopped.max(began));
        let waits = self.report.stop_waits.get_or_insert_default();
        match during {
            StopDuring::Part => waits.part_ms += ms,
            StopDuring::Rescue => waits.rescue_ms += ms,
            StopDuring::Guess => waits.guess_ms += ms,
        }
    }

    pub fn capture_finished(&mut self, finish_started: Instant) {
        if let Some(stopped) = self.stopped {
            self.report.timings.stop_queue_ms = Some(
                finish_started
                    .saturating_duration_since(stopped)
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64,
            );
        } else {
            // Automatic/fault stop: there was no user F8 stop request.
            self.stopped = Some(finish_started);
        }
    }

    pub fn finish(mut self, outcome: Outcome) -> AttemptReport {
        self.report.outcome = outcome;
        self.report.memory_end = MemoryState::now();
        self.report.timings.stop_to_complete_ms = self.stopped.map(elapsed_ms);
        if let Some(job) = self.gpu_job.take().filter(|job| job.is_finished()) {
            self.report.gpu = job.join().ok().flatten();
        }
        self.report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_time_after_the_stop_counts_and_each_wait_is_kept_apart() {
        let mut metrics =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now());
        let now = Instant::now();
        let Some(long_ago) = now.checked_sub(Duration::from_secs(5)) else {
            return;
        };
        // Not stopped yet: nothing waits.
        metrics.waited_after_stop(StopDuring::Part, long_ago);
        assert_eq!(metrics.report.stop_waits, None);
        // Stopped 2 s ago, during a part that began 5 s ago; then the careful try.
        metrics.stop_requested(now - Duration::from_secs(2));
        metrics.waited_after_stop(StopDuring::Part, long_ago);
        metrics.waited_after_stop(StopDuring::Rescue, now - Duration::from_secs(1));
        let waits = metrics.report.stop_waits.expect("waits");
        assert!((2_000..2_900).contains(&waits.part_ms), "{waits:?}");
        assert!((1_000..1_900).contains(&waits.rescue_ms), "{waits:?}");
        assert_eq!(waits.guess_ms, 0);
    }

    #[test]
    fn later_success_preserves_error_and_keeps_only_latest_attempt() {
        let store = DiagnosticsStore::default();
        let failure = FailureReport {
            attempt: 1,
            stage: FailureStage::CaptureStart,
            code: FailureCode::AudioBuild,
            backend_kind: Some(BackendKind::DeviceBusy),
            fault_position: None,
            memory: MemoryState::now(),
            gpu: None,
            cloud_fallback: None,
            cloud_attempts: None,
            peak: None,
            memory_hold: None,
        };
        let memory = failure.memory.expect("Windows reports the memory state");
        assert!(memory.load_percent <= 100 && memory.commit_percent <= 100);
        store.failed(failure.clone());
        for attempt in 1..=20 {
            store.completed(
                SessionMetrics::new(
                    Uuid::new_v4(),
                    attempt,
                    DiagnosticModel::Standard,
                    Instant::now(),
                )
                .finish(Outcome::SentUnverified),
            );
        }
        let state = store.snapshot();
        assert_eq!(state.last_error, Some(failure));
        assert_eq!(state.latest.unwrap().attempt, 20);
        assert_eq!(state.revision, 21);
        let json = serde_json::to_value(store.snapshot()).unwrap();
        // revision, latest, last_error, last_empty, recent_errors, recent_slow, gaps, escape,
        // punctuation, echo, summary, history_problem
        assert_eq!(json.as_object().unwrap().len(), 12);
        assert!(state.last_empty.is_none());
        assert!(json.get("history").is_none());
        assert_eq!(state.summary.attempts, 20);
        assert_eq!(state.summary.delivered, 20);
    }

    #[test]
    fn escape_release_counts_survive_a_restart_and_older_files_read_zero() {
        let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
        let store = DiagnosticsStore::with_history(path.clone());
        store.escape_released(EscapeRelease::Released);
        store.escape_released(EscapeRelease::Released);
        store.escape_released(EscapeRelease::TimedOut);
        store.escape_released(EscapeRelease::UnregisterFailed);
        store.escape_released(EscapeRelease::NotPosted);
        let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
        assert!(restarted.escape.since > 0);
        assert_eq!(
            (
                restarted.escape.released,
                restarted.escape.timed_out,
                restarted.escape.unregister_failed,
                restarted.escape.not_posted
            ),
            (2, 1, 1, 1)
        );
        // A file from before the counts (no "escape") starts them at zero.
        std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
        let older = DiagnosticsStore::with_history(path.clone()).snapshot();
        let _ = std::fs::remove_file(&path);
        assert_eq!(older.escape, EscapeStats::default());
        assert_eq!(older.history_problem, None);
    }

    #[test]
    fn punctuation_requests_are_counted_and_survive_a_restart_with_the_slow_record() {
        let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
        let store = DiagnosticsStore::with_history(path.clone());
        let mut calls = PunctuationCalls::default();
        calls.note::<String>(Some(&Ok(String::new())));
        calls.note::<String>(Some(&Err(crate::polish::PolishError::Changed)));
        calls.note::<String>(None);
        calls.note::<String>(Some(&Err(crate::polish::PolishError::Unreachable)));
        // Not sent for lack of time: kept apart from the requests (0.3.25).
        calls.skipped = 1;
        assert_eq!(
            (
                calls.asked,
                calls.used,
                calls.changed,
                calls.late,
                calls.failed
            ),
            (4, 1, 1, 1, 1)
        );
        let mut slow =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
                .finish(Outcome::SentUnverified);
        slow.timings.stop_to_complete_ms = Some(4_000);
        slow.punctuation_calls = Some(calls);
        let steps = PunctuationSteps {
            fill: Some(PunctuationStep {
                ms: 4_100,
                load_ms: Some(2_300),
                calls,
                commas: 3,
                stops: 1,
            }),
            judge: None,
        };
        slow.punctuation_steps = Some(steps);
        slow.local_model = Some("qwen2.5:7b-instruct".into());
        store.completed(slow);
        // A recording that did not ask is not counted.
        let mut quiet =
            SessionMetrics::new(Uuid::new_v4(), 2, DiagnosticModel::Standard, Instant::now())
                .finish(Outcome::SentUnverified);
        quiet.punctuation_calls = Some(PunctuationCalls::default());
        store.completed(quiet);
        let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
        assert!(restarted.punctuation.since > 0);
        assert_eq!(restarted.punctuation.recordings, 1);
        assert_eq!(restarted.punctuation.calls, calls);
        assert_eq!(restarted.recent_slow[0].punctuation_calls, Some(calls));
        assert_eq!(restarted.recent_slow[0].punctuation_steps, Some(steps));
        assert_eq!(
            restarted.recent_slow[0].local_model_kind,
            Some(LocalModelKind::Qwen25_7b)
        );
        assert_eq!(LocalModelKind::of("gemma3:4b"), LocalModelKind::Gemma3_4b);
        assert_eq!(LocalModelKind::of("llama3:8b"), LocalModelKind::Other);
        // A file from before the counts starts them at zero.
        std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
        let older = DiagnosticsStore::with_history(path.clone()).snapshot();
        let _ = std::fs::remove_file(&path);
        assert_eq!(older.punctuation, PunctuationStats::default());
    }

    #[test]
    fn copied_words_are_counted_and_survive_a_restart_with_the_slow_record() {
        let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
        let store = DiagnosticsStore::with_history(path.clone());
        let mut checks = EchoChecks {
            checked: 1,
            replaced: 1,
        };
        checks.add(EchoChecks {
            checked: 1,
            replaced: 0,
        });
        for (attempt, ms, echo) in [
            (1, 3_000, Some(checks)),
            (2, 700, Some(EchoChecks::default())),
            // Not recognized while speaking: not counted.
            (3, 700, None),
        ] {
            let mut report = SessionMetrics::new(
                Uuid::new_v4(),
                attempt,
                DiagnosticModel::Standard,
                Instant::now(),
            )
            .finish(Outcome::SentUnverified);
            report.timings.stop_to_complete_ms = Some(ms);
            report.echo_checks = echo;
            store.completed(report);
        }
        let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
        assert!(restarted.echo.since > 0);
        assert_eq!(restarted.echo.recordings, 2);
        assert_eq!(restarted.echo.checks, checks);
        assert_eq!(restarted.recent_slow[0].echo_checks, Some(checks));
        // A file from before the counts starts them at zero.
        std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
        let older = DiagnosticsStore::with_history(path.clone()).snapshot();
        let _ = std::fs::remove_file(&path);
        assert_eq!(older.echo, EchoStats::default());
    }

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
    fn a_click_tells_apart_from_a_loud_voice_and_a_gap() {
        let rate = 48_000;
        // Quiet speech with one full-scale sample 2 s in: a click from the device.
        let mut click = vec![0.1_f32; rate as usize * 4];
        click[96_000] = 1.0;
        let detail = peak_detail(&click, rate, 0, 4_800, None, 0);
        assert_eq!(detail.peak_at_ms, 2_000);
        assert_eq!(detail.peak_db, 0);
        assert_eq!((detail.near_full, detail.near_full_bursts), (1, 1));
        assert!(!detail.near_gap);
        // The same click right after a tolerated gap at the start.
        let mut early = vec![0.1_f32; rate as usize];
        early[6_000] = 1.0;
        let detail = peak_detail(&early, rate, 1, 4_800, None, 1);
        assert!(detail.near_gap && detail.xruns == 1);
        // A fatal gap 2 s in, next to the click.
        assert!(peak_detail(&click, rate, 0, 4_800, Some(97_000), 1).near_gap);
        // A loud voice: many samples near full scale in three separate moments.
        let mut voice = vec![0.2_f32; rate as usize * 4];
        for start in [10_000, 60_000, 150_000] {
            for sample in &mut voice[start..start + 500] {
                *sample = 0.95;
            }
        }
        let detail = peak_detail(&voice, rate, 0, 4_800, None, 0);
        assert_eq!((detail.near_full, detail.near_full_bursts), (1_500, 3));
        assert_eq!(detail.peak_db, -1);
        // Silence.
        assert_eq!(
            peak_detail(&[0.0; 100], rate, 0, 4_800, None, 0).peak_db,
            -100
        );
    }

    #[test]
    fn a_fault_position_written_before_later_faults_still_loads() {
        let old: FaultPosition =
            serde_json::from_str(r#"{"callback":2,"audio_ms":20,"xruns":3}"#).unwrap();
        assert_eq!(old.later_faults, 0);
    }

    #[test]
    fn recent_errors_slow_recordings_and_gaps_survive_a_restart() {
        let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
        let store = DiagnosticsStore::with_history(path.clone());
        let memory = MemoryState {
            load_percent: 92,
            available_mb: 1_200,
            commit_percent: 90,
            commit_free_mb: Some(1_800),
        };
        let peak = PeakDetail {
            peak_at_ms: 31_250,
            peak_db: 0,
            near_full: 3,
            near_full_bursts: 1,
            xruns: 0,
            near_gap: false,
        };
        let hold = MemoryHold {
            at_end: true,
            free_mb: 4_500,
            needed_free_mb: 5_860,
            model_mb: 3_300,
            commit_free_mb: Some(9_000),
            needed_commit_mb: 3_072,
        };
        for attempt in 1..=7 {
            store.failed(FailureReport {
                attempt,
                stage: FailureStage::CaptureStream,
                code: FailureCode::AudioStream,
                backend_kind: Some(BackendKind::Xrun),
                fault_position: Some(FaultPosition {
                    callback: 40,
                    audio_ms: 800,
                    xruns: 2,
                    later_faults: 1,
                    fault_wait_ms: Some(64),
                }),
                memory: Some(memory),
                gpu: None,
                cloud_fallback: None,
                cloud_attempts: None,
                peak: Some(peak),
                memory_hold: Some(hold),
            });
        }
        let mut slow =
            SessionMetrics::new(Uuid::new_v4(), 8, DiagnosticModel::Standard, Instant::now())
                .finish(Outcome::SentUnverified);
        slow.timings.stop_to_complete_ms = Some(5_767);
        slow.memory_start = Some(memory);
        slow.capture_callbacks = Some(500);
        slow.startup_xruns = Some(1);
        slow.audio_gap = Some(true);
        slow.peak = Some(peak);
        slow.memory_hold = Some(hold);
        // A cloud request that stalled: where it stopped is kept with the slow recording.
        slow.cloud_fallback = Some(crate::cloud::CloudError::Timeout);
        slow.local_used = Some(true);
        slow.timings.handoff_ms = Some(2_150);
        slow.stopped_during = Some(StopDuring::Rescue);
        slow.stop_waits = Some(StopWaits {
            part_ms: 250,
            rescue_ms: 1_900,
            guess_ms: 0,
        });
        slow.callback_wait_ms = Some(48);
        slow.cloud_drafts = Some(vec![CloudDraft {
            service: "openai".into(),
            model: "a-model".into(),
            ms: 200,
            ok: false,
            fallback: false,
            model_gone: true,
        }]);
        let mut stalled = crate::cloud::CloudTrace::default();
        stalled.model = "whisper-large-v3".into();
        stalled.send_ms = Some(3_000);
        stalled.stopped_in = Some(crate::cloud::Step::Send);
        stalled.abandoned = true;
        slow.cloud_attempts = Some(vec![stalled]);
        store.completed(slow);
        // A recording that failed with too many gaps at the start, counted apart (N-11).
        let mut failed = SessionMetrics::new(
            Uuid::new_v4(),
            10,
            DiagnosticModel::Standard,
            Instant::now(),
        )
        .finish(Outcome::Failed);
        failed.memory_start = Some(memory);
        failed.capture_callbacks = Some(3);
        failed.capture_fault = Some(CaptureFault::StartupGaps);
        store.completed(failed);
        let mut quick =
            SessionMetrics::new(Uuid::new_v4(), 9, DiagnosticModel::Standard, Instant::now())
                .finish(Outcome::SentUnverified);
        quick.timings.stop_to_complete_ms = Some(700);
        store.completed(quick);

        let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
        let _ = std::fs::remove_file(&path);
        // Newest first, at most five, marked as from before the restart.
        assert_eq!(restarted.recent_errors.len(), HISTORY_LIMIT);
        assert_eq!(restarted.recent_errors[0].report.attempt, 7);
        // Errors after the first fatal one are kept with it (review 2026-12-10, C3-07).
        assert_eq!(
            restarted.recent_errors[0]
                .report
                .fault_position
                .map(|position| position.later_faults),
            Some(1)
        );
        assert!(restarted
            .recent_errors
            .iter()
            .all(|record| record.earlier_run));
        assert_eq!(restarted.recent_slow.len(), 1);
        assert_eq!(restarted.recent_slow[0].stop_to_complete_ms, 5_767);
        let kept = &restarted.recent_slow[0];
        assert_eq!(kept.cloud_fallback, Some(crate::cloud::CloudError::Timeout));
        assert_eq!(kept.local_used, Some(true));
        assert!(kept.draft_model_gone);
        // Where the stop waited and how long the capture thread waited (2026-12-22).
        assert_eq!(kept.handoff_ms, Some(2_150));
        assert_eq!(kept.stopped_during, Some(StopDuring::Rescue));
        assert_eq!(
            kept.stop_waits,
            Some(StopWaits {
                part_ms: 250,
                rescue_ms: 1_900,
                guess_ms: 0,
            })
        );
        assert_eq!(kept.callback_wait_ms, Some(48));
        assert_eq!(
            restarted.recent_errors[0]
                .report
                .fault_position
                .and_then(|position| position.fault_wait_ms),
            Some(64)
        );
        // The committed memory left is kept with errors and slow recordings (2026-12-15).
        assert_eq!(restarted.recent_errors[0].report.memory, Some(memory));
        assert_eq!(
            kept.memory.and_then(|kept| kept.commit_free_mb),
            Some(1_800)
        );
        // Where the loudest moment was is kept with both (2026-12-18).
        assert_eq!(restarted.recent_errors[0].report.peak, Some(peak));
        assert_eq!(kept.peak, Some(peak));
        // Why the local-AI punctuation was held back is kept with both (2026-12-18).
        assert_eq!(restarted.recent_errors[0].report.memory_hold, Some(hold));
        assert_eq!(kept.memory_hold, Some(hold));
        let trace = &kept.cloud_attempts.as_ref().expect("cloud steps kept")[0];
        assert_eq!(trace.stopped_in, Some(crate::cloud::Step::Send));
        assert!(trace.abandoned);
        assert_eq!(
            restarted.gaps.bands[2],
            GapBand {
                recordings: 2,
                start_gaps: 1,
                mid_gaps: 1,
                start_failures: 1,
                other_faults: 0,
            }
        );
        assert!(restarted.gaps.since > 0);
        // The session's own counts and last error start afresh.
        assert!(restarted.last_error.is_none());
        assert_eq!(restarted.summary.attempts, 0);
    }

    fn a_failure(attempt: u64) -> FailureReport {
        FailureReport {
            attempt,
            stage: FailureStage::CaptureStream,
            code: FailureCode::AudioStream,
            backend_kind: None,
            fault_position: None,
            memory: None,
            gpu: None,
            cloud_fallback: None,
            cloud_attempts: None,
            peak: None,
            memory_hold: None,
        }
    }

    #[test]
    fn a_broken_history_is_set_aside_and_said_and_a_changed_record_is_skipped() {
        let folder = std::env::temp_dir().join(format!("vw-history-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("diagnostics-history.json");

        std::fs::write(&path, b"{ not json").unwrap();
        let store = DiagnosticsStore::with_history(path.clone());
        assert_eq!(
            store.snapshot().history_problem,
            Some(HistoryProblem::Unreadable)
        );
        let aside = |folder: &std::path::Path| {
            std::fs::read_dir(folder)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("diagnostics-history.broken-")
                })
                .count()
        };
        assert_eq!(aside(&folder), 1);
        // The next save writes a fresh file; the problem from the start stays shown.
        let saved = store.failed(a_failure(1));
        assert_eq!(saved.history_problem, Some(HistoryProblem::Unreadable));
        assert_eq!(
            DiagnosticsStore::with_history(path.clone())
                .snapshot()
                .history_problem,
            None
        );

        // A file from a newer version is neither read nor written over (C2-07).
        let future = br#"{"schema_version": 99, "errors": []}"#;
        std::fs::write(&path, future).unwrap();
        let newer = DiagnosticsStore::with_history(path.clone());
        assert_eq!(
            newer.snapshot().history_problem,
            Some(HistoryProblem::Newer)
        );
        let _ = newer.failed(a_failure(2));
        assert_eq!(std::fs::read(&path).unwrap(), future);
        assert_eq!(aside(&folder), 1);

        // One record a later version changed is skipped; the others are kept.
        let good = serde_json::to_value(ErrorRecord {
            at: 1,
            earlier_run: false,
            report: a_failure(5),
        })
        .unwrap();
        let mut changed = good.clone();
        changed["report"]["code"] = serde_json::json!("a_code_from_the_future");
        let file = serde_json::json!({ "errors": [changed, good] });
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let kept = DiagnosticsStore::with_history(path.clone()).snapshot();
        assert_eq!(kept.history_problem, None);
        assert_eq!(kept.recent_errors.len(), 1);
        assert_eq!(kept.recent_errors[0].report.attempt, 5);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_history_that_cannot_be_written_is_said_until_a_save_succeeds() {
        let folder = std::env::temp_dir().join(format!("vw-history-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        // A file where the history's folder should be: nothing can be written under it.
        let blocker = folder.join("blocked");
        std::fs::write(&blocker, b"").unwrap();
        let store = DiagnosticsStore::with_history(blocker.join("diagnostics-history.json"));
        assert_eq!(store.snapshot().history_problem, None);
        let failed = store.failed(a_failure(1));
        assert_eq!(failed.history_problem, Some(HistoryProblem::NotSaved));
        assert_eq!(failed.recent_errors.len(), 1);
        std::fs::remove_file(&blocker).unwrap();
        assert_eq!(store.failed(a_failure(2)).history_problem, None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn memory_is_read_when_recording_starts_and_when_processing_finishes() {
        let mut metrics =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now());
        assert!(metrics.report.memory_start.is_none() && metrics.report.memory_end.is_none());
        metrics.started();
        assert!(metrics.report.memory_start.is_some());
        assert!(metrics.report.memory_end.is_none());
        let report = metrics.finish(Outcome::SentUnverified);
        assert!(report.memory_start.is_some() && report.memory_end.is_some());
        let json = serde_json::to_value(&report).unwrap();
        for key in ["memory_start", "memory_end"] {
            let memory = json[key]
                .as_object()
                .expect("memory is exported as numbers");
            assert_eq!(memory.len(), 4);
            assert!(memory.values().all(serde_json::Value::is_number));
        }
    }

    #[test]
    fn summary_counts_paths_reasons_and_bounded_duration_statistics() {
        let store = DiagnosticsStore::default();
        let report = |path, reason, outcome, ms| {
            let mut report =
                SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
                    .finish(outcome);
            report.recognition_path = path;
            report.fallback_reason = reason;
            report.timings.stop_to_complete_ms = ms;
            report
        };
        for ms in 1..=60_u64 {
            store.completed(report(
                Some(RecognitionPath::Short),
                None,
                Outcome::SentUnverified,
                Some(ms * 10),
            ));
        }
        // An empty result is neither delivered nor failed, and its time is not counted.
        store.completed(report(
            Some(RecognitionPath::ShortFallback),
            Some(FallbackReason::NoSpeech),
            Outcome::Empty,
            Some(99_999),
        ));
        store.completed(report(
            Some(RecognitionPath::ShortFallback),
            Some(FallbackReason::NoSpeech),
            Outcome::Failed,
            None,
        ));
        let summary = store.snapshot().summary;
        assert_eq!(summary.attempts, 62);
        assert_eq!((summary.delivered, summary.failed), (60, 1));
        assert_eq!(summary.empty, 1);
        assert_eq!(
            store.snapshot().last_empty.map(|empty| empty.attempt),
            Some(1)
        );
        assert_eq!(
            (summary.fast_path, summary.fallback, summary.full_path),
            (60, 2, 0)
        );
        assert_eq!(
            summary.fallback_reasons,
            vec![ReasonCount {
                reason: FallbackReason::NoSpeech,
                count: 2
            }]
        );
        // Only the 50 most recent delivered durations (110..=600 ms) are kept.
        let stats = summary.stop_to_complete.unwrap();
        assert_eq!(stats.count, 50);
        assert_eq!(stats.max_ms, 600);
        assert_eq!(stats.median_ms, 360);
        assert_eq!(stats.p90_ms, 550);
    }

    #[test]
    fn cloud_drafts_are_summarized_per_model_with_times_of_successes_only() {
        let store = DiagnosticsStore::default();
        let draft = |service: &str, ms, ok| CloudDraft {
            service: service.into(),
            model: format!("{service}-model"),
            ms,
            ok,
            fallback: false,
            model_gone: false,
        };
        for drafts in [
            vec![
                draft("openai", 1_800, true),
                draft("anthropic", 2_400, true),
            ],
            vec![
                draft("openai", 2_000, true),
                draft("anthropic", 60_000, false),
            ],
            vec![draft("openai", 1_600, true)],
        ] {
            let mut report =
                SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
                    .finish(Outcome::SentUnverified);
            report.cloud_drafts = Some(drafts);
            store.completed(report);
        }
        let cloud = store.snapshot().summary.cloud;
        assert_eq!(cloud.len(), 2);
        let openai = &cloud[0];
        assert_eq!(
            (openai.service.as_str(), openai.ok, openai.failed),
            ("openai", 3, 0)
        );
        let time = openai.time.unwrap();
        assert_eq!((time.count, time.median_ms, time.max_ms), (3, 1_800, 2_000));
        let anthropic = &cloud[1];
        assert_eq!((anthropic.ok, anthropic.failed), (1, 1));
        // The failed attempt's time is not mixed into the speed.
        assert_eq!(anthropic.time.unwrap().max_ms, 2_400);
    }

    #[test]
    fn early_stop_counts_start_delay_and_auto_stop_has_no_queue_measurement() {
        let now = Instant::now();
        let mut metrics = SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Unknown, now);
        let stop = now - Duration::from_millis(40);
        metrics.stop_requested(stop);
        metrics.stop_requested(now);
        metrics.capture_finished(now);
        let report = metrics.finish(Outcome::Cancelled);
        assert_eq!(report.timings.stop_queue_ms, Some(40));
        assert!(report.timings.stop_to_complete_ms.unwrap() >= 40);
        let mut automatic = SessionMetrics::new(Uuid::new_v4(), 2, DiagnosticModel::Unknown, now);
        automatic.capture_finished(now);
        let report = automatic.finish(Outcome::Failed);
        assert_eq!(report.timings.stop_queue_ms, None);
        assert!(report.timings.stop_to_complete_ms.is_some());
    }

    #[test]
    fn arbitrary_preset_never_reaches_diagnostics() {
        let marker = "private/path or dictionary content";
        let report = SessionMetrics::new(
            Uuid::new_v4(),
            1,
            DiagnosticModel::from_preset(Some(marker)),
            Instant::now(),
        )
        .finish(Outcome::Failed);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains(marker));
        assert!(!json.contains("session_id"));
        assert_eq!(report.model, DiagnosticModel::Unknown);
        assert_eq!(report.timings.stop_to_complete_ms, None);
    }

    #[test]
    fn loudness_tells_silence_from_a_voice() {
        let silent = loudness(&[0.0_f32; 16_000]);
        assert_eq!(
            (silent.peak_db, silent.voiced_ms, silent.audio_ms),
            (-100, 0, 1_000)
        );
        // Half a second of a tone at a tenth of full scale (-20 dB), then quiet.
        let mut samples: Vec<f32> = (0..8_000).map(|i| 0.1 * (i as f32 * 0.2).sin()).collect();
        samples.extend(std::iter::repeat_n(0.001_f32, 8_000));
        let voice = loudness(&samples);
        assert!((-21..=-20).contains(&voice.peak_db), "{}", voice.peak_db);
        assert_eq!(voice.voiced_ms, 500);
    }
}
