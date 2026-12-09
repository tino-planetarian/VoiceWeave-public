//! The phase other threads see (the gate), the Esc key and the recording indicator, kept
//! in step in one place: each change of the session sets them, so Esc is never left taken
//! while text is being entered, and the indicator never outlives its recording (review
//! 2026-12-09, A2-04 and structure item 4).

use super::*;

/// Esc as the cancel key: whether it is asked for, when to ask again after Windows
/// refused it, and whether the user was told.
struct EscapeKey {
    armed: bool,
    retry: Instant,
    warned: bool,
}

pub(super) struct Phase {
    gate: Arc<AtomicU8>,
    app: App,
    overlay: Overlay,
    escape: Mutex<EscapeKey>,
}

impl Phase {
    pub(super) fn new(gate: Arc<AtomicU8>, app: App) -> Self {
        Self {
            gate,
            overlay: app.overlay(),
            app,
            escape: Mutex::new(EscapeKey {
                armed: false,
                retry: Instant::now(),
                warned: false,
            }),
        }
    }

    /// The gate and Esc follow the session and the engine.
    pub(super) fn follow(&self, coordinator: &Coordinator) {
        let phase = match &coordinator.session {
            SessionState::Idle if coordinator.engine == EngineState::Ready => IDLE,
            SessionState::Idle if coordinator.engine == EngineState::Loading => LOADING,
            SessionState::Idle => UNAVAILABLE,
            SessionState::StartingCapture(_) => STARTING,
            SessionState::Recording(_) => RECORDING,
            SessionState::Delivering(_) => DELIVERING,
            _ => BUSY,
        };
        self.gate.store(phase, Ordering::Release);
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

    /// The recording indicator.
    pub(super) fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    /// Text is about to be typed or copied: Esc goes back to the other programs.
    pub(super) fn delivering(&self) {
        self.gate.store(DELIVERING, Ordering::Release);
        self.escape(false);
    }

    /// The engine or the microphone cannot be used.
    pub(super) fn unavailable(&self) {
        self.gate.store(UNAVAILABLE, Ordering::Release);
        self.escape(false);
        self.overlay.close();
    }

    /// Asks for Esc (or gives it back) when that changes. Posting to the shortcut thread
    /// does not wait.
    fn escape(&self, wanted: bool) {
        let mut escape = self.escape.lock().expect("escape lock");
        if wanted != escape.armed && self.app.set_escape(wanted) {
            escape.armed = wanted;
            escape.retry = Instant::now() + Duration::from_secs(1);
            escape.warned = false;
        }
    }

    /// Each tick: asks again for what an unposted request did not get, and when another
    /// program holds Esc, asks again each second and says so once.
    pub(super) fn tick(&self, coordinator: &Coordinator) {
        let wanted = escape_wanted(&coordinator.session);
        self.escape(wanted);
        let mut escape = self.escape.lock().expect("escape lock");
        if wanted && escape.armed && self.app.escape_refused() {
            // Pressing Esc cancels nothing then (review 2026-12-09, C2-04). Shown when the
            // indicator closes.
            if !escape.warned {
                escape.warned = true;
                outcome_notice(&self.app, "Escを他のアプリが使っていたため、Escでは取り消せませんでした。取り消すときはトレイのメニューから操作してください");
            }
            if Instant::now() >= escape.retry {
                self.app.set_escape(true);
                escape.retry = Instant::now() + Duration::from_secs(1);
            }
        }
    }
}
