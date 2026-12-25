//! The AI's draft of a recording: polishing the words, or writing the text they ask for.

use super::draft::DraftError;
use super::inbox::Interrupted;
use super::recording::{Mode, Recording};
use super::run::Pipeline;
use super::{local_ai, text};
use crate::clock::elapsed_ms;
use crate::ollama::OllamaError;
use crate::polish::{Context, PolishResult};
use crate::settings::{PolishSettings, PunctuationSettings};
use crate::text::dictionary;
use std::time::Instant;

const POLISHING: &str = "整形中です";

/// A draft to use in place of the transcript.
pub(super) struct Draft {
    pub(super) text: String,
    /// The service that wrote it: a text the backup wrote is offered for a revision only to
    /// the backup.
    writer: String,
}

impl Recording {
    /// What the AI is told next to the words.
    fn context(&self, polish: &PolishSettings) -> Context {
        let options = &self.options;
        let screen = self.screen.read();
        let reference = match &self.mode {
            Mode::Compose(_, reference) => Some(reference.clone()),
            _ => None,
        };
        let compose = reference.is_some();
        let reference = reference.unwrap_or_default();
        Context {
            profile: polish.profile.clone(),
            terms: dictionary::terms(&options.dictionary),
            notes: dictionary::notes(&options.dictionary),
            screen: screen.terms.clone(),
            // Every provider gets the same excerpt: what the user turned on is the screen as
            // a reference, whoever wrote what it shows (decision 2026-12-19, see
            // docs/PHASE1_DESIGN.md).
            screen_text: screen.excerpt.clone(),
            glossary: options.glossary.clone(),
            compose,
            reference: reference.copied,
            previous: reference.previous,
        }
    }
}

impl Pipeline {
    /// Asks the AI for a draft of `transcript`. Err: the text to use instead.
    pub(super) async fn polish(
        &mut self,
        transcript: &str,
        polish: &PolishSettings,
        recording: &Recording,
    ) -> Result<Draft, String> {
        let app = self.desk.app.clone();
        app.polishing();
        let started = Instant::now();
        let context = recording.context(polish);
        self.desk.note(|report| {
            if context.compose {
                report.compose_reference_chars = Some(context.reference.chars().count());
                report.compose_revision = Some(!context.previous.is_empty());
            }
            report.screen_chars =
                (!context.screen_text.is_empty()).then(|| context.screen_text.chars().count());
        });
        let request = tokio::task::spawn_blocking({
            let (app, polish, cancel) = (app.clone(), polish.clone(), recording.cancel.clone());
            let original = transcript.to_owned();
            move || app.write_draft(&polish, &original, &context, &cancel)
        });
        let (draft, reports) = match self.inbox.unless_cancelled(&app, POLISHING, request).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => (Err(DraftError::Local(OllamaError::BadResponse)), Vec::new()),
            Err(Interrupted::Cancelled | Interrupted::Disconnected) => {
                // Nothing more is sent (review 2026-12-09, C2-03; 2026-12-10, C3-04).
                recording.cancel.give_up();
                (Err(DraftError::Local(OllamaError::Empty)), Vec::new())
            }
        };
        // Cancelled while the draft was being written, also with the answer already in: it is
        // not used (C2-03).
        let cancelled = recording.cancel.cancelled();
        // The chosen cloud service was slow (or its model is gone) and the other one wrote
        // the draft.
        let backup = reports
            .iter()
            .find(|draft| draft.fallback && draft.ok)
            .map(|draft| draft.service.clone());
        let model_gone = reports.iter().any(|draft| draft.model_gone);
        let local = polish.provider == "local";
        // Asked once for both uses below: it asks Ollama (review 2026-12-25, A6-07).
        let punctuation = (local || (draft.is_err() && !cancelled))
            .then(|| self.punctuation_after_draft(recording))
            .flatten();
        if let Some(punctuation) = punctuation.as_ref().filter(|_| local) {
            // The polish model pushed the punctuation model off the GPU (6 GB holds one): it
            // is loaded back now, not at the next recording.
            local_ai::warm_up(&recording.options.ollama, &punctuation.model);
        }
        self.desk.note(|report| {
            report.cloud_drafts = (!reports.is_empty()).then_some(reports);
            report.timings.polish_ms = Some(elapsed_ms(started));
            report.polish = Some(match &draft {
                _ if cancelled => PolishResult::Cancelled,
                Ok(_) => PolishResult::Drafted,
                Err(error) => error.result(),
            });
        });
        match draft {
            _ if cancelled => Err(transcript.to_owned()),
            Ok(text) => {
                if backup.is_some() {
                    app.notice(if model_gone {
                        "選んだAIのモデルを使えないため、もう一方のAIで整形しました。VoiceWeaveを新しい版に更新してください"
                    } else {
                        "選んだAIの応答が遅いため、もう一方のAIで整形しました"
                    });
                }
                Ok(Draft {
                    text,
                    writer: backup.unwrap_or_else(|| polish.provider.clone()),
                })
            }
            Err(error) => {
                app.notice(error.notice());
                Err(self.without_draft(transcript, punctuation, recording).await)
            }
        }
    }

    /// The local AI's punctuation once polishing is over, if there is memory for it.
    fn punctuation_after_draft(&self, recording: &Recording) -> Option<PunctuationSettings> {
        let options = &recording.options;
        let (punctuation, _) = options
            .punctuate
            .then(|| self.recognizer.local_ai.decide(options, false))?;
        punctuation
    }

    /// The transcript goes in instead of a failed draft; a polish recording skipped the AI
    /// punctuation, so it is added now, counted and finished like any recording: tidied,
    /// closed, paragraphs (review 2026-12-14, A4-05/C4-07).
    /// Only with the model loaded already: after a failed polish the user has waited, and a
    /// cold model adds up to 2.5 s more; the rules' marks stay then. Off for before/after
    /// comparisons (review 2026-12-17, A5-06/C5-09).
    async fn without_draft(
        &mut self,
        transcript: &str,
        punctuation: Option<PunctuationSettings>,
        recording: &Recording,
    ) -> String {
        let options = &recording.options;
        let punctuation = punctuation
            .filter(|punctuation| local_ai::is_loaded(&options.ollama, &punctuation.model));
        let text = match punctuation {
            Some(punctuation) => {
                // The punctuation counts are this model's, not the polish model's (C4-07).
                let model = punctuation.model.clone();
                self.desk.note(|report| report.local_model = Some(model));
                let marked = self
                    .desk
                    .punctuate_with_ai(punctuation, transcript.to_owned(), recording)
                    .await;
                text::punctuate(&marked, transcript, options)
            }
            None => transcript.to_owned(),
        };
        // Split into paragraphs as any recording (review 2026-12-17, A4-05).
        self.desk.split(text, options)
    }

    /// The draft is surely used: a composed text is kept for a spoken revision ("shorter")
    /// within minutes, and a polished one offers its corrections of terms as dictionary
    /// entries (in memory; the user registers each one with a button).
    pub(super) fn keep_draft(&mut self, transcript: &str, draft: Draft, recording: &Recording) {
        let options = &recording.options;
        if let Mode::Compose(_, reference) = &recording.mode {
            // New writing, not a corrected transcript.
            self.last_composed
                .remember(&draft.text, &reference.copied, &draft.writer);
            return;
        }
        let mut vocabulary = options.glossary.clone();
        vocabulary.extend(dictionary::terms(&options.dictionary));
        let found = crate::text::candidates::find(transcript, &draft.text, &vocabulary);
        if found.is_empty() {
            return;
        }
        let known: Vec<String> = options
            .dictionary
            .iter()
            .flat_map(|entry| entry.aliases.iter().cloned())
            .collect();
        let app = &self.desk.app;
        if app.candidates().add(found, &known) {
            app.emit("dictionary_candidates", ());
        }
    }
}
