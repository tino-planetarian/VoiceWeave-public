//! What the pipeline shares with the threads around it: the keys, the tray, the lock
//! watcher and the settings window.

use super::cancel::Cancellation;
use super::coordinator::EngineState;
use super::session::SessionFlags;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the pipeline is doing, as the other threads see it: it decides which keys are taken
/// and whether settings can be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stage {
    /// The recognizer is being prepared, or a settings change is on its way.
    Loading,
    Idle,
    /// A key asked for a recording; the microphone is not running yet.
    Starting,
    Recording,
    /// Stopping, recognizing or drafting.
    Busy,
    Unavailable,
    /// Text is being typed or copied.
    Delivering,
}

impl Stage {
    const ALL: [Self; 7] = [
        Self::Loading,
        Self::Idle,
        Self::Starting,
        Self::Recording,
        Self::Busy,
        Self::Unavailable,
        Self::Delivering,
    ];
}

/// The recognizer, for the settings window; the default says there is no voice input.
#[derive(Clone, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct EngineStatus {
    pub(super) enabled: bool,
    pub(super) phase: Option<EngineState>,
    pub(super) active_preset: Option<String>,
    pub(super) external_override: bool,
    /// "cpu" or "cuda": what the loaded engine actually runs on.
    pub(super) device: Option<String>,
}

pub(crate) struct Shared {
    stage: AtomicU8,
    pub(super) cancellation: Cancellation,
    pub(super) session: SessionFlags,
    /// The lock screen (or another secure desktop) is shown: no recording starts.
    screen_locked: AtomicBool,
    engine: Mutex<EngineStatus>,
}

impl Shared {
    pub(super) fn new() -> Self {
        Self {
            stage: AtomicU8::new(Stage::Loading as u8),
            cancellation: Cancellation::default(),
            session: SessionFlags::default(),
            screen_locked: AtomicBool::new(false),
            engine: Mutex::new(EngineStatus {
                enabled: true,
                phase: Some(EngineState::Loading),
                active_preset: None,
                external_override: std::env::var_os("VOICEWEAVE_MODEL_DIR").is_some(),
                device: None,
            }),
        }
    }

    pub(super) fn stage(&self) -> Stage {
        Stage::ALL[usize::from(self.stage.load(Ordering::Acquire))]
    }

    pub(super) fn set_stage(&self, stage: Stage) {
        self.stage.store(stage as u8, Ordering::Release);
    }

    /// Moves on only if nothing else did meanwhile; returns whether it did.
    pub(super) fn advance(&self, from: Stage, to: Stage) -> bool {
        self.stage
            .compare_exchange(from as u8, to as u8, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(super) fn screen_locked(&self) -> bool {
        self.screen_locked.load(Ordering::Acquire)
    }

    pub(super) fn set_screen_locked(&self, locked: bool) {
        self.screen_locked.store(locked, Ordering::Release);
    }

    pub(super) fn engine(&self) -> MutexGuard<'_, EngineStatus> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_reads_back_as_it_was_set_and_advances_only_from_where_it_is() {
        let shared = Shared::new();
        for stage in Stage::ALL {
            shared.set_stage(stage);
            assert_eq!(shared.stage(), stage);
        }
        shared.set_stage(Stage::Idle);
        assert!(shared.advance(Stage::Idle, Stage::Starting));
        assert!(!shared.advance(Stage::Idle, Stage::Loading));
        assert_eq!(shared.stage(), Stage::Starting);
    }
}
