//! The dictionary, the field glossary and the suggestions for them.

use crate::text::candidates::{Candidate, CandidateStore, ScreenWordStore};
use crate::text::dictionary::DictionaryEntry;
use crate::text::{dictionary, glossary};
use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct DictionaryPreview {
    text: String,
    replacements: usize,
    hints: Vec<String>,
}

/// Show what the unsaved dictionary would do to a sample sentence, using the same
/// replacement code as recognition. The sample is not stored.
#[tauri::command]
pub(crate) fn preview_dictionary(text: String, entries: Vec<DictionaryEntry>) -> DictionaryPreview {
    let sample: String = text.chars().take(500).collect();
    let (text, replacements) = dictionary::apply_aliases(&sample, &entries);
    DictionaryPreview {
        text,
        replacements,
        hints: dictionary::hints(&entries),
    }
}

/// The glossary text with the starting glossary's missing terms added (nothing saved).
#[tauri::command]
pub(crate) fn glossary_with_defaults(current: String) -> String {
    glossary::with_defaults(&current)
}

/// Dictionary suggestions from the drafting model's corrections (in memory only).
#[tauri::command]
pub(crate) fn dictionary_candidates(store: State<'_, CandidateStore>) -> Vec<Candidate> {
    store.list()
}

/// Drop a suggestion once the user registered it (`dismissed` false) or turned it down
/// (`dismissed` true: not offered again while the app runs).
#[tauri::command]
pub(crate) fn remove_dictionary_candidate(
    store: State<'_, CandidateStore>,
    term: String,
    alias: String,
    dismissed: bool,
) {
    let near = Vec::new();
    store.remove(&Candidate { term, alias, near }, dismissed);
}

/// Names often on the screen, offered for the field glossary (in memory only).
#[tauri::command]
pub(crate) fn screen_word_candidates(store: State<'_, ScreenWordStore>) -> Vec<String> {
    store.list()
}

/// Drop a screen-name suggestion once added to the glossary (`dismissed` false) or turned
/// down (`dismissed` true: not offered again while the app runs).
#[tauri::command]
pub(crate) fn remove_screen_word_candidate(
    store: State<'_, ScreenWordStore>,
    word: String,
    dismissed: bool,
) {
    store.remove(&word, dismissed);
}
