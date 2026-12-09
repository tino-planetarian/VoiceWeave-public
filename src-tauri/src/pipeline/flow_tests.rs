//! The main loop from key to text, with a fake app, microphone and recognizer: a
//! recording is typed, one stopped by the lock screen is only copied, a cancelled one
//! gives nothing, a lock stop for an ended recording leaves the next one alone, and Esc
//! is given back before any text is typed.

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

    /// The record key with a window to type into, as `dispatch` sends it.
    async fn press_record(&self) {
        if self.phase() == IDLE {
            // A new recording, as dispatch does.
            self.pipeline.session.begin();
        }
        let generation = self.pipeline.cancellation.load(Ordering::Acquire);
        self.send(PipelineCommand::Hotkey(
            HotkeyEvent::Record,
            Some(Target::fake()),
            generation,
            Instant::now(),
        ))
        .await;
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
    // What keep_after_lock does when the screen locks during a recording.
    let session = &harness.pipeline.session;
    session.keep_copy_only(STOP_LOCKED);
    harness
        .send(PipelineCommand::LockStop(session.current()))
        .await;
    assert_eq!(harness.delivered(1).await, vec![copied()]);
    // The next recording types again.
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
