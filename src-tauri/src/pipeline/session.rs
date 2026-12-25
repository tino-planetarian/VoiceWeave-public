//! What one recording session carries from the hotkeys and the lock watcher to the pipeline:
//! its number, whether its result may only be copied, why it stopped by itself, and a stop
//! from the lock screen waiting for the pipeline (review 2026-12-09, structure 1 and C2-01).
//!
//! Kept together, a new session clears them in one step, and a stop from the lock screen
//! names the session it was for: one that arrives after that session ended never stops the
//! next one.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Why a recording stopped by itself, told with its outcome: a notice at the stop is not
/// shown while the indicator is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopNote {
    MaxDuration,
    Gap,
    Locked,
    Resumed,
}

#[derive(Default)]
struct State {
    /// The current session's number; a new one is taken whenever a hotkey arrives while
    /// the app is idle. 0 before the first.
    number: u64,
    /// The PC was locked (or slept) during this session, or the recording stopped at a gap
    /// in the audio: the result is copied to the clipboard and not typed.
    copy_only: bool,
    note: Option<StopNote>,
    /// The session a stop from the lock screen is waiting for, when the command queue was
    /// full.
    lock_stop: Option<u64>,
    /// The recognizer is being prepared again with a last result to give: re-paste and
    /// copy of it are taken meanwhile (they do not need the recognizer).
    last_result_while_loading: bool,
}

#[derive(Default)]
pub(crate) struct SessionFlags(Mutex<State>);

impl SessionFlags {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new session: typing is allowed again and no stop note is left over. Returns its
    /// number.
    pub(crate) fn begin(&self) -> u64 {
        let mut state = self.state();
        state.copy_only = false;
        state.note = None;
        state.number += 1;
        state.number
    }

    pub(crate) fn current(&self) -> u64 {
        self.state().number
    }

    /// Whether a stop from the lock screen for `session` still concerns the session now.
    pub(crate) fn is_current(&self, session: u64) -> bool {
        session == self.current()
    }

    /// The result of this session is only copied, with `note` told as the reason.
    pub(crate) fn keep_copy_only(&self, note: StopNote) {
        let mut state = self.state();
        state.copy_only = true;
        state.note = Some(note);
    }

    /// The recording stopped by itself for `note`; the result is still typed.
    pub(crate) fn stopped_for(&self, note: StopNote) {
        self.state().note = Some(note);
    }

    pub(crate) fn copy_only(&self) -> bool {
        self.state().copy_only
    }

    pub(crate) fn note(&self) -> Option<StopNote> {
        self.state().note
    }

    /// The queue was full: the pipeline stops the current session's recording at its next
    /// tick.
    pub(crate) fn request_lock_stop(&self) {
        let mut state = self.state();
        state.lock_stop = Some(state.number).filter(|&number| number != 0);
    }

    /// The waiting stop from the lock screen, once.
    pub(crate) fn take_lock_stop(&self) -> Option<u64> {
        self.state().lock_stop.take()
    }

    pub(crate) fn serve_last_result_while_loading(&self, serve: bool) {
        self.state().last_result_while_loading = serve;
    }

    pub(crate) fn last_result_while_loading(&self) -> bool {
        self.state().last_result_while_loading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_session_clears_copy_only_and_the_stop_note() {
        let flags = SessionFlags::default();
        assert_eq!(flags.begin(), 1);
        flags.keep_copy_only(StopNote::Gap);
        assert!(flags.copy_only());
        assert_eq!(flags.note(), Some(StopNote::Gap));
        assert_eq!(flags.begin(), 2);
        assert!(!flags.copy_only());
        assert_eq!(flags.note(), None);
        flags.stopped_for(StopNote::MaxDuration);
        assert!(!flags.copy_only());
        assert_eq!(flags.note(), Some(StopNote::MaxDuration));
    }

    #[test]
    fn a_lock_stop_names_its_session_and_is_taken_once() {
        let flags = SessionFlags::default();
        flags.request_lock_stop();
        assert_eq!(flags.take_lock_stop(), None);
        flags.begin();
        flags.keep_copy_only(StopNote::Locked);
        flags.request_lock_stop();
        let stop = flags.take_lock_stop().expect("a waiting stop");
        assert!(flags.is_current(stop));
        assert_eq!(flags.take_lock_stop(), None);
    }

    #[test]
    fn a_lock_stop_for_an_ended_session_does_not_concern_the_next() {
        // C2-01: the stop was queued, the recording ended, and another one started.
        let flags = SessionFlags::default();
        let locked = flags.begin();
        flags.request_lock_stop();
        flags.begin();
        let stop = flags.take_lock_stop().expect("a waiting stop");
        assert_eq!(stop, locked);
        assert!(!flags.is_current(stop));
    }
}
