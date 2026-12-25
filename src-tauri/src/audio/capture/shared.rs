//! What the capture thread and the rest of the app share during one recording, and what
//! happens when a block of audio arrives.

use super::faults::FAULT_NONE;
use super::priority::boost_capture_thread;
use super::samples::{CaptureSample, RawSamples};
use super::waits::CallbackWaits;
use super::BackendKind;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;

pub(super) struct Shared {
    pub(super) samples: Mutex<RawSamples>,
    pub(super) max_frames: usize,
    pub(super) channels: usize,
    pub(super) level_bits: AtomicU32,
    pub(super) callback_count: AtomicUsize,
    pub(super) priority_boosted: AtomicBool,
    pub(super) frame_count: AtomicUsize,
    pub(super) failed: AtomicBool,
    /// An Xrun after the start-up window: the audio has a short gap. The recording stops
    /// (`failed`), but what was captured is kept for a clipboard-only result.
    pub(super) mid_xrun: AtomicBool,
    /// A failure other than an Xrun (device lost, sample append failed): nothing is kept.
    pub(super) hard_fault: AtomicBool,
    pub(super) startup_xruns: AtomicUsize,
    /// Every Xrun the backend reported, tolerated or not.
    pub(super) xruns: AtomicUsize,
    /// Callback count and captured frames when the first fatal stream error arrived;
    /// usize::MAX until then. Positions only, never audio.
    pub(super) fault_callback: AtomicUsize,
    pub(super) fault_frames: AtomicUsize,
    /// What the first fatal error was (FAULT_*), decided where it happens together
    /// with its position, not from the last error's kind (C2-11, review 2026-12-10 C3-07).
    pub(super) first_fault: AtomicU8,
    /// Fatal errors after the first, counted apart so they never change its class.
    pub(super) later_faults: AtomicUsize,
    pub(super) last_error: Mutex<Option<String>>,
    pub(super) last_error_kind: Mutex<Option<BackendKind>>,
    /// The kind of the first fatal error, which the diagnostics report.
    pub(super) fault_kind: Mutex<Option<BackendKind>>,
    pub(super) overflow: AtomicBool,
    pub(super) max_duration_reached: AtomicBool,
    /// A mono copy for recognition while speaking, emptied by the reader about once a
    /// second. Separate from `samples`, so reading never makes the callback's
    /// `try_lock` on the recording fail.
    pub(super) tap: Mutex<Vec<f32>>,
    /// The copy is never allowed to grow past this (no reader): it stops instead.
    pub(super) tap_limit: usize,
    pub(super) tap_overflow: AtomicBool,
    /// Captured frames in the first 0.1 s: one Xrun this early is a start-up gap (before
    /// anyone speaks), reported as a warning instead of failing the recording.
    pub(super) startup_frames: usize,
    pub(super) waits: CallbackWaits,
}

impl Shared {
    /// Nothing recorded yet; `sample_rate` sets the start-up window (0.1 s) and how much
    /// audio the copy for recognition while speaking may hold (a minute).
    pub(super) fn new(
        samples: RawSamples,
        max_frames: usize,
        channels: usize,
        sample_rate: u32,
    ) -> Self {
        Self {
            samples: Mutex::new(samples),
            max_frames,
            channels,
            level_bits: AtomicU32::new(0),
            callback_count: AtomicUsize::new(0),
            priority_boosted: AtomicBool::new(false),
            frame_count: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
            mid_xrun: AtomicBool::new(false),
            hard_fault: AtomicBool::new(false),
            startup_xruns: AtomicUsize::new(0),
            xruns: AtomicUsize::new(0),
            fault_callback: AtomicUsize::new(usize::MAX),
            fault_frames: AtomicUsize::new(usize::MAX),
            first_fault: AtomicU8::new(FAULT_NONE),
            later_faults: AtomicUsize::new(0),
            waits: CallbackWaits::default(),
            last_error: Mutex::new(None),
            last_error_kind: Mutex::new(None),
            fault_kind: Mutex::new(None),
            overflow: AtomicBool::new(false),
            max_duration_reached: AtomicBool::new(false),
            tap: Mutex::new(Vec::new()),
            tap_limit: sample_rate as usize * 60,
            tap_overflow: AtomicBool::new(false),
            startup_frames: sample_rate as usize / 10,
        }
    }
}

/// `carry` holds copy frames the callback could not hand over yet (the reader held the
/// copy's lock at that instant); they go with the next block.
pub(super) fn consume<T: CaptureSample>(data: &[T], shared: &Shared, carry: &mut Vec<f32>) {
    shared.waits.arrived();
    if shared.callback_count.fetch_add(1, Ordering::Relaxed) == 0 {
        let boosted = boost_capture_thread();
        shared.priority_boosted.store(boosted, Ordering::Release);
    }
    // After the first failure nothing more is kept: a rescued recording ends where the
    // gap happened, instead of joining the audio before and after it.
    if shared.failed.load(Ordering::Acquire) {
        return;
    }
    let Ok(mut samples) = shared.samples.try_lock() else {
        shared.overflow.store(true, Ordering::Release);
        return;
    };
    let frames = data.len() / shared.channels;
    let available = shared.max_frames - samples.frame_len(shared.channels);
    let captured = frames.min(available);
    if captured != frames {
        shared.max_duration_reached.store(true, Ordering::Release);
    }
    if !data.len().is_multiple_of(shared.channels) {
        shared.overflow.store(true, Ordering::Release);
    }
    let data = &data[..captured * shared.channels];
    if !T::append(&mut samples, data) {
        shared.hard_fault.store(true, Ordering::Release);
        shared.failed.store(true, Ordering::Release);
        return;
    }
    let peak = data
        .iter()
        .map(|sample| sample.to_f32().abs())
        .fold(0.0_f32, f32::max);
    shared.frame_count.fetch_add(captured, Ordering::Release);
    shared.level_bits.store(peak.to_bits(), Ordering::Release);
    if !shared.tap_overflow.load(Ordering::Relaxed) {
        carry.extend(data.chunks_exact(shared.channels).map(|frame| {
            let mono =
                frame.iter().map(|sample| sample.to_f32()).sum::<f32>() / shared.channels as f32;
            if mono.is_finite() {
                mono.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
        if let Ok(mut tap) = shared.tap.try_lock() {
            if tap.len() + carry.len() > shared.tap_limit {
                shared.tap_overflow.store(true, Ordering::Relaxed);
            } else {
                tap.extend_from_slice(carry);
            }
            carry.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_raw_samples_convert_after_capture() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(RawSamples::I16(Vec::with_capacity(8)), 4, 2, 48_000)
        };
        consume(&[32767_i16, -32768, 16384, 16384], &shared, &mut Vec::new());
        assert_eq!(shared.frame_count.load(Ordering::Acquire), 2);
        let buffer = std::mem::replace(
            &mut *shared.samples.lock().unwrap(),
            RawSamples::I16(Vec::new()),
        );
        let mono = buffer.into_mono(2);
        assert!(mono[0].abs() < 0.0001);
        assert!((mono[1] - 0.5).abs() < 0.0001);
        assert!(!shared.overflow.load(Ordering::Acquire));
    }

    #[test]
    fn raw_buffer_duration_limit_is_reported() {
        let shared = Shared {
            tap_limit: 1_000,
            ..Shared::new(RawSamples::F32(Vec::with_capacity(2)), 2, 1, 48_000)
        };
        consume(&[0.1_f32, 0.2, 0.3], &shared, &mut Vec::new());
        assert_eq!(shared.frame_count.load(Ordering::Acquire), 2);
        assert!(shared.max_duration_reached.load(Ordering::Acquire));
        assert!(!shared.overflow.load(Ordering::Acquire));
    }
}
