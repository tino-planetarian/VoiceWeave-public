//! Compose mode: what a spoken request refers to, the text the user copied or the text
//! composed just before.

use std::time::{Duration, Instant};

/// How long the last composed text stays available for a revision.
const REVISE_WITHIN: Duration = Duration::from_secs(600);

/// What one compose recording refers to: the copied reference text and the text composed
/// just before (for a spoken revision); both may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Reference {
    pub(super) copied: String,
    pub(super) previous: String,
}

/// The last composed text and the reference it was written from, in memory only, for a
/// spoken revision ("shorter") within minutes.
#[derive(Default)]
pub(super) struct LastComposed(Option<Composed>);

struct Composed {
    text: String,
    reference: String,
    /// The service it was written with ("local", "openai", ...).
    provider: String,
    at: Instant,
}

impl LastComposed {
    pub(super) fn remember(&mut self, text: &str, reference: &str, provider: &str) {
        self.0 = Some(Composed {
            text: text.to_owned(),
            reference: reference.to_owned(),
            provider: provider.to_owned(),
            at: Instant::now(),
        });
    }

    /// For a new compose recording: a freshly copied text means a new task (no previous
    /// text); otherwise the last text is offered for revision, with the reference it was
    /// written from.
    /// `use_copied`: the setting to use copied text. Off, the reference kept with the last
    /// text is not sent again either (review 2026-12-09, C2-02).
    pub(super) fn reference(
        &self,
        copied: Option<String>,
        provider: &str,
        use_copied: bool,
    ) -> Reference {
        self.reference_at(copied, provider, use_copied, Instant::now())
    }

    /// The last text is offered only within `REVISE_WITHIN` and with the same service: a
    /// text written by the local AI (which never leaves the PC) is never sent to an outside
    /// service after the setting changed, nor one service's text to another (review 2026-12,
    /// G-06).
    fn reference_at(
        &self,
        copied: Option<String>,
        provider: &str,
        use_copied: bool,
        now: Instant,
    ) -> Reference {
        if let Some(copied) = copied {
            return Reference {
                copied,
                previous: String::new(),
            };
        }
        self.0
            .as_ref()
            .filter(|last| last.provider == provider && now.duration_since(last.at) < REVISE_WITHIN)
            .map(|last| Reference {
                copied: if use_copied {
                    last.reference.clone()
                } else {
                    String::new()
                },
                previous: last.text.clone(),
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written_by(provider: &str) -> LastComposed {
        let mut last = LastComposed::default();
        last.remember("前の文", "元のメール", provider);
        last
    }

    fn reference(copied: &str, previous: &str) -> Reference {
        Reference {
            copied: copied.into(),
            previous: previous.into(),
        }
    }

    #[test]
    fn a_new_copy_starts_a_new_text_otherwise_the_last_one_can_be_revised() {
        let last = written_by("local");
        assert_eq!(
            last.reference(Some("新しいメール".into()), "local", true),
            reference("新しいメール", "")
        );
        assert_eq!(
            last.reference(None, "local", true),
            reference("元のメール", "前の文")
        );
        // Copied text is not used: the one kept with the last text is not sent again.
        assert_eq!(
            last.reference(None, "local", false),
            reference("", "前の文")
        );
        assert_eq!(
            LastComposed::default().reference(None, "local", true),
            Reference::default()
        );
    }

    #[test]
    fn a_composed_text_is_revised_only_with_the_same_service_within_ten_minutes() {
        let last = written_by("local");
        let after = |time| Instant::now() + time;
        let offered = |provider: &str, at| {
            !last
                .reference_at(None, provider, true, at)
                .previous
                .is_empty()
        };
        assert!(offered("local", after(Duration::from_secs(60))));
        // Written on this PC: never sent out after switching to an outside service.
        assert!(!offered("openai", after(Duration::from_secs(60))));
        assert!(!offered("anthropic", after(Duration::ZERO)));
        assert!(!offered("local", after(REVISE_WITHIN)));
    }
}
