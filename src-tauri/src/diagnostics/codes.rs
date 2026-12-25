//! The fixed codes a report is made of, and how the parts' own errors map to them.

use crate::audio::capture::{backend_kind, AudioError, BackendKind};
use crate::recognizer::worker::WorkerError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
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
    #[default]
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

#[derive(Clone, Copy, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    SentUnverified,
    CopiedOnly,
    Empty,
    Cancelled,
    #[default]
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

impl From<&WorkerError> for FailureCode {
    fn from(error: &WorkerError) -> Self {
        match error {
            WorkerError::Launch => Self::WorkerLaunch,
            WorkerError::Timeout => Self::WorkerTimeout,
            WorkerError::Io => Self::WorkerIo,
            WorkerError::Protocol => Self::WorkerProtocol,
            WorkerError::Remote("MODEL_NOT_READY") => Self::WorkerNotReady,
            WorkerError::Remote("INVALID_AUDIO_FORMAT") => Self::WorkerAudioFormat,
            WorkerError::Remote("INVALID_AUDIO_LENGTH") => Self::WorkerAudioLength,
            WorkerError::Remote("INVALID_AUDIO_VALUES") => Self::WorkerAudioValues,
            WorkerError::Remote(_) => Self::WorkerRemote,
            WorkerError::ModelMissing => Self::WorkerModelMissing,
            WorkerError::InvalidAudio => Self::WorkerInvalidAudio,
            WorkerError::Termination => Self::WorkerTermination,
        }
    }
}

/// The code for a microphone error, and what the audio backend said.
pub fn audio_failure(error: AudioError) -> (FailureCode, Option<BackendKind>) {
    let of = |code, kind| (code, Some(backend_kind(kind)));
    match error {
        AudioError::NoInputDevice => (FailureCode::NoInputDevice, None),
        AudioError::UnsupportedFormat => (FailureCode::UnsupportedFormat, None),
        AudioError::CaptureFailed => (FailureCode::AudioStream, None),
        AudioError::Overflow => (FailureCode::AudioOverflow, None),
        AudioError::TooShort => (FailureCode::AudioTooShort, None),
        AudioError::ConversionFailed => (FailureCode::AudioConversion, None),
        AudioError::InputConfigFailed(kind) => of(FailureCode::AudioConfig, kind),
        AudioError::BuildStreamFailed(kind) => of(FailureCode::AudioBuild, kind),
        AudioError::PlayStreamFailed(kind) => of(FailureCode::AudioPlay, kind),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_failure_categories_preserve_only_fixed_backend_codes() {
        assert_eq!(
            audio_failure(AudioError::InputConfigFailed(
                cpal::ErrorKind::PermissionDenied
            )),
            (
                FailureCode::AudioConfig,
                Some(BackendKind::PermissionDenied)
            )
        );
        assert_eq!(
            audio_failure(AudioError::BuildStreamFailed(cpal::ErrorKind::DeviceBusy)),
            (FailureCode::AudioBuild, Some(BackendKind::DeviceBusy))
        );
        assert_eq!(
            audio_failure(AudioError::PlayStreamFailed(
                cpal::ErrorKind::StreamInvalidated
            )),
            (FailureCode::AudioPlay, Some(BackendKind::StreamInvalidated))
        );
        assert_eq!(
            audio_failure(AudioError::TooShort),
            (FailureCode::AudioTooShort, None)
        );
        assert_eq!(backend_kind(cpal::ErrorKind::Xrun), BackendKind::Xrun);
    }
}
