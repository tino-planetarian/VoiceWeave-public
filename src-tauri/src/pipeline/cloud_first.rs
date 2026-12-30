//! Recognition in the cloud mode: the whole recording to Groq, with this PC standing in when
//! the cloud is slow or fails.

use super::cancel::CancelToken;
use super::host::App;
use super::inbox::{busy_answer, Inbox, Interrupted};
use super::recognizer::{Answer, Recognizer, Speech};
use crate::cloud::{CloudError, CloudTrace};
use crate::recognizer::worker::{TranscriptionResult, WorkerError, WorkerTimings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A local request still running when the cloud answered gets this long to end: on the GPU
/// it usually has. Left running, its reply would be read as the answer to the next
/// request, so after this the engine is stopped (it loads again when next needed).
const LOCAL_FINISH: Duration = Duration::from_millis(1_500);
/// Without a loaded GPU engine, this PC starts only when the cloud has not answered by
/// then (or failed): loading the model, or recognizing on the CPU, costs more than the
/// usual cloud answer takes.
const LOCAL_HEDGE: Duration = Duration::from_secs(3);

/// What the cloud mode's recognition gave.
pub(super) struct CloudOutcome {
    pub(super) answer: Result<Answer, Interrupted>,
    /// The Groq model whose text is used (None: this PC's text, or none).
    pub(super) cloud_model: Option<&'static str>,
    /// Why the cloud's text is not used (None: it is, or the wait was cancelled).
    pub(super) cloud_error: Option<CloudError>,
    /// Whether this PC recognized the recording too (Some), and its result was used (true).
    pub(super) local_used: Option<bool>,
    pub(super) traces: Vec<CloudTrace>,
}

/// What one side gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Text,
    /// A valid answer with no words (silence, or nothing caught).
    Empty,
    Failed,
}

impl Side {
    fn of(text: Option<&str>) -> Self {
        match text {
            Some(text) if !text.trim().is_empty() => Self::Text,
            Some(_) => Self::Empty,
            None => Self::Failed,
        }
    }
}

/// Which result the cloud mode takes, from what has come back so far (None while
/// waiting). Groq's large-v3 makes fewer errors than the PC's model, so its text wins
/// whenever it is in time. An empty answer does not win over words from the other side
/// (review 2026-12-10, C3-05): the side with words is used.
#[derive(Debug, PartialEq, Eq)]
enum RaceStep {
    Cloud,
    Local,
    /// Both failed: this PC's failure goes on (the usual failure handling).
    Failed,
    /// The cloud answered while this PC's request runs: give it LOCAL_FINISH.
    FinishLocal,
    /// The cloud failed before this PC started: start it now.
    StartLocal,
    Wait,
}

fn race_step(
    cloud: Option<Side>,
    local: Option<Side>,
    local_started: bool,
    grace_over: bool,
) -> RaceStep {
    use Side::*;
    match (cloud, local) {
        (Some(Text), Some(_)) => RaceStep::Cloud,
        (Some(Text), None) if !local_started => RaceStep::Cloud,
        (Some(Text), None) => RaceStep::FinishLocal,
        // Nothing heard in the cloud: this PC's words if it caught any. This PC is not
        // started for it; a request already running gets its moment to end.
        (Some(Empty), Some(Text)) => RaceStep::Local,
        (Some(Empty), Some(_)) => RaceStep::Cloud,
        (Some(Empty), None) if !local_started => RaceStep::Cloud,
        (Some(Empty), None) => RaceStep::FinishLocal,
        (Some(Failed), Some(Text | Empty)) => RaceStep::Local,
        (Some(Failed), Some(Failed)) => RaceStep::Failed,
        (Some(Failed), None) if !local_started => RaceStep::StartLocal,
        // This PC's words after the grace; nothing heard here waits for the cloud.
        (None, Some(Text)) if grace_over => RaceStep::Local,
        _ => RaceStep::Wait,
    }
}

type CloudAnswer = Result<(String, &'static str), CloudError>;

/// Whose words are used.
enum Winner {
    Cloud(String, &'static str),
    Local(TranscriptionResult, CloudError),
    Neither(WorkerError, CloudError),
}

/// The winner once the race has ended (`race_step` said so, or a side ran out of time).
fn winner(cloud: Option<CloudAnswer>, local: Option<Answer>) -> Winner {
    match (cloud, local) {
        // Nothing heard in the cloud, words here (C3-05).
        (Some(Ok((text, _))), Some(Ok(result)))
            if text.trim().is_empty() && !result.text.trim().is_empty() =>
        {
            Winner::Local(result, CloudError::Empty)
        }
        (Some(Ok((text, model))), _) => Winner::Cloud(text, model),
        // The cloud had not answered when this PC's words were taken after the grace:
        // late, not timed out (C3-08).
        (None, Some(Ok(result))) => Winner::Local(result, CloudError::Late),
        (Some(Err(error)), Some(Ok(result))) => Winner::Local(result, error),
        (cloud, local) => Winner::Neither(
            local.and_then(Result::err).unwrap_or(WorkerError::Timeout),
            cloud.and_then(Result::err).unwrap_or(CloudError::Timeout),
        ),
    }
}

/// Recognizes the whole recording on Groq, with this PC as the stand-in: it starts at once
/// when its GPU engine is loaded, else after LOCAL_HEDGE without an answer or as soon as the
/// cloud fails. The cloud's text is used if it comes within `cloud_grace` (or before this
/// PC's); otherwise this PC's. The cloud is never waited for past `transcribe_deadline` (a
/// request still running is left to end on its own; its answer is dropped). Esc cancels the
/// whole wait.
/// `cloud_hints`: the words that may leave the PC with the voice; this PC always uses the
/// speech's own (R-04).
pub(super) async fn recognize(
    app: &App,
    recognizer: &mut Recognizer,
    inbox: &mut Inbox,
    speech: &Speech<'_>,
    cloud_hints: Vec<String>,
    cancel: &CancelToken,
) -> CloudOutcome {
    let traces: Arc<Mutex<Vec<Arc<Mutex<CloudTrace>>>>> = Arc::default();
    let started = Instant::now();
    let begun = tokio::time::Instant::now();
    let deadline = begun + crate::cloud::transcribe_deadline(speech.samples.len());
    let grace = begun + crate::cloud::cloud_grace(speech.samples.len());
    let ready_now = recognizer.on_gpu();
    let go = tokio::sync::Notify::new();
    let local_started = AtomicBool::new(false);
    let (ended, local_running) = {
        // None: not sent, Esc came before the voice left (review 2026-12-10, C3-04).
        // The cancel itself arrives as a command below.
        let request = {
            let samples = speech.samples.to_vec();
            let english = speech.english;
            let (app, traces, cancel) = (app.clone(), traces.clone(), cancel.clone());
            tokio::task::spawn_blocking(move || {
                (!cancel.cancelled()).then(|| {
                    app.transcribe_in_cloud(&samples, &cloud_hints, english, &traces, &|| {
                        cancel.cancelled()
                    })
                })
            })
        };
        let mut skipped = false;
        tokio::pin!(request);
        let local = async {
            if !ready_now {
                tokio::select! {
                    _ = tokio::time::sleep(LOCAL_HEDGE) => {}
                    _ = go.notified() => {}
                }
            }
            local_started.store(true, Ordering::Release);
            recognizer.recognize(speech, !ready_now).await
        };
        tokio::pin!(local);
        let mut cloud: Option<CloudAnswer> = None;
        let mut mine: Option<Answer> = None;
        let mut finish_by: Option<tokio::time::Instant> = None;
        let interrupted = loop {
            let now = tokio::time::Instant::now();
            let step = race_step(
                cloud
                    .as_ref()
                    .map(|answer| Side::of(answer.as_ref().ok().map(|(text, _)| text.as_str()))),
                mine.as_ref()
                    .map(|answer| Side::of(answer.as_ref().ok().map(|result| &*result.text))),
                local_started.load(Ordering::Acquire),
                now >= grace,
            );
            match step {
                RaceStep::Cloud | RaceStep::Local | RaceStep::Failed => break None,
                RaceStep::FinishLocal => {
                    let by = *finish_by.get_or_insert(now + LOCAL_FINISH);
                    if now >= by {
                        break None;
                    }
                }
                RaceStep::StartLocal => go.notify_one(),
                RaceStep::Wait => {}
            }
            tokio::select! {
                biased;
                answer = &mut request, if cloud.is_none() && !skipped => match answer {
                    Ok(None) => skipped = true,
                    Ok(Some(answer)) => cloud = Some(answer),
                    Err(_) => cloud = Some(Err(CloudError::BadResponse)),
                },
                answer = &mut local, if mine.is_none() => mine = Some(answer),
                _ = tokio::time::sleep_until(deadline), if cloud.is_none() => {
                    cloud = Some(Err(CloudError::Timeout));
                }
                _ = tokio::time::sleep_until(grace), if cloud.is_none() && now < grace
                    && matches!(mine, Some(Ok(_))) => {}
                _ = tokio::time::sleep_until(finish_by.unwrap_or(deadline)), if finish_by.is_some() => {}
                command = inbox.arrival() => {
                    if let Err(interrupted) = busy_answer(app, super::RECOGNIZING, command) {
                        break Some(interrupted);
                    }
                }
            }
        };
        let local_running = local_started.load(Ordering::Acquire) && mine.is_none();
        let ended = match interrupted {
            Some(interrupted) => Err(interrupted),
            None => Ok(winner(cloud, mine)),
        };
        (ended, local_running)
    };
    let local_asked = local_started.load(Ordering::Acquire);
    if local_running {
        // Never leave a reply in the pipe for the next request.
        recognizer.clear().await;
    }
    let traces = finished_traces(&traces);
    let (answer, cloud_model, cloud_error, local_used) = match ended {
        Ok(Winner::Cloud(text, model)) => {
            let result = TranscriptionResult {
                text,
                timings: WorkerTimings {
                    total_ms: Some(crate::clock::elapsed_ms(started)),
                    ..Default::default()
                },
                topic_pass: false,
                echo: Default::default(),
                replies: Default::default(),
            };
            let local_used = local_asked.then_some(false);
            (Ok(Ok(result)), Some(model), None, local_used)
        }
        Ok(Winner::Local(result, error)) => (Ok(Ok(result)), None, Some(error), Some(true)),
        // Both failed: no result was used (review 2026-12-14, C4-09).
        Ok(Winner::Neither(local, error)) => (Ok(Err(local)), None, Some(error), None),
        // Nothing used: not "the cloud's result" (C4-09).
        Err(interrupted) => (Err(interrupted), None, None, None),
    };
    CloudOutcome {
        answer,
        cloud_model,
        cloud_error,
        local_used,
        traces,
    }
}

/// The requests' records as they are now; those still running are marked as left behind.
fn finished_traces(traces: &Mutex<Vec<Arc<Mutex<CloudTrace>>>>) -> Vec<CloudTrace> {
    let Ok(traces) = traces.lock() else {
        return Vec::new();
    };
    traces
        .iter()
        .filter_map(|trace| {
            let mut trace = trace.lock().ok()?;
            trace.abandon();
            Some(trace.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_wins_when_in_time_and_this_pc_stands_in_otherwise() {
        use RaceStep::*;
        let (text, empty, failed) = (Some(Side::Text), Some(Side::Empty), Some(Side::Failed));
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
}
