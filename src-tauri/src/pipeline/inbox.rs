//! The commands from the keys, the tray, the lock watcher and the settings window: their
//! queue, and what they do during a wait.

use super::cancel::CancelToken;
use super::host::App;
use crate::desktop::hotkeys::HotkeyEvent;
use crate::desktop::input::Target;
use crate::pipeline::coordinator::SessionState;
use crate::settings::Settings;
use std::collections::VecDeque;
use std::future::Future;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};

/// The keys that start a recording. The one that starts it decides what is done with the
/// words; any of them stops it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordKey {
    Plain,
    Polish,
    Compose,
    English,
}

impl RecordKey {
    pub(super) fn of(event: HotkeyEvent) -> Option<Self> {
        match event {
            HotkeyEvent::Record => Some(Self::Plain),
            HotkeyEvent::Polish => Some(Self::Polish),
            HotkeyEvent::Compose => Some(Self::Compose),
            HotkeyEvent::English => Some(Self::English),
            HotkeyEvent::Repaste | HotkeyEvent::Cancel => None,
        }
    }
}

pub(crate) struct KeyPress {
    pub(super) key: RecordKey,
    /// The window to type into.
    pub(super) target: Option<Target>,
    pub(super) cancel: CancelToken,
    pub(super) at: Instant,
}

pub(crate) enum Command {
    /// Starts a recording, or stops the one in progress.
    Record(KeyPress),
    Repaste {
        target: Option<Target>,
        cancel: CancelToken,
    },
    CopyLastResult(CancelToken),
    Cancel,
    /// From the lock screen and wake-up watcher: stop the recording in progress, if any
    /// when it is handled. It never starts one (review 2026-12-09, C2-01/A2-01). It names
    /// the session it was for: a later session is not stopped.
    LockStop(u64),
    RetryEngine,
    ReloadEngine,
    SaveSettings {
        settings: Box<Settings>,
        revision: u64,
        reply: oneshot::Sender<Result<Settings, String>>,
    },
}

impl Command {
    /// Drops the command. A settings change is told that nothing was saved.
    pub(super) fn refuse(self) {
        if let Self::SaveSettings { reply, .. } = self {
            let _ = reply.send(Err("処理中です。設定は変更していません".into()));
        }
    }

    /// Whether it must act during a wait for the worker in a recording (R-02): the stop
    /// keys while recording, and the cancel key while recording or stopping. Everything
    /// else waits for the main loop, which takes it right after the wait.
    pub(super) fn is_urgent(&self, session: &SessionState) -> bool {
        match self {
            Self::Record(_) | Self::LockStop(_) => matches!(session, SessionState::Recording(_)),
            Self::Cancel => matches!(
                session,
                SessionState::Recording(_) | SessionState::StoppingCapture(_)
            ),
            _ => false,
        }
    }
}

/// Why a wait ended before its work did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Interrupted {
    Cancelled,
    /// Nobody can send commands any more: the pipeline ends.
    Disconnected,
}

pub(super) struct Inbox {
    arrivals: mpsc::Receiver<Command>,
    /// Commands that came during a wait and wait for the main loop, in order.
    held: VecDeque<Command>,
}

impl Inbox {
    pub(super) fn new(arrivals: mpsc::Receiver<Command>) -> Self {
        Self {
            arrivals,
            held: VecDeque::new(),
        }
    }

    /// The next command for the main loop: those held during a wait come first.
    pub(super) async fn next(&mut self) -> Option<Command> {
        match self.held.pop_front() {
            Some(command) => Some(command),
            None => self.arrivals.recv().await,
        }
    }

    /// The next command to arrive, past those held.
    pub(super) async fn arrival(&mut self) -> Option<Command> {
        self.arrivals.recv().await
    }

    pub(super) fn hold(&mut self, command: Command) {
        self.held.push_back(command);
    }

    /// Ahead of everything held and queued.
    pub(super) fn hold_first(&mut self, command: Command) {
        self.held.push_front(command);
    }

    pub(super) fn nothing_held(&self) -> bool {
        self.held.is_empty()
    }

    /// Drops what is still queued: keys pressed while the app was busy.
    pub(super) fn discard(&mut self) {
        while let Ok(command) = self.arrivals.try_recv() {
            command.refuse();
        }
    }

    /// The same, but a re-paste or copy of the last result is kept for the main loop.
    pub(super) fn discard_but_last_result(&mut self) {
        while let Ok(command) = self.arrivals.try_recv() {
            match command {
                Command::Repaste { .. } | Command::CopyLastResult(_) => self.hold(command),
                command => command.refuse(),
            }
        }
    }

    /// Awaits the worker during a recording (recognition while speaking) while the stop and
    /// cancel keys keep working: `urgent` acts on them at once, so the microphone stops when
    /// the user asks, not when the worker answers (R-02). The worker's answer is still
    /// awaited, never dropped: an abandoned request would leave its reply in the pipe for the
    /// next one. Commands `urgent` hands back are held for the main loop.
    pub(super) async fn while_working<T>(
        &mut self,
        work: impl Future<Output = T>,
        mut urgent: impl FnMut(Command) -> Option<Command>,
    ) -> T {
        tokio::pin!(work);
        let mut open = true;
        loop {
            tokio::select! {
                biased;
                result = &mut work => return result,
                command = self.arrivals.recv(), if open => match command {
                    Some(command) => self.held.extend(urgent(command)),
                    // The main loop sees the closed channel after the wait.
                    None => open = false,
                },
            }
        }
    }

    /// Awaits `work` after the recording has stopped, when only a cancel does anything
    /// (`busy_answer`).
    pub(super) async fn unless_cancelled<T>(
        &mut self,
        app: &App,
        busy: &'static str,
        work: impl Future<Output = T>,
    ) -> Result<T, Interrupted> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                result = &mut work => return Ok(result),
                command = self.arrivals.recv() => busy_answer(app, busy, command)?,
            }
        }
    }
}

/// What a command does once the recording has stopped: a cancel (or the closed channel)
/// ends the wait, and anything else is answered with `busy`.
pub(super) fn busy_answer(
    app: &App,
    busy: &'static str,
    command: Option<Command>,
) -> Result<(), Interrupted> {
    match command {
        Some(Command::Cancel) => Err(Interrupted::Cancelled),
        // Already stopped: the result is only copied (keep_after_lock).
        Some(Command::LockStop(_)) => Ok(()),
        Some(command) => {
            command.refuse();
            app.notice(busy);
            Ok(())
        }
        None => Err(Interrupted::Disconnected),
    }
}

#[cfg(test)]
mod tests {
    use super::super::cancel::Cancellation;
    use super::*;
    use crate::pipeline::coordinator::{Action, Coordinator, EngineState};
    use std::time::Duration;

    fn record(key: RecordKey) -> Command {
        Command::Record(KeyPress {
            key,
            target: None,
            cancel: Cancellation::default().token(),
            at: Instant::now(),
        })
    }

    #[test]
    fn only_stop_and_cancel_act_during_a_wait_and_only_while_recording() {
        let mut coordinator = Coordinator {
            engine: EngineState::Ready,
            ..Coordinator::default()
        };
        assert!(!record(RecordKey::Plain).is_urgent(&coordinator.session));
        assert!(!Command::Cancel.is_urgent(&coordinator.session));
        // A stop from the lock screen never acts while idle: it would start a recording.
        assert!(!Command::LockStop(1).is_urgent(&coordinator.session));
        let Action::StartCapture(id) = coordinator.on_f8(None) else {
            panic!("no recording")
        };
        coordinator.capture_started(id);
        assert!(matches!(coordinator.session, SessionState::Recording(_)));
        assert!(Command::LockStop(1).is_urgent(&coordinator.session));
        for key in [
            RecordKey::Plain,
            RecordKey::Polish,
            RecordKey::Compose,
            RecordKey::English,
        ] {
            assert!(record(key).is_urgent(&coordinator.session));
        }
        assert!(Command::Cancel.is_urgent(&coordinator.session));
        let token = Cancellation::default().token();
        let repaste = Command::Repaste {
            target: None,
            cancel: token.clone(),
        };
        assert!(!repaste.is_urgent(&coordinator.session));
        assert!(!Command::RetryEngine.is_urgent(&coordinator.session));
        assert!(!Command::CopyLastResult(token).is_urgent(&coordinator.session));
        // Stopping: a second stop waits (the main loop says "busy"); cancel still acts.
        assert!(matches!(coordinator.on_f8(None), Action::StopCapture(_)));
        assert!(!record(RecordKey::Plain).is_urgent(&coordinator.session));
        assert!(!Command::LockStop(1).is_urgent(&coordinator.session));
        assert!(Command::Cancel.is_urgent(&coordinator.session));
    }

    #[tokio::test]
    async fn the_stop_key_acts_while_a_slow_worker_is_still_working() {
        let (sender, receiver) = mpsc::channel(4);
        let mut inbox = Inbox::new(receiver);
        let started = Instant::now();
        // A worker that takes 400 ms; the stop key comes after 30 ms.
        let slow_worker = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            "answer"
        };
        let keys = sender.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let _ = keys.send(Command::Cancel).await;
            let _ = keys.send(Command::RetryEngine).await;
            let _ = keys.send(Command::LockStop(7)).await;
        });
        let mut acted_at = None;
        let answer = inbox
            .while_working(slow_worker, |command| match command {
                Command::Cancel => {
                    acted_at = Some(started.elapsed());
                    None
                }
                other => Some(other),
            })
            .await;
        // The worker's answer is still taken, not dropped.
        assert_eq!(answer, "answer");
        let acted_at = acted_at.expect("the cancel key was not handled during the wait");
        assert!(acted_at < Duration::from_millis(300), "{acted_at:?}");
        assert!(started.elapsed() >= Duration::from_millis(400));
        // The rest waits for the main loop, in order, and comes before newer commands.
        sender.try_send(Command::Cancel).unwrap();
        assert!(matches!(inbox.next().await, Some(Command::RetryEngine)));
        assert!(matches!(inbox.next().await, Some(Command::LockStop(7))));
        assert!(matches!(inbox.next().await, Some(Command::Cancel)));
    }

    #[tokio::test]
    async fn a_closed_command_channel_does_not_end_the_wait_early() {
        let (sender, receiver) = mpsc::channel(4);
        drop(sender);
        let mut inbox = Inbox::new(receiver);
        let work = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            1
        };
        assert_eq!(inbox.while_working(work, Some).await, 1);
        assert!(inbox.nothing_held());
        assert!(inbox.next().await.is_none());
    }

    #[tokio::test]
    async fn queued_settings_request_gets_a_reply_when_discarded() {
        let (sender, receiver) = mpsc::channel(4);
        let mut inbox = Inbox::new(receiver);
        let (reply, response) = oneshot::channel();
        let save = Command::SaveSettings {
            settings: Box::default(),
            revision: 0,
            reply,
        };
        assert!(sender.try_send(save).is_ok());
        inbox.discard();
        assert!(response.await.unwrap().is_err());
    }
}
