//! Recognition while the user speaks: about once a second the audio since the last cut goes
//! to the recognizer, which is idle while recording (design: docs/STREAMING_DESIGN.md), and
//! the text so far is shown live.

use super::desk::{Desk, Flow};
use super::inbox::Inbox;
use super::options::Options;
use super::recording::Recording;
use super::run::Pipeline;
use super::streaming::{StreamState, MIN_PENDING_SECONDS};
use super::text;
use crate::diagnostics::StopDuring;
use crate::recognizer::worker::{StreamStep, Worker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Recognition while speaking waits for a local model being loaded at most this long:
/// a large model (14B) takes far longer, and the recording would miss it entirely.
const MAX_WARM_UP_WAIT: Duration = Duration::from_secs(10);
const STEP_EVERY: Duration = Duration::from_secs(1);
/// After a part was recognized: more may already be waiting.
const NEXT_PART_AFTER: Duration = Duration::from_millis(200);
/// A guess needs this much unconfirmed speech, and is never longer than the last
/// `GUESS_MAX_SECONDS` (longer audio would take the worker too long while speaking).
const GUESS_MIN_SECONDS: f32 = 0.8;
const GUESS_MAX_SECONDS: usize = 20;
/// A guess that took this long stops the guesses for the rest of the recording: the
/// GPU is too busy, and the confirmed parts and the final text come first.
const GUESS_GIVE_UP: Duration = Duration::from_millis(2_500);

/// Where the recognition while speaking of one recording stands.
pub(super) struct Live {
    /// The parts recognized so far, once the recording runs.
    stream: Option<StreamState>,
    next_step: Instant,
    /// When the next guess of the unconfirmed part may run, and whether guesses were
    /// stopped for this recording (too slow).
    next_guess: Instant,
    guesses_off: bool,
    /// The local model being loaded for this recording. Recognition while speaking waits
    /// for it: loading it next to the recognizer's work could run the GPU out of memory. A
    /// load started for an earlier recording does not hold up this one (review 2026-12-17,
    /// C5-09).
    warming: Option<(JoinHandle<()>, Instant)>,
}

impl Default for Live {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            stream: None,
            next_step: now,
            next_guess: now,
            guesses_off: false,
            warming: None,
        }
    }
}

impl Live {
    pub(super) fn wait_for(&mut self, loading: JoinHandle<()>) {
        self.warming = Some((loading, Instant::now()));
    }

    fn is_warm(&self) -> bool {
        self.warming.as_ref().is_none_or(|(loading, since)| {
            loading.is_finished() || since.elapsed() >= MAX_WARM_UP_WAIT
        })
    }

    /// The parts recognized while speaking, for finishing the recording.
    pub(super) fn take_parts(&mut self) -> Option<StreamState> {
        self.stream.take()
    }
}

/// What a step of recognition while speaking works with.
struct Listening<'a> {
    desk: &'a mut Desk,
    inbox: &'a mut Inbox,
    worker: &'a mut Worker,
    options: &'a Options,
    hints: Vec<String>,
}

impl Pipeline {
    /// One look at the audio since the last cut, when one is due.
    pub(super) async fn recognize_while_speaking(&mut self) -> Flow {
        let Some(Recording {
            mode,
            options,
            screen,
            live,
            ..
        }) = &mut self.recording
        else {
            return Flow::Continue(());
        };
        // The wait for the local AI's loading exists because a small GPU (6 GB) cannot hold
        // it and the Whisper recognizer at once; Parakeet runs on the CPU, so it never waits
        // (a cold AI model made recordings crawl).
        if !self.desk.is_recording()
            || Instant::now() < live.next_step
            || !(self.recognizer.is_parakeet() || live.is_warm())
            || mode.is_english()
            || !options.streaming
            || !self.recognizer.keeps_up_with_speech()
        {
            return Flow::Continue(());
        }
        live.next_step = Instant::now() + STEP_EVERY;
        if live.stream.is_none() {
            live.stream = self.desk.tap().map(StreamState::new);
        }
        let slow_model = self.recognizer.preset() == Some("accurate");
        let (Some(stream), Some(worker)) = (live.stream.as_mut(), self.recognizer.worker()) else {
            return Flow::Continue(());
        };
        let mut listening = Listening {
            desk: &mut self.desk,
            inbox: &mut self.inbox,
            worker,
            hints: options.hints(&screen.read().terms),
            options,
        };
        stream.pull();
        if listening.recognize_part(stream).await? {
            live.next_step = Instant::now() + NEXT_PART_AFTER;
            return Flow::Continue(());
        }
        // Not after a stop that came during the wait above.
        if listening.desk.is_recording()
            && options.live_preview
            && !live.guesses_off
            && !stream.failed
            && Instant::now() >= live.next_guess
            && stream.pending_seconds() >= GUESS_MIN_SECONDS
        {
            if let Some(quick) = listening.guess(stream).await? {
                live.next_guess =
                    Instant::now() + Duration::from_secs(if slow_model { 2 } else { 1 });
                live.guesses_off = !quick;
            }
        }
        Flow::Continue(())
    }
}

impl Listening<'_> {
    /// Recognizes the audio since the last cut up to its last finished pause. Returns
    /// whether there was such a part.
    async fn recognize_part(&mut self, stream: &mut StreamState) -> Flow<bool> {
        if stream.failed || stream.pending_seconds() < MIN_PENDING_SECONDS {
            return Flow::Continue(false);
        }
        let Some(pending) = stream.pending_16k() else {
            stream.give_up("resample");
            return Flow::Continue(false);
        };
        let context = stream.context();
        self.worker.set_topics(Vec::new());
        let request = self
            .worker
            .stream_step(Uuid::new_v4(), &pending, &self.hints, &context);
        let step = self
            .desk
            .while_speaking(self.inbox, StopDuring::Part, request)
            .await?;
        let part = match step {
            // Cancelled during the wait: nothing of it is used (review 2026-12, G-07).
            // After a stop the parts are still used, so they go on.
            _ if self.desk.is_cancelled() => None,
            Ok(step) if step.reject.is_none() => {
                if step.cut.is_some() && step.topic_pass {
                    stream.topic_passes += 1;
                }
                stream.echo.add(step.echo);
                stream.replies.add(step.replies);
                step.cut.map(|cut| (cut, step.text))
            }
            // The quick way doubted this part (too dense, repeated…). Recognize just this
            // part the careful way and go on, instead of giving up for the whole recording:
            // one doubtful part in a long recording is likely.
            Ok(StreamStep {
                cut: Some(cut),
                reject: Some(_),
                ..
            }) => {
                let request = self.worker.transcribe_with_hints(
                    Uuid::new_v4(),
                    &pending[..cut],
                    &self.hints,
                    &context,
                );
                let rescued = self
                    .desk
                    .while_speaking(self.inbox, StopDuring::Rescue, request)
                    .await?;
                match rescued {
                    Ok(result) => {
                        stream.rescued += 1;
                        stream.echo.add(result.echo);
                        stream.replies.add(result.replies);
                        Some((cut, result.text))
                    }
                    Err(_) => {
                        stream.give_up("rescue_failed");
                        None
                    }
                }
            }
            Ok(_) => {
                stream.give_up("rejected");
                None
            }
            Err(_) => {
                stream.give_up("worker_error");
                None
            }
        };
        let Some((cut, text)) = part.filter(|_| !self.desk.is_cancelled()) else {
            return Flow::Continue(false);
        };
        stream.commit(cut, text);
        if self.options.live_preview {
            self.show(stream, "");
        }
        Flow::Continue(true)
    }

    /// Live text, speed first: a guess of the part still being spoken, shown after the
    /// confirmed text and replaced as more is heard. Display only: the input never uses it.
    /// One at a time, at most once a second (every 2 s with the slower accurate model).
    /// Returns whether it was quick enough to go on with guesses; None: there was none.
    async fn guess(&mut self, stream: &StreamState) -> Flow<Option<bool>> {
        let Some(pending) = stream.pending_16k() else {
            return Flow::Continue(None);
        };
        let start = pending.len().saturating_sub(GUESS_MAX_SECONDS * 16_000);
        let context = stream.context();
        self.worker.set_topics(Vec::new());
        let started = Instant::now();
        let request = self.worker.transcribe_with_hints(
            Uuid::new_v4(),
            &pending[start..],
            &self.hints,
            &context,
        );
        let guess = self
            .desk
            .while_speaking(self.inbox, StopDuring::Guess, request)
            .await?;
        let quick = started.elapsed() < GUESS_GIVE_UP;
        self.desk.note(|report| {
            *report.tentative_previews.get_or_insert(0) += 1;
            let slowest = report.tentative_max_ms.get_or_insert(0);
            *slowest = (*slowest).max(crate::clock::elapsed_ms(started));
        });
        // A failed guess changes nothing; the parts go on as usual.
        let Ok(guess) = guess else {
            return Flow::Continue(Some(false));
        };
        // Not after a cancel that came during the wait (review 2026-12-25, A6-07).
        if !self.desk.is_cancelled() {
            self.show(stream, guess.text.trim());
        }
        Flow::Continue(Some(quick))
    }

    fn show(&self, stream: &StreamState, guess: &str) {
        let shown = |words: &str| text::shown(words, self.options);
        self.desk
            .app
            .preview_text(&shown(&stream.text()), &shown(guess));
    }
}
