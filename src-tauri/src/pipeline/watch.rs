//! Follows the text box for up to a minute after a text was typed into it, to suggest the
//! words the user corrected there for the dictionary (an opt-in setting).
//!
//! It only reads, on a thread of its own, and ends as soon as the box loses the focus, the
//! text is gone (sent), the next recording starts or reading becomes slow. What was read is
//! dropped there; the suggestions stay in memory like those from the drafts, and the
//! diagnostics count only how often each of this happened.

use super::host::{App, TypedField};
use crate::desktop::field::Look;
use crate::desktop::input::Target;
use crate::desktop::reading::readings;
use crate::diagnostics::Watched;
use crate::text::corrections::{self, Place};
use crate::text::dictionary::DictionaryEntry;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Between two looks. A test's text box does not need the time.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 400 });
/// Looks until the typed text must have appeared (5 seconds), and in all (a minute).
const TO_APPEAR: usize = 12;
const LOOKS: usize = 150;
/// A look slower than this (a very long document) ends it.
const SLOW: Duration = Duration::from_millis(200);

/// The watch in progress; ends with the next one, the next recording and the app.
#[derive(Default)]
pub(super) struct Watch(Option<Arc<AtomicBool>>);

impl Watch {
    pub(super) fn stop(&mut self) {
        if let Some(stopped) = self.0.take() {
            stopped.store(true, Ordering::Release);
        }
    }

    /// Follows `text`, just typed into `target`.
    pub(super) fn follow(
        &mut self,
        app: &App,
        target: Target,
        text: &str,
        dictionary: &[DictionaryEntry],
    ) {
        self.stop();
        let typed = corrections::plain(text);
        if !(corrections::MIN_CHARS..=corrections::MAX_CHARS).contains(&typed.len()) {
            return;
        }
        let dictionary = dictionary.to_vec();
        let stopped = Arc::new(AtomicBool::new(false));
        self.0 = Some(stopped.clone());
        let app = app.clone();
        std::thread::spawn(move || {
            let Some(mut field) = app.typed_field(target) else {
                return;
            };
            let (watched, found) = watch(&typed, &mut field, &stopped);
            let added = !found.is_empty() && app.candidates().add(found, &dictionary);
            let watched = if added { Watched::Suggested } else { watched };
            let state = app.diagnostics().corrections_watched(watched);
            app.emit_to("main", "diagnostics", state);
            if added {
                app.emit("dictionary_candidates", ());
            }
        });
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Looks until the end, and compares what was left of the text then: the steps in between
/// (half a word typed, a conversion not finished) are no corrections.
fn watch(
    typed: &[char],
    field: &mut TypedField,
    stopped: &AtomicBool,
) -> (Watched, Vec<crate::text::candidates::Candidate>) {
    let holds = |text: &str| Place::find(typed, &corrections::plain(text)).is_some();
    let mut place: Option<Place> = None;
    // The last text seen at two looks in a row, and the last one seen.
    let mut settled: Vec<char> = typed.to_vec();
    let mut last: Vec<char> = Vec::new();
    let mut slow = false;
    for look in 0..LOOKS {
        std::thread::sleep(EVERY);
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let started = Instant::now();
        let seen = field.look(&holds);
        slow = started.elapsed() > SLOW && !cfg!(test);
        match seen {
            Some(Look::Gone) => break,
            Some(Look::Text(text)) => {
                let shown = corrections::plain(&text);
                if place.is_none() {
                    place = Place::find(typed, &shown);
                }
                let Some(now) = place.as_ref().and_then(|place| place.now(&shown)) else {
                    break;
                };
                if now == last {
                    settled.clone_from(&now);
                }
                last = now;
            }
            None if look + 1 >= TO_APPEAR => break,
            None => {}
        }
        if slow {
            break;
        }
    }
    if place.is_none() {
        return (Watched::Unreadable, Vec::new());
    }
    let found = corrections::find(typed, &settled, &|a, b| readings([a, b]));
    let watched = if settled != typed {
        Watched::Edited
    } else if slow {
        Watched::Slow
    } else {
        Watched::Unchanged
    };
    (watched, found)
}
