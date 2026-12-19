//! Whether the PC is short of memory for the local AI that punctuates (Ollama). Lost
//! audio (Xrun) and long waits were seen at 96% memory use on a 16 GB PC (2026-11-03),
//! and the model is the biggest single user. While memory is short the recording uses the
//! built-in rules for punctuation instead and the model is taken off.
//!
//! The decision is made from amounts, not percentages, so it works the same on any size of
//! PC: the model must fit in the free memory with some room left (only the room once it is
//! loaded), and the committed memory (RAM plus page file) must not be nearly at its limit.
//! On a 40 GB PC 84% committed still left 8 GB (2026-12-15), which the old percentages
//! wrongly called short. The decision has a margin (it turns on at one level and off at a
//! higher one), so it does not flip back and forth around the limit. After a few
//! recordings in a short-memory state the user is asked once whether to switch to the
//! rules for good.

use crate::diagnostics::MemoryState;

/// Free physical memory to keep besides the model.
const FREE_ROOM_MB: u64 = 1536;
/// Committed memory still available before the limit, at least.
const COMMIT_ROOM_MB: u64 = 2048;
/// More of both needed to count as enough again after being short.
const CLEAR_EXTRA_MB: u64 = 1024;
/// Recordings made while short of memory before the user is asked.
pub const ASK_AFTER_RECORDINGS: u32 = 3;

/// Short of memory right now (no model, no margin): for advice to the user.
pub fn is_tight(memory: MemoryState) -> bool {
    short_by(memory, 0, 0)
}

/// Short when the free memory is below the room plus `model_mb`, or the committed memory
/// left is below its room (each raised by `extra_mb`). Old records without the committed
/// memory left count as enough on that side.
fn short_by(memory: MemoryState, model_mb: u64, extra_mb: u64) -> bool {
    memory.available_mb < FREE_ROOM_MB + model_mb + extra_mb
        || memory
            .commit_free_mb
            .is_some_and(|left| left < COMMIT_ROOM_MB + extra_mb)
}

#[derive(Default)]
pub struct Gate {
    tight: bool,
    recordings: u32,
    asked: bool,
}

impl Gate {
    pub const fn new() -> Self {
        Self {
            tight: false,
            recordings: 0,
            asked: false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Nothing,
    /// Memory just became short: take the model off, tell the user.
    BecameTight,
    /// Short of memory for several recordings: ask whether to switch for good (once).
    AskUser,
}

impl Gate {
    /// Free and committed memory needed now, in MB, for a model still needing `model_mb`
    /// (with the margin while short), for the record of a decision.
    pub fn needed_mb(&self, model_mb: u64) -> (u64, u64) {
        let extra = if self.tight { CLEAR_EXTRA_MB } else { 0 };
        (FREE_ROOM_MB + model_mb + extra, COMMIT_ROOM_MB + extra)
    }

    /// `memory`: the PC's memory now (None when unknown, which counts as enough).
    /// `model_mb`: memory the model still needs: its size when it is not loaded, 0 when it
    /// is loaded already or its size is unknown.
    /// `recording`: this call belongs to a finished recording (counted toward asking).
    /// Returns whether the memory is short, and what the caller should do about it.
    pub fn observe(
        &mut self,
        memory: Option<MemoryState>,
        model_mb: u64,
        recording: bool,
    ) -> (bool, Event) {
        let was_tight = self.tight;
        self.tight = memory.is_some_and(|memory| {
            short_by(memory, model_mb, if was_tight { CLEAR_EXTRA_MB } else { 0 })
        });
        if !self.tight {
            // Counted again from zero the next time memory is short.
            self.recordings = 0;
            return (false, Event::Nothing);
        }
        let mut event = if was_tight {
            Event::Nothing
        } else {
            Event::BecameTight
        };
        if recording {
            self.recordings += 1;
            if self.recordings >= ASK_AFTER_RECORDINGS && !self.asked {
                self.asked = true;
                event = Event::AskUser;
            }
        }
        (true, event)
    }
}

/// How long the question stays on screen before it counts as "leave as it is".
pub const ASK_SECONDS: u64 = 40;

#[cfg(test)]
mod tests {
    use super::*;

    const GEMMA_MB: u64 = 3_300;

    fn memory(free_mb: u64, commit_free_mb: u64) -> Option<MemoryState> {
        Some(MemoryState {
            load_percent: 0,
            available_mb: free_mb,
            commit_percent: 0,
            commit_free_mb: Some(commit_free_mb),
        })
    }

    #[test]
    fn enough_memory_changes_nothing() {
        let mut gate = Gate::default();
        assert_eq!(
            gate.observe(memory(6_000, 8_000), GEMMA_MB, true),
            (false, Event::Nothing)
        );
        assert_eq!(gate.observe(None, GEMMA_MB, true), (false, Event::Nothing));
    }

    #[test]
    fn a_large_pc_with_a_high_commit_percentage_but_room_left_is_not_short() {
        // Seen 2026-12-15 on 40 GB: 63% in use, 14.4 GB free, 42.3 of 50.2 GB committed.
        let mut gate = Gate::default();
        let state = Some(MemoryState {
            load_percent: 63,
            available_mb: 14_700,
            commit_percent: 84,
            commit_free_mb: Some(8_100),
        });
        assert_eq!(gate.observe(state, GEMMA_MB, true), (false, Event::Nothing));
    }

    #[test]
    fn the_model_must_fit_until_it_is_loaded() {
        // 4 GB free: not enough to load a 3.3 GB model with room left ...
        let mut gate = Gate::default();
        assert_eq!(
            gate.observe(memory(4_000, 8_000), GEMMA_MB, false),
            (true, Event::BecameTight)
        );
        // ... but enough once the model is in memory.
        let mut gate = Gate::default();
        assert_eq!(
            gate.observe(memory(4_000, 8_000), 0, false),
            (false, Event::Nothing)
        );
    }

    #[test]
    fn each_limit_alone_makes_it_short() {
        // A 16 GB PC at 96% in use (2026-11-03), and committed memory nearly at its
        // limit (2026-12-06: 96%).
        for state in [memory(650, 8_000), memory(6_000, 1_000)] {
            let mut gate = Gate::default();
            assert_eq!(
                gate.observe(state, 0, false),
                (true, Event::BecameTight),
                "{state:?}"
            );
        }
    }

    #[test]
    fn it_does_not_flip_back_and_forth_around_the_limit() {
        let mut gate = Gate::default();
        assert!(gate.observe(memory(1_000, 1_500), 0, false).0);
        // Slightly better, past the limit but not by the extra margin: still short.
        assert_eq!(
            gate.observe(memory(2_000, 2_500), 0, false),
            (true, Event::Nothing)
        );
        // Past the margin on every count: back to normal.
        assert_eq!(
            gate.observe(memory(3_000, 4_000), 0, false),
            (false, Event::Nothing)
        );
        // Short again: the event fires again.
        assert_eq!(
            gate.observe(memory(1_000, 1_500), 0, false),
            (true, Event::BecameTight)
        );
    }

    #[test]
    fn the_user_is_asked_once_after_a_few_recordings() {
        let mut gate = Gate::default();
        let short = memory(500, 1_000);
        assert_eq!(gate.observe(short, 0, true).1, Event::BecameTight);
        // Calls that are not a finished recording (while speaking) are not counted.
        for _ in 0..10 {
            assert_eq!(gate.observe(short, 0, false).1, Event::Nothing);
        }
        assert_eq!(gate.observe(short, 0, true).1, Event::Nothing);
        assert_eq!(gate.observe(short, 0, true).1, Event::AskUser);
        // Only once.
        assert_eq!(gate.observe(short, 0, true).1, Event::Nothing);
    }

    #[test]
    fn recordings_are_counted_again_after_memory_was_enough() {
        let mut gate = Gate::default();
        let short = memory(500, 1_000);
        assert_eq!(gate.observe(short, 0, true).1, Event::BecameTight);
        assert_eq!(gate.observe(short, 0, true).1, Event::Nothing);
        assert!(!gate.observe(memory(8_000, 8_000), 0, true).0);
        // Two short recordings earlier do not count toward the question any more.
        assert_eq!(gate.observe(short, 0, true).1, Event::BecameTight);
        assert_eq!(gate.observe(short, 0, true).1, Event::Nothing);
        assert_eq!(gate.observe(short, 0, true).1, Event::AskUser);
    }

    #[test]
    fn records_without_the_committed_memory_left_go_by_the_free_memory() {
        let old = MemoryState {
            load_percent: 95,
            available_mb: 6_000,
            commit_percent: 97,
            commit_free_mb: None,
        };
        assert!(!is_tight(old));
    }
}
