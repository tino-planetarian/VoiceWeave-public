//! One recording's progress and the one place that ends it: the session, the microphone,
//! what the user is told and what is kept for the diagnostics move together here.

use super::host::{App, Overlay};
use super::inbox::{Command, Inbox};
use super::phase::Phase;
use super::recognizer::Recognizer;
use super::shared::Shared;
use super::watch::Watch;
use crate::audio::capture::{AudioTap, BackendKind};
use crate::audio::recording::{CaptureDispatchError, CaptureEvent, CaptureService};
use crate::desktop::input::Target;
use crate::diagnostics::{
    AttemptReport, FailureCode, FailureReport, FailureStage, FaultPosition, Outcome,
    SessionMetrics, StopDuring,
};
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use crate::pipeline::coordinator::{Action, Coordinator, EngineState, SessionState};
use std::future::Future;
use std::ops::ControlFlow;
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use uuid::Uuid;

/// Goes on, or ends the pipeline (`Break`): the microphone or the channel is gone.
pub(super) type Flow<T = ()> = ControlFlow<(), T>;

pub(super) struct Desk {
    pub(super) app: App,
    pub(super) shared: Arc<Shared>,
    pub(super) coordinator: Coordinator,
    /// The text box followed after the last text was typed.
    pub(super) watch: Watch,
    phase: Phase,
    /// Locked only because its receiver cannot be shared between threads, while the
    /// pipeline's task may move between them.
    capture: Mutex<CaptureService>,
    /// The measurements of the recording in progress, until it has ended.
    metrics: Option<SessionMetrics>,
}

/// A failure for the diagnostics.
pub(super) struct Failure {
    pub(super) stage: FailureStage,
    pub(super) code: FailureCode,
    pub(super) backend_kind: Option<BackendKind>,
    pub(super) fault_position: Option<FaultPosition>,
    /// The GPU's memory at that moment.
    pub(super) gpu: Option<GpuMemory>,
}

impl Failure {
    pub(super) fn new(stage: FailureStage, code: FailureCode) -> Self {
        Self {
            stage,
            code,
            backend_kind: None,
            fault_position: None,
            gpu: None,
        }
    }
}

impl Desk {
    pub(super) fn new(app: App, shared: Arc<Shared>, capture: CaptureService) -> Self {
        Self {
            phase: Phase::new(app.clone(), shared.clone()),
            watch: Watch::default(),
            app,
            shared,
            coordinator: Coordinator::default(),
            capture: Mutex::new(capture),
            metrics: None,
        }
    }

    pub(super) fn is_idle(&self) -> bool {
        matches!(self.coordinator.session, SessionState::Idle)
    }

    pub(super) fn is_starting(&self) -> bool {
        matches!(self.coordinator.session, SessionState::StartingCapture(_))
    }

    pub(super) fn is_recording(&self) -> bool {
        matches!(self.coordinator.session, SessionState::Recording(_))
    }

    /// The recording was cancelled while its recognition was awaited: nothing of it is used.
    pub(super) fn is_cancelled(&self) -> bool {
        matches!(
            self.coordinator.session,
            SessionState::CancellingCapture(_) | SessionState::Idle
        )
    }

    /// The recording indicator.
    pub(super) fn overlay(&self) -> &Overlay {
        self.phase.overlay()
    }

    // ---- What the other threads and the settings window see ----

    pub(super) fn follow(&self) {
        self.phase.follow(&self.coordinator);
    }

    pub(super) fn tick(&self) {
        self.phase.tick(&self.coordinator);
    }

    /// Text is about to be typed or copied.
    pub(super) fn delivering(&self) {
        self.phase.delivering();
    }

    pub(super) fn unavailable(&self) {
        self.phase.unavailable();
    }

    pub(super) fn publish(&mut self, recognizer: &Recognizer) {
        self.coordinator.worker_generation = recognizer.slot.generation();
        let status = {
            let mut status = self.shared.engine();
            status.phase = Some(self.coordinator.engine);
            status.active_preset = recognizer.preset().map(str::to_owned);
            status.device = recognizer.device().map(str::to_owned);
            status.clone()
        };
        self.app.emit("engine_status", status);
    }

    // ---- The diagnostics of the recording ----

    pub(super) fn measure(&mut self, metrics: SessionMetrics) {
        self.metrics = Some(metrics);
    }

    pub(super) fn metrics(&mut self) -> Option<&mut SessionMetrics> {
        self.metrics.as_mut()
    }

    /// The measurements of recording `id`, if it is the one in progress.
    pub(super) fn metrics_of(&mut self, id: Uuid) -> Option<&mut SessionMetrics> {
        self.metrics.as_mut().filter(|metrics| metrics.id == id)
    }

    /// Notes something in the recording's report.
    pub(super) fn note(&mut self, note: impl FnOnce(&mut AttemptReport)) {
        if let Some(metrics) = &mut self.metrics {
            note(&mut metrics.report);
        }
    }

    pub(super) fn failed(&self, failure: Failure) {
        let report = self.metrics.as_ref().map(|metrics| &metrics.report);
        let state = self.app.diagnostics().failed(FailureReport {
            attempt: report.map_or(0, |report| report.attempt),
            stage: failure.stage,
            code: failure.code,
            backend_kind: failure.backend_kind,
            fault_position: failure.fault_position,
            memory: MemoryState::now(),
            gpu: failure.gpu,
            cloud_fallback: report.and_then(|report| report.cloud_fallback),
            cloud_attempts: report.and_then(|report| report.cloud_attempts.clone()),
            peak: report.and_then(|report| report.peak),
            memory_hold: report.and_then(|report| report.memory_hold),
            microphone: report.and_then(|report| report.microphone),
        });
        self.app.emit_to("main", "diagnostics", state);
    }

    /// Recording `id` has ended: its report is complete.
    pub(super) fn finish(&mut self, id: Uuid, outcome: Outcome) {
        if let Some(metrics) = self.metrics.take_if(|metrics| metrics.id == id) {
            let state = self.app.diagnostics().completed(metrics.finish(outcome));
            self.app.emit_to("main", "diagnostics", state);
        }
    }

    // ---- The microphone ----

    fn capture(&self) -> MutexGuard<'_, CaptureService> {
        self.capture.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn next_capture_event(&self) -> Result<CaptureEvent, TryRecvError> {
        self.capture().try_recv()
    }

    /// Read access to the audio of the recording in progress.
    pub(super) fn tap(&self) -> Option<AudioTap> {
        self.capture().tap()
    }

    /// How loud it is now, and the seconds left before the recording stops by itself.
    pub(super) fn level(&self) -> (f32, Option<u64>) {
        let capture = self.capture();
        (capture.level(), capture.seconds_left())
    }

    pub(super) fn start_microphone(&mut self, id: Uuid, preferred: Option<String>) -> Flow {
        let started = self.capture().start_with(id, preferred);
        self.told_microphone(
            started,
            id,
            FailureStage::CaptureStart,
            "録音を開始できませんでした",
        )
    }

    pub(super) fn stop_microphone(&mut self, id: Uuid) -> Flow {
        let stopped = self.capture().stop(id);
        self.told_microphone(
            stopped,
            id,
            FailureStage::CaptureStop,
            "録音を停止できませんでした",
        )
    }

    pub(super) fn cancel_microphone(&mut self, id: Uuid) -> Flow {
        let cancelled = self.capture().cancel(id);
        self.told_microphone(
            cancelled,
            id,
            FailureStage::CaptureStop,
            "録音を取り消せませんでした",
        )
    }

    /// A microphone that does not take a command ends the pipeline: whether it still records
    /// is not known.
    fn told_microphone(
        &mut self,
        told: Result<(), CaptureDispatchError>,
        id: Uuid,
        stage: FailureStage,
        message: &str,
    ) -> Flow {
        if told.is_ok() {
            return Flow::Continue(());
        }
        self.coordinator.cancel();
        self.coordinator.engine = EngineState::Unavailable;
        self.unavailable();
        self.app.notice(message);
        self.failed(Failure::new(stage, FailureCode::AudioDispatch));
        self.finish(id, Outcome::Failed);
        Flow::Break(())
    }

    /// The capture thread has ended.
    pub(super) fn microphone_gone(&mut self) -> Flow {
        self.coordinator.cancel();
        self.coordinator.engine = EngineState::Unavailable;
        self.follow();
        self.app
            .notice("録音サービスが停止しました。入力は行いません");
        self.failed(Failure::new(
            FailureStage::CaptureStream,
            FailureCode::AudioDisconnected,
        ));
        if let Some(id) = self.metrics.as_ref().map(|metrics| metrics.id) {
            self.finish(id, Outcome::Failed);
        }
        Flow::Break(())
    }

    // ---- The keys during a recording ----

    /// A key (or the lock screen) stops the recording. `during`: what the recognizer was
    /// doing for the words spoken so far.
    pub(super) fn stop(
        &mut self,
        target: Option<Target>,
        at: Instant,
        during: Option<StopDuring>,
    ) -> Flow {
        if let Some(metrics) = &mut self.metrics {
            metrics.stop_requested(at);
        }
        let Action::StopCapture(id) = self.coordinator.on_f8(target) else {
            // Still starting: it stops once the microphone runs.
            return Flow::Continue(());
        };
        if let Some(during) = during {
            self.note(|report| {
                report.stopped_during.get_or_insert(during);
            });
        }
        self.overlay().transcribing();
        self.stop_microphone(id)
    }

    /// Esc (or the tray) cancels recording `id`; "取り消しました" follows once the
    /// microphone has stopped.
    pub(super) fn cancel_capture(&mut self, id: Uuid) -> Flow {
        self.overlay().hide();
        self.cancel_microphone(id)?;
        self.app.notice("録音を取り消しています");
        Flow::Continue(())
    }

    /// Awaits the recognizer while the user speaks; the stop and cancel keys act at once
    /// (R-02). `busy`: what it is doing, noted when a stop comes, with the time the stop
    /// waited for it.
    pub(super) async fn while_speaking<T>(
        &mut self,
        inbox: &mut Inbox,
        busy: StopDuring,
        work: impl Future<Output = T>,
    ) -> Flow<T> {
        let began = Instant::now();
        let mut flow = Flow::Continue(());
        let answer = inbox
            .while_working(work, |command| {
                let (acted, kept) = self.act_while_speaking(command, busy);
                if acted.is_break() {
                    flow = acted;
                }
                kept
            })
            .await;
        flow?;
        if let Some(metrics) = &mut self.metrics {
            metrics.waited_after_stop(busy, began);
        }
        Flow::Continue(answer)
    }

    /// The stop and cancel keys, as in the main loop. Other commands are handed back to wait
    /// for it.
    fn act_while_speaking(
        &mut self,
        command: Command,
        busy: StopDuring,
    ) -> (Flow, Option<Command>) {
        if matches!(command, Command::LockStop(session) if !self.shared.session.is_current(session))
        {
            // For a session that already ended: dropped (review 2026-12-09, C2-01).
            return (Flow::Continue(()), None);
        }
        if !command.is_urgent(&self.coordinator.session) {
            return (Flow::Continue(()), Some(command));
        }
        let flow = match command {
            Command::Record(press) => self.stop(press.target, press.at, Some(busy)),
            Command::LockStop(_) => self.stop(None, Instant::now(), Some(busy)),
            _ => match self.coordinator.request_cancel() {
                Action::CancelCapture(id) => self.cancel_capture(id),
                _ => Flow::Continue(()),
            },
        };
        self.follow();
        (flow, None)
    }

    // ---- How a recording ends without a text ----

    /// Cancelled before its recognition: nothing is kept.
    pub(super) fn recording_cancelled(&mut self, id: Uuid) {
        self.recording_ended(id, Outcome::Cancelled, "録音を取り消しました");
    }

    /// The capture of `id` ended with nothing to recognize.
    pub(super) fn recording_ended(&mut self, id: Uuid, outcome: Outcome, message: &str) {
        if self.coordinator.capture_failed(id) {
            self.overlay().hide();
            self.app.notice(message);
            self.finish(id, outcome);
        }
    }

    /// Cancelled during its recognition, or right after it: nothing is kept.
    pub(super) fn recognition_cancelled(&mut self, id: Uuid, message: &str) {
        self.coordinator.request_cancel();
        self.overlay().hide();
        self.follow();
        self.app.notice(message);
        self.finish(id, Outcome::Cancelled);
    }
}
