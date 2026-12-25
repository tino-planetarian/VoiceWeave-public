//! The pipeline's door for the other threads: the keys, the tray, the lock watcher and the
//! settings window. Nothing here waits for the pipeline except a settings save.

use super::coordinator::EngineState;
use super::host::App;
use super::inbox::{Command, Inbox, KeyPress, RecordKey};
use super::session::StopNote;
use super::shared::{EngineStatus, Shared, Stage};
use crate::desktop::hotkeys::HotkeyEvent;
use crate::desktop::input::{self, Target};
use crate::settings::Settings;
use std::sync::Arc;
use std::time::Instant;
use tauri::AppHandle;
use tokio::sync::{mpsc, oneshot};

const BUSY: &str = "処理中です";

#[derive(Clone)]
pub struct PipelineSender {
    pub(super) sender: mpsc::Sender<Command>,
    pub(super) shared: Arc<Shared>,
}

impl PipelineSender {
    pub(super) fn new() -> (Self, Inbox) {
        let (sender, arrivals) = mpsc::channel(4);
        let shared = Arc::new(Shared::new());
        (Self { sender, shared }, Inbox::new(arrivals))
    }

    fn send(&self, command: Command) -> bool {
        self.sender.try_send(command).is_ok()
    }

    /// Re-prepare the saved model, e.g. after the GPU runtime was installed.
    pub fn reload_engine(&self) {
        self.send(Command::ReloadEngine);
    }

    pub fn status(&self) -> EngineStatus {
        let mut status = self.shared.engine().clone();
        if self.shared.stage() == Stage::Unavailable && status.phase == Some(EngineState::Ready) {
            status.phase = Some(EngineState::Unavailable);
            status.active_preset = None;
        }
        status
    }

    /// The lock screen (or another secure desktop) is shown or gone, told by its watcher at
    /// every tick.
    pub fn set_screen_locked(&self, locked: bool) {
        self.shared.set_screen_locked(locked);
    }

    pub async fn save_settings(
        &self,
        settings: Settings,
        revision: u64,
    ) -> Result<Settings, String> {
        let previous = self.shared.stage();
        if !matches!(previous, Stage::Idle | Stage::Unavailable)
            || !self.shared.advance(previous, Stage::Loading)
        {
            return Err("処理中です。音声入力が終わってから設定を保存してください".into());
        }
        let (reply, answer) = oneshot::channel();
        if !self.send(Command::SaveSettings {
            settings: Box::new(settings),
            revision,
            reply,
        }) {
            self.shared.advance(Stage::Loading, previous);
            return Err("設定要求を送れませんでした".into());
        }
        answer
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
        let at = Instant::now();
        let shared = &self.shared;
        let stage = shared.stage();
        // None: a re-paste.
        let record = RecordKey::of(event);
        // The last result is pasted while the recognizer is prepared again, e.g. after Esc
        // during recognition: pasting does not need it.
        let last_while_loading = record.is_none()
            && stage == Stage::Loading
            && shared.session.last_result_while_loading();
        let allowed = match record {
            Some(_) => matches!(stage, Stage::Idle | Stage::Starting | Stage::Recording),
            None => matches!(stage, Stage::Idle | Stage::Unavailable) || last_while_loading,
        };
        if !allowed {
            // Through notice(): F8 during start-up must be visible with settings closed.
            app.notice(match stage {
                Stage::Loading => "認識エンジンを準備中です",
                Stage::Unavailable => "認識エンジンを準備できませんでした",
                _ => BUSY,
            });
            return;
        }
        if (stage == Stage::Idle || record.is_none()) && shared.screen_locked() {
            // Nothing is recorded or typed on the lock screen (review 2026-12-09, A2-03;
            // re-paste: 2026-12-14, C4-04).
            return;
        }
        let cancel = shared.cancellation.token();
        let target = target();
        if matches!(stage, Stage::Idle | Stage::Unavailable) || last_while_loading {
            // A new session, or a re-paste of the last result: typing is allowed again.
            // Re-paste after a recording that ended copy-only (a lock, a gap) and then
            // failed must not stay copy-only (review 2026-12, G-04).
            shared.session.begin();
        }
        // A recording is starting from now on, not once the pipeline gets to it: the lock
        // watcher stops it (keep_after_lock), and a second press does not begin another
        // session meanwhile. A lock before this is caught right before the microphone
        // starts (review 2026-12-10, C3-01/A3-01).
        let reserved = stage == Stage::Idle
            && record.is_some()
            && shared.advance(Stage::Idle, Stage::Starting);
        let command = match record {
            Some(key) => Command::Record(KeyPress {
                key,
                target,
                cancel,
                at,
            }),
            None => Command::Repaste { target, cancel },
        };
        if !self.send(command) {
            if reserved {
                shared.advance(Stage::Starting, Stage::Idle);
            }
            app.notice(BUSY);
        } else if record.is_some() && stage == Stage::Recording {
            // Switch immediately so the user sees that recording has stopped.
            app.transcribing();
        }
    }

    pub fn cancel(&self, handle: &AppHandle) {
        self.cancel_from(&App::from(handle));
    }

    pub(super) fn cancel_from(&self, app: &App) {
        self.shared.cancellation.cancel();
        if self.shared.stage() == Stage::Delivering {
            app.notice("処理の取消を試みます。完了済みの操作は戻せません");
        } else if !self.send(Command::Cancel) {
            app.notice("取消要求を送れませんでした。録音中なら再試行してください");
        }
    }

    /// For the lock screen and wake-up: stop a recording and keep its words, but only on the
    /// clipboard (see `SessionFlags::copy_only`); a recognition in progress ends the same
    /// way. Nothing happens when the app is idle.
    pub fn keep_after_lock(&self, handle: &AppHandle, resumed: bool) -> bool {
        self.keep_after_lock_for(&App::from(handle), resumed)
    }

    pub(super) fn keep_after_lock_for(&self, app: &App, resumed: bool) -> bool {
        let shared = &self.shared;
        let note = if resumed {
            StopNote::Resumed
        } else {
            StopNote::Locked
        };
        let stage = shared.stage();
        match stage {
            Stage::Delivering => {
                // The text may be about to be typed: the cancellation checked right before
                // the keys are sent stops it, and the result stays on the clipboard (review
                // 2026-12, N-03). Keys already sent cannot be taken back.
                // Said with the outcome (review 2026-12-09, C2-06).
                shared.session.keep_copy_only(note);
                shared.cancellation.cancel();
                return true;
            }
            Stage::Idle | Stage::Unavailable | Stage::Loading => {
                // A re-paste or copy asked for before the lock (or the sleep) and still
                // waiting, e.g. while the recognizer is prepared again, is not typed into
                // whatever window comes back: it is cancelled (review 2026-12-14, C4-04).
                shared.cancellation.cancel();
                return false;
            }
            Stage::Starting | Stage::Recording | Stage::Busy => {}
        }
        // The result of this session is only copied, never typed: whoever unlocks the PC
        // later is not typing into whatever window comes back.
        // Said with the outcome: a notice now is not shown while the indicator is up
        // (review 2026-12, G-04).
        shared.session.keep_copy_only(note);
        if matches!(stage, Stage::Starting | Stage::Recording) {
            // A stop-only command: it also ends a wait for the worker during the recording
            // at once. When the queue is full, the pipeline stops the recording at its
            // next tick instead (review 2026-12, G-04/N-03; 2026-12-09, C2-01/A2-01).
            // What was said so far is recognized and copied.
            if !self.send(Command::LockStop(shared.session.current())) {
                shared.session.request_lock_stop();
            }
            app.transcribing();
        }
        app.notice(if resumed {
            "スリープから復帰したため、録音を止めました。入力はせず、結果はクリップボードにコピーします"
        } else {
            "画面がロックされたため、録音を止めました。入力はせず、結果はクリップボードにコピーします"
        });
        true
    }

    pub fn retry_engine(&self, handle: &AppHandle) {
        if !matches!(self.shared.stage(), Stage::Idle | Stage::Unavailable)
            || !self.send(Command::RetryEngine)
        {
            App::from(handle).notice(BUSY);
        }
    }

    pub fn copy_last_result(&self, handle: &AppHandle) {
        let stage = self.shared.stage();
        let allowed = matches!(stage, Stage::Idle | Stage::Unavailable)
            || (stage == Stage::Loading && self.shared.session.last_result_while_loading());
        if !allowed || !self.send(Command::CopyLastResult(self.shared.cancellation.token())) {
            App::from(handle).notice(BUSY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recording_or_loading_rejects_settings_without_queueing() {
        let (pipeline, mut inbox) = PipelineSender::new();
        for stage in [
            Stage::Loading,
            Stage::Starting,
            Stage::Recording,
            Stage::Busy,
            Stage::Delivering,
        ] {
            pipeline.shared.set_stage(stage);
            assert!(pipeline
                .save_settings(Settings::default(), 0)
                .await
                .is_err());
            assert_eq!(pipeline.shared.stage(), stage);
        }
        drop(pipeline);
        assert!(inbox.next().await.is_none());
    }

    #[tokio::test]
    async fn disconnected_settings_channel_releases_reservation() {
        let (pipeline, inbox) = PipelineSender::new();
        drop(inbox);
        pipeline.shared.set_stage(Stage::Idle);
        assert!(pipeline
            .save_settings(Settings::default(), 0)
            .await
            .is_err());
        assert_eq!(pipeline.shared.stage(), Stage::Idle);
    }

    #[tokio::test]
    async fn settings_request_reserves_gate_before_worker_receives_it() {
        let (pipeline, mut inbox) = PipelineSender::new();
        pipeline.shared.set_stage(Stage::Idle);
        let request = pipeline.clone();
        let task = tokio::spawn(async move { request.save_settings(Settings::default(), 0).await });
        let command = inbox.next().await.expect("the request");
        assert_eq!(pipeline.shared.stage(), Stage::Loading);
        assert!(pipeline
            .save_settings(Settings::default(), 0)
            .await
            .is_err());
        command.refuse();
        assert!(task.await.unwrap().is_err());
    }
}
