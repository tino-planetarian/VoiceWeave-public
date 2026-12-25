//! The user's cancel: Esc, the tray, or a lock that must keep a text from being typed.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// Counts the cancels. Work takes a token when it is asked for; every cancel after that
/// stops it, and none reaches work asked for later.
#[derive(Clone, Default)]
pub(crate) struct Cancellation(Arc<AtomicU64>);

impl Cancellation {
    pub(crate) fn cancel(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn token(&self) -> CancelToken {
        CancelToken {
            count: self.0.clone(),
            taken_at: self.0.load(Ordering::Acquire),
            given_up: Arc::default(),
        }
    }
}

/// Whether the user cancelled since this token was taken. Asked right before every step
/// that cannot be taken back: a request that has not started is never sent after a cancel,
/// even one waiting for its thread (review 2026-12-10, C3-04), and no key is typed.
#[derive(Clone)]
pub(crate) struct CancelToken {
    count: Arc<AtomicU64>,
    taken_at: u64,
    given_up: Arc<AtomicBool>,
}

impl CancelToken {
    pub(crate) fn cancelled(&self) -> bool {
        self.given_up.load(Ordering::Acquire) || self.count.load(Ordering::Acquire) != self.taken_at
    }

    /// Cancels this work alone, for all copies of the token (the pipeline is ending, or the
    /// cancel came as a command).
    pub(super) fn give_up(&self) {
        self.given_up.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_reaches_the_work_before_it_and_not_the_work_after() {
        let cancellation = Cancellation::default();
        let before = cancellation.token();
        let copy = before.clone();
        assert!(!before.cancelled());
        cancellation.cancel();
        assert!(before.cancelled() && copy.cancelled());
        assert!(!cancellation.token().cancelled());
    }

    #[test]
    fn work_given_up_alone_leaves_the_rest() {
        let cancellation = Cancellation::default();
        let (given_up, other) = (cancellation.token(), cancellation.token());
        let copy = given_up.clone();
        given_up.give_up();
        assert!(given_up.cancelled() && copy.cancelled());
        assert!(!other.cancelled());
    }
}
