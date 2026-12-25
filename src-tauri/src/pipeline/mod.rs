use crate::coordinator::{Action, Coordinator, EngineState, SessionState};
use crate::diagnostics::{
    self, BackendKind, DiagnosticModel, FailureCode, FailureReport, FailureStage, Outcome,
    SessionMetrics,
};
use crate::engine::{EngineSlot, WorkerBackend};
use crate::hotkeys::HotkeyEvent;
use crate::input::{self, CopiedReason, DeliveryOutcome, Target};
use crate::models::{self, ModelSelection};
use crate::recording::{CaptureEvent, CaptureService, CaptureStopReason};
use crate::settings::Settings;
use crate::EngineStatus;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::AppHandle;
use tokio::sync::{mpsc, oneshot};

type RuntimeEngine = EngineSlot<WorkerBackend>;

mod compose;
mod config;
mod delivery;
mod events;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod flow_tests;
mod host;
mod phase;
mod recognize;
mod session;
use compose::*;
use config::*;
pub use delivery::set_screen_locked;
use delivery::*;
use events::*;
pub(crate) use host::App;
use host::Overlay;
use phase::Phase;
use recognize::*;
use session::SessionFlags;

const LOADING: u8 = 0;
const IDLE: u8 = 1;
const STARTING: u8 = 2;
const RECORDING: u8 = 3;
const BUSY: u8 = 4;
const UNAVAILABLE: u8 = 5;
const DELIVERING: u8 = 6;

pub(crate) enum PipelineCommand {
    Hotkey(HotkeyEvent, Option<Target>, u64, Instant),
    CopyLastResult(u64),
    Cancel,
    /// From the lock screen and wake-up watcher: stop the recording in progress, if any
    /// when it is handled. It never starts one (review 2026-12-09, C2-01/A2-01). It names
    /// the session it was for: a later session is not stopped.
    LockStop(u64),
    RetryEngine,
    ReloadEngine,
    SaveSettings(
        Box<Settings>,
        u64,
        oneshot::Sender<Result<Settings, String>>,
    ),
}

#[derive(Clone)]
pub struct PipelineSender {
    sender: mpsc::Sender<PipelineCommand>,
    gate: Arc<AtomicU8>,
    cancellation: Arc<AtomicU64>,
    engine_status: Arc<Mutex<EngineStatus>>,
    session: Arc<SessionFlags>,
}

impl PipelineSender {
    pub(crate) fn new() -> (Self, mpsc::Receiver<PipelineCommand>) {
        let (sender, receiver) = mpsc::channel(4);
        (
            Self {
                sender,
                gate: Arc::new(AtomicU8::new(LOADING)),
                cancellation: Arc::new(AtomicU64::new(0)),
                engine_status: Arc::new(Mutex::new(EngineStatus {
                    enabled: true,
                    phase: "loading".into(),
                    active_preset: None,
                    external_override: std::env::var_os("VOICEWEAVE_MODEL_DIR").is_some(),
                    device: None,
                })),
                session: Arc::new(SessionFlags::default()),
            },
            receiver,
        )
    }

    pub fn gate(&self) -> Arc<AtomicU8> {
        self.gate.clone()
    }

    pub fn cancellation(&self) -> Arc<AtomicU64> {
        self.cancellation.clone()
    }

    /// Re-prepare the saved model, e.g. after the GPU runtime was installed.
    pub fn reload_engine(&self) {
        let _ = self.sender.try_send(PipelineCommand::ReloadEngine);
    }

    pub fn engine_status(&self) -> Arc<Mutex<EngineStatus>> {
        self.engine_status.clone()
    }

    pub(crate) fn session_flags(&self) -> Arc<SessionFlags> {
        self.session.clone()
    }

    pub fn status(&self) -> EngineStatus {
        let mut status = self
            .engine_status
            .lock()
            .expect("engine status lock")
            .clone();
        if self.gate.load(Ordering::Acquire) == UNAVAILABLE && status.phase == "ready" {
            status.phase = "unavailable".into();
            status.active_preset = None;
        }
        status
    }

    pub async fn save_settings(
        &self,
        settings: Settings,
        revision: u64,
    ) -> Result<Settings, String> {
        let previous = self.gate.load(Ordering::Acquire);
        if !matches!(previous, IDLE | UNAVAILABLE)
            || self
                .gate
                .compare_exchange(previous, LOADING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err("処理中です。音声入力が終わってから設定を保存してください".into());
        }
        let (reply, receiver) = oneshot::channel();
        if self
            .sender
            .try_send(PipelineCommand::SaveSettings(
                Box::new(settings),
                revision,
                reply,
            ))
            .is_err()
        {
            let _ =
                self.gate
                    .compare_exchange(LOADING, previous, Ordering::AcqRel, Ordering::Acquire);
            return Err("設定要求を送れませんでした".into());
        }
        receiver
            .await
            .map_err(|_| "設定処理が終了しました。アプリを再起動してください".to_owned())?
    }

    pub fn dispatch(&self, handle: &AppHandle, event: HotkeyEvent) {
        self.dispatch_to(&App::from(handle), event, input::capture_target);
    }

    /// `dispatch` for any app; `target` reads the window to type into (a test gives its
    /// own).
    pub(super) fn dispatch_to(
        &self,
        app: &App,
        event: HotkeyEvent,
        target: impl FnOnce() -> Option<Target>,
    ) {
        if event == HotkeyEvent::Cancel {
            self.cancel_from(app);
            return;
        }
        let received = Instant::now();
        let phase = self.gate.load(Ordering::Acquire);
        // The last result is pasted while the recognizer is prepared again, e.g. after Esc
        // during recognition: pasting does not need it.
        let last_while_loading = event == HotkeyEvent::Repaste
            && phase == LOADING
            && self.session.last_result_while_loading();
        let allowed = match event {
            HotkeyEvent::Record
            | HotkeyEvent::Polish
            | HotkeyEvent::Compose
            | HotkeyEvent::English => {
                matches!(phase, IDLE | STARTING | RECORDING)
            }
            HotkeyEvent::Repaste => matches!(phase, IDLE | UNAVAILABLE) || last_while_loading,
            HotkeyEvent::Cancel => false,
        };
        if !allowed {
            let message = match phase {
                LOADING => "認識エンジンを準備中です",
                UNAVAILABLE => "認識エンジンを準備できませんでした",
                _ => "処理中です",
            };
            // Through notice(): F8 during start-up must be visible with settings closed.
            notice(app, message);
            return;
        }
        if (phase == IDLE || event == HotkeyEvent::Repaste) && app.screen_locked() {
            // Nothing is recorded or typed on the lock screen (review 2026-12-09, A2-03;
            // re-paste: 2026-12-14, C4-04).
            return;
        }
        let generation = self.cancellation.load(Ordering::Acquire);
        let target = target();
        if matches!(phase, IDLE | UNAVAILABLE) || last_while_loading {
            // A new session, or a re-paste of the last result: typing is allowed again.
            // Re-paste after a recording that ended copy-only (a lock, a gap) and then
            // failed must not stay copy-only (review 2026-12, G-04).
            self.session.begin();
        }
        // A recording is starting from now on, not once the pipeline gets to it: the lock
        // watcher stops it (keep_after_lock), and a second press does not begin another
        // session meanwhile. A lock before this is caught right before the microphone
        // starts (review 2026-12-10, C3-01/A3-01).
        let reserved = phase == IDLE
            && event != HotkeyEvent::Repaste
            && self
                .gate
                .compare_exchange(IDLE, STARTING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok();
        if self
            .sender
            .try_send(PipelineCommand::Hotkey(event, target, generation, received))
            .is_err()
        {
            if reserved {
                let _ =
                    self.gate
                        .compare_exchange(STARTING, IDLE, Ordering::AcqRel, Ordering::Acquire);
            }
            notice(app, "処理中です");
        } else if event != HotkeyEvent::Repaste && phase == RECORDING {
            // Switch immediately so the user sees that recording has stopped.
            app.transcribing();
        }
    }

    pub fn cancel(&self, handle: &AppHandle) {
        self.cancel_from(&App::from(handle));
    }

    fn cancel_from(&self, app: &App) {
        self.cancellation.fetch_add(1, Ordering::AcqRel);
        if self.gate.load(Ordering::Acquire) == DELIVERING {
            notice(app, "処理の取消を試みます。完了済みの操作は戻せません");
            return;
        }
        if self.sender.try_send(PipelineCommand::Cancel).is_err() {
            notice(
                app,
                "取消要求を送れませんでした。録音中なら再試行してください",
            );
        }
    }

    /// For the lock screen and wake-up: stop a recording and keep its words, but only on the
    /// clipboard (see `SessionFlags::copy_only`); a recognition in progress ends the same way. Nothing
    /// happens when the app is idle. `message` is shown to the user.
    pub fn keep_after_lock(&self, handle: &AppHandle, resumed: bool) -> bool {
        self.keep_after_lock_for(&App::from(handle), resumed)
    }

    pub(super) fn keep_after_lock_for(&self, app: &App, resumed: bool) -> bool {
        let phase = self.gate.load(Ordering::Acquire);
        if phase == DELIVERING {
            // The text may be about to be typed: the cancellation checked right before the
            // keys are sent stops it, and the result stays on the clipboard (review 2026-12,
            // N-03). Keys already sent cannot be taken back.
            // Said with the outcome (review 2026-12-09, C2-06).
            self.session
                .keep_copy_only(if resumed { STOP_RESUMED } else { STOP_LOCKED });
            self.cancellation.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        if matches!(phase, IDLE | UNAVAILABLE | LOADING) {
            // A re-paste or copy asked for before the lock (or the sleep) and still
            // waiting, e.g. while the recognizer is prepared again, is not typed into
            // whatever window comes back: its generation no longer matches (review
            // 2026-12-14, C4-04).
            self.cancellation.fetch_add(1, Ordering::AcqRel);
            return false;
        }
        // The result of this session is only copied, never typed: whoever unlocks the PC
        // later is not typing into whatever window comes back.
        // Said with the outcome: a notice now is not shown while the indicator is up
        // (review 2026-12, G-04).
        self.session
            .keep_copy_only(if resumed { STOP_RESUMED } else { STOP_LOCKED });
        if matches!(phase, STARTING | RECORDING) {
            // A stop-only command: it also ends a wait for the worker during the recording
            // at once. When the queue is full, the pipeline stops the recording at its
            // next tick instead (review 2026-12, G-04/N-03; 2026-12-09, C2-01/A2-01).
            // What was said so far is recognized and copied.
            if self
                .sender
                .try_send(PipelineCommand::LockStop(self.session.current()))
                .is_err()
            {
                self.session.request_lock_stop();
            }
            app.transcribing();
        }
        notice(
            app,
            if resumed {
                "スリープから復帰したため、録音を止めました。入力はせず、結果はクリップボードにコピーします"
            } else {
                "画面がロックされたため、録音を止めました。入力はせず、結果はクリップボードにコピーします"
            },
        );
        true
    }

    pub fn retry_engine(&self, handle: &AppHandle) {
        let app = &App::from(handle);
        if !matches!(self.gate.load(Ordering::Acquire), IDLE | UNAVAILABLE) {
            notice(app, "処理中です");
            return;
        }
        if self.sender.try_send(PipelineCommand::RetryEngine).is_err() {
            notice(app, "処理中です");
        }
    }

    pub fn copy_last_result(&self, handle: &AppHandle) {
        let app = &App::from(handle);
        let phase = self.gate.load(Ordering::Acquire);
        if !matches!(phase, IDLE | UNAVAILABLE)
            && !(phase == LOADING && self.session.last_result_while_loading())
        {
            notice(app, "処理中です");
            return;
        }
        let generation = self.cancellation.load(Ordering::Acquire);
        if self
            .sender
            .try_send(PipelineCommand::CopyLastResult(generation))
            .is_err()
        {
            notice(app, "処理中です");
        }
    }
}

fn notice(app: &App, message: &'static str) {
    app.emit("user_notice", message);
    // The settings window is usually closed, so also show it briefly on screen.
    app.flash(message);
}

/// A recording's outcome: shown once the recording indicator closes, never dropped
/// (ordinary notices are skipped while the indicator is shown).
fn outcome_notice(app: &App, message: &str) {
    app.emit("user_notice", message);
    app.flash_outcome(message);
}

fn discard_queued(hotkeys: &mut mpsc::Receiver<PipelineCommand>) {
    while let Ok(command) = hotkeys.try_recv() {
        reject_settings(command);
    }
}

fn reject_settings(command: PipelineCommand) {
    if let PipelineCommand::SaveSettings(_, _, reply) = command {
        let _ = reply.send(Err("処理中です。設定は変更していません".into()));
    }
}

/// Whether a command must act during a wait for the worker in a recording (R-02): the
/// stop keys while recording, and the cancel key while recording or stopping. Everything
/// else waits for the main loop, which takes it right after the wait.
fn is_urgent(command: &PipelineCommand, session: &SessionState) -> bool {
    match command {
        PipelineCommand::Hotkey(
            HotkeyEvent::Record | HotkeyEvent::Polish | HotkeyEvent::Compose | HotkeyEvent::English,
            ..,
        ) => matches!(session, SessionState::Recording(_)),
        PipelineCommand::Cancel => matches!(
            session,
            SessionState::Recording(_) | SessionState::StoppingCapture(_)
        ),
        PipelineCommand::LockStop(_) => matches!(session, SessionState::Recording(_)),
        _ => false,
    }
}

/// Awaits the worker during a recording (recognition while speaking) while the stop and
/// cancel keys keep working: `urgent` acts on them at once, so the microphone stops when
/// the user asks, not when the worker answers (R-02). The worker's answer is still
/// awaited, never dropped: an abandoned request would leave its reply in the pipe for the
/// next one. Commands `urgent` hands back wait in `held`, in order, for the main loop.
async fn wait_for_worker<T>(
    work: impl std::future::Future<Output = T>,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
    held: &mut std::collections::VecDeque<PipelineCommand>,
    mut urgent: impl FnMut(PipelineCommand) -> Option<PipelineCommand>,
) -> T {
    tokio::pin!(work);
    let mut open = true;
    loop {
        tokio::select! {
            biased;
            result = &mut work => return result,
            command = hotkeys.recv(), if open => match command {
                Some(command) => held.extend(urgent(command)),
                // The main loop sees the closed channel after the wait.
                None => open = false,
            },
        }
    }
}

/// The next command for the main loop: those held during a wait come first.
async fn next_command(
    held: &mut std::collections::VecDeque<PipelineCommand>,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
) -> Option<PipelineCommand> {
    match held.pop_front() {
        Some(command) => Some(command),
        None => hotkeys.recv().await,
    }
}

/// Prepares the recognizer again while the last result can still be re-pasted or copied:
/// neither needs the recognizer. Other commands are dropped, as before. A re-paste or copy
/// still queued when the recognizer is ready is kept for the main loop.
async fn prepare_serving_last(
    last: LastResultDoor<'_>,
    worker: &mut RuntimeEngine,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
    held: &mut std::collections::VecDeque<PipelineCommand>,
) -> Result<(), String> {
    let LastResultDoor {
        app,
        coordinator,
        session,
        ..
    } = last;
    session.serve_last_result_while_loading(coordinator.can_repaste());
    let prepare = prepare_saved_model(app, worker);
    tokio::pin!(prepare);
    let mut open = true;
    let result = loop {
        tokio::select! {
            biased;
            result = &mut prepare => break result,
            command = hotkeys.recv(), if open => match command {
                Some(command) => serve_last(&last, command).await,
                None => open = false,
            },
        }
    };
    session.serve_last_result_while_loading(false);
    while let Ok(command) = hotkeys.try_recv() {
        match command {
            PipelineCommand::Hotkey(HotkeyEvent::Repaste, ..)
            | PipelineCommand::CopyLastResult(_) => {
                held.push_back(command);
            }
            command => reject_settings(command),
        }
    }
    result
}

/// Cloud mode with an NVIDIA GPU: this PC's recognizer stands by to answer at once when the
/// cloud is slow (recognize_cloud_first). One stopped by a cancel or a request cut short is
/// loaded again while idle (review 2026-12-10, A3-03). Any command stops the loading (the
/// half-started recognizer is ended) and is handled as usual; the loading is tried again at
/// the next idle. Returns false when the recognizer cannot stand by on the GPU.
async fn restore_standby(
    app: &App,
    worker: &mut RuntimeEngine,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
    held: &mut std::collections::VecDeque<PipelineCommand>,
) -> bool {
    let loaded = {
        let prepare = prepare_saved_model(app, worker);
        tokio::pin!(prepare);
        tokio::select! {
            biased;
            command = hotkeys.recv() => {
                held.extend(command);
                None
            }
            result = &mut prepare => Some(result.is_ok()),
        }
    };
    match loaded {
        None => {
            let _ = worker.clear().await;
            true
        }
        Some(true) if worker.device() == Some("cuda") => true,
        Some(_) => {
            let _ = worker.clear().await;
            false
        }
    }
}

/// What a re-paste or copy of the last result needs during a preparation.
#[derive(Clone, Copy)]
struct LastResultDoor<'a> {
    app: &'a App,
    coordinator: &'a Coordinator,
    phase: &'a Phase,
    cancellation: &'a Arc<AtomicU64>,
    session: &'a SessionFlags,
}

/// A re-paste or copy of the last result during a preparation; anything else is dropped.
async fn serve_last(last: &LastResultDoor<'_>, command: PipelineCommand) {
    let LastResultDoor {
        app,
        coordinator,
        phase,
        cancellation,
        session,
    } = *last;
    let text = || {
        coordinator
            .last_result
            .as_ref()
            .map(|last| last.final_text.clone())
            .unwrap_or_default()
    };
    match command {
        PipelineCommand::Hotkey(HotkeyEvent::Repaste, target, generation, _) => {
            if cancellation.load(Ordering::Acquire) != generation {
                notice(app, "再貼り付けを取り消しました");
            } else if coordinator.can_repaste() {
                phase.delivering();
                let _ = deliver(
                    app,
                    text(),
                    target,
                    cancellation.clone(),
                    generation,
                    session,
                )
                .await;
                phase.follow(coordinator);
            } else {
                notice(app, "直前の結果はありません");
            }
        }
        PipelineCommand::CopyLastResult(generation) => {
            if cancellation.load(Ordering::Acquire) != generation {
                notice(app, "コピーを取り消しました");
            } else if coordinator.can_repaste() {
                phase.delivering();
                copy_last_result(app, text(), cancellation.clone(), generation).await;
                phase.follow(coordinator);
            } else {
                notice(app, "直前の結果はありません");
            }
        }
        command => reject_settings(command),
    }
}

/// A microphone that would not stop or cancel during a wait (handled after it).
struct CaptureFailure {
    id: uuid::Uuid,
    message: &'static str,
}

/// What the stop and cancel keys do during a wait for the worker: the same as in the main
/// loop. Other commands are handed back to wait for the main loop.
struct WaitKeys<'a> {
    app: &'a App,
    coordinator: &'a mut Coordinator,
    capture: &'a Mutex<CaptureService>,
    overlay: &'a Overlay,
    metrics: &'a mut Option<SessionMetrics>,
    phase: &'a Phase,
    session: &'a SessionFlags,
    failure: Option<CaptureFailure>,
    /// What the worker is doing during this wait, noted when a stop comes.
    busy: crate::diagnostics::StopDuring,
}

impl WaitKeys<'_> {
    fn act(&mut self, command: PipelineCommand) -> Option<PipelineCommand> {
        if let PipelineCommand::LockStop(session) = command {
            if !self.session.is_current(session) {
                // For a session that already ended: dropped (review 2026-12-09, C2-01).
                return None;
            }
        }
        if !is_urgent(&command, &self.coordinator.session) {
            return Some(command);
        }
        let (target, received) = match command {
            PipelineCommand::Hotkey(_, target, _, received) => (Some(target), received),
            PipelineCommand::LockStop(_) => (Some(None), Instant::now()),
            _ => (None, Instant::now()),
        };
        match target {
            Some(target) => {
                if let Some(metrics) = self.metrics.as_mut() {
                    metrics.stop_requested(received);
                }
                if let Action::StopCapture(id) = self.coordinator.on_f8(target) {
                    if let Some(metrics) = self.metrics.as_mut() {
                        metrics.report.stopped_during.get_or_insert(self.busy);
                    }
                    self.overlay.transcribing();
                    if self.capture.lock().expect("capture lock").stop(id).is_err() {
                        self.failure = Some(CaptureFailure {
                            id,
                            message: "録音を停止できませんでした",
                        });
                    }
                }
            }
            None => {
                if let Action::CancelCapture(id) = self.coordinator.request_cancel() {
                    self.overlay.hide();
                    if self
                        .capture
                        .lock()
                        .expect("capture lock")
                        .cancel(id)
                        .is_err()
                    {
                        self.failure = Some(CaptureFailure {
                            id,
                            message: "録音を取り消せませんでした",
                        });
                    } else {
                        notice(self.app, "録音を取り消しています");
                    }
                }
            }
        }
        self.phase.follow(self.coordinator);
        None
    }

    /// After the wait: a microphone that would not stop ends the pipeline, as in the main
    /// loop. Returns whether it did.
    fn failed(self) -> bool {
        let Some(failure) = self.failure else {
            return false;
        };
        self.coordinator.cancel();
        self.coordinator.engine = EngineState::Unavailable;
        self.phase.unavailable();
        notice(self.app, failure.message);
        diagnostic_failure(
            self.app,
            self.metrics,
            FailureStage::CaptureStop,
            FailureCode::AudioDispatch,
            None,
        );
        finish_metrics(self.app, self.metrics, failure.id, Outcome::Failed);
        true
    }
}

fn discard_after_settings(
    coordinator: &Coordinator,
    commands: &mut mpsc::Receiver<PipelineCommand>,
) {
    // A recording may have won the race against the settings reservation.
    // Its queued Stop/Cancel must still run when the settings request is rejected.
    if matches!(coordinator.session, SessionState::Idle) {
        discard_queued(commands);
    }
}

fn publish_engine(
    app: &App,
    coordinator: &mut Coordinator,
    engine: &RuntimeEngine,
    status: &Mutex<EngineStatus>,
) {
    coordinator.worker_generation = engine.generation();
    let phase = match coordinator.engine {
        EngineState::Loading => "loading",
        EngineState::MissingModel => "missing_model",
        EngineState::Ready => "ready",
        EngineState::Unavailable => "unavailable",
    };
    let mut current = status.lock().expect("engine status lock");
    current.phase = phase.into();
    current.active_preset = engine.selection().map(|selection| selection.preset.clone());
    current.device = engine.device().map(str::to_owned);
    app.emit("engine_status", current.clone());
}

struct PipelineLifetime {
    app: App,
    gate: Arc<AtomicU8>,
    status: Arc<Mutex<EngineStatus>>,
}

impl Drop for PipelineLifetime {
    fn drop(&mut self) {
        self.gate.store(UNAVAILABLE, Ordering::Release);
        // Esc is taken only while recording; a pipeline that ended early must give it
        // back, or Esc stays away from every other program (review 2026-12, G-08).
        self.app.set_escape(false);
        if let Ok(mut status) = self.status.lock() {
            status.phase = "unavailable".into();
            status.active_preset = None;
            self.app.emit("engine_status", status.clone());
        }
    }
}

pub async fn run(
    handle: AppHandle,
    hotkeys: mpsc::Receiver<PipelineCommand>,
    gate: Arc<AtomicU8>,
    cancellation: Arc<AtomicU64>,
    engine_status: Arc<Mutex<EngineStatus>>,
    session: Arc<SessionFlags>,
) {
    let app = App::from(&handle);
    let _lifetime = PipelineLifetime {
        app: app.clone(),
        gate: gate.clone(),
        status: engine_status.clone(),
    };
    let capture = match CaptureService::spawn() {
        Ok(capture) => capture,
        Err(_) => {
            gate.store(UNAVAILABLE, Ordering::Release);
            notice(&app, "録音サービスを開始できませんでした");
            return;
        }
    };
    serve(
        app,
        capture,
        hotkeys,
        gate,
        cancellation,
        engine_status,
        session,
    )
    .await;
}

/// The main loop, with the app and the microphone it is given (fakes in a test).
async fn serve(
    app: App,
    capture: CaptureService,
    mut hotkeys: mpsc::Receiver<PipelineCommand>,
    gate: Arc<AtomicU8>,
    cancellation: Arc<AtomicU64>,
    engine_status: Arc<Mutex<EngineStatus>>,
    session: Arc<SessionFlags>,
) {
    let phase = Phase::new(gate.clone(), app.clone());
    let overlay = phase.overlay();
    let mut coordinator = Coordinator::default();
    let mut metrics: Option<SessionMetrics> = None;
    let mut attempt = 0_u64;
    let capture = Mutex::new(capture);
    let (exe, args, cwd) = match app.worker_command() {
        Ok(command) => command,
        Err(_) => {
            notice(&app, "認識ワーカーが見つかりません");
            return;
        }
    };
    let mut worker = RuntimeEngine::new(WorkerBackend {
        executable: exe,
        args,
        cwd,
        cuda_dir: app.cuda_dir(),
        // Set from the settings before each preparation (prepare_saved_model).
        english_dir: None,
        english_before: None,
    });
    let startup = if cloud_mode(&app) {
        // With an NVIDIA GPU, this PC's recognizer is loaded too, to stand in for a slow
        // cloud request at once (recognize_cloud_first). Without it, or if it cannot load,
        // the cloud still works; the PC's model loads only when the cloud is slow or fails.
        if tokio::task::spawn_blocking(crate::gpu::snapshot)
            .await
            .ok()
            .flatten()
            .is_some()
        {
            let _ = prepare_saved_model(&app, &mut worker).await;
            if worker.device() != Some("cuda") {
                let _ = worker.clear().await;
            }
        }
        Ok(())
    } else {
        prepare_saved_model(&app, &mut worker).await
    };
    match startup {
        Ok(()) => {
            coordinator.engine = EngineState::Ready;
        }
        Err(message) => {
            coordinator.engine = EngineState::Unavailable;
            let missing_model = message == crate::models::ModelError::Missing.message();
            app.flash(&message);
            app.emit("user_notice", message);
            // First run (or a removed model): the app lives in the tray, so open the
            // settings window where the model can be installed, and say so on screen.
            if missing_model {
                app.show_main_window();
                app.flash("認識モデルが未導入です。設定画面から導入してください");
            }
        }
    }
    publish_engine(&app, &mut coordinator, &worker, &engine_status);
    phase.follow(&coordinator);
    if cloud_mode(&app) {
        notice(&app, "音声入力の準備ができました（クラウドで認識）");
    } else if worker.selection().is_some() {
        notice(&app, "音声入力の準備ができました");
    }
    let mut ticker = tokio::time::interval(Duration::from_millis(20));
    let mut level_tick = false;
    // The countdown shown near the automatic stop (the last COUNTDOWN_SECONDS).
    let mut shown_left: Option<u64> = None;
    let mut active_generation = cancellation.load(Ordering::Acquire);
    let mut polish_session: Option<crate::settings::PolishSettings> = None;
    // Compose mode for this recording: the copied reference text (maybe empty).
    let mut compose_session: Option<ComposeSession> = None;
    // This recording was started with the English shortcut: the whole recording is
    // recognized as English after stop (no recognition while speaking), without the
    // Japanese text steps.
    let mut english_session = false;
    // The local AI punctuates this recording: decided (and the model loaded) when it
    // starts. Memory found enough again only at the end does not turn it on: the model
    // was not loaded, and the recording only waited the time limit (2026-12-14).
    let mut ai_punctuation_session = false;
    let mut stream: Option<crate::streaming::StreamState> = None;
    let mut next_stream_step = Instant::now();
    // Live text, speed first: when the next guess of the unconfirmed part may run, and
    // whether guesses were stopped for this recording (too slow).
    let mut next_guess = Instant::now();
    let mut guesses_off = false;
    // The local model being loaded for this recording. Recognition while speaking waits
    // for it: loading it next to the recognizer's work could run the GPU out of memory.
    let mut warming: Option<(std::thread::JoinHandle<()>, Instant)> = None;
    // The input window being read when a recording starts, and the words it gave.
    let mut screen_job: Option<std::thread::JoinHandle<crate::screen::ScreenRead>> = None;
    let mut screen_read = crate::screen::ScreenRead::default();
    // Commands that came during a wait for the worker in a recording (wait_for_worker).
    let mut held = std::collections::VecDeque::new();
    // A cancelled recognition cleared the worker: prepared again once idle.
    let mut reprepare_after_cancel = false;
    // This PC's recognizer has run on the GPU: in the cloud mode it stands by again
    // whenever it was stopped (restore_standby).
    let mut gpu_standby = false;
    // The cancel count when the app last became idle: an Esc that a recording already
    // acted on is in it, so its late command stays silent, while a later cancel from the
    // tray (after a lock while idle, too) is answered (review 2026-12-17, A5-07).
    let mut settled_generation = active_generation;
    let mut was_idle = true;
    loop {
        let idle_now = matches!(coordinator.session, SessionState::Idle);
        if idle_now && !was_idle {
            settled_generation = cancellation.load(Ordering::Acquire);
        }
        was_idle = idle_now;
        tokio::select! {
            biased;
            command = next_command(&mut held, &mut hotkeys) => {
                let Some(command) = command else { break };
                // A stop from the lock screen acts only on a recording still in progress
                // now; one that already ended (or none) is left alone, and nothing starts.
                let command = match command {
                    PipelineCommand::LockStop(stopped) => {
                        if !session.is_current(stopped)
                            || !matches!(coordinator.session, SessionState::StartingCapture(_) | SessionState::Recording(_)) {
                            continue;
                        }
                        PipelineCommand::Hotkey(HotkeyEvent::Record, None, cancellation.load(Ordering::Acquire), Instant::now())
                    }
                    command => command,
                };
                match command {
                    PipelineCommand::Hotkey(event @ (HotkeyEvent::Record | HotkeyEvent::Polish | HotkeyEvent::Compose | HotkeyEvent::English), target, generation, received) => {
                      if event == HotkeyEvent::English
                          && matches!(coordinator.session, SessionState::Idle)
                          && !cloud_mode(&app)
                          && needs_english_model(&worker)
                          && worker.backend_mut().english_dir.is_none()
                      {
                          notice(&app, "Parakeetで英語を使うには英語のモデルが必要です。設定の「基本」タブから導入してください");
                          // The key reserved the start (dispatch): back to idle.
                          phase.follow(&coordinator);
                          continue;
                      }
                      if event == HotkeyEvent::English
                          && matches!(coordinator.session, SessionState::Idle)
                          && !cloud_mode(&app)
                          && needs_english_model(&worker)
                          && worker.handle_mut().is_some_and(|handle| !handle.english_ready())
                      {
                          // Refused before recording: after it, the speech would be lost.
                          notice(&app, "英語のモデルを準備できませんでした。日本語の録音は使えます。設定の「基本」タブで英語のモデルを入れ直すか、アプリを再起動してください");
                          phase.follow(&coordinator);
                          continue;
                      }
                      if matches!(coordinator.session, SessionState::StartingCapture(_) | SessionState::Recording(_)) {
                          if let Some(metrics) = metrics.as_mut() { metrics.stop_requested(received); }
                      }
                      match coordinator.on_f8(target) {
                        Action::StartCapture(id) => {
                            attempt += 1;
                            stream = None;
                            guesses_off = false;
                            next_guess = Instant::now();
                            // Read the input window's words while the user speaks (option).
                            screen_read = crate::screen::ScreenRead::default();
                            screen_job = target.filter(|_| screen_context_enabled(&app)).map(|target| {
                                let window = target.foreground_handle();
                                let mut vocabulary = glossary_terms(&app);
                                vocabulary.extend(crate::dictionary::terms(&text_settings(&app).0));
                                std::thread::spawn(move || crate::screen::collect(window, &vocabulary))
                            });
                            // The key that starts a recording decides its mode; either key stops it.
                            english_session = event == HotkeyEvent::English;
                            polish_session = matches!(event, HotkeyEvent::Polish | HotkeyEvent::Compose)
                                .then(|| polish_settings(&app))
                                .flatten();
                            // Compose mode: take the text the user copied (an email to
                            // answer) now, before anything is pasted.
                            compose_session = polish_session
                                .as_ref()
                                .filter(|polish| event == HotkeyEvent::Compose && polish.compose_enabled)
                                .map(|polish| {
                                    let copied = polish
                                        .compose_clipboard
                                        .then(crate::input::copied_reference)
                                        .flatten();
                                    let started = start_compose(copied, &polish.provider, polish.compose_clipboard);
                                    notice(&app, if !started.previous.is_empty() {
                                        "作文モード：直前の文章を直すか、新しく作ります"
                                    } else if !started.reference.is_empty() {
                                        "作文モード：コピーした文章を参考にして作ります"
                                    } else {
                                        "作文モード：話した依頼から文章を作ります"
                                    });
                                    started
                                });
                            if event == HotkeyEvent::Compose && compose_session.is_none() {
                                // Compose off: an ordinary polish recording would surprise.
                                polish_session = None;
                            }
                            // Whether this recording uses the local-AI punctuation is
                            // decided once the microphone runs (below): it asks Ollama.
                            ai_punctuation_session = false;
                            // A load started for an earlier recording does not hold up
                            // this one (review 2026-12-17, C5-09).
                            warming = None;
                            if let Some(polish) = polish_session.clone().filter(|polish| polish.provider == "local") {
                                // Load the model while the user speaks; errors surface later.
                                warming = Some((std::thread::spawn(move || {
                                    let _ = crate::polish::warm_up(&polish.endpoint, &polish.model);
                                }), Instant::now()));
                            } else if polish_session.is_none() && matches!(event, HotkeyEvent::Polish | HotkeyEvent::Compose) {
                                notice(&app, "整形モードは設定でオフのため、通常の音声入力で録音します");
                            }
                            let model = if cloud_mode(&app) {
                                DiagnosticModel::Cloud
                            } else if english_session && needs_english_model(&worker) {
                                DiagnosticModel::ParakeetEn
                            } else {
                                DiagnosticModel::from_preset(worker.selection().map(|model| model.preset.as_str()))
                            };
                            metrics = Some(SessionMetrics::new(id, attempt, model, received));
                            if let Some(metrics) = metrics.as_mut() {
                                metrics.report.device = worker.device().map(str::to_owned);
                                metrics.report.local_model = match polish_session.as_ref() {
                                    Some(polish) if polish.provider == "local" => Some(polish.model.clone()),
                                    Some(_) => None,
                                    // Set once the microphone runs (below).
                                    None => None,
                                };
                                // Read once the recording runs, not while the microphone starts.
                                metrics.gpu_job = Some(std::thread::spawn(|| {
                                    std::thread::sleep(Duration::from_millis(1500));
                                    crate::gpu::snapshot()
                                }));
                            }
                            if cancellation.load(Ordering::Acquire) != generation {
                                coordinator.capture_failed(id);
                                notice(&app, "録音開始前に取り消しました");
                                finish_metrics(&app, &mut metrics, id, Outcome::Cancelled);
                            } else if app.screen_locked() || session.copy_only() {
                                // Locked after the key was pressed: nothing is recorded on
                                // the lock screen. A lock from here on finds the recording
                                // starting and stops it (review 2026-12-10, C3-01/A3-01).
                                // A lock or a wake-up while the key was on its way left
                                // copy-only behind, and its stop came before the key: no
                                // recording either (review 2026-12-14, A4-03).
                                coordinator.capture_failed(id);
                                notice(&app, if session.note() == STOP_RESUMED && !app.screen_locked() {
                                    "スリープから復帰したため、録音を始めませんでした"
                                } else {
                                    "画面がロックされたため、録音を始めませんでした"
                                });
                                finish_metrics(&app, &mut metrics, id, Outcome::Cancelled);
                            } else if capture.lock().expect("capture lock").start_with(id, preferred_device(&app)).is_err() {
                                coordinator.cancel();
                                coordinator.engine = EngineState::Unavailable;
                                phase.unavailable();
                                notice(&app, "録音を開始できませんでした");
                                diagnostic_failure(&app, &metrics, FailureStage::CaptureStart, FailureCode::AudioDispatch, None);
                                finish_metrics(&app, &mut metrics, id, Outcome::Failed);
                                return;
                            } else {
                                active_generation = generation;
                                // Asked of Ollama only now, with the microphone already
                                // recording: a stopped or slow Ollama no longer delays it,
                                // and recordings that use no AI punctuation (English,
                                // polishing) do not ask at all (review 2026-12-17,
                                // A5-01/C5-02). Load the model while the user speaks; only
                                // one fits next to the recognizer, so never both. Off for
                                // before/after comparisons (C5-09).
                                let (ai_punctuation, hold) = if polish_session.is_none()
                                    && !english_session
                                    && std::env::var("VOICEWEAVE_PUNCTUATION").as_deref() != Ok("off")
                                {
                                    punctuation_decision(&app, false)
                                } else {
                                    (None, None)
                                };
                                ai_punctuation_session = ai_punctuation.is_some();
                                if let Some(metrics) = metrics.as_mut() {
                                    metrics.report.memory_hold = hold;
                                }
                                if let Some(punctuation) = ai_punctuation {
                                    if let Some(metrics) = metrics.as_mut() {
                                        metrics.report.local_model = Some(punctuation.model.clone());
                                    }
                                    let endpoint = polish_endpoint(&app);
                                    warming = Some((std::thread::spawn(move || {
                                        let _ = crate::polish::warm_up(&endpoint, &punctuation.model);
                                    }), Instant::now()));
                                }
                            }
                        }
                        Action::StopCapture(id) => {
                            overlay.transcribing();
                            if capture.lock().expect("capture lock").stop(id).is_err() {
                                coordinator.cancel();
                                coordinator.engine = EngineState::Unavailable;
                                phase.unavailable();
                                notice(&app, "録音を停止できませんでした");
                                diagnostic_failure(&app, &metrics, FailureStage::CaptureStop, FailureCode::AudioDispatch, None);
                                finish_metrics(&app, &mut metrics, id, Outcome::Failed);
                                return;
                            }
                        }
                        Action::Busy => notice(&app, "処理中です"),
                        Action::NeedsEngine => notice(&app, "認識エンジンを準備中です"),
                        _ => {}
                      }
                    },
                    // Esc is handled in dispatch() as a cancel request and never queued.
                    PipelineCommand::Hotkey(HotkeyEvent::Cancel, ..) | PipelineCommand::LockStop(_) => {}
                    PipelineCommand::Hotkey(HotkeyEvent::Repaste, target, generation, _) => {
                        if cancellation.load(Ordering::Acquire) != generation {
                            notice(&app, "再貼り付けを取り消しました");
                        } else if coordinator.can_repaste() {
                            let text = coordinator.last_result.as_ref()
                                .map(|last| last.final_text.clone()).unwrap_or_default();
                            phase.delivering();
                            let _ = deliver(&app, text, target, cancellation.clone(), generation, &session).await;
                            discard_queued(&mut hotkeys);
                        } else {
                            notice(&app, "直前の結果はありません");
                        }
                    }
                    PipelineCommand::CopyLastResult(generation) => {
                        if cancellation.load(Ordering::Acquire) != generation {
                            notice(&app, "コピーを取り消しました");
                        } else if coordinator.can_repaste() {
                            let text = coordinator.last_result.as_ref()
                                .map(|last| last.final_text.clone()).unwrap_or_default();
                            phase.delivering();
                            copy_last_result(&app, text, cancellation.clone(), generation).await;
                        } else {
                            notice(&app, "直前の結果はありません");
                        }
                    }
                    PipelineCommand::Cancel => {
                        match coordinator.request_cancel() {
                            Action::CancelCapture(id) => {
                                overlay.hide();
                                if capture.lock().expect("capture lock").cancel(id).is_err() {
                                    coordinator.cancel();
                                    coordinator.engine = EngineState::Unavailable;
                                    phase.unavailable();
                                    notice(&app, "録音を取り消せませんでした");
                                    diagnostic_failure(&app, &metrics, FailureStage::CaptureStop, FailureCode::AudioDispatch, None);
                                    finish_metrics(&app, &mut metrics, id, Outcome::Failed);
                                    return;
                                }
                                notice(&app, "録音を取り消しています");
                            }
                            Action::None if matches!(coordinator.session, SessionState::StartingCapture(_)) => {
                                notice(&app, "録音開始後に取り消します");
                            }
                            Action::Busy => notice(&app, "入力処理中の取り消しはできません"),
                            // The Esc that already cancelled this recording (seen through
                            // the cancel count while waiting for the local AI or the
                            // recognizer) comes in afterwards: "取り消しました" stays the
                            // last word (review 2026-12-14, A4-04).
                            _ if cancellation.load(Ordering::Acquire) == settled_generation => {}
                            _ => notice(&app, "取り消す録音はありません"),
                        }
                    }
                    PipelineCommand::RetryEngine => {
                        if !matches!(coordinator.session, SessionState::Idle) {
                            notice(&app, "処理中です");
                        } else if coordinator.engine == EngineState::Ready {
                            notice(&app, "認識エンジンは利用できます");
                        } else {
                            coordinator.engine = EngineState::Loading;
                            phase.follow(&coordinator);
                            publish_engine(&app, &mut coordinator, &worker, &engine_status);
                            let last = LastResultDoor { app: &app, coordinator: &coordinator, phase: &phase,
                                cancellation: &cancellation, session: &session };
                            match prepare_serving_last(last, &mut worker, &mut hotkeys, &mut held).await {
                                Ok(()) => {
                                    coordinator.engine = EngineState::Ready;
                                    notice(&app, "認識エンジンを再準備しました");
                                }
                                Err(message) => {
                                    coordinator.engine = engine_state(&worker);
                                    app.flash(&message);
                                    app.emit("user_notice", message);
                                }
                            }
                        }
                    }
                    PipelineCommand::ReloadEngine => {
                        if !matches!(coordinator.session, SessionState::Idle)
                            || coordinator.engine == EngineState::Loading
                        {
                            notice(&app, "処理中のため、GPUでの再準備は後で行ってください");
                        } else if worker.device() != Some("cuda") {
                            // Pick up a newly installed runtime. A failure restores the previous engine.
                            worker.backend_mut().cuda_dir = app.cuda_dir();
                            coordinator.engine = EngineState::Loading;
                            phase.follow(&coordinator);
                            publish_engine(&app, &mut coordinator, &worker, &engine_status);
                            let last = LastResultDoor { app: &app, coordinator: &coordinator, phase: &phase,
                                cancellation: &cancellation, session: &session };
                            match prepare_serving_last(last, &mut worker, &mut hotkeys, &mut held).await {
                                Ok(()) => {
                                    coordinator.engine = EngineState::Ready;
                                    notice(&app, "認識エンジンを再準備しました");
                                }
                                Err(message) => {
                                    coordinator.engine = engine_state(&worker);
                                    app.flash(&message);
                                    app.emit("user_notice", message);
                                }
                            }
                        }
                    }
                    PipelineCommand::SaveSettings(candidate, revision, reply) => {
                        let result = apply_settings(&app, &mut worker, &mut coordinator, &phase,
                            &engine_status, *candidate, revision).await;
                        discard_after_settings(&coordinator, &mut hotkeys);
                        let _ = reply.send(result);
                    }
                }
                publish_engine(&app, &mut coordinator, &worker, &engine_status);
                phase.follow(&coordinator);
            }
            _ = ticker.tick() => {
                if screen_job.as_ref().is_some_and(std::thread::JoinHandle::is_finished) {
                    screen_read = screen_job.take().and_then(|job| job.join().ok()).unwrap_or_default();
                    if app.screen_words().saw(&screen_read.words) {
                        app.emit("dictionary_candidates", ());
                    }
                }
                // The PC was locked or woke from sleep and the queue was full: stop ahead
                // of anything queued. Whether a recording is still in progress is decided
                // when the command is handled: the capture events below can end it in
                // this same tick (review 2026-12-09, C2-01).
                if let Some(stopped) = session.take_lock_stop() {
                    held.push_front(PipelineCommand::LockStop(stopped));
                }
                // A cancelled recognition cleared the worker: prepare it again by itself.
                if matches!(coordinator.session, SessionState::Idle)
                    && std::mem::take(&mut reprepare_after_cancel)
                    && coordinator.engine == EngineState::Unavailable
                {
                    held.push_back(PipelineCommand::RetryEngine);
                }
                gpu_standby |= worker.device() == Some("cuda");
                if gpu_standby
                    && held.is_empty()
                    && matches!(coordinator.session, SessionState::Idle)
                    && coordinator.engine == EngineState::Ready
                    && worker.handle_mut().is_none()
                    && cloud_mode(&app)
                {
                    gpu_standby = restore_standby(&app, &mut worker, &mut hotkeys, &mut held).await;
                    publish_engine(&app, &mut coordinator, &worker, &engine_status);
                }
                phase.tick(&coordinator);
                loop {
                    let event = { capture.lock().expect("capture lock").try_recv() };
                    match event {
                        Ok(event) => {
                            if !on_capture_event(event, PipelineContext {
                                app: &app,
                                metrics: &mut metrics,
                                capture: &capture,
                                coordinator: &mut coordinator,
                                worker: &mut worker,
                                hotkeys: &mut hotkeys,
                                phase: &phase,
                                overlay,
                                cancellation: &cancellation,
                                expected_generation: active_generation,
                                polish: polish_session.clone(),
                                compose: compose_session.clone(),
                                english: english_session,
                                ai_punctuation: ai_punctuation_session,
                                stream: stream.take(),
                                screen: screen_read.clone(),
                                session: &session,
                                reprepare: &mut reprepare_after_cancel,
                            }).await {
                                return;
                            }
                            publish_engine(&app, &mut coordinator, &worker, &engine_status);
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            coordinator.cancel();
                            coordinator.engine = EngineState::Unavailable;
                            phase.follow(&coordinator);
                            notice(&app, "録音サービスが停止しました。入力は行いません");
                            diagnostic_failure(&app, &metrics, FailureStage::CaptureStream, FailureCode::AudioDisconnected, None);
                            if let Some(id) = metrics.as_ref().map(|metrics| metrics.id) {
                                finish_metrics(&app, &mut metrics, id, Outcome::Failed);
                            }
                            return;
                        }
                    }
                }
                level_tick = !level_tick;
                if level_tick && matches!(coordinator.session, SessionState::Recording(_)) {
                    let (level, left) = {
                        let capture = capture.lock().expect("capture lock");
                        (capture.level(), capture.seconds_left())
                    };
                    overlay.level(level);
                    // Measured by the clock that stops the recording, not the screen's
                    // own (review 2026-12, N-14).
                    let left = left.filter(|left| *left <= COUNTDOWN_SECONDS);
                    if left != shown_left {
                        overlay.seconds_left(left);
                        shown_left = left;
                    }
                } else if !matches!(coordinator.session, SessionState::Recording(_)) {
                    shown_left = None;
                }
                // Recognition while speaking: about once a second, send the audio since
                // the last cut. The worker is idle while recording. The waits for the local
                // AI (its loading, a part's punctuation) exist because the GPU (6 GB) cannot
                // hold it and the Whisper recognizer at once; Parakeet runs on the CPU, so
                // it never waits for them (a cold AI model made recordings crawl).
                let cpu_engine = worker
                    .selection()
                    .is_some_and(|model| models::engine(&model.preset) != "whisper");
                if matches!(coordinator.session, SessionState::Recording(_))
                    && Instant::now() >= next_stream_step
                    && (cpu_engine
                        || warming.as_ref().is_none_or(|(job, started)| {
                            job.is_finished() || started.elapsed() >= MAX_WARM_UP_WAIT
                        }))
                    && !english_session
                    && streaming_enabled(&app)
                    && streams_while_speaking(worker.selection().map(|model| model.preset.as_str()), worker.device())
                {
                    next_stream_step = Instant::now() + Duration::from_secs(1);
                    if stream.is_none() {
                        stream = capture.lock().expect("capture lock").tap().map(crate::streaming::StreamState::new);
                    }
                    let slow_model = worker.selection().is_some_and(|model| model.preset == "accurate");
                    if let (Some(state), Some(active_worker)) = (stream.as_mut(), worker.handle_mut()) {
                        state.pull();
                        let mut committed = false;
                        if !state.failed
                            && state.pending_seconds() >= crate::streaming::MIN_PENDING_SECONDS
                        {
                            match state.pending_16k() {
                                Some(pending) => {
                                    let (dictionary, _) = text_settings(&app);
                                    let hints = crate::screen::with_hints(crate::dictionary::hints(&dictionary), &screen_read.terms);
                                    active_worker.set_topics(Vec::new());
                                    let wait_began = Instant::now();
                                    let mut keys = WaitKeys { app: &app, coordinator: &mut coordinator, capture: &capture, overlay, metrics: &mut metrics, phase: &phase, session: &session, failure: None, busy: crate::diagnostics::StopDuring::Part };
                                    let step = wait_for_worker(
                                        active_worker.stream_step(uuid::Uuid::new_v4(), &pending, &hints, &state.context()),
                                        &mut hotkeys, &mut held, |command| keys.act(command),
                                    ).await;
                                    if keys.failed() {
                                        return;
                                    }
                                    if let Some(metrics) = metrics.as_mut() {
                                        metrics.waited_after_stop(crate::diagnostics::StopDuring::Part, wait_began);
                                    }
                                    let recognized = match step {
                                        // Cancelled during the wait: nothing of it is used
                                        // (review 2026-12, G-07). After a stop the parts are
                                        // still used, so they go on.
                                        _ if stream_cancelled(&coordinator.session) => None,
                                        Ok(step) if step.reject.is_none() => {
                                            if step.cut.is_some() && step.topic_pass {
                                                state.topic_passes += 1;
                                            }
                                            state.echo.add(step.echo);
                                            step.cut.map(|cut| (cut, step.text))
                                        }
                                        // The quick way doubted this part (too dense, repeated…).
                                        // Recognize just this part the careful way and go on,
                                        // instead of giving up for the whole recording: one
                                        // doubtful part in a long recording is likely.
                                        Ok(crate::worker::StreamStep { cut: Some(cut), reject: Some(_), .. }) => {
                                            let wait_began = Instant::now();
                                            let mut keys = WaitKeys { app: &app, coordinator: &mut coordinator, capture: &capture, overlay, metrics: &mut metrics, phase: &phase, session: &session, failure: None, busy: crate::diagnostics::StopDuring::Rescue };
                                            let rescued = wait_for_worker(
                                                active_worker.transcribe_with_hints(uuid::Uuid::new_v4(), &pending[..cut], &hints, &state.context()),
                                                &mut hotkeys, &mut held, |command| keys.act(command),
                                            ).await;
                                            if keys.failed() {
                                                return;
                                            }
                                            if let Some(metrics) = metrics.as_mut() {
                                                metrics.waited_after_stop(crate::diagnostics::StopDuring::Rescue, wait_began);
                                            }
                                            match rescued
                                            {
                                                Ok(result) => {
                                                    state.rescued += 1;
                                                    state.echo.add(result.echo);
                                                    Some((cut, result.text))
                                                }
                                                Err(_) => {
                                                    state.give_up("rescue_failed");
                                                    None
                                                }
                                            }
                                        }
                                        Ok(_) => {
                                            state.give_up("rejected");
                                            None
                                        }
                                        Err(_) => {
                                            state.give_up("worker_error");
                                            None
                                        }
                                    };
                                    if let Some((cut, text)) = recognized.filter(|_| !stream_cancelled(&coordinator.session)) {
                                        state.commit(cut, text);
                                        committed = true;
                                        if live_preview_enabled(&app) {
                                            app.preview_text(&shown_text(&app, &state.text()), "");
                                        }
                                        // More may already be waiting.
                                        next_stream_step = Instant::now() + Duration::from_millis(200);
                                    }
                                }
                                None => state.give_up("resample"),
                            }
                        }
                        // Live text, speed first: a guess of the part still being spoken,
                        // shown after the confirmed text and replaced as more is heard.
                        // Display only: the input never uses it. One at a time, at most
                        // once a second (every 2 s with the slower accurate model).
                        // Not after a stop that came during the wait above.
                        if !committed
                            && matches!(coordinator.session, SessionState::Recording(_))
                            && !guesses_off
                            && !state.failed
                            && Instant::now() >= next_guess
                            && state.pending_seconds() >= GUESS_MIN_SECONDS
                            && live_preview_enabled(&app)
                        {
                            if let Some(pending) = state.pending_16k() {
                                let start = pending.len().saturating_sub(GUESS_MAX_SECONDS * 16_000);
                                let (dictionary, _) = text_settings(&app);
                                let hints = crate::screen::with_hints(crate::dictionary::hints(&dictionary), &screen_read.terms);
                                active_worker.set_topics(Vec::new());
                                let started = Instant::now();
                                let wait_began = Instant::now();
                                let mut keys = WaitKeys { app: &app, coordinator: &mut coordinator, capture: &capture, overlay, metrics: &mut metrics, phase: &phase, session: &session, failure: None, busy: crate::diagnostics::StopDuring::Guess };
                                let guess = wait_for_worker(
                                    active_worker.transcribe_with_hints(uuid::Uuid::new_v4(), &pending[start..], &hints, &state.context()),
                                    &mut hotkeys, &mut held, |command| keys.act(command),
                                ).await;
                                if keys.failed() {
                                    return;
                                }
                                if let Some(metrics) = metrics.as_mut() {
                                    metrics.waited_after_stop(crate::diagnostics::StopDuring::Guess, wait_began);
                                }
                                let took = started.elapsed();
                                next_guess = Instant::now() + Duration::from_secs(if slow_model { 2 } else { 1 });
                                guesses_off = took >= GUESS_GIVE_UP;
                                if let Some(metrics) = metrics.as_mut() {
                                    let count = metrics.report.tentative_previews.get_or_insert(0);
                                    *count += 1;
                                    let slowest = metrics.report.tentative_max_ms.get_or_insert(0);
                                    *slowest = (*slowest).max(diagnostics::elapsed_ms(started));
                                }
                                match guess {
                                    Ok(guess) => {
                                        app.preview_text(&shown_text(&app, &state.text()),
                                            &shown_text(&app, guess.text.trim()),
                                        );
                                    }
                                    // A failed guess changes nothing; the parts go on as usual.
                                    Err(_) => guesses_off = true,
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    phase.unavailable();
    drop(capture);
    let _ = worker.clear().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_wins_when_in_time_and_this_pc_stands_in_otherwise() {
        use RaceStep::*;
        let (text, empty, failed) = (
            Some(Answer::Text),
            Some(Answer::Empty),
            Some(Answer::Failed),
        );
        // Nothing back yet: wait (this PC starts by itself after LOCAL_HEDGE).
        assert_eq!(race_step(None, None, false, false), Wait);
        assert_eq!(race_step(None, None, true, true), Wait);
        // The cloud's text is used at once if this PC was not asked or has answered.
        assert_eq!(race_step(text, None, false, false), Cloud);
        assert_eq!(race_step(text, text, true, false), Cloud);
        assert_eq!(race_step(text, failed, true, true), Cloud);
        // ...and this PC's running request gets a moment to end.
        assert_eq!(race_step(text, None, true, false), FinishLocal);
        // This PC's text waits for the cloud until the grace is over.
        assert_eq!(race_step(None, text, true, false), Wait);
        assert_eq!(race_step(None, text, true, true), Local);
        // A failed cloud starts this PC at once, then its text is used.
        assert_eq!(race_step(failed, None, false, false), StartLocal);
        assert_eq!(race_step(failed, None, true, false), Wait);
        assert_eq!(race_step(failed, text, true, false), Local);
        // This PC failed: the cloud is still waited for (until its deadline).
        assert_eq!(race_step(None, failed, true, true), Wait);
        assert_eq!(race_step(failed, failed, true, true), Failed);
        // Nothing heard in the cloud: this PC's words win, else the empty answer stands.
        assert_eq!(race_step(empty, text, true, false), Local);
        assert_eq!(race_step(empty, empty, true, false), Cloud);
        assert_eq!(race_step(empty, failed, true, false), Cloud);
        // ...this PC is not started for it, but one running gets its moment.
        assert_eq!(race_step(empty, None, false, false), Cloud);
        assert_eq!(race_step(empty, None, true, false), FinishLocal);
        // Nothing heard on this PC: the cloud is waited for, even after the grace.
        assert_eq!(race_step(None, empty, true, true), Wait);
        assert_eq!(race_step(text, empty, true, true), Cloud);
        assert_eq!(race_step(failed, empty, true, true), Local);
    }

    #[test]
    fn a_gap_and_the_limit_stop_a_recording_by_itself_but_a_fault_does_not() {
        assert!(stopped_by_itself(CaptureStopReason::Gap));
        assert!(stopped_by_itself(CaptureStopReason::MaxDuration));
        assert!(!stopped_by_itself(CaptureStopReason::User));
        assert!(!stopped_by_itself(CaptureStopReason::Fault));
    }

    #[test]
    fn only_a_gap_after_the_start_counts_as_one_in_the_middle() {
        use crate::audio::FirstFault;
        let diagnostics =
            |first: Option<FirstFault>, at_ms: Option<u64>| crate::recording::CaptureDiagnostics {
                callbacks: 0,
                frames: 0,
                startup_xruns: 0,
                stream_error: None,
                stream_error_kind: Some(BackendKind::Xrun),
                fault_position: at_ms.map(|ms| (0, ms, 1)),
                first_fault: first,
                later_faults: 0,
                longest_wait_ms: 0,
                fault_wait_ms: None,
                timings: crate::audio::CaptureStopTimings {
                    began: std::time::Instant::now(),
                    stream_stop_ms: 0,
                    conversion_ms: 0,
                },
            };
        // Too many gaps at the start, before any audio: a start-up failure.
        let start = diagnostics(Some(FirstFault::StartupGaps), Some(0));
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &start));
        assert_eq!(
            capture_fault(&start),
            crate::diagnostics::CaptureFault::StartupGaps
        );
        // A gap 12 s in that also lost samples: still a gap in the middle.
        let middle = diagnostics(Some(FirstFault::MidGap), Some(12_000));
        assert!(mid_recording_gap(CaptureStopReason::Fault, &middle));
        // Another kind of error first is not a gap, even when the last one reported
        // was a gap after the start-up window (review 2026-12-10, C3-07).
        let mut unplugged = diagnostics(Some(FirstFault::Other), Some(12_000));
        unplugged.later_faults = 1;
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &unplugged));
        assert_eq!(
            capture_fault(&unplugged),
            crate::diagnostics::CaptureFault::Other
        );
        // A gap stop whose audio was too short to recognize.
        assert!(mid_recording_gap(
            CaptureStopReason::Gap,
            &diagnostics(Some(FirstFault::MidGap), Some(200))
        ));
        // Ten tolerated gaps at the start, then another failure whose last reported
        // kind is still a gap: not a start-up failure (C2-11).
        let mut later = diagnostics(Some(FirstFault::Other), Some(20));
        later.startup_xruns = crate::audio::MAX_STARTUP_XRUNS;
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &later));
        assert_eq!(
            capture_fault(&later),
            crate::diagnostics::CaptureFault::Other
        );
    }

    #[test]
    fn a_recording_that_stopped_by_itself_says_why_with_its_outcome() {
        let sent = DeliveryOutcome::SentUnverified;
        let copied = DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget);
        let cancelled = DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled);
        assert!(stop_outcome_message(STOP_MAX_DURATION, &sent)
            .is_some_and(|message| message.contains("300秒")
                && message.contains("貼り付けを実行しました")
                && message.contains("確かめて")));
        // Neither typed nor copied: the stop is still explained.
        for note in [STOP_MAX_DURATION, STOP_GAP, STOP_LOCKED, STOP_RESUMED] {
            for failed in [
                DeliveryOutcome::ClipboardUnavailable,
                DeliveryOutcome::SendFailed(5),
            ] {
                assert!(stop_outcome_message(note, &failed)
                    .is_some_and(|message| message.contains("直前の結果は保持")));
            }
        }
        assert!(stop_outcome_message(STOP_MAX_DURATION, &copied)
            .is_some_and(|message| message.contains("コピーしました")));
        assert!(stop_outcome_message(STOP_GAP, &copied)
            .is_some_and(|message| message.contains("入力はしていません")));
        // A gap is never typed, so no message claims it was; cancels keep their own.
        assert_eq!(stop_outcome_message(STOP_GAP, &sent), None);
        assert_eq!(stop_outcome_message(STOP_MAX_DURATION, &cancelled), None);
        assert_eq!(stop_outcome_message(STOP_NONE, &sent), None);
        // A lock or a wake-up is said with the outcome, as the notice at the stop is not
        // shown while the indicator is up.
        assert!(stop_outcome_message(STOP_LOCKED, &copied)
            .is_some_and(|message| message.starts_with("画面がロックされた")));
        assert!(stop_outcome_message(STOP_RESUMED, &copied)
            .is_some_and(|message| message.starts_with("スリープから復帰")));
        // A cancel caused by the lock is said with it; one by the user keeps its own.
        assert!(stop_outcome_message(STOP_LOCKED, &cancelled)
            .is_some_and(|message| message.contains("クリップボードにコピー")));
        assert!(
            stop_outcome_message(STOP_RESUMED, &DeliveryOutcome::Cancelled)
                .is_some_and(|message| message.contains("直前の結果は保持"))
        );
        assert_eq!(
            stop_outcome_message(STOP_GAP, &DeliveryOutcome::Cancelled),
            None
        );
        // Another text on the clipboard: never "paste it" (C2-06).
        let changed = DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged);
        for note in [STOP_MAX_DURATION, STOP_GAP, STOP_LOCKED, STOP_RESUMED] {
            assert!(stop_outcome_message(note, &changed)
                .is_some_and(|message| !message.contains("Ctrl+V")
                    && message.contains("今回の結果ではありません")));
        }
    }

    #[test]
    fn a_new_copy_starts_a_new_text_otherwise_the_last_one_can_be_revised() {
        let last = Some(("前の文".to_owned(), "元のメール".to_owned()));
        assert_eq!(
            compose_session_from(Some("新しいメール".into()), last.clone()),
            ComposeSession {
                reference: "新しいメール".into(),
                previous: String::new()
            }
        );
        assert_eq!(
            compose_session_from(None, last),
            ComposeSession {
                reference: "元のメール".into(),
                previous: "前の文".into()
            }
        );
        assert_eq!(compose_session_from(None, None), ComposeSession::default());
    }

    #[test]
    fn a_composed_text_is_revised_only_with_the_same_service_within_ten_minutes() {
        let at = Instant::now();
        let last = LastCompose {
            text: "前の文".into(),
            reference: "元のメール".into(),
            provider: "local".into(),
            at,
        };
        assert!(last.revisable_with("local", at + Duration::from_secs(60)));
        // Written on this PC: never sent out after switching to an outside service.
        assert!(!last.revisable_with("openai", at + Duration::from_secs(60)));
        assert!(!last.revisable_with("anthropic", at));
        assert!(!last.revisable_with("local", at + REVISE_WITHIN));
    }

    mod drafts {
        use super::*;
        use crate::cloud::{CloudError, Provider, Timed};

        /// A fake service: Luna answers after `luna_ms`, Haiku after `haiku_ms`.
        fn fake(
            luna_ms: u64,
            luna_ok: bool,
            haiku_ms: u64,
        ) -> impl Fn(Provider, String) -> Timed + Send + Sync + 'static {
            move |provider, model| {
                let (ms, ok) = match provider {
                    Provider::OpenAi | Provider::Groq => (luna_ms, luna_ok),
                    Provider::Anthropic => (haiku_ms, true),
                };
                std::thread::sleep(Duration::from_millis(ms));
                Timed {
                    provider,
                    result: if ok {
                        Ok(format!("{model}の文"))
                    } else {
                        Err(CloudError::Rejected)
                    },
                    model,
                    seconds: ms as f64 / 1000.0,
                }
            }
        }

        fn race(
            fake: impl Fn(Provider, String) -> Timed + Send + Sync + 'static,
            backup: bool,
        ) -> (Timed, Vec<crate::diagnostics::CloudDraft>) {
            let mut reports = Vec::new();
            let draft = race_drafts(
                (Provider::OpenAi, "luna".into()),
                backup.then(|| (Provider::Anthropic, "haiku".into())),
                Duration::from_millis(100),
                &Abandon::default(),
                &mut reports,
                fake,
            );
            (draft, reports)
        }

        #[test]
        fn after_a_cancel_the_other_service_is_not_asked() {
            let mut reports = Vec::new();
            // Esc right after the chosen request left.
            let abandoned = Abandon::default();
            let request = {
                let abandoned = abandoned.clone();
                let fake = fake(300, true, 10);
                move |provider, model| {
                    abandoned.set();
                    fake(provider, model)
                }
            };
            let draft = race_drafts(
                (Provider::OpenAi, "luna".into()),
                Some((Provider::Anthropic, "haiku".into())),
                Duration::from_millis(50),
                &abandoned,
                &mut reports,
                request,
            );
            // Only the chosen service was asked, although it was slower than `after`.
            assert_eq!(draft.result.unwrap(), "lunaの文");
            assert!(reports.iter().all(|report| !report.fallback));
        }

        #[test]
        fn a_request_waiting_to_leave_is_not_sent_after_a_cancel() {
            // Esc moved the counter after the draft began, before the request left (C3-04).
            let counter = Arc::new(AtomicU64::new(1));
            let abandoned = Abandon::new(counter, 0);
            let asked = Arc::new(AtomicU64::new(0));
            let mut reports = Vec::new();
            let request = {
                let asked = asked.clone();
                let fake = fake(10, true, 10);
                move |provider, model| {
                    asked.fetch_add(1, Ordering::AcqRel);
                    fake(provider, model)
                }
            };
            let draft = race_drafts(
                (Provider::OpenAi, "luna".into()),
                Some((Provider::Anthropic, "haiku".into())),
                Duration::from_millis(20),
                &abandoned,
                &mut reports,
                request,
            );
            assert_eq!(asked.load(Ordering::Acquire), 0);
            assert!(draft.result.is_err());
            assert!(reports.is_empty());
        }

        #[test]
        fn a_cancel_before_the_draft_sends_nothing() {
            // Every service, the comparison and the local AI alike (review 2026-12-09, C2-03).
            for provider in ["openai", "anthropic", "compare", "local"] {
                let polish = crate::settings::PolishSettings {
                    provider: provider.into(),
                    ..Default::default()
                };
                let mut reports = Vec::new();
                let draft = draft_text(
                    &polish,
                    "元の文",
                    &crate::polish::Context::default(),
                    &Abandon::already(),
                    &mut reports,
                );
                assert!(matches!(
                    draft,
                    Err(DraftError::Local(crate::polish::PolishError::Empty))
                ));
                assert!(reports.is_empty());
            }
        }

        #[test]
        fn a_prompt_answer_never_asks_the_other_service() {
            let (draft, reports) = race(fake(10, true, 10), true);
            assert_eq!(draft.result.unwrap(), "lunaの文");
            assert_eq!(reports.len(), 1);
            assert!(!reports[0].fallback);
        }

        #[test]
        fn a_slow_answer_lets_the_backup_write_the_draft() {
            let (draft, reports) = race(fake(1_000, true, 20), true);
            assert_eq!(draft.result.unwrap(), "haikuの文");
            assert!(reports.iter().any(|report| report.fallback && report.ok));
        }

        /// The chosen service answers at once that its model is gone; the other writes.
        fn gone(backup_ok: bool) -> impl Fn(Provider, String) -> Timed + Send + Sync + 'static {
            move |provider, model| Timed {
                provider,
                result: match provider {
                    Provider::Anthropic if backup_ok => Ok(format!("{model}の文")),
                    Provider::Anthropic => Err(CloudError::Unreachable),
                    _ => Err(CloudError::ModelGone),
                },
                model,
                seconds: 0.0,
            }
        }

        #[test]
        fn a_model_that_is_gone_lets_the_backup_write_or_says_so() {
            let (draft, reports) = race(gone(true), true);
            assert_eq!(draft.result.unwrap(), "haikuの文");
            assert!(reports.iter().any(|report| report.model_gone));
            assert!(reports.iter().any(|report| report.fallback && report.ok));
            // The backup failed too, or there is none: the user hears about the model.
            for backup in [true, false] {
                let (draft, _) = race(gone(false), backup);
                assert_eq!(draft.result, Err(CloudError::ModelGone));
            }
        }

        #[test]
        fn other_quick_errors_do_not_send_the_text_to_the_other_service() {
            let (draft, reports) = race(fake(10, false, 10), true);
            assert_eq!(draft.result, Err(CloudError::Rejected));
            assert_eq!(reports.len(), 1);
        }

        #[test]
        fn the_slow_service_is_still_used_when_it_answers_first() {
            let (draft, reports) = race(fake(150, true, 1_000), true);
            assert_eq!(draft.result.unwrap(), "lunaの文");
            assert!(!reports.iter().any(|report| report.fallback && report.ok));
        }

        #[test]
        fn a_failed_slow_answer_waits_for_the_backup_and_no_backup_means_waiting() {
            let (draft, _) = race(fake(300, false, 500), true);
            assert_eq!(draft.result.unwrap(), "haikuの文");
            let (draft, reports) = race(fake(300, true, 10), false);
            assert_eq!(draft.result.unwrap(), "lunaの文");
            assert_eq!(reports.len(), 1);
        }

        #[test]
        fn the_wait_grows_with_the_transcript() {
            assert_eq!(fallback_after("短い"), Duration::from_secs(6));
            assert_eq!(fallback_after(&"あ".repeat(700)), Duration::from_secs(10));
            assert_eq!(
                fallback_after(&"あ".repeat(10_000)),
                Duration::from_secs(20)
            );
        }
    }

    #[tokio::test]
    async fn recording_or_loading_rejects_settings_without_queueing() {
        let (pipeline, mut receiver) = PipelineSender::new();
        for phase in [LOADING, STARTING, RECORDING, BUSY, DELIVERING] {
            pipeline.gate.store(phase, Ordering::Release);
            assert!(pipeline
                .save_settings(Settings::default(), 0)
                .await
                .is_err());
            assert!(receiver.try_recv().is_err());
        }
    }

    #[test]
    fn a_recording_that_won_the_settings_race_keeps_its_cancel_command() {
        let (pipeline, mut receiver) = PipelineSender::new();
        assert!(pipeline.sender.try_send(PipelineCommand::Cancel).is_ok());
        let mut coordinator = Coordinator {
            engine: EngineState::Ready,
            ..Coordinator::default()
        };
        assert!(matches!(coordinator.on_f8(None), Action::StartCapture(_)));
        discard_after_settings(&coordinator, &mut receiver);
        assert!(matches!(receiver.try_recv(), Ok(PipelineCommand::Cancel)));
    }

    fn hotkey(event: HotkeyEvent) -> PipelineCommand {
        PipelineCommand::Hotkey(event, None, 0, Instant::now())
    }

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
        let action = coordinator.recognized(id, generation, "a".into(), "a".into());
        assert_eq!(action, Action::Deliver(id));
        assert!(!escape_wanted(&coordinator.session));
        coordinator.delivery_done(id);
        assert!(!escape_wanted(&coordinator.session));
    }

    #[test]
    fn only_stop_and_cancel_act_during_a_wait_and_only_while_recording() {
        let mut coordinator = Coordinator {
            engine: EngineState::Ready,
            ..Coordinator::default()
        };
        assert!(!is_urgent(
            &hotkey(HotkeyEvent::Record),
            &coordinator.session
        ));
        assert!(!is_urgent(&PipelineCommand::Cancel, &coordinator.session));
        // A stop from the lock screen never acts while idle: it would start a recording.
        assert!(!is_urgent(
            &PipelineCommand::LockStop(1),
            &coordinator.session
        ));
        let Action::StartCapture(id) = coordinator.on_f8(None) else {
            panic!("no recording")
        };
        coordinator.capture_started(id);
        assert!(matches!(coordinator.session, SessionState::Recording(_)));
        assert!(is_urgent(
            &PipelineCommand::LockStop(1),
            &coordinator.session
        ));
        for event in [
            HotkeyEvent::Record,
            HotkeyEvent::Polish,
            HotkeyEvent::Compose,
            HotkeyEvent::English,
        ] {
            assert!(is_urgent(&hotkey(event), &coordinator.session));
        }
        assert!(is_urgent(&PipelineCommand::Cancel, &coordinator.session));
        assert!(!is_urgent(
            &hotkey(HotkeyEvent::Repaste),
            &coordinator.session
        ));
        assert!(!is_urgent(
            &PipelineCommand::RetryEngine,
            &coordinator.session
        ));
        assert!(!is_urgent(
            &PipelineCommand::CopyLastResult(0),
            &coordinator.session
        ));
        // Stopping: a second stop waits (the main loop says "busy"); cancel still acts.
        assert!(matches!(coordinator.on_f8(None), Action::StopCapture(_)));
        assert!(!is_urgent(
            &hotkey(HotkeyEvent::Record),
            &coordinator.session
        ));
        assert!(!is_urgent(
            &PipelineCommand::LockStop(1),
            &coordinator.session
        ));
        assert!(is_urgent(&PipelineCommand::Cancel, &coordinator.session));
    }

    #[tokio::test]
    async fn the_stop_key_acts_while_a_slow_worker_is_still_working() {
        let (pipeline, mut receiver) = PipelineSender::new();
        let mut held = std::collections::VecDeque::new();
        let started = Instant::now();
        // A worker that takes 400 ms; the stop key comes after 30 ms.
        let slow_worker = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            "answer"
        };
        let sender = pipeline.sender.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let _ = sender.send(PipelineCommand::Cancel).await;
            let _ = sender.send(PipelineCommand::RetryEngine).await;
            let _ = sender.send(PipelineCommand::CopyLastResult(7)).await;
        });
        let mut acted_at = None;
        let answer = wait_for_worker(
            slow_worker,
            &mut receiver,
            &mut held,
            |command| match command {
                PipelineCommand::Cancel => {
                    acted_at = Some(started.elapsed());
                    None
                }
                other => Some(other),
            },
        )
        .await;
        // The worker's answer is still taken, not dropped.
        assert_eq!(answer, "answer");
        let acted_at = acted_at.expect("the cancel key was not handled during the wait");
        assert!(acted_at < Duration::from_millis(300), "{acted_at:?}");
        assert!(started.elapsed() >= Duration::from_millis(400));
        // The rest waits for the main loop, in order, and comes before newer commands.
        pipeline.sender.try_send(PipelineCommand::Cancel).unwrap();
        assert!(matches!(
            next_command(&mut held, &mut receiver).await,
            Some(PipelineCommand::RetryEngine)
        ));
        assert!(matches!(
            next_command(&mut held, &mut receiver).await,
            Some(PipelineCommand::CopyLastResult(7))
        ));
        assert!(matches!(
            next_command(&mut held, &mut receiver).await,
            Some(PipelineCommand::Cancel)
        ));
    }

    #[tokio::test]
    async fn a_closed_command_channel_does_not_end_the_wait_early() {
        let (pipeline, mut receiver) = PipelineSender::new();
        drop(pipeline);
        let mut held = std::collections::VecDeque::new();
        let answer = wait_for_worker(
            async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                1
            },
            &mut receiver,
            &mut held,
            Some,
        )
        .await;
        assert_eq!(answer, 1);
        assert!(held.is_empty());
        assert!(next_command(&mut held, &mut receiver).await.is_none());
    }

    #[tokio::test]
    async fn disconnected_settings_channel_releases_reservation() {
        let (pipeline, receiver) = PipelineSender::new();
        drop(receiver);
        pipeline.gate.store(IDLE, Ordering::Release);
        assert!(pipeline
            .save_settings(Settings::default(), 0)
            .await
            .is_err());
        assert_eq!(pipeline.gate.load(Ordering::Acquire), IDLE);
    }

    #[tokio::test]
    async fn queued_settings_request_gets_a_reply_when_discarded() {
        let (pipeline, mut receiver) = PipelineSender::new();
        let (reply, response) = oneshot::channel();
        pipeline
            .sender
            .try_send(PipelineCommand::SaveSettings(Box::default(), 0, reply))
            .unwrap();
        discard_queued(&mut receiver);
        assert!(response.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn settings_request_reserves_gate_before_worker_receives_it() {
        let (pipeline, mut receiver) = PipelineSender::new();
        pipeline.gate.store(IDLE, Ordering::Release);
        let request = pipeline.clone();
        let task = tokio::spawn(async move { request.save_settings(Settings::default(), 0).await });
        let command = receiver.recv().await.unwrap();
        assert_eq!(pipeline.gate.load(Ordering::Acquire), LOADING);
        assert!(pipeline
            .save_settings(Settings::default(), 0)
            .await
            .is_err());
        reject_settings(command);
        assert!(task.await.unwrap().is_err());
    }
}
