//! How long the capture thread went without audio.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// When the data callbacks arrived, to tell a capture thread that was held up (WASAPI then
/// drops what did not fit its buffer and reports a gap, an Xrun) from other causes.
/// Times only, never audio.
#[derive(Default)]
pub(super) struct CallbackWaits {
    origin: std::sync::OnceLock<Instant>,
    /// Microseconds from the first callback to the latest, plus one (0: none yet).
    last_us: AtomicU64,
    /// The longest time between two callbacks in this recording.
    longest_us: AtomicU64,
    /// The longest wait up to the first fatal error, plus one (0: no fatal error, or it
    /// came before any audio). Not the time since the previous callback: after a hold-up
    /// the audio still in the buffer arrives at once before the gap is reported, so that
    /// time is always about 0 (seen 2026-12-24).
    fault_wait_us: AtomicU64,
}

impl CallbackWaits {
    fn now_us(&self) -> u64 {
        let origin = self.origin.get_or_init(Instant::now);
        u64::try_from(origin.elapsed().as_micros()).unwrap_or(u64::MAX - 1) + 1
    }

    pub(super) fn arrived(&self) {
        let now = self.now_us();
        let previous = self.last_us.swap(now, Ordering::AcqRel);
        if previous != 0 {
            self.longest_us
                .fetch_max(now.saturating_sub(previous), Ordering::AcqRel);
        }
    }

    /// At the first fatal error: the longest the thread had gone without audio so far.
    pub(super) fn fault(&self) {
        let last = self.last_us.load(Ordering::Acquire);
        if last != 0 {
            let since = self.now_us().saturating_sub(last);
            let longest = since.max(self.longest_us.load(Ordering::Acquire));
            let _ = self.fault_wait_us.compare_exchange(
                0,
                longest.saturating_add(1),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    /// The longest wait (ms), and the longest up to the first fatal error (ms) if any.
    pub(super) fn report(&self) -> (u64, Option<u64>) {
        let fault = self.fault_wait_us.load(Ordering::Acquire);
        (
            self.longest_us.load(Ordering::Acquire) / 1000,
            (fault != 0).then(|| (fault - 1) / 1000),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_up_before_a_gap_is_kept_although_audio_arrived_right_before_it() {
        let waits = CallbackWaits::default();
        assert_eq!(waits.report(), (0, None));
        waits.fault(); // Before any audio: no wait to tell.
        waits.arrived();
        // Held up, then the buffered audio at once, then the gap.
        std::thread::sleep(std::time::Duration::from_millis(40));
        waits.arrived();
        waits.arrived();
        waits.fault();
        // Only the first gap counts, and a longer wait after it does not change it.
        std::thread::sleep(std::time::Duration::from_millis(300));
        waits.arrived();
        waits.fault();
        let (longest, fault) = waits.report();
        assert!(longest >= 300, "{longest}");
        assert!(
            fault.is_some_and(|fault| (40..300).contains(&fault)),
            "{fault:?}"
        );
    }
}
