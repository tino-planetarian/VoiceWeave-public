//! The stage other threads see, the Esc key and the recording indicator, kept in step in
//! one place: each change of the session sets them, so Esc is never left taken while text is
//! being entered, and the indicator never outlives its recording (review 2026-12-09, A2-04
//! and structure item 4).

use super::host::{App, Overlay};
use super::shared::{Shared, Stage};
use crate::pipeline::coordinator::{Coordinator, EngineState, SessionState};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const ASK_AGAIN: Duration = Duration::from_secs(1);

/// Esc as the cancel key: whether it is asked for, when to ask again after Windows
/// refused it, and whether it is refused now (said when the session ends).
struct EscapeKey {
    armed: bool,
    retry: Instant,
    refused: bool,
}

pub(super) struct Phase {
    app: App,
    shared: Arc<Shared>,
    overlay: Overlay,
    escape: Mutex<EscapeKey>,
}

/// Esc cancels from the start of a recording until the text is ready: recording,
/// recognition and the AI's draft, whether the recording was stopped by hand or by itself
/// (decided 2026-12-08; before, only while recording, and recognition after a manual stop
/// could be cancelled only from the tray). Not while the text is being entered, and not
/// when idle: then Esc belongs to the other programs.
fn escape_wanted(session: &SessionState) -> bool {
    matches!(
        session,
        SessionState::StartingCapture(_)
            | SessionState::Recording(_)
            | SessionState::StoppingCapture(_)
            | SessionState::Transcribing(_)
    )
}

impl Phase {
    pub(super) fn new(app: App, shared: Arc<Shared>) -> Self {
        Self {
            overlay: app.overlay(),
            app,
            shared,
            escape: Mutex::new(EscapeKey {
                armed: false,
                retry: Instant::now(),
                refused: false,
            }),
        }
    }

    /// The stage and Esc follow the session and the engine.
    pub(super) fn follow(&self, coordinator: &Coordinator) {
        self.shared.set_stage(match &coordinator.session {
            SessionState::Idle => match coordinator.engine {
                EngineState::Ready => Stage::Idle,
                EngineState::Loading => Stage::Loading,
                _ => Stage::Unavailable,
            },
            SessionState::StartingCapture(_) => Stage::Starting,
            SessionState::Recording(_) => Stage::Recording,
            SessionState::Delivering(_) => Stage::Delivering,
            _ => Stage::Busy,
        });
        self.escape(escape_wanted(&coordinator.session));
        // Each ending closes the indicator itself, before its notice (a notice is not
        // shown over the indicator); this only catches one that was missed.
        if matches!(
            coordinator.session,
            SessionState::Idle | SessionState::CancellingCapture(_)
        ) {
            self.overlay.close();
        }
    }

    pub(super) fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    /// Text is about to be typed or copied: Esc goes back to the other programs.
    pub(super) fn delivering(&self) {
        self.shared.set_stage(Stage::Delivering);
        self.escape(false);
    }

    /// The engine or the microphone cannot be used.
    pub(super) fn unavailable(&self) {
        self.shared.set_stage(Stage::Unavailable);
        self.escape(false);
        self.overlay.close();
    }

    fn escape_key(&self) -> MutexGuard<'_, EscapeKey> {
        self.escape.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for Esc (or gives it back) when that changes. Posting to the shortcut thread
    /// does not wait. When the session ends with Esc still refused, the user is told.
    fn escape(&self, wanted: bool) {
        let mut escape = self.escape_key();
        if wanted != escape.armed && self.app.set_escape(wanted) {
            escape.armed = wanted;
            escape.retry = Instant::now() + ASK_AGAIN;
            if !wanted && std::mem::take(&mut escape.refused) {
                // Pressing Esc cancelled nothing (review 2026-12-09, C2-04). Said once,
                // when the session ends: Esc taken later in the session needs no warning
                // (review 2026-12-10, A3-02). Shown when the indicator closes.
                self.app.outcome_notice("Escを他のアプリが使っていたため、Escでは取り消せませんでした。取り消すときはトレイのメニューから操作してください");
            }
            escape.refused = false;
        }
    }

    /// Each tick: asks again for what an unposted request did not get, and while another
    /// program holds Esc, asks again each second.
    pub(super) fn tick(&self, coordinator: &Coordinator) {
        let wanted = escape_wanted(&coordinator.session);
        self.escape(wanted);
        let mut escape = self.escape_key();
        if !wanted && !escape.armed && self.app.escape_held() {
            // Windows refused to give Esc back: ask again each second, or Esc stays
            // away from the other programs until the next recording (review
            // 2026-12-14, C4-03/A4-01).
            if Instant::now() >= escape.retry {
                self.app.set_escape(false);
                escape.retry = Instant::now() + ASK_AGAIN;
            }
            return;
        }
        if !(wanted && escape.armed) {
            return;
        }
        if self.app.escape_refused() {
            escape.refused = true;
            if Instant::now() >= escape.retry {
                self.app.set_escape(true);
                escape.retry = Instant::now() + ASK_AGAIN;
            }
        } else if self.app.escape_held() {
            escape.refused = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::coordinator::Action;

    #[test]
    fn esc_is_taken_from_the_start_until_the_text_is_entered() {
        let mut coordinator = Coordinator {
            engine: EngineState::Ready,
            ..Coordinator::default()
        };
        assert!(!escape_wanted(&coordinator.session));
        let Action::StartCapture(id) = coordinator.on_f8(None) else {
            panic!("no recording")
        };
        assert!(escape_wanted(&coordinator.session));
        coordinator.capture_started(id);
        assert!(escape_wanted(&coordinator.session));
        assert!(matches!(coordinator.on_f8(None), Action::StopCapture(_)));
        assert!(escape_wanted(&coordinator.session));
        assert!(coordinator.capture_stopped(id, true));
        // Recognition and the AI's draft, after a manual stop too.
        assert!(matches!(coordinator.session, SessionState::Transcribing(_)));
        assert!(escape_wanted(&coordinator.session));
        let generation = match &coordinator.session {
            SessionState::Transcribing(session) => session.worker_generation,
            _ => unreachable!(),
        };
        let action = coordinator.recognized(id, generation, "a".into());
        assert_eq!(action, Action::Deliver(id));
        assert!(!escape_wanted(&coordinator.session));
        coordinator.delivery_done(id);
        assert!(!escape_wanted(&coordinator.session));
    }
}
