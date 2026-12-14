//! The main loop from key to text, with a fake app, microphone and recognizer: a
//! recording is typed, one stopped by the lock screen is only copied, a cancelled one
//! gives nothing, a lock stop for an ended recording leaves the next one alone, Esc is
//! given back before any text is typed, and a lock right after the key never records on
//! the lock screen. Keys and the lock go through the same doors as in the app.

use super::fake::{Delivered, FakeApp};
use super::*;

const WAIT: Duration = Duration::from_secs(30);
/// What the fake recognizer hears in every recording (worker/tests/fake_worker.py), with
/// the full stop the punctuation rules add.
const HEARD: &str = "試験の文章です。";

struct Harness {
    fake: Arc<FakeApp>,
    pipeline: PipelineSender,
    task: tokio::task::JoinHandle<()>,
}

impl Harness {
    async fn start() -> Self {
        let fake = Arc::new(FakeApp::new());
        let (pipeline, receiver) = PipelineSender::new();
        let task = tokio::spawn(serve(
            App::Fake(fake.clone()),
            CaptureService::scripted(),
            receiver,
            pipeline.gate(),
            pipeline.cancellation(),
            pipeline.engine_status(),
            pipeline.session_flags(),
        ));
        let harness = Self {
            fake,
            pipeline,
            task,
        };
        harness.wait_for(IDLE).await;
        harness
    }

    fn phase(&self) -> u8 {
        self.pipeline.gate.load(Ordering::Acquire)
    }

    async fn wait_until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(
                started.elapsed() < WAIT,
                "timed out waiting for {what}: phase {}, notices {:?}",
                self.phase(),
                self.fake.notices()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn wait_for(&self, phase: u8) {
        self.wait_until(&format!("phase {phase}"), |harness| {
            harness.phase() == phase
        })
        .await;
    }

    async fn send(&self, command: PipelineCommand) {
        self.pipeline
            .sender
            .send(command)
            .await
            .expect("pipeline is running");
    }

    fn app(&self) -> App {
        App::Fake(self.fake.clone())
    }

    /// The record key with a window to type into, through the same door as the real key
    /// (review 2026-12-10, A3-06).
    async fn press_record(&self) {
        self.pipeline
            .dispatch_to(&self.app(), HotkeyEvent::Record, || Some(Target::fake()));
    }

    /// What the lock watcher does: the lock screen is shown, then the session is stopped.
    fn lock(&self) -> bool {
        self.fake.locked.store(true, Ordering::Release);
        self.pipeline.keep_after_lock_for(&self.app(), false)
    }

    fn unlock(&self) {
        self.fake.locked.store(false, Ordering::Release);
    }

    async fn record(&self) {
        self.press_record().await;
        self.wait_for(RECORDING).await;
    }

    /// Waits for the `count`th request to type or copy, and for the pipeline to be idle.
    async fn delivered(&self, count: usize) -> Vec<Delivered> {
        self.wait_until(&format!("{count} deliveries"), |harness| {
            harness.fake.delivered().len() >= count
        })
        .await;
        self.wait_for(IDLE).await;
        self.fake.delivered()
    }

    async fn finish(self) {
        drop(self.pipeline);
        tokio::time::timeout(WAIT, self.task)
            .await
            .expect("the pipeline ends when its senders are gone")
            .expect("the pipeline did not panic");
    }
}

fn typed() -> Delivered {
    Delivered {
        text: HEARD.into(),
        typed: true,
    }
}

fn copied() -> Delivered {
    Delivered {
        text: HEARD.into(),
        typed: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_is_recognized_and_typed() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Esc is taken when the recording starts and given back before the text is typed,
    // not at the next tick (review 2026-12-09, A2-04).
    assert_eq!(
        harness.fake.escape_and_delivery(),
        vec![Some(true), Some(false), None]
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_stopped_by_the_lock_screen_is_only_copied() {
    let harness = Harness::start().await;
    harness.record().await;
    assert!(harness.lock());
    assert_eq!(harness.delivered(1).await, vec![copied()]);
    // The next recording types again.
    harness.unlock();
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(2).await, vec![copied(), typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_recording_gives_nothing() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.send(PipelineCommand::Cancel).await;
    harness.wait_for(IDLE).await;
    // Esc goes back as soon as the recording is cancelled.
    assert_eq!(
        harness.fake.escape_and_delivery(),
        vec![Some(true), Some(false)]
    );
    // Still nothing after the next recording's text arrives.
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_stop_for_an_ended_recording_leaves_the_next_alone() {
    let harness = Harness::start().await;
    harness.record().await;
    let ended = harness.pipeline.session.current();
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Late, while idle: nothing starts.
    harness.send(PipelineCommand::LockStop(ended)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), IDLE);
    // Late, during the next recording: it keeps recording.
    harness.record().await;
    harness.send(PipelineCommand::LockStop(ended)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), RECORDING);
    harness.press_record().await;
    assert_eq!(harness.delivered(2).await, vec![typed(), typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_typed_when_the_screen_locks_right_after_the_key() {
    let harness = Harness::start().await;
    harness.press_record().await;
    // Before the pipeline has even started the microphone, the key has reserved the start:
    // the lock watcher stops it (review 2026-12-10, C3-01/A3-01).
    assert_ne!(harness.phase(), IDLE);
    assert!(harness.lock());
    harness.wait_for(IDLE).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(harness.phase(), IDLE);
    assert!(harness
        .fake
        .delivered()
        .iter()
        .all(|delivered| !delivered.typed));
    // Locked: the key starts nothing.
    harness.press_record().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(harness.phase(), IDLE);
    harness.unlock();
    harness.record().await;
    harness.press_record().await;
    harness
        .wait_until("a typed recording", |harness| {
            harness.fake.delivered().last() == Some(&typed())
        })
        .await;
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_up_right_after_the_key_records_nothing() {
    let harness = Harness::start().await;
    harness.press_record().await;
    // Woken from sleep (the screen is not locked) while the key is on its way: its stop
    // may come before the key, and the key then starts nothing (review 2026-12-14, A4-03).
    assert!(harness.pipeline.keep_after_lock_for(&harness.app(), true));
    harness.wait_for(IDLE).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(harness.phase(), IDLE);
    assert!(harness
        .fake
        .delivered()
        .iter()
        .all(|delivered| !delivered.typed));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_re_paste_asked_for_before_a_lock_is_not_typed_after_it() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // A re-paste taken before the lock (or a wake-up) and handled after it, as when it
    // waited for the recognizer (review 2026-12-14, C4-04).
    let generation = harness.pipeline.cancellation().load(Ordering::Acquire);
    assert!(!harness.pipeline.keep_after_lock_for(&harness.app(), true));
    harness
        .send(PipelineCommand::Hotkey(
            HotkeyEvent::Repaste,
            Some(Target::fake()),
            generation,
            Instant::now(),
        ))
        .await;
    harness
        .wait_until("the refused re-paste", |harness| {
            harness
                .fake
                .notices()
                .contains(&"再貼り付けを取り消しました".to_owned())
        })
        .await;
    assert_eq!(harness.fake.delivered().len(), 1);
    // On the lock screen the key types nothing.
    harness.lock();
    harness.pipeline.dispatch_to(
        &harness.app(),
        HotkeyEvent::Repaste,
        || Some(Target::fake()),
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(harness.fake.delivered().len(), 1);
    harness.unlock();
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_press_while_starting_does_not_begin_another_session() {
    let harness = Harness::start().await;
    let before = harness.pipeline.session.current();
    harness.press_record().await;
    harness.press_record().await;
    assert_eq!(harness.pipeline.session.current(), before + 1);
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    harness.finish().await;
}

const ESCAPE_WARNING: &str = "Escを他のアプリが使っていたため";

fn warned_about_escape(harness: &Harness) -> bool {
    harness
        .fake
        .notices()
        .iter()
        .any(|notice| notice.starts_with(ESCAPE_WARNING))
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_held_by_another_program_all_along_is_told_once_the_recording_ends() {
    let harness = Harness::start().await;
    harness.fake.escape_refused.store(true, Ordering::Release);
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Not while recording: Esc may still be taken later (review 2026-12-10, A3-02).
    assert!(!warned_about_escape(&harness));
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    assert!(warned_about_escape(&harness));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_windows_did_not_give_back_is_asked_back_again() {
    let harness = Harness::start().await;
    harness.fake.escape_kept.store(true, Ordering::Release);
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Still ours after the text: given back again each second (review 2026-12-14,
    // C4-03/A4-01), not only at the next recording.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let after = harness.fake.escape_and_delivery();
    let delivered = after.iter().position(Option::is_none).expect("delivered");
    assert!(after[delivered + 1..].contains(&Some(false)));
    harness.fake.escape_kept.store(false, Ordering::Release);
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    let settled = harness.fake.escape_and_delivery().len();
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert_eq!(harness.fake.escape_and_delivery().len(), settled);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_taken_later_in_the_recording_needs_no_warning() {
    let harness = Harness::start().await;
    harness.fake.escape_refused.store(true, Ordering::Release);
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The other program let Esc go; the retry got it.
    harness.fake.escape_refused.store(false, Ordering::Release);
    tokio::time::sleep(Duration::from_millis(100)).await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    assert!(!warned_about_escape(&harness));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_result_is_pasted_while_the_recognizer_is_prepared_again() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // A slow preparation, as after Esc during recognition.
    harness.fake.hold_prepare(true);
    harness.send(PipelineCommand::ReloadEngine).await;
    harness.wait_for(LOADING).await;
    // Recording still waits for the recognizer.
    harness
        .pipeline
        .dispatch_to(&harness.app(), HotkeyEvent::Record, || Some(Target::fake()));
    assert!(harness
        .fake
        .notices()
        .contains(&"認識エンジンを準備中です".to_owned()));
    // The last result is pasted at once, and the preparation goes on.
    harness.pipeline.dispatch_to(
        &harness.app(),
        HotkeyEvent::Repaste,
        || Some(Target::fake()),
    );
    harness
        .wait_until("the re-paste", |harness| {
            harness.fake.delivered().len() == 2
        })
        .await;
    harness.wait_for(LOADING).await;
    assert_eq!(harness.fake.delivered(), vec![typed(), typed()]);
    harness.fake.hold_prepare(false);
    harness.wait_for(IDLE).await;
    // The refused recording key left nothing behind.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), IDLE);
    assert_eq!(harness.fake.delivered().len(), 2);
    harness.finish().await;
}

fn recognizer(app: &App) -> RuntimeEngine {
    let (executable, args, cwd) = app.worker_command().expect("fake worker");
    RuntimeEngine::new(WorkerBackend {
        executable,
        args,
        cwd,
        cuda_dir: app.cuda_dir(),
        english_dir: None,
        english_before: None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_standby_recognizer_off_the_gpu_is_not_kept() {
    let fake = Arc::new(FakeApp::new());
    let app = App::Fake(fake.clone());
    let mut worker = recognizer(&app);
    let (_sender, mut hotkeys) = mpsc::channel(4);
    let mut held = std::collections::VecDeque::new();
    // The fake recognizer runs on the CPU: it is not left loaded, and not tried again.
    assert!(!restore_standby(&app, &mut worker, &mut hotkeys, &mut held).await);
    assert!(worker.handle_mut().is_none());
    assert!(held.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_during_the_standby_loading_stops_it_and_is_handled() {
    let fake = Arc::new(FakeApp::new());
    let app = App::Fake(fake.clone());
    let mut worker = recognizer(&app);
    let (sender, mut hotkeys) = mpsc::channel(4);
    let mut held = std::collections::VecDeque::new();
    fake.hold_prepare(true);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = sender
            .send(PipelineCommand::Hotkey(
                HotkeyEvent::Record,
                None,
                0,
                Instant::now(),
            ))
            .await;
    });
    let started = Instant::now();
    // Stopped, to be tried again at the next idle; the key waits for the main loop.
    assert!(restore_standby(&app, &mut worker, &mut hotkeys, &mut held).await);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(worker.handle_mut().is_none());
    assert!(matches!(
        held.front(),
        Some(PipelineCommand::Hotkey(HotkeyEvent::Record, ..))
    ));
}
