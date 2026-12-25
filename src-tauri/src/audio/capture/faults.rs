//! What went wrong while recording: a gap at the start (only a warning), a gap in the
//! middle (what was recorded so far is kept, for copying only), or a real failure.

use super::shared::Shared;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

/// What the microphone's own software (the backend) said was wrong.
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

pub fn backend_kind(kind: cpal::ErrorKind) -> BackendKind {
    match kind {
        cpal::ErrorKind::DeviceBusy => BackendKind::DeviceBusy,
        cpal::ErrorKind::DeviceChanged => BackendKind::DeviceChanged,
        cpal::ErrorKind::DeviceNotAvailable => BackendKind::DeviceNotAvailable,
        cpal::ErrorKind::HostUnavailable => BackendKind::HostUnavailable,
        cpal::ErrorKind::InvalidInput => BackendKind::InvalidInput,
        cpal::ErrorKind::PermissionDenied => BackendKind::PermissionDenied,
        cpal::ErrorKind::RealtimeDenied => BackendKind::RealtimeDenied,
        cpal::ErrorKind::ResourceExhausted => BackendKind::ResourceExhausted,
        cpal::ErrorKind::StreamInvalidated => BackendKind::StreamInvalidated,
        cpal::ErrorKind::UnsupportedConfig => BackendKind::UnsupportedConfig,
        cpal::ErrorKind::UnsupportedOperation => BackendKind::UnsupportedOperation,
        cpal::ErrorKind::Xrun => BackendKind::Xrun,
        _ => BackendKind::Other,
    }
}

/// Gaps tolerated at the start; more mean the device is not delivering audio at all.
pub const MAX_STARTUP_XRUNS: usize = 10;

pub(super) const FAULT_NONE: u8 = 0;
const FAULT_STARTUP_GAPS: u8 = 1;
const FAULT_MID_GAP: u8 = 2;
const FAULT_OTHER: u8 = 3;

/// What the first fatal stream error of a recording was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstFault {
    /// One gap too many at the start, before anyone speaks.
    StartupGaps,
    /// A gap after the start-up window, in the middle of speech.
    MidGap,
    /// Any other stream error (the device lost, and so on).
    Other,
}

pub(super) fn first_fault(shared: &Shared) -> Option<FirstFault> {
    match shared.first_fault.load(Ordering::Acquire) {
        FAULT_STARTUP_GAPS => Some(FirstFault::StartupGaps),
        FAULT_MID_GAP => Some(FirstFault::MidGap),
        FAULT_OTHER => Some(FirstFault::Other),
        _ => None,
    }
}

/// The recording failed only because of gaps (Xruns) after the start: the captured audio
/// is whole apart from them and can be recognized for a clipboard-only result. Any other
/// failure, or lost samples (overflow), keeps the recording failed.
pub(super) fn gap_only(shared: &Shared) -> bool {
    shared.failed.load(Ordering::Acquire)
        && shared.mid_xrun.load(Ordering::Acquire)
        && !shared.hard_fault.load(Ordering::Acquire)
        && !shared.overflow.load(Ordering::Acquire)
}

pub(super) fn mark_stream_error(shared: &Shared, kind: cpal::ErrorKind) {
    if kind == cpal::ErrorKind::Xrun {
        shared.xruns.fetch_add(1, Ordering::AcqRel);
    }
    let callbacks = shared.callback_count.load(Ordering::Acquire);
    // The stream settling in: before any audio, or within the first 0.1 s of it (seen
    // 2026-10-17 after the 2nd packet of the first recording after start, 0.02 s in).
    let starting =
        callbacks == 0 || shared.frame_count.load(Ordering::Acquire) < shared.startup_frames;
    if kind == cpal::ErrorKind::Xrun
        && starting
        && shared.startup_xruns.load(Ordering::Acquire) < MAX_STARTUP_XRUNS
    {
        // The start may have gaps, before anyone speaks: a warning the caller must see,
        // not a failure. Seen 2026-12-06: three in the first 0.05 s stopped a recording.
        shared.startup_xruns.fetch_add(1, Ordering::AcqRel);
    } else {
        // Remember where the first fatal error happened, to tell a start-up gap from
        // one in the middle of speech. Later errors keep the first position.
        if shared
            .fault_callback
            .compare_exchange(usize::MAX, callbacks, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            shared.fault_frames.store(
                shared.frame_count.load(Ordering::Acquire),
                Ordering::Release,
            );
            shared.waits.fault();
            let first = match (kind == cpal::ErrorKind::Xrun, starting) {
                (true, true) => FAULT_STARTUP_GAPS,
                (true, false) => FAULT_MID_GAP,
                (false, _) => FAULT_OTHER,
            };
            shared.first_fault.store(first, Ordering::Release);
            if let Ok(mut slot) = shared.fault_kind.lock() {
                *slot = Some(backend_kind(kind));
            }
        } else {
            shared.later_faults.fetch_add(1, Ordering::AcqRel);
        }
        if kind == cpal::ErrorKind::Xrun && !starting {
            shared.mid_xrun.store(true, Ordering::Release);
        } else {
            // Any other error, or more gaps at the start than tolerated (the device is
            // not delivering audio): a failure, never a gap to rescue.
            shared.hard_fault.store(true, Ordering::Release);
        }
        shared.failed.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::super::samples::RawSamples;
    use super::super::shared::consume;
    use super::*;

    #[test]
    fn start_up_xruns_are_warnings_later_ones_fail() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(RawSamples::F32(Vec::new()), 48_000, 1, 48_000)
        };
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert_eq!(shared.startup_xruns.load(Ordering::Acquire), 1);
        assert!(!shared.failed.load(Ordering::Acquire));

        // Past the start-up window (0.1 s of audio), a gap fails the recording.
        shared.callback_count.store(10, Ordering::Release);
        shared.frame_count.store(4_800, Ordering::Release);
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(shared.failed.load(Ordering::Acquire));
        // A gap in the middle: the audio is kept for a clipboard-only result.
        assert!(gap_only(&shared));

        // Lost samples or any other stream error: nothing is kept.
        shared.overflow.store(true, Ordering::Release);
        assert!(!gap_only(&shared));
        shared.overflow.store(false, Ordering::Release);
        mark_stream_error(&shared, cpal::ErrorKind::DeviceNotAvailable);
        assert!(!gap_only(&shared));
    }

    #[test]
    fn xruns_in_the_first_tenth_of_a_second_are_warnings() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(
                RawSamples::F32(Vec::with_capacity(48_000)),
                48_000,
                1,
                48_000,
            )
        };
        // Two 10 ms packets (0.02 s), then a lost one: a start-up gap.
        consume(&[0.0_f32; 480], &shared, &mut Vec::new());
        consume(&[0.0_f32; 480], &shared, &mut Vec::new());
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(!shared.failed.load(Ordering::Acquire));
        assert_eq!(shared.startup_xruns.load(Ordering::Acquire), 1);
        // More in the same start-up window are warnings too.
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(!shared.failed.load(Ordering::Acquire));
        assert_eq!(shared.startup_xruns.load(Ordering::Acquire), 3);
        // Once 0.1 s of audio has arrived, a gap fails the recording.
        consume(&[0.0_f32; 4_800], &shared, &mut Vec::new());
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(shared.failed.load(Ordering::Acquire));
    }

    #[test]
    fn an_xrun_after_the_first_tenth_of_a_second_fails() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(
                RawSamples::F32(Vec::with_capacity(48_000)),
                48_000,
                1,
                48_000,
            )
        };
        consume(&[0.0_f32; 4_800], &shared, &mut Vec::new());
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(shared.failed.load(Ordering::Acquire));
        assert_eq!(shared.startup_xruns.load(Ordering::Acquire), 0);
    }

    #[test]
    fn endless_pre_callback_xruns_fail() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(RawSamples::F32(Vec::new()), 48_000, 1, 48_000)
        };
        for _ in 0..MAX_STARTUP_XRUNS {
            mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        }
        assert!(!shared.failed.load(Ordering::Acquire));
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(shared.failed.load(Ordering::Acquire));
        // The tolerated ones are not the fault; the one after them is, before any audio.
        assert_eq!(shared.fault_callback.load(Ordering::Acquire), 0);
        assert_eq!(shared.fault_frames.load(Ordering::Acquire), 0);
        assert_eq!(shared.xruns.load(Ordering::Acquire), MAX_STARTUP_XRUNS + 1);
        // A start-up failure, not a gap in the middle: nothing to rescue, and only the
        // tolerated ones count as start-up warnings.
        assert!(!shared.mid_xrun.load(Ordering::Acquire));
        assert!(!gap_only(&shared));
        assert_eq!(
            shared.startup_xruns.load(Ordering::Acquire),
            MAX_STARTUP_XRUNS
        );
        assert_eq!(first_fault(&shared), Some(FirstFault::StartupGaps));
        assert_eq!(shared.later_faults.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_mid_recording_xrun_records_where_it_happened_and_keeps_the_first() {
        let shared = Shared {
            tap_limit: 1_000,
            startup_frames: 0,
            ..Shared::new(RawSamples::F32(Vec::with_capacity(8)), 8, 1, 48_000)
        };
        consume(&[0.1_f32, 0.2], &shared, &mut Vec::new());
        consume(&[0.3_f32], &shared, &mut Vec::new());
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        consume(&[0.4_f32], &shared, &mut Vec::new());
        mark_stream_error(&shared, cpal::ErrorKind::Xrun);
        assert!(shared.failed.load(Ordering::Acquire));
        assert_eq!(shared.fault_callback.load(Ordering::Acquire), 2);
        assert_eq!(shared.fault_frames.load(Ordering::Acquire), 3);
        assert_eq!(shared.xruns.load(Ordering::Acquire), 2);
        // Audio after the gap is not joined on: the kept audio ends where it happened.
        assert_eq!(shared.frame_count.load(Ordering::Acquire), 3);
        match &*shared.samples.lock().unwrap() {
            RawSamples::F32(samples) => assert_eq!(samples.as_slice(), &[0.1, 0.2, 0.3]),
            _ => panic!("f32 samples expected"),
        }
        assert!(gap_only(&shared));
        assert_eq!(first_fault(&shared), Some(FirstFault::MidGap));
        assert_eq!(shared.later_faults.load(Ordering::Acquire), 1);
    }

    #[test]
    fn the_first_fatal_error_decides_the_kind_whatever_comes_after() {
        let fresh = || Shared {
            tap_limit: 1_000,
            startup_frames: 0,
            ..Shared::new(RawSamples::F32(Vec::with_capacity(8)), 8, 1, 48_000)
        };
        // The device lost first, then a gap: not a gap in the middle (review C3-07).
        let lost_first = fresh();
        consume(&[0.1_f32, 0.2], &lost_first, &mut Vec::new());
        mark_stream_error(&lost_first, cpal::ErrorKind::DeviceNotAvailable);
        mark_stream_error(&lost_first, cpal::ErrorKind::Xrun);
        assert_eq!(first_fault(&lost_first), Some(FirstFault::Other));
        assert_eq!(lost_first.later_faults.load(Ordering::Acquire), 1);
        assert!(!gap_only(&lost_first));
        // The other order: the gap came first and stays the kind, the loss is counted.
        let gap_first = fresh();
        consume(&[0.1_f32, 0.2], &gap_first, &mut Vec::new());
        mark_stream_error(&gap_first, cpal::ErrorKind::Xrun);
        mark_stream_error(&gap_first, cpal::ErrorKind::DeviceNotAvailable);
        assert_eq!(first_fault(&gap_first), Some(FirstFault::MidGap));
        assert_eq!(gap_first.later_faults.load(Ordering::Acquire), 1);
        // The audio is not whole, so it is still not rescued as a gap.
        assert!(!gap_only(&gap_first));
    }
}
