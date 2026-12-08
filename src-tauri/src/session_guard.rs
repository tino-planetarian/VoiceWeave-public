//! Stops a recording when the PC is locked or wakes from sleep, and makes the result of the
//! session in progress clipboard-only (PHASE1_DESIGN: lock and suspend end the session;
//! the words already spoken are kept on the clipboard at the user's request, never typed).
//! Without it, a user who walks away from a locked PC could leave the microphone running,
//! and a result that arrives after the lock could be typed into the same window once the PC
//! is unlocked.
//!
//! No window procedure is needed: while the lock screen is shown, the input desktop cannot
//! be opened; after sleep, the time slept shows as the difference between a clock that
//! counts sleep (GetTickCount64) and one that does not (QueryUnbiasedInterruptTime). A
//! watcher stalled by paging moves both alike, so it is not taken for sleep (review
//! 2026-12, G-04: the gap between ticks alone was).

use crate::pipeline::PipelineSender;
use std::time::Duration;
use tauri::AppHandle;
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

const TICK: Duration = Duration::from_millis(500);
/// This much time slept between two ticks means the PC slept.
const SLEEP_GAP: Duration = Duration::from_secs(5);
/// DESKTOP_SWITCHDESKTOP: refused for the lock screen's desktop.
const SWITCH_DESKTOP: u32 = 0x0100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Locked,
    Resumed,
}

/// The decision, kept apart from the operating system calls so it can be tested.
#[derive(Default)]
pub struct Watch {
    locked: bool,
}

impl Watch {
    /// `locked`: the input desktop is not available now. `slept`: time the PC slept since
    /// the last tick. Reports the moment of locking once (not at every tick while
    /// locked), and a wake-up.
    pub fn observe(&mut self, locked: bool, slept: Duration) -> Option<Reason> {
        let was_locked = std::mem::replace(&mut self.locked, locked);
        if locked && !was_locked {
            Some(Reason::Locked)
        } else if slept > SLEEP_GAP {
            Some(Reason::Resumed)
        } else {
            None
        }
    }
}

fn input_desktop_available() -> bool {
    // SAFETY: plain Win32 calls; the handle is closed at once.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, SWITCH_DESKTOP);
        if desktop.is_null() {
            false
        } else {
            CloseDesktop(desktop);
            true
        }
    }
}

/// Milliseconds including sleep, and milliseconds excluding it.
fn clocks() -> (u64, u64) {
    let mut unbiased = 0_u64;
    // SAFETY: plain Win32 calls writing to a local.
    unsafe {
        QueryUnbiasedInterruptTime(&mut unbiased);
        (GetTickCount64(), unbiased / 10_000)
    }
}

/// Time slept between two readings of `clocks`.
fn slept_between(before: (u64, u64), after: (u64, u64)) -> Duration {
    let total = after.0.saturating_sub(before.0);
    let awake = after.1.saturating_sub(before.1);
    Duration::from_millis(total.saturating_sub(awake))
}

/// Watch for the rest of the run; stops the session in progress (if any).
pub fn start(app: AppHandle, pipeline: PipelineSender) {
    std::thread::spawn(move || {
        let mut watch = Watch::default();
        let mut last = clocks();
        loop {
            std::thread::sleep(TICK);
            let now = clocks();
            let slept = slept_between(last, now);
            last = now;
            let locked = !input_desktop_available();
            crate::pipeline::set_screen_locked(locked);
            if let Some(reason) = watch.observe(locked, slept) {
                pipeline.keep_after_lock(&app, reason == Reason::Resumed);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKS: Duration = Duration::from_millis(500);

    #[test]
    fn locking_is_reported_once_not_at_every_tick() {
        let mut watch = Watch::default();
        assert_eq!(watch.observe(false, TICKS), None);
        assert_eq!(watch.observe(true, TICKS), Some(Reason::Locked));
        assert_eq!(watch.observe(true, TICKS), None);
        assert_eq!(watch.observe(true, TICKS), None);
        assert_eq!(watch.observe(false, TICKS), None);
        // Locking again is a new event.
        assert_eq!(watch.observe(true, TICKS), Some(Reason::Locked));
    }

    #[test]
    fn a_long_gap_between_ticks_means_the_pc_slept() {
        let mut watch = Watch::default();
        assert_eq!(watch.observe(false, TICKS), None);
        assert_eq!(
            watch.observe(false, Duration::from_secs(90)),
            Some(Reason::Resumed)
        );
        assert_eq!(watch.observe(false, TICKS), None);
        // A brief stall of the app itself is not a sleep.
        assert_eq!(watch.observe(false, Duration::from_secs(2)), None);
    }

    #[test]
    fn only_time_the_awake_clock_missed_counts_as_sleep() {
        // A watcher stalled for 8 s by paging: both clocks moved alike.
        assert_eq!(
            slept_between((1_000, 1_000), (9_000, 9_000)),
            Duration::ZERO
        );
        // 90 s asleep: only the clock that counts sleep moved on.
        assert_eq!(
            slept_between((1_000, 1_000), (91_500, 1_500)),
            Duration::from_secs(90)
        );
        // Readings never make a negative time.
        assert_eq!(
            slept_between((5_000, 5_000), (5_000, 6_000)),
            Duration::ZERO
        );
    }
}
