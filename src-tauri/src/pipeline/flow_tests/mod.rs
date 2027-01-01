//! The main loop from key to text, with a fake app, microphone, recognizer, local AI and
//! outside services (`fake`): what the user sees and gets, and what is kept for the
//! diagnostics. Keys and the lock go through the same doors as in the app.

mod cloud;
mod corrections;
mod delivery;
mod keys;
mod polish;
mod recognition;
mod speaking;
mod text;

use super::coordinator::EngineState;
use super::draft::DraftError;
use super::fake::{Delivered, FakeApp};
use super::host::App;
use super::inbox::Command;
use super::run::serve;
use super::sender::PipelineSender;
use super::shared::Stage;
use crate::audio::recording::{CaptureService, CaptureStopReason, Take};
use crate::desktop::hotkeys::HotkeyEvent;
use crate::desktop::input::Target;
use crate::diagnostics::Outcome;
use crate::settings::Settings;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);
/// What the fake recognizer hears in every recording (worker/tests/fake_worker.py), with
/// the full stop the punctuation rules add.
const HEARD: &str = "試験の文章です。";

struct Harness {
    fake: Arc<FakeApp>,
    pipeline: PipelineSender,
    task: tokio::task::JoinHandle<()>,
    /// The part of the story that belongs to the start-up.
    began: usize,
}

impl Harness {
    async fn start() -> Self {
        Self::with(FakeApp::new(), Vec::new()).await
    }

    /// The first recordings go as `takes` says (then two seconds, stopped by the key).
    async fn with(fake: FakeApp, takes: Vec<Take>) -> Self {
        let fake = Arc::new(fake);
        let (pipeline, inbox) = PipelineSender::new();
        let app = fake.clone();
        let task = tokio::spawn(serve(
            App::Fake(fake.clone()),
            CaptureService::scripted_takes(takes, move || app.microphone_released()),
            inbox,
            pipeline.shared.clone(),
        ));
        let mut harness = Self {
            fake,
            pipeline,
            task,
            began: 0,
        };
        // Ready is said right after the phase changes.
        harness
            .wait_until("the start", |harness| {
                harness.phase() == Stage::Idle && !harness.fake.story().is_empty()
            })
            .await;
        harness.began = harness.fake.story().len();
        harness
    }

    fn phase(&self) -> Stage {
        self.pipeline.shared.stage()
    }

    async fn wait_until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(
                started.elapsed() < WAIT,
                "timed out waiting for {what}: phase {:?}, notices {:?}",
                self.phase(),
                self.fake.notices()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn wait_for(&self, phase: Stage) {
        self.wait_until(&format!("phase {phase:?}"), |harness| {
            harness.phase() == phase
        })
        .await;
    }

    async fn send(&self, command: Command) {
        self.pipeline
            .sender
            .send(command)
            .await
            .expect("pipeline is running");
    }

    fn app(&self) -> App {
        App::Fake(self.fake.clone())
    }

    /// A key with a window to type into, through the same door as the real key (review
    /// 2026-12-10, A3-06).
    fn press(&self, key: HotkeyEvent) {
        self.pipeline
            .dispatch_to(&self.app(), key, || Some(Target::fake()));
    }

    async fn press_record(&self) {
        self.press(HotkeyEvent::Record);
    }

    /// Esc, as the shortcut thread hands it on.
    fn press_esc(&self) {
        self.press(HotkeyEvent::Cancel);
    }

    /// What the lock watcher does: the lock screen is shown, then the session is stopped.
    fn lock(&self) -> bool {
        self.pipeline.set_screen_locked(true);
        self.pipeline.keep_after_lock_for(&self.app(), false)
    }

    fn unlock(&self) {
        self.pipeline.set_screen_locked(false);
    }

    async fn record(&self) {
        self.record_with(HotkeyEvent::Record).await;
    }

    async fn record_with(&self, key: HotkeyEvent) {
        self.press(key);
        self.wait_for(Stage::Recording).await;
    }

    /// One whole recording with `key`, until the app is idle again.
    async fn say(&self, key: HotkeyEvent) {
        let ended = self.ended();
        self.record_with(key).await;
        self.press(key);
        self.wait_ended(ended + 1).await;
    }

    /// How many recordings have ended, whatever came of them.
    fn ended(&self) -> usize {
        self.fake.diagnostics.snapshot().summary.attempts as usize
    }

    async fn wait_ended(&self, count: usize) {
        self.wait_until(&format!("{count} recordings to end"), |harness| {
            harness.ended() >= count
        })
        .await;
        self.wait_until("the pipeline to rest", |harness| {
            matches!(harness.phase(), Stage::Idle | Stage::Unavailable)
        })
        .await;
    }

    /// The recognizer has been asked `count` requests of `kind`.
    async fn wait_asked(&self, kind: &str, count: usize) {
        self.wait_until(&format!("{count} {kind} requests"), |harness| {
            harness.fake.asked(kind).len() >= count
        })
        .await;
    }

    /// What the user has seen and got since the app was ready (`FakeApp::story`).
    fn story(&self) -> Vec<String> {
        self.fake.story()[self.began..].to_vec()
    }

    /// Waits for the `count`th request to type or copy, and for the pipeline to be idle.
    async fn delivered(&self, count: usize) -> Vec<Delivered> {
        self.wait_until(&format!("{count} deliveries"), |harness| {
            harness.fake.delivered().len() >= count
        })
        .await;
        self.wait_for(Stage::Idle).await;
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

/// A dictionary word with the ways it is misheard.
fn entry(term: &str, aliases: &[&str]) -> crate::text::dictionary::DictionaryEntry {
    crate::text::dictionary::DictionaryEntry {
        id: term.to_owned(),
        term: term.to_owned(),
        aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        enabled: true,
        note: String::new(),
        hint: true,
        near_aliases: Vec::new(),
        near: Vec::new(),
    }
}

/// The start and the stop of a recording by hand, as the user sees them.
const RECORDING_BY_HAND: [&str; 3] = [
    "[recording",
    "> 録音中です。もう一度押すと停止します",
    "> 録音を停止しました。認識中です",
];

/// A whole recording by hand: the start and stop, then `rest`.
fn by_hand(rest: &[&str]) -> Vec<String> {
    RECORDING_BY_HAND
        .iter()
        .chain(rest)
        .map(|line| (*line).to_owned())
        .collect()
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
