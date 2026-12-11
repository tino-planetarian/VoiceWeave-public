//! What one recording session carries from the hotkeys and the lock watcher to the pipeline:
//! its number, whether its result may only be copied, why it stopped by itself, and a stop
//! from the lock screen waiting for the pipeline (review 2026-12-09, structure 1 and C2-01).
//!
//! These were separate global flags. Kept together, a new session clears them in one place,
//! and a stop from the lock screen names the session it was for: one that arrives after
//! that session ended never stops the next one.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

use super::STOP_NONE;

#[derive(Default)]
pub(crate) struct SessionFlags {
    /// The current session's number; a new one is taken whenever a hotkey arrives while
    /// the app is idle. 0 before the first.
    number: AtomicU64,
    /// The PC was locked (or slept) during this session, or the recording stopped at a gap
    /// in the audio: the result is copied to the clipboard and not typed.
    copy_only: AtomicBool,
    /// Why the recording stopped by itself (`STOP_*`), told with its outcome: a notice at
    /// the stop is not shown while the indicator is up.
    note: AtomicU8,
    /// The session a stop from the lock screen is waiting for, when the command queue was
    /// full; 0 when none.
    lock_stop: AtomicU64,
    /// The recognizer is being prepared again with a last result to give: re-paste and
    /// copy of it are taken meanwhile (they do not need the recognizer).
    last_result_while_loading: AtomicBool,
}

impl SessionFlags {
    /// A new session: typing is allowed again and no stop note is left over. Returns its
    /// number.
    pub(crate) fn begin(&self) -> u64 {
        self.copy_only.store(false, Ordering::Release);
        self.note.store(STOP_NONE, Ordering::Release);
        self.number.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn current(&self) -> u64 {
        self.number.load(Ordering::Acquire)
    }

    /// The result of this session is only copied, with `note` told as the reason.
    pub(crate) fn keep_copy_only(&self, note: u8) {
        self.copy_only.store(true, Ordering::Release);
        self.note.store(note, Ordering::Release);
    }

    /// The recording stopped by itself for `note`; the result is still typed.
    pub(crate) fn stopped_for(&self, note: u8) {
        self.note.store(note, Ordering::Release);
    }

    pub(crate) fn copy_only(&self) -> bool {
        self.copy_only.load(Ordering::Acquire)
    }

    pub(crate) fn note(&self) -> u8 {
        self.note.load(Ordering::Acquire)
    }

    /// The queue was full: the pipeline stops the current session's recording at its next
    /// tick.
    pub(crate) fn request_lock_stop(&self) {
        self.lock_stop.store(self.current(), Ordering::Release);
    }

    /// The waiting stop from the lock screen, once.
    pub(crate) fn take_lock_stop(&self) -> Option<u64> {
        Some(self.lock_stop.swap(0, Ordering::AcqRel)).filter(|&session| session != 0)
    }

    pub(crate) fn serve_last_result_while_loading(&self, serve: bool) {
        self.last_result_while_loading
            .store(serve, Ordering::Release);
    }

    pub(crate) fn last_result_while_loading(&self) -> bool {
        self.last_result_while_loading.load(Ordering::Acquire)
    }

    /// Whether a stop from the lock screen for `session` still concerns the session now.
    pub(crate) fn is_current(&self, session: u64) -> bool {
        session == self.current()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{STOP_GAP, STOP_LOCKED, STOP_MAX_DURATION};
    use super::*;

    #[test]
    fn a_new_session_clears_copy_only_and_the_stop_note() {
        let flags = SessionFlags::default();
        assert_eq!(flags.begin(), 1);
        flags.keep_copy_only(STOP_GAP);
        assert!(flags.copy_only());
        assert_eq!(flags.note(), STOP_GAP);
        assert_eq!(flags.begin(), 2);
        assert!(!flags.copy_only());
        assert_eq!(flags.note(), STOP_NONE);
        flags.stopped_for(STOP_MAX_DURATION);
        assert!(!flags.copy_only());
        assert_eq!(flags.note(), STOP_MAX_DURATION);
    }

    #[test]
    fn a_lock_stop_names_its_session_and_is_taken_once() {
        let flags = SessionFlags::default();
        assert_eq!(flags.take_lock_stop(), None);
        flags.begin();
        flags.keep_copy_only(STOP_LOCKED);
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
