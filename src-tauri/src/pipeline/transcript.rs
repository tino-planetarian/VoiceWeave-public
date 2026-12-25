//! The recognized words made into the text that goes in: spelled, punctuated (by the rules
//! and, when chosen, the local AI) and split into paragraphs, with what was done counted in
//! the diagnostics.

use super::desk::Desk;
use super::options::Options;
use super::recording::{Mode, Recording};
use super::{local_ai, text};
use crate::clock::elapsed_ms;
use crate::polish::PolishResult;
use crate::settings::PunctuationSettings;
use std::time::{Duration, Instant};

/// How often the wait for the local AI looks for a cancel.
const POLL: Duration = Duration::from_millis(20);

impl Desk {
    /// The recognized words as they go in without an AI's draft: spelled, punctuated and
    /// split into paragraphs.
    pub(super) async fn transcript(
        &mut self,
        raw: &str,
        recording: &Recording,
        punctuation: Option<PunctuationSettings>,
    ) -> String {
        let options = &recording.options;
        let english = recording.mode.is_english();
        // Before any punctuation: where the user's spaced terms were said.
        let (spoken, applied) = text::spell(raw, options, english);
        self.note(|report| applied.note(report));
        if english {
            return spoken;
        }
        // The local AI (opt-in) runs once on the whole text (2026-12-13: asking per part held
        // up recognition while speaking, and judged without context): the rules, the model on
        // stretches still unmarked, then the model's judging of the commas after plain endings
        // (`punctuation::punctuate`). Only marks ever change.
        let marked = match punctuation {
            Some(punctuation) => {
                self.punctuate_with_ai(punctuation, spoken.clone(), recording)
                    .await
            }
            None => spoken.clone(),
        };
        let text = text::punctuate(&marked, &spoken, options);
        if matches!(recording.mode, Mode::Plain) {
            self.split(text, options)
        } else {
            text
        }
    }

    /// Splits a long transcript into paragraphs before topic words (option); only blank lines
    /// are added.
    pub(super) fn split(&mut self, text: String, options: &Options) -> String {
        if !options.paragraphs {
            return text;
        }
        let (split, breaks) = crate::text::postprocess::paragraphs(&text);
        self.note(|report| report.paragraph_breaks = Some(breaks));
        split
    }

    /// The local AI's punctuation of a recognized text (`punctuation::punctuate`), counted
    /// in the diagnostics. Esc does not wait for it: the cancel is taken by the caller, before
    /// the text becomes the last result (review 2026-12-10, A3-04), and stops the model
    /// (2026-12-14, C4-06). The text as it was when it fails or is cancelled.
    pub(super) async fn punctuate_with_ai(
        &mut self,
        punctuation: PunctuationSettings,
        text: String,
        recording: &Recording,
    ) -> String {
        let started = Instant::now();
        let job = local_ai::punctuate(
            &recording.options.ollama,
            punctuation.model,
            text.clone(),
            recording.cancel.clone(),
        );
        while !job.is_finished() && !recording.cancel.cancelled() {
            tokio::time::sleep(POLL).await;
        }
        let answer = if job.is_finished() {
            job.join().ok()
        } else {
            None
        };
        let calls = answer.as_ref().map(|(_, calls, _)| *calls);
        let unused = calls.is_some_and(|calls| calls.asked == 0 && calls.skipped == 0);
        self.note(|report| {
            if !unused {
                report.timings.punctuation_ms = Some(elapsed_ms(started));
            }
            report.punctuation = match calls {
                None => Some(PolishResult::Cancelled),
                Some(_) if unused => None,
                Some(calls) if calls.asked == 0 => Some(PolishResult::Timeout),
                Some(calls) if calls.used > 0 => Some(PolishResult::Drafted),
                Some(calls) if calls.late > 0 => Some(PolishResult::Timeout),
                Some(calls) if calls.changed > 0 => Some(PolishResult::Changed),
                Some(_) => Some(PolishResult::BadResponse),
            };
            report.punctuation_calls = calls;
            report.punctuation_steps = answer.as_ref().map(|(_, _, steps)| *steps);
        });
        answer.map_or(text, |(text, _, _)| text)
    }
}
