//! Recognition of the stopped recording: what is left after the parts recognized while
//! speaking, or all of it; on this PC or on Groq; once more when it fails; and what is done
//! when it was cancelled or gave nothing.

use super::cloud_first;
use super::desk::{Desk, Failure};
use super::finish::CANCELLED;
use super::inbox::Interrupted;
use super::recognizer::{self, Answer, Speech};
use super::recording::Recording;
use super::run::Pipeline;
use super::streaming::{StreamState, MIN_TAIL_SAMPLES};
use super::{text, RECOGNIZING};
use crate::clock::elapsed_ms;
use crate::desktop::input::DeliveryOutcome;
use crate::diagnostics::{DiagnosticModel, FailureStage, Outcome, Recovery};
use crate::pipeline::coordinator::EngineState;
use crate::recognizer::worker::TranscriptionResult;
use std::time::Instant;
use uuid::Uuid;

const CANCELLED_AND_PREPARING: &str = "認識を取り消しました。認識エンジンを準備し直しています";
const FAILED: &str = "認識に失敗しました。入力は行いません";

impl Pipeline {
    /// Recognizes what the parts in `used` do not cover. A failed recognition (a worker
    /// stalled by a full GPU, or one that crashed) loses nothing yet: the whole recording is
    /// still here. The engine is restarted (which also takes this app's local models off the
    /// GPU) and recognizes the recording once more from the start; `used` is empty then.
    pub(super) async fn recognize(
        &mut self,
        id: Uuid,
        recording: &Recording,
        samples: &[f32],
        used: &mut Option<&StreamState>,
    ) -> Result<Answer, Interrupted> {
        let options = &recording.options;
        let hints = options.hints(&recording.screen.read().terms);
        let whole = Speech {
            id,
            samples,
            hints: &hints,
            topics: &options.glossary_topics,
            english: recording.mode.is_english(),
        };
        let started = Instant::now();
        let answer = if options.cloud {
            self.recognize_in_cloud(&whole, recording).await
        } else {
            self.recognize_here(&whole, *used).await
        };
        self.desk
            .note(|report| report.timings.worker_roundtrip_ms = Some(elapsed_ms(started)));
        let Ok(Err(error)) = &answer else {
            return answer;
        };
        let mut failure = Failure::new(FailureStage::Worker, error.into());
        if options.cloud {
            self.desk.failed(failure);
            return answer;
        }
        let gpu = self.desk.app.gpu_memory_now().await;
        failure.gpu = gpu;
        self.desk.failed(failure);
        if !recognizer::retry_helps(error) {
            return answer;
        }
        self.desk.app.notice(recognizer::failure_notice(gpu));
        let started = Instant::now();
        let again = self
            .inbox
            .unless_cancelled(
                &self.desk.app,
                RECOGNIZING,
                self.recognizer.recognize(&whole, true),
            )
            .await;
        self.desk
            .note(|report| report.timings.retry_ms = Some(elapsed_ms(started)));
        if matches!(again, Ok(Ok(_))) {
            // The whole recording was recognized: no parts go in front.
            *used = None;
            let device = self.recognizer.device().map(str::to_owned);
            self.desk.note(|report| {
                report.recovery = Some(Recovery::Retried);
                report.device = device;
            });
            self.desk.app.outcome_notice("認識をやり直して成功しました");
        }
        again
    }

    /// On this PC: what is left after `used`, or everything.
    async fn recognize_here(
        &mut self,
        speech: &Speech<'_>,
        used: Option<&StreamState>,
    ) -> Result<Answer, Interrupted> {
        let (samples, context, topics) = match used {
            // Topics only for a recording recognized in one go: while speaking, the
            // earlier parts already serve as context and the second pass added time
            // without better terms (synthetic field-specific speech, 2026-10-13).
            Some(parts) => {
                let start = parts.committed_16k().min(speech.samples.len());
                (&speech.samples[start..], parts.context(), Vec::new())
            }
            None => (speech.samples, String::new(), speech.topics.to_vec()),
        };
        if used.is_some() && samples.len() < MIN_TAIL_SAMPLES {
            return Ok(Ok(TranscriptionResult {
                text: String::new(),
                timings: Default::default(),
                topic_pass: false,
                echo: Default::default(),
                replies: Default::default(),
            }));
        }
        let worker = self.recognizer.worker().expect("checked by generation()");
        worker.set_topics(topics);
        let request = async {
            if speech.english {
                worker.transcribe_english(speech.id, samples).await
            } else {
                worker
                    .transcribe_with_hints(speech.id, samples, speech.hints, &context)
                    .await
            }
        };
        self.inbox
            .unless_cancelled(&self.desk.app, RECOGNIZING, request)
            .await
    }

    /// The whole recording, after the stop, to Groq; this PC recognizes it too when the cloud
    /// is slow or fails (at once when its GPU engine is loaded): the speech is never lost to
    /// a bad connection, and a stalled request no longer holds the result (65 s for 7 s of
    /// speech, 2026-12-09).
    async fn recognize_in_cloud(
        &mut self,
        speech: &Speech<'_>,
        recording: &Recording,
    ) -> Result<Answer, Interrupted> {
        // The hints (dictionary words, registered words seen on screen) leave the PC with the
        // voice only when the user turned that on (R-04). This PC always uses them.
        let cloud_hints = if recording.options.cloud_hints {
            speech.hints.to_vec()
        } else {
            Vec::new()
        };
        let outcome = cloud_first::recognize(
            &self.desk.app,
            &mut self.recognizer,
            &mut self.inbox,
            speech,
            cloud_hints,
            &recording.cancel,
        )
        .await;
        let recognizer = &self.recognizer;
        self.desk.note(|report| {
            report.cloud_attempts = (!outcome.traces.is_empty()).then_some(outcome.traces);
            report.local_used = outcome.local_used;
            report.cloud_fallback = outcome.cloud_error;
            if let Some(model) = outcome.cloud_model {
                report.device = Some("cloud".into());
                report.cloud_model = Some(model.to_owned());
            } else if outcome.local_used == Some(true) {
                report.device = recognizer.device().map(str::to_owned);
                report.model = DiagnosticModel::from_preset(recognizer.preset());
            }
        });
        if let (Some(error), Ok(Ok(_))) = (outcome.cloud_error, &outcome.answer) {
            self.desk.app.outcome_notice(error.transcribe_notice());
        }
        outcome.answer
    }

    /// Cancelled during the recognition, or right after it. In the cloud mode the recognition
    /// already left this PC's engine in order (cloud_first stops it if its request was
    /// interrupted; review 2026-12-09, A2-02/C2-05). Here an interrupted request is never
    /// sent again: the engine is stopped, and prepared again by the main loop once idle.
    pub(super) async fn recognition_cancelled(&mut self, id: Uuid, cloud: bool) {
        if cloud {
            self.desk.recognition_cancelled(id, CANCELLED);
            return;
        }
        self.desk.coordinator.engine = EngineState::Unavailable;
        self.recognizer.clear().await;
        self.prepare_when_idle = true;
        self.desk.recognition_cancelled(id, CANCELLED_AND_PREPARING);
    }

    /// Nothing was recognized after the stop. The parts recognized while speaking are copied
    /// (never typed), so the speech is not lost; the part after the last of them is missing.
    /// None: cancelled before that, and the recording has ended.
    pub(super) async fn recognition_failed(
        &mut self,
        id: Uuid,
        recording: &Recording,
        parts: Option<&StreamState>,
    ) -> Option<Outcome> {
        let cloud = recording.options.cloud;
        let desk = &mut self.desk;
        desk.coordinator.cancel();
        // In the cloud mode, the next recording goes to the cloud again.
        desk.coordinator.engine = if cloud {
            EngineState::Ready
        } else {
            EngineState::Unavailable
        };
        self.recognizer.clear().await;
        let salvaged = parts
            .map(|parts| text::salvage(parts, &recording.options))
            .filter(|text| !text.trim().is_empty());
        let copied = match &salvaged {
            Some(text) => desk.copy(text.clone(), &recording.cancel).await,
            None => None,
        };
        let copied = matches!(copied, Some(DeliveryOutcome::CopiedOnly(_)));
        // Esc while the recognizer was stopped, or before the copy: nothing of the recording
        // is kept, and the last result stays the one before it (review 2026-12-25, C6-03).
        if recording.cancel.cancelled() && !copied {
            self.recognition_cancelled(id, cloud).await;
            return None;
        }
        // Also kept as the last result: re-paste and "copy the last result" bring it back if
        // the clipboard is changed or busy (review 2026-12, G-11).
        if salvaged.is_some() {
            desk.coordinator.last_result = salvaged;
        }
        let recovery = if copied {
            Recovery::Salvaged
        } else {
            Recovery::Lost
        };
        desk.app.outcome_notice(match recovery {
            Recovery::Salvaged => "認識に失敗しました。話している間に認識できた部分（最後の部分を除く）をクリップボードにコピーしました。Ctrl+Vで貼り付けられます",
            _ => FAILED,
        });
        desk.note(|report| report.recovery = Some(recovery));
        Some(Outcome::Failed)
    }
}

impl Desk {
    pub(super) fn note_recognized(
        &mut self,
        result: &TranscriptionResult,
        used: Option<&StreamState>,
    ) {
        self.note(|report| {
            let timings = &result.timings;
            report.timings.worker_total_ms = timings.total_ms;
            report.timings.worker_frontend_ms = timings.frontend_ms;
            report.timings.worker_decode_ms = timings.decode_ms;
            report.recognition_path = timings.path;
            report.fallback_reason = timings.fallback_reason;
            report.topic_passes =
                Some(used.map_or(0, |parts| parts.topic_passes) + usize::from(result.topic_pass));
            report.echo_checks = used.map(|parts| {
                let mut echo = parts.echo;
                echo.add(result.echo);
                echo
            });
            let mut replies = used.map(|parts| parts.replies).unwrap_or_default();
            replies.add(result.replies);
            report.reply_checks = Some(replies);
        });
    }
}
