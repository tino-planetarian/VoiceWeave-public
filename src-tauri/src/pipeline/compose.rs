//! Drafts from the local model or a cloud service: polishing and composing.

use super::*;

/// Whether the user cancelled this recording. Set by the main loop on Esc, and also read
/// straight from the cancellation counter right before each request leaves: a request
/// that has not started is never sent after a cancel, even one waiting for its thread
/// (review 2026-12-10, C3-04). A request already sent cannot be taken back.
#[derive(Clone, Default)]
pub(super) struct Abandon {
    flag: Arc<std::sync::atomic::AtomicBool>,
    cancellation: Option<(Arc<AtomicU64>, u64)>,
}

impl Abandon {
    pub(super) fn new(cancellation: Arc<AtomicU64>, generation: u64) -> Self {
        Self {
            flag: Arc::default(),
            cancellation: Some((cancellation, generation)),
        }
    }

    #[cfg(test)]
    pub(super) fn already() -> Self {
        let abandon = Self::default();
        abandon.set();
        abandon
    }

    pub(super) fn set(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub(super) fn is_set(&self) -> bool {
        self.flag.load(Ordering::Acquire)
            || self
                .cancellation
                .as_ref()
                .is_some_and(|(counter, generation)| counter.load(Ordering::Acquire) != *generation)
    }
}

/// Why no draft came back, from the local model or a cloud service.
#[derive(Clone, Copy)]
pub(super) enum DraftError {
    Local(crate::polish::PolishError),
    Cloud(crate::cloud::CloudError),
}

impl DraftError {
    pub(super) fn notice(self) -> &'static str {
        match self {
            Self::Local(error) => error.notice(),
            Self::Cloud(error) => error.notice(),
        }
    }

    /// The nearest diagnostics category.
    pub(super) fn result(self) -> crate::polish::PolishResult {
        use crate::cloud::CloudError as C;
        use crate::polish::PolishError as P;
        match self {
            Self::Local(error) => error.into(),
            Self::Cloud(error) => match error {
                C::Unreachable => P::Unreachable,
                C::Timeout | C::Late => P::Timeout,
                C::BadResponse => P::BadResponse,
                C::Empty => P::Empty,
                C::NoKey | C::Unauthorized | C::Limited | C::Rejected => P::Rejected,
            }
            .into(),
        }
    }
}

/// Write the draft with the model the settings choose. "compare" asks both cloud
/// services at once and pastes both drafts with their times, for choosing between them.
/// Also returns each cloud draft's service, model and time for diagnostics.
/// Blocking; run off the async runtime.
/// Offer the drafting model's term corrections as dictionary entries (in memory; the
/// user registers each one with a button).
pub(super) fn suggest_entries(
    app: &App,
    original: &str,
    draft: &str,
    vocabulary: &[String],
    dictionary: &[crate::settings::DictionaryEntry],
) {
    let found = crate::candidates::find(original, draft, vocabulary);
    if found.is_empty() {
        return;
    }
    let known: Vec<String> = dictionary
        .iter()
        .flat_map(|entry| entry.aliases.iter().cloned())
        .collect();
    if app.candidates().add(found, &known) {
        app.emit("dictionary_candidates", ());
    }
}

/// Compose mode for one recording: the copied reference text and the text composed just
/// before (for a spoken revision); both may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ComposeSession {
    pub(super) reference: String,
    pub(super) previous: String,
}

/// The last composed text and its reference, in memory only, for a spoken revision.
pub(super) struct LastCompose {
    pub(super) text: String,
    pub(super) reference: String,
    /// The service it was written with ("local", "openai", ...).
    pub(super) provider: String,
    pub(super) at: Instant,
}

impl LastCompose {
    /// Offered for revision only within `REVISE_WITHIN` and with the same service: a text
    /// written by the local AI (which never leaves the PC) is never sent to an outside
    /// service after the setting changed, nor one service's text to another
    /// (review 2026-12, G-06).
    pub(super) fn revisable_with(&self, provider: &str, now: Instant) -> bool {
        self.provider == provider && now.duration_since(self.at) < REVISE_WITHIN
    }
}

pub(super) static LAST_COMPOSE: Mutex<Option<LastCompose>> = Mutex::new(None);

/// How long the last composed text stays available for a revision.
pub(super) const REVISE_WITHIN: Duration = Duration::from_secs(600);

/// A new compose recording: a freshly copied text means a new task (no previous text);
/// otherwise the text composed within `REVISE_WITHIN` is offered for revision, with the
/// reference it was written from.
/// `use_reference`: the setting to use copied text. Off, the reference kept with the last
/// text is not sent again either (review 2026-12-09, C2-02).
pub(super) fn start_compose(
    copied: Option<String>,
    provider: &str,
    use_reference: bool,
) -> ComposeSession {
    let last = LAST_COMPOSE.lock().ok().and_then(|last| {
        last.as_ref()
            .filter(|last| last.revisable_with(provider, Instant::now()))
            .map(|last| {
                let reference = if use_reference {
                    last.reference.clone()
                } else {
                    String::new()
                };
                (last.text.clone(), reference)
            })
    });
    compose_session_from(copied, last)
}

pub(super) fn compose_session_from(
    copied: Option<String>,
    last: Option<(String, String)>,
) -> ComposeSession {
    match (copied, last) {
        (Some(reference), _) => ComposeSession {
            reference,
            previous: String::new(),
        },
        (None, Some((previous, reference))) => ComposeSession {
            reference,
            previous,
        },
        (None, None) => ComposeSession::default(),
    }
}

/// Texts the local AI wrote (drafts and composed texts) in this run, newest last, in
/// memory only. They may still be on the screen when an outside service is chosen next
/// (review 2026-12-14, C4-02).
static LOCAL_DRAFTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
const LOCAL_DRAFTS_KEPT: usize = 20;
/// A sentence this long found in the screen excerpt counts as the local AI's text.
const LOCAL_DRAFT_PIECE: usize = 8;

pub(super) fn remember_local_draft(text: &str) {
    if let Ok(mut drafts) = LOCAL_DRAFTS.lock() {
        drafts.push(text.to_owned());
        let extra = drafts.len().saturating_sub(LOCAL_DRAFTS_KEPT);
        drafts.drain(..extra);
    }
}

/// The screen excerpt to send with a draft request to `provider`. An outside service gets
/// none when the excerpt holds a sentence the local AI wrote: what the local AI wrote
/// never leaves the PC, even shown on the screen (review 2026-12-14, C4-02).
pub(super) fn screen_excerpt_for(provider: &str, excerpt: &str) -> String {
    let drafts = LOCAL_DRAFTS
        .lock()
        .map(|drafts| drafts.clone())
        .unwrap_or_default();
    excerpt_without_drafts(provider, excerpt, &drafts)
}

fn excerpt_without_drafts(provider: &str, excerpt: &str, drafts: &[String]) -> String {
    let compact = |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let screen = compact(excerpt);
    let shows_a_draft = drafts.iter().any(|draft| {
        draft
            .split(['。', '\n', '！', '？', '!', '?'])
            .map(compact)
            .any(|piece| piece.chars().count() >= LOCAL_DRAFT_PIECE && screen.contains(&piece))
    });
    if provider != "local" && shows_a_draft {
        String::new()
    } else {
        excerpt.to_owned()
    }
}

pub(super) fn remember_compose(text: &str, reference: &str, provider: &str) {
    if let Ok(mut last) = LAST_COMPOSE.lock() {
        *last = Some(LastCompose {
            text: text.to_owned(),
            reference: reference.to_owned(),
            provider: provider.to_owned(),
            at: Instant::now(),
        });
    }
}

/// `abandoned` is set when the user cancelled: a request already sent cannot be taken
/// back, but no further service is asked (R-08).
pub(super) fn write_draft(
    polish: &crate::settings::PolishSettings,
    original: &str,
    context: &crate::polish::Context,
    abandoned: &Abandon,
) -> (
    Result<String, DraftError>,
    Vec<crate::diagnostics::CloudDraft>,
) {
    let mut reports = Vec::new();
    let draft = draft_text(polish, original, context, abandoned, &mut reports);
    (draft, reports)
}

/// How long to wait for the chosen cloud service before also asking the other one: 6 s,
/// plus 1 s for each 175 characters of transcript (GPT-6 Luna usually took 4–5 s for 700
/// characters, now and then 8–12 s, once 31 s; 2026-10-13).
pub(super) fn fallback_after(original: &str) -> Duration {
    let chars = original.chars().count() as u64;
    Duration::from_secs(6 + chars / 175).min(Duration::from_secs(20))
}

/// The chosen service's draft; if it has not answered within `after` and a backup is
/// given, the backup is asked too and the first successful answer is used (the other one
/// is left to finish on its own). Reports the drafts that answered before the return.
pub(super) fn first_draft(
    chosen: (crate::cloud::Provider, String),
    backup: Option<(crate::cloud::Provider, String)>,
    system: &'static str,
    user: &str,
    after: Duration,
    abandoned: &Abandon,
    reports: &mut Vec<crate::diagnostics::CloudDraft>,
) -> crate::cloud::Timed {
    let user = user.to_owned();
    race_drafts(
        chosen,
        backup,
        after,
        abandoned,
        reports,
        move |provider, model| crate::cloud::timed(provider, &model, system, &user, CLOUD_TIMEOUT),
    )
}

/// `first_draft` with the request as a function (tests pass a slow fake).
pub(super) fn race_drafts(
    chosen: (crate::cloud::Provider, String),
    backup: Option<(crate::cloud::Provider, String)>,
    after: Duration,
    abandoned: &Abandon,
    reports: &mut Vec<crate::diagnostics::CloudDraft>,
    request: impl Fn(crate::cloud::Provider, String) -> crate::cloud::Timed + Send + Sync + 'static,
) -> crate::cloud::Timed {
    let request = std::sync::Arc::new(request);
    // None: not sent, the user cancelled before it left (C3-04).
    let (sender, receiver) = std::sync::mpsc::channel::<(bool, Option<crate::cloud::Timed>)>();
    let ask = |(provider, model): (crate::cloud::Provider, String), fallback: bool| {
        let sender = sender.clone();
        let request = request.clone();
        let abandoned = abandoned.clone();
        std::thread::spawn(move || {
            let draft = (!abandoned.is_set()).then(|| request(provider, model));
            let _ = sender.send((fallback, draft));
        });
    };
    let (chosen_provider, chosen_model) = (chosen.0, chosen.1.clone());
    ask(chosen, false);
    let mut answers: Vec<(bool, crate::cloud::Timed)> = Vec::new();
    let mut waiting = 1;
    match receiver.recv_timeout(after) {
        Ok((fallback, draft)) => {
            waiting -= 1;
            answers.extend(draft.map(|draft| (fallback, draft)));
        }
        Err(_) => {
            // After a cancel nobody wants the draft: do not send the text to a second
            // service (it would cost money and the result is thrown away).
            if let Some(backup) = backup.filter(|_| !abandoned.is_set()) {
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
        reports.push(crate::diagnostics::CloudDraft {
            fallback: *fallback,
            ..draft.report()
        });
    }
    match answers.iter().position(|(_, draft)| draft.result.is_ok()) {
        Some(index) => answers.swap_remove(index).1,
        None => answers
            .pop()
            .map(|(_, draft)| draft)
            .unwrap_or(crate::cloud::Timed {
                provider: chosen_provider,
                model: chosen_model,
                seconds: 0.0,
                result: Err(crate::cloud::CloudError::BadResponse),
            }),
    }
}

pub(super) fn draft_text(
    polish: &crate::settings::PolishSettings,
    original: &str,
    context: &crate::polish::Context,
    abandoned: &Abandon,
    reports: &mut Vec<crate::diagnostics::CloudDraft>,
) -> Result<String, DraftError> {
    use crate::cloud::Provider;
    if abandoned.is_set() {
        // Cancelled before anything was sent.
        return Err(DraftError::Local(crate::polish::PolishError::Empty));
    }
    let cloud = |provider: Provider| -> (Provider, String) {
        let model = match provider {
            Provider::OpenAi => polish.openai_model.clone(),
            Provider::Anthropic => polish.anthropic_model.clone(),
            Provider::Groq => unreachable!("Groq only recognizes speech"),
        };
        (provider, model)
    };
    let system = crate::polish::system_prompt_for(context);
    let user = crate::polish::user_message(original, context);
    let draft = match polish.provider.as_str() {
        "openai" | "anthropic" => {
            let chosen = Provider::parse(&polish.provider).expect("checked");
            let other = match chosen {
                Provider::OpenAi | Provider::Groq => Provider::Anthropic,
                Provider::Anthropic => Provider::OpenAi,
            };
            let backup = (polish.fallback && crate::cloud::has_key(other)).then(|| cloud(other));
            let draft = first_draft(
                cloud(chosen),
                backup,
                system,
                &user,
                fallback_after(original),
                abandoned,
                reports,
            );
            draft
                .result
                .map(|text| crate::polish::cleanup(&text))
                .map_err(DraftError::Cloud)?
        }
        "compare" => {
            let jobs: Vec<_> = [Provider::OpenAi, Provider::Anthropic]
                .into_iter()
                .map(|provider| {
                    let (provider, model) = cloud(provider);
                    let user = user.clone();
                    let abandoned = abandoned.clone();
                    std::thread::spawn(move || {
                        // Right before it leaves (C3-04).
                        (!abandoned.is_set()).then(|| {
                            crate::cloud::timed(provider, &model, system, &user, CLOUD_TIMEOUT)
                        })
                    })
                })
                .collect();
            let drafts: Vec<crate::cloud::Timed> = jobs
                .into_iter()
                .filter_map(|job| job.join().ok().flatten())
                .collect();
            if drafts.is_empty() && abandoned.is_set() {
                return Err(DraftError::Local(crate::polish::PolishError::Empty));
            }
            reports.extend(drafts.iter().map(crate::cloud::Timed::report));
            if let Some(error) = drafts
                .iter()
                .all(|draft| draft.result.is_err())
                .then(|| drafts.first().and_then(|draft| draft.result.clone().err()))
                .flatten()
            {
                return Err(DraftError::Cloud(error));
            }
            drafts
                .iter()
                .map(|draft| {
                    let body = match &draft.result {
                        Ok(text) => crate::polish::cleanup(text),
                        Err(error) => format!("（失敗: {}）", error.status()),
                    };
                    format!(
                        "【{} {}（{:.1}秒）】\n{body}",
                        draft.provider.label(),
                        draft.model,
                        draft.seconds
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        _ => crate::polish::polish(
            &polish.endpoint,
            &polish.model,
            original,
            context,
            crate::polish::polish_timeout(original),
        )
        .map_err(DraftError::Local)?,
    };
    // A composed text stands alone: the spoken request is not pasted below it.
    Ok(crate::polish::compose(
        &draft,
        original,
        polish.append_original && !context.compose,
    ))
}

#[cfg(test)]
mod local_draft_tests {
    use super::excerpt_without_drafts;

    #[test]
    fn a_screen_showing_the_local_ai_s_text_is_not_sent_outside() {
        let drafts = vec![
            "来週の打ち合わせは火曜日の午後に変更します。資料は前日までに送ります。".to_owned(),
        ];
        let screen = "件名: 打ち合わせ\n来週の打ち合わせは 火曜日の午後に変更します。";
        // Review 2026-12-14, C4-02.
        assert_eq!(excerpt_without_drafts("openai", screen, &drafts), "");
        assert_eq!(excerpt_without_drafts("local", screen, &drafts), screen);
        let other = "減価償却の計算は来週です";
        assert_eq!(excerpt_without_drafts("openai", other, &drafts), other);
        // A short common phrase alone does not count.
        let drafts = vec!["了解です。".to_owned()];
        assert_eq!(
            excerpt_without_drafts("openai", "了解です", &drafts),
            "了解です"
        );
    }
}
