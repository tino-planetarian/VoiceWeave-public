//! The recognized words on their way to the text: the user's spellings, the rules for
//! spoken Japanese, the marks and the paragraphs. Texts in, texts out.

use super::options::Options;
use super::streaming::StreamState;
use crate::diagnostics::AttemptReport;
use crate::text::{dictionary, glossary, postprocess, spoken};

/// What the rules did, for the diagnostics; None: the rule was not used.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Applied {
    pub(super) subtitle_tail_removed: bool,
    pub(super) repeats_collapsed: bool,
    pub(super) fillers_removed: Option<usize>,
    pub(super) restatements_fixed: Option<usize>,
    pub(super) numbers_tidied: Option<usize>,
}

impl Applied {
    pub(super) fn note(self, report: &mut AttemptReport) {
        report.subtitle_tail_removed = Some(self.subtitle_tail_removed);
        report.repeats_collapsed = Some(self.repeats_collapsed);
        report.fillers_removed = self.fillers_removed;
        report.restatements_fixed = self.restatements_fixed;
        report.numbers_tidied = self.numbers_tidied;
    }
}

/// Runs `rule` on the text when it is `on`; returns what it counted.
fn apply(text: &mut String, on: bool, rule: impl Fn(&str) -> (String, usize)) -> Option<usize> {
    on.then(|| {
        let (changed, count) = rule(text);
        *text = changed;
        count
    })
}

/// The recognizer's words in the user's spelling, without its inventions and without what
/// only belongs to speech; no marks are placed yet.
pub(super) fn spell(recognized: &str, options: &Options, english: bool) -> (String, Applied) {
    // A stock subtitle line Whisper invented over trailing silence goes first, before
    // anything else reads the text.
    let (text, subtitle_tail_removed) = postprocess::remove_subtitle_tail(recognized);
    // A phrase written over and over (a Whisper decoding loop) becomes one.
    let (text, repeats_collapsed) = postprocess::collapse_repeats(&text);
    // Declared aliases (design §9).
    let (mut text, _) = dictionary::apply_aliases(&text, &options.dictionary);
    let mut applied = Applied {
        subtitle_tail_removed,
        repeats_collapsed,
        ..Applied::default()
    };
    // English: the Japanese word lists and rules do not apply.
    if !english {
        // Other spellings of the glossary's names (白鳥座) its way (はくちょう座).
        text = glossary::align(&text, &options.glossary).0;
        applied.fillers_removed = apply(
            &mut text,
            options.remove_fillers,
            postprocess::remove_fillers,
        );
        // How speech is written: a restatement keeps its correction, and kanji numbers with
        // a unit become digits.
        applied.restatements_fixed = apply(
            &mut text,
            options.fix_restatements,
            spoken::fix_restatements,
        );
        applied.numbers_tidied = apply(&mut text, options.tidy_numbers, spoken::tidy_numbers);
    }
    (text, applied)
}

/// The rules' 、 and 。 at confident boundaries (unless punctuation is off), then the marks
/// tidied: none at the start, none doubled where parts meet, a 。 at the end. The user's
/// terms with a space keep it where they were said: `spoken` is the text before any marks.
pub(super) fn punctuate(text: &str, spoken: &str, options: &Options) -> String {
    let text = if options.punctuate {
        postprocess::punctuate(text).text
    } else {
        text.to_owned()
    };
    dictionary::keep_term_spaces(
        &postprocess::close_final(&postprocess::tidy_marks(&text)),
        spoken,
        &options.dictionary,
    )
}

/// Live text as shown: the dictionary's and the glossary's spellings applied.
pub(super) fn shown(text: &str, options: &Options) -> String {
    let (text, _) = dictionary::apply_aliases(text, &options.dictionary);
    glossary::align(&text, &options.glossary).0
}

/// The parts recognized while speaking, with the dictionary's spellings and rule
/// punctuation, for copying when the recording could not be finished.
pub(super) fn salvage(stream: &StreamState, options: &Options) -> String {
    let text = shown(&stream.text(), options);
    // A term with a space keeps it, as in a finished recording (review 2026-12-17, A5-06).
    dictionary::keep_term_spaces(
        &postprocess::tidy_marks(&postprocess::punctuate(&text).text),
        &text,
        &options.dictionary,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_rule_that_is_off_counts_nothing_and_leaves_the_words() {
        let mut settings = Settings::default();
        let (text, applied) = spell("えーと三十分です", &Options::from(settings.clone()), false);
        assert_eq!(text, "30分です");
        assert_eq!(applied.fillers_removed, Some(1));
        assert_eq!(applied.numbers_tidied, Some(1));
        assert_eq!(applied.restatements_fixed, Some(0));
        settings.remove_fillers = false;
        settings.tidy_numbers = false;
        settings.fix_restatements = false;
        let (text, applied) = spell("えーと三十分です", &Options::from(settings), false);
        assert_eq!(text, "えーと三十分です");
        assert_eq!(applied, Applied::default());
    }

    #[test]
    fn english_keeps_the_words_and_uses_no_japanese_rule() {
        let options = Options::from(Settings::default());
        let (text, applied) = spell("well, thirty minutes", &options, true);
        assert_eq!(text, "well, thirty minutes");
        assert_eq!(applied, Applied::default());
    }

    #[test]
    fn without_punctuation_only_the_marks_already_there_are_tidied() {
        let mut options = Options::from(Settings::default());
        let long = "雨が降ってきたのでそのまま家に帰って夕食の支度をすることにしました";
        assert!(punctuate(long, long, &options).contains('、'));
        options.punctuate = false;
        assert_eq!(punctuate(long, long, &options), format!("{long}。"));
    }
}
