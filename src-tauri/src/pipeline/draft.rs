//! Asking an AI for a draft: the local model, a cloud service (with the other one as its
//! backup), or both to compare. Blocking: run off the async runtime.

use super::cancel::CancelToken;
use crate::cloud::{CloudError, Provider, Timed};
use crate::diagnostics::CloudDraft;
use crate::ollama::OllamaError;
use crate::polish::{self, Context, PolishResult};
use crate::settings::PolishSettings;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// Time allowed for a cloud draft. Cloud models answer in seconds; this only bounds a
/// stalled connection.
const CLOUD_TIMEOUT: Duration = Duration::from_secs(60);

/// Why no draft came back, from the local model or a cloud service.
#[derive(Clone, Copy)]
pub(super) enum DraftError {
    Local(OllamaError),
    Cloud(CloudError),
}

impl DraftError {
    pub(super) fn notice(self) -> &'static str {
        match self {
            Self::Local(error) => error.notice(),
            Self::Cloud(error) => error.notice(),
        }
    }

    /// The nearest diagnostics category.
    pub(super) fn result(self) -> PolishResult {
        use {CloudError as C, OllamaError as P};
        match self {
            Self::Local(error) => error.into(),
            Self::Cloud(error) => match error {
                C::Unreachable => P::Unreachable,
                C::Timeout | C::Late => P::Timeout,
                C::BadResponse => P::BadResponse,
                C::Empty => P::Empty,
                C::NoKey | C::Unauthorized | C::Limited | C::Rejected | C::ModelGone => P::Rejected,
            }
            .into(),
        }
    }
}

/// Writes the draft with the model the settings choose. "compare" asks both cloud services
/// at once and gives both drafts with their times, for choosing between them.
/// Also returns each cloud draft's service, model and time for the diagnostics.
/// After a cancel no further service is asked (R-08); a request already sent cannot be taken
/// back.
pub(super) fn write_draft(
    polish: &PolishSettings,
    original: &str,
    context: &Context,
    cancel: &CancelToken,
) -> (Result<String, DraftError>, Vec<CloudDraft>) {
    let mut reports = Vec::new();
    let draft = if cancel.cancelled() {
        // Before anything was sent.
        Err(DraftError::Local(OllamaError::Empty))
    } else {
        ask(polish, original, context, cancel, &mut reports)
    };
    // A composed text stands alone: the spoken request is not pasted below it.
    let with_original = polish.append_original && !context.compose;
    let draft = draft.map(|draft| polish::compose(&draft, original, with_original));
    (draft, reports)
}

fn ask(
    polish: &PolishSettings,
    original: &str,
    context: &Context,
    cancel: &CancelToken,
    reports: &mut Vec<CloudDraft>,
) -> Result<String, DraftError> {
    let prompt = Prompt {
        system: polish::system_prompt_for(context),
        user: polish::user_message(original, context),
    };
    match (polish.provider.as_str(), Provider::parse(&polish.provider)) {
        ("compare", _) => compare(prompt, cancel, reports),
        (_, Some(chosen @ (Provider::OpenAi | Provider::Anthropic))) => {
            let other = match chosen {
                Provider::Anthropic => Provider::OpenAi,
                _ => Provider::Anthropic,
            };
            let backup = (polish.fallback && crate::cloud::has_key(other)).then_some(other);
            race(
                with_model(chosen),
                backup.map(with_model),
                fallback_after(original),
                cancel,
                reports,
                move |provider, model| prompt.ask(provider, &model),
            )
            .result
            .map(|text| polish::cleanup(&text))
            .map_err(DraftError::Cloud)
        }
        _ => polish::polish(
            &polish.endpoint,
            &polish.model,
            original,
            context,
            polish::polish_timeout(original),
        )
        .map_err(DraftError::Local),
    }
}

/// What a cloud service is asked.
#[derive(Clone)]
struct Prompt {
    system: &'static str,
    user: String,
}

impl Prompt {
    fn ask(&self, provider: Provider, model: &str) -> Timed {
        crate::cloud::timed(provider, model, self.system, &self.user, CLOUD_TIMEOUT)
    }
}

fn with_model(provider: Provider) -> (Provider, String) {
    let model = match provider {
        Provider::OpenAi => crate::cloud::OPENAI_MODEL,
        Provider::Anthropic => crate::cloud::ANTHROPIC_MODEL,
        Provider::Groq => unreachable!("Groq only recognizes speech"),
    };
    (provider, model.to_owned())
}

/// Both services at once, each draft under its name and time.
fn compare(
    prompt: Prompt,
    cancel: &CancelToken,
    reports: &mut Vec<CloudDraft>,
) -> Result<String, DraftError> {
    let jobs = [Provider::OpenAi, Provider::Anthropic].map(|provider| {
        let (provider, model) = with_model(provider);
        let (prompt, cancel) = (prompt.clone(), cancel.clone());
        // Asked again right before it leaves (C3-04).
        std::thread::spawn(move || (!cancel.cancelled()).then(|| prompt.ask(provider, &model)))
    });
    let drafts: Vec<Timed> = jobs
        .into_iter()
        .filter_map(|job| job.join().ok().flatten())
        .collect();
    if drafts.is_empty() && cancel.cancelled() {
        return Err(DraftError::Local(OllamaError::Empty));
    }
    reports.extend(drafts.iter().map(|draft| CloudDraft::of(draft, false)));
    if drafts.iter().all(|draft| draft.result.is_err()) {
        if let Some(error) = drafts.first().and_then(|draft| draft.result.clone().err()) {
            return Err(DraftError::Cloud(error));
        }
    }
    let told: Vec<String> = drafts
        .iter()
        .map(|draft| {
            let body = match &draft.result {
                Ok(text) => polish::cleanup(text),
                Err(error) => format!("（失敗: {}）", error.status()),
            };
            format!(
                "【{} {}（{:.1}秒）】\n{body}",
                draft.provider.label(),
                draft.model,
                draft.seconds
            )
        })
        .collect();
    Ok(told.join("\n\n"))
}

/// How long to wait for the chosen cloud service before also asking the other one: 6 s,
/// plus 1 s for each 175 characters of transcript (GPT-6 Luna usually took 4–5 s for 700
/// characters, now and then 8–12 s, once 31 s; 2026-10-13).
fn fallback_after(original: &str) -> Duration {
    let chars = original.chars().count() as u64;
    Duration::from_secs(6 + chars / 175).min(Duration::from_secs(20))
}

/// The chosen service's draft; if it has not answered within `after` and a backup is
/// given, the backup is asked too and the first successful answer is used (the other one
/// is left to finish on its own). A chosen service that no longer has the model answers at
/// once; the backup is asked then too. Reports the drafts that answered before the return.
fn race(
    chosen: (Provider, String),
    backup: Option<(Provider, String)>,
    after: Duration,
    cancel: &CancelToken,
    reports: &mut Vec<CloudDraft>,
    request: impl Fn(Provider, String) -> Timed + Send + Sync + 'static,
) -> Timed {
    let request = Arc::new(request);
    // None: not sent, the user cancelled before it left (C3-04).
    let (sender, receiver) = mpsc::channel::<(bool, Option<Timed>)>();
    let ask = |(provider, model): (Provider, String), fallback: bool| {
        let sender = sender.clone();
        let request = request.clone();
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            let draft = (!cancel.cancelled()).then(|| request(provider, model));
            let _ = sender.send((fallback, draft));
        });
    };
    let (chosen_provider, chosen_model) = (chosen.0, chosen.1.clone());
    ask(chosen, false);
    let mut answers: Vec<(bool, Timed)> = Vec::new();
    let mut waiting = 1;
    match receiver.recv_timeout(after) {
        Ok((fallback, draft)) => {
            waiting -= 1;
            let gone = draft
                .as_ref()
                .is_some_and(|draft| matches!(draft.result, Err(CloudError::ModelGone)));
            answers.extend(draft.map(|draft| (fallback, draft)));
            if let Some(backup) = backup.filter(|_| gone && !cancel.cancelled()) {
                ask(backup, true);
                waiting += 1;
            }
        }
        Err(_) => {
            // After a cancel nobody wants the draft: do not send the text to a second
            // service (it would cost money and the result is thrown away).
            if let Some(backup) = backup.filter(|_| !cancel.cancelled()) {
                ask(backup, true);
                waiting += 1;
            }
        }
    }
    drop(sender);
    // Wait until one answer succeeds or every asked service has answered.
    while waiting > 0 && !answers.iter().any(|(_, draft)| draft.result.is_ok()) {
        match receiver.recv() {
            Ok((fallback, draft)) => {
                waiting -= 1;
                answers.extend(draft.map(|draft| (fallback, draft)));
            }
            Err(_) => break,
        }
    }
    for (fallback, draft) in &answers {
        reports.push(CloudDraft::of(draft, *fallback));
    }
    // Without a draft, a model that is gone is what the user can act on (update the app).
    let told = answers
        .iter()
        .position(|(_, draft)| draft.result.is_ok())
        .or_else(|| {
            answers
                .iter()
                .position(|(_, draft)| matches!(draft.result, Err(CloudError::ModelGone)))
        });
    match told {
        Some(index) => answers.swap_remove(index).1,
        None => answers.pop().map(|(_, draft)| draft).unwrap_or(Timed {
            provider: chosen_provider,
            model: chosen_model,
            seconds: 0.0,
            result: Err(CloudError::BadResponse),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::cancel::Cancellation;
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A fake service: Luna answers after `luna_ms`, Haiku after `haiku_ms`.
    fn fake(
        luna_ms: u64,
        luna_ok: bool,
        haiku_ms: u64,
    ) -> impl Fn(Provider, String) -> Timed + Send + Sync + 'static {
        move |provider, model| {
            let (ms, ok) = match provider {
                Provider::OpenAi | Provider::Groq => (luna_ms, luna_ok),
                Provider::Anthropic => (haiku_ms, true),
            };
            std::thread::sleep(Duration::from_millis(ms));
            Timed {
                provider,
                result: if ok {
                    Ok(format!("{model}の文"))
                } else {
                    Err(CloudError::Rejected)
                },
                model,
                seconds: ms as f64 / 1000.0,
            }
        }
    }

    fn race(
        fake: impl Fn(Provider, String) -> Timed + Send + Sync + 'static,
        backup: bool,
    ) -> (Timed, Vec<CloudDraft>) {
        let mut reports = Vec::new();
        let draft = super::race(
            (Provider::OpenAi, "luna".into()),
            backup.then(|| (Provider::Anthropic, "haiku".into())),
            Duration::from_millis(100),
            &Cancellation::default().token(),
            &mut reports,
            fake,
        );
        (draft, reports)
    }

    #[test]
    fn after_a_cancel_the_other_service_is_not_asked() {
        let mut reports = Vec::new();
        // Esc right after the chosen request left.
        let cancel = Cancellation::default().token();
        let request = {
            let cancel = cancel.clone();
            let fake = fake(300, true, 10);
            move |provider, model| {
                cancel.give_up();
                fake(provider, model)
            }
        };
        let draft = super::race(
            (Provider::OpenAi, "luna".into()),
            Some((Provider::Anthropic, "haiku".into())),
            Duration::from_millis(50),
            &cancel,
            &mut reports,
            request,
        );
        // Only the chosen service was asked, although it was slower than `after`.
        assert_eq!(draft.result.unwrap(), "lunaの文");
        assert!(reports.iter().all(|report| !report.fallback));
    }

    #[test]
    fn a_request_waiting_to_leave_is_not_sent_after_a_cancel() {
        // Esc came after the draft began, before the request left (C3-04).
        let cancellation = Cancellation::default();
        let cancel = cancellation.token();
        cancellation.cancel();
        let asked = Arc::new(AtomicU64::new(0));
        let mut reports = Vec::new();
        let request = {
            let asked = asked.clone();
            let fake = fake(10, true, 10);
            move |provider, model| {
                asked.fetch_add(1, Ordering::AcqRel);
                fake(provider, model)
            }
        };
        let draft = super::race(
            (Provider::OpenAi, "luna".into()),
            Some((Provider::Anthropic, "haiku".into())),
            Duration::from_millis(20),
            &cancel,
            &mut reports,
            request,
        );
        assert_eq!(asked.load(Ordering::Acquire), 0);
        assert!(draft.result.is_err());
        assert!(reports.is_empty());
    }

    #[test]
    fn a_cancel_before_the_draft_sends_nothing() {
        // Every service, the comparison and the local AI alike (review 2026-12-09, C2-03).
        for provider in ["openai", "anthropic", "compare", "local"] {
            let polish = PolishSettings {
                provider: provider.into(),
                ..Default::default()
            };
            let cancel = Cancellation::default().token();
            cancel.give_up();
            let (draft, reports) = write_draft(&polish, "元の文", &Context::default(), &cancel);
            assert!(matches!(draft, Err(DraftError::Local(OllamaError::Empty))));
            assert!(reports.is_empty());
        }
    }

    #[test]
    fn a_prompt_answer_never_asks_the_other_service() {
        let (draft, reports) = race(fake(10, true, 10), true);
        assert_eq!(draft.result.unwrap(), "lunaの文");
        assert_eq!(reports.len(), 1);
        assert!(!reports[0].fallback);
    }

    #[test]
    fn a_slow_answer_lets_the_backup_write_the_draft() {
        let (draft, reports) = race(fake(1_000, true, 20), true);
        assert_eq!(draft.result.unwrap(), "haikuの文");
        assert!(reports.iter().any(|report| report.fallback && report.ok));
    }

    /// The chosen service answers at once that its model is gone; the other writes.
    fn gone(backup_ok: bool) -> impl Fn(Provider, String) -> Timed + Send + Sync + 'static {
        move |provider, model| Timed {
            provider,
            result: match provider {
                Provider::Anthropic if backup_ok => Ok(format!("{model}の文")),
                Provider::Anthropic => Err(CloudError::Unreachable),
                _ => Err(CloudError::ModelGone),
            },
            model,
            seconds: 0.0,
        }
    }

    #[test]
    fn a_model_that_is_gone_lets_the_backup_write_or_says_so() {
        let (draft, reports) = race(gone(true), true);
        assert_eq!(draft.result.unwrap(), "haikuの文");
        assert!(reports.iter().any(|report| report.model_gone));
        assert!(reports.iter().any(|report| report.fallback && report.ok));
        // The backup failed too, or there is none: the user hears about the model.
        for backup in [true, false] {
            let (draft, _) = race(gone(false), backup);
            assert_eq!(draft.result, Err(CloudError::ModelGone));
        }
    }

    #[test]
    fn other_quick_errors_do_not_send_the_text_to_the_other_service() {
        let (draft, reports) = race(fake(10, false, 10), true);
        assert_eq!(draft.result, Err(CloudError::Rejected));
        assert_eq!(reports.len(), 1);
    }

    #[test]
    fn the_slow_service_is_still_used_when_it_answers_first() {
        let (draft, reports) = race(fake(150, true, 1_000), true);
        assert_eq!(draft.result.unwrap(), "lunaの文");
        assert!(!reports.iter().any(|report| report.fallback && report.ok));
    }

    #[test]
    fn a_failed_slow_answer_waits_for_the_backup_and_no_backup_means_waiting() {
        let (draft, _) = race(fake(300, false, 500), true);
        assert_eq!(draft.result.unwrap(), "haikuの文");
        let (draft, reports) = race(fake(300, true, 10), false);
        assert_eq!(draft.result.unwrap(), "lunaの文");
        assert_eq!(reports.len(), 1);
    }

    #[test]
    fn the_wait_grows_with_the_transcript() {
        assert_eq!(fallback_after("短い"), Duration::from_secs(6));
        assert_eq!(fallback_after(&"あ".repeat(700)), Duration::from_secs(10));
        assert_eq!(
            fallback_after(&"あ".repeat(10_000)),
            Duration::from_secs(20)
        );
    }
}
