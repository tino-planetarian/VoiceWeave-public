//! A stopped recording on its way to the text: recognition, the words made into text, an
//! AI's draft when one was asked for, and typing it.

use super::desk::{Desk, Failure, Flow};
use super::inbox::Interrupted;
use super::recording::{Mode, Recording};
use super::run::Pipeline;
use super::streaming::StreamState;
use crate::audio::capture::CapturedAudio;
use crate::clock::elapsed_ms;
use crate::desktop::input::DeliveryOutcome;
use crate::diagnostics::{FailureCode, FailureStage, Outcome};
use crate::pipeline::coordinator::{Action, EngineState, SessionState};
use crate::settings::PunctuationSettings;
use std::time::Instant;
use uuid::Uuid;

/// The answer to a cancel during or right after the recognition.
pub(super) const CANCELLED: &str = "認識を取り消しました";

impl Pipeline {
    /// Recognizes the stopped recording and gives the user its text.
    pub(super) async fn finish(&mut self, id: Uuid, audio: CapturedAudio) -> Flow {
        let Some(mut recording) = self.recording.take() else {
            return Flow::Continue(());
        };
        let flow = self
            .finish_recording(id, &mut recording, &audio.samples)
            .await;
        self.recording = Some(recording);
        flow
    }

    async fn finish_recording(
        &mut self,
        id: Uuid,
        recording: &mut Recording,
        samples: &[f32],
    ) -> Flow {
        let cloud = recording.options.cloud;
        let Some(generation) = self.generation(cloud) else {
            self.no_recognizer(id);
            return Flow::Continue(());
        };
        let parts = recording.live.take_parts();
        // Recognition while speaking: only the part after the last cut is left. A stream that
        // gave up after recognizing some parts is not used to finish the recording (the whole
        // audio is recognized instead), but is kept for the rescue: if that fails too, its
        // parts are still copied (R-05).
        let mut used = parts.as_ref().filter(|parts| parts.usable());
        self.desk.note(|report| {
            report.stream_parts = used.map(StreamState::parts);
            report.stream_rescued = used.map(|parts| parts.rescued);
            report.stream_failure = parts
                .as_ref()
                .and_then(|parts| parts.failure)
                .map(str::to_owned);
            report.screen_terms = recording
                .options
                .screen_context
                .then(|| recording.screen.read().terms.clone());
        });
        let answer = self.recognize(id, recording, samples, &mut used).await;
        let punctuation = self.punctuation_for(recording);
        let answer = match answer {
            Ok(answer) => answer,
            Err(interrupted) => {
                self.recognition_cancelled(id, cloud).await;
                return match interrupted {
                    Interrupted::Cancelled => Flow::Continue(()),
                    Interrupted::Disconnected => Flow::Break(()),
                };
            }
        };
        let outcome = match answer {
            Ok(result) => {
                self.desk.note_recognized(&result, used);
                // The parts go in front of the remainder.
                let raw = match used {
                    Some(parts) => format!("{}{}", parts.text(), result.text),
                    None => result.text,
                };
                if recording.cancel.cancelled() {
                    self.recognition_cancelled(id, cloud).await;
                    return Flow::Continue(());
                }
                match self
                    .write(id, generation, recording, raw, punctuation)
                    .await
                {
                    Some(outcome) => outcome,
                    None => return Flow::Continue(()),
                }
            }
            // Recorded already, with the GPU's memory at the first failure.
            Err(_) => match self.recognition_failed(id, recording, parts.as_ref()).await {
                Some(outcome) => outcome,
                None => return Flow::Continue(()),
            },
        };
        self.inbox.discard();
        self.desk.overlay().hide();
        self.desk.finish(id, outcome);
        Flow::Continue(())
    }

    /// The recognizer the recording's text will belong to; None: there is none.
    fn generation(&mut self, cloud: bool) -> Option<u64> {
        match &self.desk.coordinator.session {
            SessionState::Transcribing(session) if cloud => Some(session.worker_generation),
            _ if cloud => Some(self.recognizer.slot.generation()),
            _ => Some(self.recognizer.worker()?.generation()),
        }
    }

    fn no_recognizer(&mut self, id: Uuid) {
        self.desk.coordinator.cancel();
        self.desk.coordinator.engine = EngineState::Unavailable;
        self.desk.overlay().hide();
        self.desk.follow();
        self.desk.failed(Failure::new(
            FailureStage::Worker,
            FailureCode::WorkerRemote,
        ));
        self.desk.finish(id, Outcome::Failed);
    }

    /// The local AI's punctuation for the finished recording. The reason for holding it back
    /// as the recording started is kept in the diagnostics; else the one as it ended.
    fn punctuation_for(&mut self, recording: &Recording) -> Option<PunctuationSettings> {
        let (punctuation, hold) = recording.decide_punctuation(&self.recognizer.local_ai, true);
        self.desk
            .note(|report| report.memory_hold = report.memory_hold.take().or(hold));
        punctuation.filter(|_| recording.ai_punctuation)
    }

    /// Makes the text of the recognized words and types it. None: cancelled, and the
    /// recording has ended.
    async fn write(
        &mut self,
        id: Uuid,
        generation: u64,
        recording: &Recording,
        raw: String,
        punctuation: Option<PunctuationSettings>,
    ) -> Option<Outcome> {
        let processing = Instant::now();
        let transcript = self.desk.transcript(&raw, recording, punctuation).await;
        let polish = recording
            .mode
            .polish()
            .filter(|_| !transcript.trim().is_empty());
        let mut draft = None;
        let mut text = transcript.clone();
        if let Some(polish) = polish {
            // The transcript is replaced with an AI's draft. Any failure keeps the
            // transcript; a cancel keeps it as the last result only.
            match self.polish(&transcript, polish, recording).await {
                Ok(written) => {
                    text = written.text.clone();
                    draft = Some(written);
                }
                Err(instead) => text = instead,
            }
        }
        // Esc after the recognition (while the local AI added punctuation): the text never
        // becomes the last result, as for a cancel during the recognition. During polishing,
        // the transcript stays the last result as for any cancel there, never a draft (review
        // 2026-12-10, A3-04; 2026-12-14, C4-05).
        // Read once: the text kept and the cancel follow the same answer, so a cancel
        // arriving in between never leaves a draft as the last result, for a revision or in
        // the dictionary's suggestions (review 2026-12-17, C5-10).
        let cancelled = recording.cancel.cancelled();
        if cancelled && polish.is_none() {
            self.desk.recognition_cancelled(id, CANCELLED);
            return None;
        }
        if cancelled {
            text = transcript;
        } else if let Some(draft) = draft {
            self.keep_draft(&transcript, draft, recording);
        }
        let action = self.desk.coordinator.recognized(id, generation, text);
        if cancelled {
            // The transcript stays for re-paste and copy, but nothing is entered.
            if action == Action::Deliver(id) {
                self.desk.coordinator.delivery_done(id);
            }
            self.desk.overlay().hide();
            // Before the app is idle again: a key pressed from then on counts.
            self.inbox.discard();
            self.desk.follow();
            self.desk
                .app
                .notice("整形を取り消しました。元の文は直前の結果として残しています");
            self.desk.finish(id, Outcome::Cancelled);
            return None;
        }
        Some(if action == Action::Deliver(id) {
            self.desk.enter(id, recording, processing).await
        } else if self.desk.is_idle() {
            self.desk
                .note(|report| report.timings.processing_ms = Some(elapsed_ms(processing)));
            self.desk
                .app
                .outcome_notice("声を文字にできませんでした。入力はしていません");
            Outcome::Empty
        } else {
            Outcome::Failed
        })
    }
}

impl Desk {
    /// Types the text that has just become the last result.
    async fn enter(&mut self, id: Uuid, recording: &Recording, processing: Instant) -> Outcome {
        self.delivering();
        let target = match &self.coordinator.session {
            SessionState::Delivering(session) => session.target,
            _ => None,
        };
        let text = self.coordinator.last_result.clone().unwrap_or_default();
        self.note(|report| report.timings.processing_ms = Some(elapsed_ms(processing)));
        let started = Instant::now();
        let delivered = self.deliver(text.clone(), target, &recording.cancel).await;
        // Words the user corrects there are offered for the dictionary. Not in a text the AI
        // composed, nor in English: the dictionary is for what was heard in Japanese.
        let heard = matches!(recording.mode, Mode::Plain | Mode::Polish(_));
        if let (Some(DeliveryOutcome::SentUnverified), Some(target)) = (delivered, target) {
            if recording.options.watch_corrections && heard {
                let dictionary = &recording.options.dictionary;
                self.watch.follow(&self.app, target, &text, dictionary);
            }
        }
        self.note(|report| report.timings.delivery_ms = Some(elapsed_ms(started)));
        let outcome = self.outcome_of(delivered);
        self.coordinator.delivery_done(id);
        outcome
    }
}
