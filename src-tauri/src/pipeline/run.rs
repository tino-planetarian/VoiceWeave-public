//! The main loop: one task that takes the commands and the microphone's events in turn, so
//! only one recording is ever in progress and nothing else touches the recognizer.

use super::cancel::CancelToken;
use super::compose::LastComposed;
use super::desk::{Desk, Flow};
use super::host::App;
use super::inbox::{Command, Inbox, KeyPress, RecordKey};
use super::options::{cloud_mode, Options};
use super::recognizer::Recognizer;
use super::recording::Recording;
use super::shared::{Shared, Stage};
use crate::audio::recording::CaptureService;
use crate::pipeline::coordinator::{Action, EngineState, SessionState};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(20);
/// The last part of a recording counts down on the indicator, so the automatic stop does
/// not come as a surprise.
const COUNTDOWN_SECONDS: u64 = 30;

pub(super) struct Pipeline {
    pub(super) desk: Desk,
    pub(super) inbox: Inbox,
    pub(super) recognizer: Recognizer,
    /// The recording in progress, or the last one (the screen may still be read for it).
    pub(super) recording: Option<Recording>,
    pub(super) last_composed: LastComposed,
    /// Recordings since the start, counted for the diagnostics.
    pub(super) attempt: u64,
    /// A cancelled recognition stopped the recognizer: it is prepared again once idle.
    pub(super) prepare_when_idle: bool,
    /// This PC's recognizer has run on the GPU: in the cloud mode it stands by again
    /// whenever it was stopped (Recognizer::stand_by).
    stands_by: bool,
    /// Taken when the app last became idle: an Esc that a recording already acted on is
    /// before it, so its late command stays silent, while a later cancel from the tray
    /// (after a lock while idle, too) is answered (review 2026-12-17, A5-07).
    settled: CancelToken,
    was_idle: bool,
    level_tick: bool,
    shown_left: Option<u64>,
}

/// Whatever ends the pipeline, the other threads see it as unavailable.
struct Lifetime {
    app: App,
    shared: Arc<Shared>,
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        self.shared.set_stage(Stage::Unavailable);
        // Esc is taken only while recording; a pipeline that ended early must give it
        // back, or Esc stays away from every other program (review 2026-12, G-08).
        self.app.set_escape(false);
        let status = {
            let mut status = self.shared.engine();
            status.phase = Some(EngineState::Unavailable);
            status.active_preset = None;
            status.clone()
        };
        self.app.emit("engine_status", status);
    }
}

/// Runs the pipeline with the PC's microphone.
pub(super) async fn run(app: App, inbox: Inbox, shared: Arc<Shared>) {
    let _lifetime = Lifetime {
        app: app.clone(),
        shared: shared.clone(),
    };
    match CaptureService::spawn() {
        Ok(capture) => serve(app, capture, inbox, shared).await,
        Err(_) => {
            shared.set_stage(Stage::Unavailable);
            app.notice("録音サービスを開始できませんでした");
        }
    }
}

/// The same with the app and the microphone it is given (fakes in a test).
pub(super) async fn serve(app: App, capture: CaptureService, inbox: Inbox, shared: Arc<Shared>) {
    let Ok(recognizer) = Recognizer::new(&app) else {
        app.notice("認識ワーカーが見つかりません");
        return;
    };
    let settled = shared.cancellation.token();
    let pipeline = Pipeline {
        desk: Desk::new(app, shared, capture),
        inbox,
        recognizer,
        recording: None,
        last_composed: LastComposed::default(),
        attempt: 0,
        prepare_when_idle: false,
        stands_by: false,
        settled,
        was_idle: true,
        level_tick: false,
        shown_left: None,
    };
    pipeline.run().await;
}

impl Pipeline {
    async fn run(mut self) {
        self.start_up().await;
        self.settled = self.desk.shared.cancellation.token();
        let mut ticker = tokio::time::interval(TICK);
        loop {
            self.note_idle();
            let flow = tokio::select! {
                biased;
                command = self.inbox.next() => match command {
                    Some(command) => self.on_command(command).await,
                    // Nobody can send commands any more: the app is closing.
                    None => Flow::Break(()),
                },
                _ = ticker.tick() => self.on_tick().await,
            };
            if flow.is_break() {
                break;
            }
        }
        self.desk.unavailable();
        let Self {
            desk,
            mut recognizer,
            ..
        } = self;
        // The microphone goes off before the recognizer is stopped: that can take seconds
        // (review 2026-12-25, C6-01).
        drop(desk);
        recognizer.clear().await;
    }

    async fn start_up(&mut self) {
        let app = self.desk.app.clone();
        let cloud = cloud_mode(&app);
        let ready = if !cloud {
            self.recognizer.prepare().await
        } else {
            // With an NVIDIA GPU, this PC's recognizer is loaded too, to stand in for a slow
            // cloud request at once (cloud_first). Without it, or if it cannot load, the
            // cloud still works; the PC's model loads only when the cloud is slow or fails.
            if app.gpu_memory_now().await.is_some() {
                let _ = self.recognizer.prepare().await;
                if !self.recognizer.on_gpu() {
                    self.recognizer.clear().await;
                }
            }
            Ok(())
        };
        self.desk.coordinator.engine = match ready {
            Ok(()) => EngineState::Ready,
            Err(message) => {
                app.notice(&message);
                // First run (or a removed model): the app lives in the tray, so open the
                // settings window where the model can be installed, and say so on screen.
                if message == crate::recognizer::models::ModelError::Missing.message() {
                    app.show_main_window();
                    app.flash("認識モデルが未導入です。設定画面から導入してください");
                }
                EngineState::Unavailable
            }
        };
        self.desk.publish(&self.recognizer);
        self.desk.follow();
        if cloud {
            app.notice("音声入力の準備ができました（クラウドで認識）");
        } else if self.recognizer.is_loaded() {
            app.notice("音声入力の準備ができました");
        }
    }

    fn note_idle(&mut self) {
        let idle = self.desk.is_idle();
        if idle && !self.was_idle {
            self.settled = self.desk.shared.cancellation.token();
        }
        self.was_idle = idle;
    }

    async fn on_command(&mut self, command: Command) -> Flow {
        match command {
            Command::Record(press) => self.on_key(press)?,
            // A stop from the lock screen acts only on a recording still in progress now. For
            // one that already ended (or none) nothing is done, and nothing is told to the
            // other threads: a key may have reserved the next start meanwhile.
            Command::LockStop(session) => {
                if !self.can_stop() || !self.desk.shared.session.is_current(session) {
                    return Flow::Continue(());
                }
                self.desk.stop(None, Instant::now(), None)?;
            }
            Command::Cancel => self.on_cancel()?,
            Command::Repaste { target, cancel } => {
                if self.desk.repaste(target, &cancel).await {
                    self.inbox.discard();
                }
            }
            Command::CopyLastResult(cancel) => self.desk.copy_last_result(&cancel).await,
            Command::RetryEngine => self.retry_engine().await,
            Command::ReloadEngine => self.reload_engine().await,
            Command::SaveSettings {
                settings,
                revision,
                reply,
            } => {
                let saved = self.save_settings(*settings, revision).await;
                // A recording may have won the race against the settings reservation.
                // Its queued Stop/Cancel must still run when the settings request is rejected.
                if self.desk.is_idle() {
                    self.inbox.discard();
                }
                let _ = reply.send(saved);
            }
        }
        self.desk.publish(&self.recognizer);
        self.desk.follow();
        Flow::Continue(())
    }

    /// A key that starts a recording, or stops the one in progress.
    fn on_key(&mut self, press: KeyPress) -> Flow {
        if self.can_stop() {
            return self.desk.stop(press.target, press.at, None);
        }
        let options = Options::load(&self.desk.app);
        if self.desk.is_idle() && press.key == RecordKey::English && !options.cloud {
            if let Some(reason) = self.recognizer.no_english() {
                self.desk.app.notice(reason);
                return Flow::Continue(());
            }
        }
        match self.desk.coordinator.on_f8(press.target) {
            Action::StartCapture(id) => return self.begin(id, press, options),
            Action::NeedsEngine => self.desk.app.notice("認識エンジンを準備中です"),
            _ => self.desk.app.notice("処理中です"),
        }
        Flow::Continue(())
    }

    fn can_stop(&self) -> bool {
        matches!(
            self.desk.coordinator.session,
            SessionState::StartingCapture(_) | SessionState::Recording(_)
        )
    }

    fn on_cancel(&mut self) -> Flow {
        let answer = match self.desk.coordinator.request_cancel() {
            Action::CancelCapture(id) => return self.desk.cancel_capture(id),
            Action::Busy => "入力処理中の取り消しはできません",
            _ if self.desk.is_starting() => "録音開始後に取り消します",
            // The Esc that already cancelled this recording (seen through its token while
            // waiting for the local AI or the recognizer) comes in afterwards:
            // "取り消しました" stays the last word (review 2026-12-14, A4-04).
            _ if !self.settled.cancelled() => return Flow::Continue(()),
            _ => "取り消す録音はありません",
        };
        self.desk.app.notice(answer);
        Flow::Continue(())
    }

    async fn retry_engine(&mut self) {
        if !self.desk.is_idle() {
            self.desk.app.notice("処理中です");
        } else if self.desk.coordinator.engine == EngineState::Ready {
            self.desk.app.notice("認識エンジンは利用できます");
        } else {
            self.prepare_again().await;
        }
    }

    /// Picks up a newly installed GPU runtime. A failure restores the previous engine.
    async fn reload_engine(&mut self) {
        if !self.desk.is_idle() || self.desk.coordinator.engine == EngineState::Loading {
            self.desk
                .app
                .notice("処理中のため、GPUでの再準備は後で行ってください");
        } else if !self.recognizer.on_gpu() {
            self.recognizer.find_gpu_runtime();
            self.prepare_again().await;
        }
    }

    /// Prepares the recognizer again while the last result can still be re-pasted or copied:
    /// neither needs the recognizer. Other commands are dropped. A re-paste or copy still
    /// queued when the recognizer is ready is kept for the main loop.
    async fn prepare_again(&mut self) {
        let Self {
            desk,
            inbox,
            recognizer,
            ..
        } = self;
        desk.coordinator.engine = EngineState::Loading;
        desk.follow();
        desk.publish(recognizer);
        desk.shared
            .session
            .serve_last_result_while_loading(desk.coordinator.can_repaste());
        let prepared = {
            let prepare = recognizer.prepare();
            tokio::pin!(prepare);
            let mut open = true;
            loop {
                tokio::select! {
                    biased;
                    result = &mut prepare => break result,
                    command = inbox.arrival(), if open => {
                        match command {
                            Some(Command::Repaste { target, cancel }) => {
                                desk.repaste(target, &cancel).await;
                            }
                            Some(Command::CopyLastResult(cancel)) => {
                                desk.copy_last_result(&cancel).await;
                            }
                            Some(command) => command.refuse(),
                            None => open = false,
                        }
                        desk.follow();
                    }
                }
            }
        };
        desk.shared.session.serve_last_result_while_loading(false);
        inbox.discard_but_last_result();
        match prepared {
            Ok(()) => {
                desk.coordinator.engine = EngineState::Ready;
                desk.app.notice("認識エンジンを再準備しました");
            }
            Err(message) => {
                desk.coordinator.engine = recognizer.state();
                desk.app.notice(&message);
            }
        }
    }

    async fn on_tick(&mut self) -> Flow {
        self.take_screen_words();
        // The PC was locked or woke from sleep and the queue was full: stop ahead of
        // anything queued. Whether a recording is still in progress is decided when the
        // command is handled: the capture events below can end it in this same tick
        // (review 2026-12-09, C2-01).
        if let Some(session) = self.desk.shared.session.take_lock_stop() {
            self.inbox.hold_first(Command::LockStop(session));
        }
        self.stands_by |= self.recognizer.on_gpu();
        if self.desk.is_idle() {
            self.keep_recognizer_ready().await;
        }
        self.desk.tick();
        loop {
            match self.desk.next_capture_event() {
                Ok(event) => {
                    self.on_capture_event(event).await?;
                    self.desk.publish(&self.recognizer);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return self.desk.microphone_gone(),
            }
        }
        self.show_level();
        self.recognize_while_speaking().await
    }

    /// Names seen on the screen become suggestions for the glossary.
    fn take_screen_words(&mut self) {
        let Some(read) = self
            .recording
            .as_mut()
            .and_then(|recording| recording.screen.just_read())
        else {
            return;
        };
        if self.desk.app.screen_words().saw(&read.words) {
            self.desk.app.emit("dictionary_candidates", ());
        }
    }

    /// While idle: a recognizer stopped by a cancel is prepared again by itself, and in the
    /// cloud mode one that ran on the GPU stands by again.
    async fn keep_recognizer_ready(&mut self) {
        if std::mem::take(&mut self.prepare_when_idle)
            && self.desk.coordinator.engine == EngineState::Unavailable
        {
            self.inbox.hold(Command::RetryEngine);
        }
        if self.stands_by
            && self.inbox.nothing_held()
            && self.desk.coordinator.engine == EngineState::Ready
            && !self.recognizer.is_loaded()
            && cloud_mode(&self.desk.app)
        {
            self.stands_by = self.recognizer.stand_by(&mut self.inbox).await;
            self.desk.publish(&self.recognizer);
        }
    }

    /// The indicator's level meter and countdown, at every other tick.
    fn show_level(&mut self) {
        self.level_tick = !self.level_tick;
        if !self.desk.is_recording() {
            self.shown_left = None;
        } else if self.level_tick {
            let (level, left) = self.desk.level();
            self.desk.overlay().level(level);
            // Measured by the clock that stops the recording, not the screen's own
            // (review 2026-12, N-14).
            let left = left.filter(|left| *left <= COUNTDOWN_SECONDS);
            if left != self.shown_left {
                self.desk.overlay().seconds_left(left);
                self.shown_left = left;
            }
        }
    }
}
