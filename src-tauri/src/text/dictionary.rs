//! The user's dictionary (design §9). A term is a recognition hint; aliases are
//! user-declared misrecognitions replaced by the term after recognition. Replacement is
//! one left-to-right pass, longest alias first, never applied again to its own output.
//! An alias that is an ordinary word as well (賞 for 衝) is replaced only near the words the
//! user gave for it (土星).
//! ASCII aliases match whole words only, so "AI" never rewrites part of "MAIL".
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DictionaryEntry {
    pub id: String,
    pub term: String,
    pub aliases: Vec<String>,
    pub enabled: bool,
    /// When this term is the right one (for example "売上や費用を帳簿に記録すること"),
    /// for the drafting model; empty when not needed.
    #[serde(default)]
    pub note: String,
    /// Shown to the recognizer as a hint before it listens. Off for terms it would
    /// otherwise write where they were never said (an unusual title) or confuse with a
    /// common word ("Claude" for "クラウド"); aliases and the note still apply.
    #[serde(default = "shown")]
    pub hint: bool,
    /// Misrecognitions that are ordinary words themselves: replaced only where one of
    /// `near` stands in the same sentence. Apart from `aliases`, so a version of the app
    /// that does not know the condition never replaces them everywhere.
    #[serde(default)]
    pub near_aliases: Vec<String>,
    #[serde(default)]
    pub near: Vec<String>,
}

fn shown() -> bool {
    true
}

/// Upper bound for the hint text handed to the recognizer. Approximates the design's
/// 200-token budget: Japanese text is roughly one token per character or more.
pub const HINT_CHAR_LIMIT: usize = 200;

/// Enabled terms meant as hints, in order, without duplicates, while their total length
/// fits the limit. Terms beyond the limit, or with the hint turned off, are left out of
/// the hint (they still apply as replacements and in drafts).
pub fn hints(entries: &[DictionaryEntry]) -> Vec<String> {
    let mut used = 0;
    let mut hints: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.enabled && entry.hint) {
        let term = entry.term.trim();
        let length = term.chars().count();
        if term.is_empty() || hints.iter().any(|hint| hint == term) {
            continue;
        }
        if used + length > HINT_CHAR_LIMIT {
            break;
        }
        used += length;
        hints.push(term.to_owned());
    }
    hints
}

/// All enabled terms, for the drafting model's spelling list (hint or not).
pub fn terms(entries: &[DictionaryEntry]) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.enabled) {
        let term = entry.term.trim();
        if !term.is_empty() && !terms.iter().any(|known| known == term) {
            terms.push(term.to_owned());
        }
    }
    terms
}

/// Upper bound for the dictionary notes sent with every draft (about 0.01 yen per draft
/// with a small cloud model). Notes beyond it are left out.
const NOTES_LIMIT: usize = 600;

/// "term：note" for enabled entries with a note, for the drafting model. All of them are
/// sent (within the limit): the term itself is often exactly what was misheard.
pub fn notes(entries: &[DictionaryEntry]) -> Vec<String> {
    let mut total = 0;
    let mut out = Vec::new();
    for entry in entries
        .iter()
        .filter(|entry| entry.enabled && !entry.note.trim().is_empty())
    {
        let line = format!("{}：{}", entry.term.trim(), entry.note.trim());
        total += line.chars().count();
        if total > NOTES_LIMIT {
            break;
        }
        out.push(line);
    }
    out
}

/// Reject an alias that would mean two different terms. Returns the conflicting alias.
pub fn conflicting_alias(entries: &[DictionaryEntry]) -> Option<String> {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for entry in entries {
        for alias in entry.aliases.iter().chain(&entry.near_aliases) {
            match seen.iter().find(|(known, _)| *known == alias.as_str()) {
                Some((_, term)) if *term != entry.term.as_str() => return Some(alias.clone()),
                Some(_) => {}
                None => seen.push((alias.as_str(), entry.term.as_str())),
            }
        }
    }
    None
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// How far from the alias, in characters, the words of its condition are looked for: a
/// long text may come without any 。.
const NEAR_CHARS: usize = 40;

/// The sentence around from..to: what comes before it and after it.
pub fn sentence_around(chars: &[char], from: usize, to: usize) -> (&[char], &[char]) {
    let ends = |c: &char| matches!(c, '。' | '！' | '？' | '!' | '?' | '\n');
    let before = &chars[from.saturating_sub(NEAR_CHARS)..from];
    let before = &before[before.iter().rposition(ends).map_or(0, |at| at + 1)..];
    let after = &chars[to..(to + NEAR_CHARS).min(chars.len())];
    let after = &after[..after.iter().position(ends).unwrap_or(after.len())];
    (before, after)
}

pub fn is_kanji(c: char) -> bool {
    matches!(c, '々' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

/// Whether a kanji word ends before `after`: no kana of its own follows (小さい, 上がる),
/// only a particle or です, だ.
fn word_ends(after: &[char]) -> bool {
    let starts = |parts: &[&str]| {
        parts.iter().any(|part| {
            let part: Vec<char> = part.chars().collect();
            after.starts_with(&part)
        })
    };
    match after.first() {
        Some('ぁ'..='ゖ') => {
            starts(&[
                "が", "を", "に", "は", "の", "で", "と", "も", "へ", "や", "だ", "か", "まで",
                "より", "なら", "など", "な、", "ね", "じゃ",
            ]) && !starts(&["がる", "がり", "がっ", "がら", "がれ", "がろ"])
        }
        _ => true,
    }
}

/// Whether one of the words `near` stands around from..to. A short kanji alias must be a
/// word there, not a part of another (受賞, 賞金, 小さい), unless `near` itself touches it (土星賞).
fn condition_met(chars: &[char], from: usize, to: usize, near: &[Vec<char>]) -> bool {
    let (before, after) = sentence_around(chars, from, to);
    let holds = |text: &[char], word: &[char]| text.windows(word.len()).any(|part| part == word);
    if !near
        .iter()
        .any(|word| holds(before, word) || holds(after, word))
    {
        return false;
    }
    let alias = &chars[from..to];
    if alias.len() > 2 || !alias.iter().all(|c| is_kanji(*c)) {
        return true;
    }
    let free_before = !before.last().is_some_and(|c| is_kanji(*c))
        || near.iter().any(|word| before.ends_with(word));
    let free_after = !after.first().is_some_and(|c| is_kanji(*c))
        || near.iter().any(|word| after.starts_with(word));
    free_before && free_after && word_ends(after)
}

/// One spelling to replace.
struct Pair<'a> {
    alias: Vec<char>,
    term: &'a str,
    /// Only near one of these; None: everywhere.
    near: Option<Vec<Vec<char>>>,
}

impl<'a> Pair<'a> {
    fn of(entry: &'a DictionaryEntry) -> impl Iterator<Item = Pair<'a>> {
        let near: Vec<Vec<char>> = entry
            .near
            .iter()
            .filter(|word| !word.is_empty())
            .map(|word| word.chars().collect())
            .collect();
        let always = entry.aliases.iter().map(|alias| (alias, None));
        let sometimes = entry
            .near_aliases
            .iter()
            .map(move |alias| (alias, Some(near.clone())));
        always
            .chain(sometimes)
            .filter(|(alias, _)| !alias.is_empty() && **alias != entry.term)
            .map(|(alias, near)| Pair {
                alias: alias.chars().collect(),
                term: &entry.term,
                near,
            })
    }
}

/// Replace declared aliases with their terms. Returns the text and the replacement count.
pub fn apply_aliases(text: &str, entries: &[DictionaryEntry]) -> (String, usize) {
    let mut pairs: Vec<Pair> = entries
        .iter()
        .filter(|entry| entry.enabled)
        .flat_map(Pair::of)
        .collect();
    // Longest first, so "音声入力アプリ" wins over "音声入力".
    pairs.sort_by_key(|pair| std::cmp::Reverse(pair.alias.len()));
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::with_capacity(text.len());
    let mut replaced = 0;
    let mut i = 0;
    while i < chars.len() {
        let matched = pairs.iter().find(|Pair { alias, near, .. }| {
            let end = i + alias.len();
            if end > chars.len() || chars[i..end] != alias[..] {
                return false;
            }
            // Whole-word rule for aliases that start or end with an ASCII letter/digit.
            let starts_word = alias.first().copied().is_some_and(is_word_char);
            let ends_word = alias.last().copied().is_some_and(is_word_char);
            let before_ok = !starts_word || i == 0 || !is_word_char(chars[i - 1]);
            let after_ok = !ends_word || end == chars.len() || !is_word_char(chars[end]);
            let near_ok = near
                .as_ref()
                .is_none_or(|near| condition_met(&chars, i, end, near));
            before_ok && after_ok && near_ok
        });
        match matched {
            Some(Pair { alias, term, .. }) => {
                output.push_str(term);
                i += alias.len();
                replaced += 1;
            }
            None => {
                output.push(chars[i]);
                i += 1;
            }
        }
    }
    (output, replaced)
}

/// The user's terms written with a space (山田 太郎) as they were entered: the rule
/// punctuation reads a space between Japanese letters as a pause and writes 、 or 。 there
/// (review 2026-12-14, A4-02). Run after the punctuation on `text`; `spoken` is the text
/// before it. Punctuation changes marks, never letters, so the term's words come up in both
/// in the same order: the space goes back only where `spoken` had it, and a 。 that was
/// there already (a sentence ending in 山田, the next one starting with 太郎) stays (reviews
/// 2026-12-17, C5-06, and 2026-12-25, C6-05). Nothing else changes.
pub fn keep_term_spaces(text: &str, spoken: &str, entries: &[DictionaryEntry]) -> String {
    let mut text = text.to_owned();
    let spoken: Vec<char> = spoken.chars().collect();
    for entry in entries.iter().filter(|entry| entry.enabled) {
        let pieces: Vec<Vec<char>> = entry
            .term
            .split(char::is_whitespace)
            .filter(|piece| !piece.is_empty())
            .map(|piece| piece.chars().collect())
            .collect();
        if pieces.len() < 2 {
            continue;
        }
        let said = places(&spoken, &pieces);
        let chars: Vec<char> = text.chars().collect();
        let written = places(&chars, &pieces);
        if said.len() != written.len() || !said.iter().any(|place| place.apart(0)) {
            continue;
        }
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for (said, written) in said.iter().zip(&written) {
            if said.apart(0) && written.apart(1) {
                out.extend(&chars[done..written.start]);
                out.push_str(&entry.term);
                done = written.end;
            }
        }
        out.extend(&chars[done..]);
        text = out;
    }
    text
}

/// Where a term's pieces follow each other, whatever marks or spaces stand between them.
struct Place {
    start: usize,
    end: usize,
    gaps: Vec<String>,
}

impl Place {
    /// Only spaces stand between the pieces, with at most `marks` 、 or 。 among them.
    fn apart(&self, marks: usize) -> bool {
        self.gaps.iter().all(|gap| {
            let found = gap.chars().filter(|c| matches!(c, '、' | '。')).count();
            let spaces = gap
                .chars()
                .filter(|c| c.is_whitespace() && *c != '\n')
                .count();
            !gap.is_empty() && found <= marks && found + spaces == gap.chars().count()
        })
    }
}

/// The places of a term's pieces in `chars`, in order, none overlapping.
fn places(chars: &[char], pieces: &[Vec<char>]) -> Vec<Place> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        match place_at(chars, at, pieces) {
            Some(place) => {
                at = place.end;
                found.push(place);
            }
            None => at += 1,
        }
    }
    found
}

fn place_at(chars: &[char], start: usize, pieces: &[Vec<char>]) -> Option<Place> {
    let (first, rest) = pieces.split_first()?;
    let begins = |at: usize, piece: &[char]| chars[at..].starts_with(piece);
    if !begins(start, first) {
        return None;
    }
    let mut end = start + first.len();
    let mut gaps = Vec::new();
    for piece in rest {
        let gap = end;
        while !begins(end, piece) {
            if chars.get(end)?.is_alphanumeric() {
                return None;
            }
            end += 1;
        }
        gaps.push(chars[gap..end].iter().collect());
        end += piece.len();
    }
    Some(Place { start, end, gaps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spaced_term_keeps_its_space_after_the_punctuation() {
        let entries = vec![entry("山田 太郎", &["やまだたろう"], true)];
        let (text, _) = apply_aliases("今日はやまだたろうさんと会いました", &entries);
        let spoken = text.clone();
        let text = crate::text::postprocess::punctuate(&text).text;
        // Review 2026-12-14, A4-02.
        assert_eq!(
            keep_term_spaces(&text, &spoken, &entries),
            "今日は山田 太郎さんと会いました"
        );
        assert_eq!(
            keep_term_spaces("山田。太郎", "山田 太郎", &entries),
            "山田 太郎"
        );
        // Only the term: other pauses keep their marks.
        assert_eq!(
            keep_term_spaces("山田、次郎", "山田 次郎", &entries),
            "山田、次郎"
        );
        assert_eq!(
            keep_term_spaces("山田太郎", "山田太郎", &entries),
            "山田太郎"
        );
        // A 。 that was spoken (recognized) already stays: the term was not said there
        // (review 2026-12-17, C5-06).
        assert_eq!(
            keep_term_spaces(
                "会ったのは山田。太郎は来ない",
                "会ったのは山田。太郎は来ない",
                &entries
            ),
            "会ったのは山田。太郎は来ない"
        );
        // As many places as were spoken with the space.
        assert_eq!(
            keep_term_spaces("山田。太郎と山田、太郎", "山田 太郎と山田。太郎", &entries),
            "山田 太郎と山田、太郎"
        );
    }

    #[test]
    fn a_spaced_term_is_restored_where_it_was_said() {
        let entries = vec![entry("山田 太郎", &[], true)];
        // Two sentences meet at the same words first, the term follows (review 2026-12-25,
        // C6-05).
        assert_eq!(
            keep_term_spaces(
                "会ったのは山田。太郎は来ない。山田、太郎は来る",
                "会ったのは山田。太郎は来ない。山田 太郎は来る",
                &entries
            ),
            "会ったのは山田。太郎は来ない。山田 太郎は来る"
        );
        // Said without a space, or with another mark, before it.
        assert_eq!(
            keep_term_spaces(
                "山田太郎と山田・太郎と山田。太郎",
                "山田太郎と山田・太郎と山田 太郎",
                &entries
            ),
            "山田太郎と山田・太郎と山田 太郎"
        );
        // Marks placed elsewhere do not move it.
        assert_eq!(
            keep_term_spaces(
                "はい、そうです。山田。太郎です。",
                "はいそうです山田 太郎です",
                &entries
            ),
            "はい、そうです。山田 太郎です。"
        );
        // A term whose parts hold a mark themselves.
        let entries = vec![entry("チ。 地球の運動", &[], true)];
        assert_eq!(
            keep_term_spaces(
                "本はチ。、地球の運動です",
                "本はチ。 地球の運動です",
                &entries
            ),
            "本はチ。 地球の運動です"
        );
    }

    #[test]
    fn a_term_without_hint_still_spells_drafts_but_is_not_a_hint() {
        let mut title = entry("チ。-地球の運動について-", &["地球の運動について"], true);
        title.hint = false;
        let entries = vec![entry("VoiceWeave", &[], true), title];
        assert_eq!(hints(&entries), vec!["VoiceWeave".to_owned()]);
        assert_eq!(terms(&entries).len(), 2);
        // Replacement still applies to a term that is not a hint.
        let (text, count) = apply_aliases("地球の運動についての番組", &entries);
        assert_eq!(
            (text.as_str(), count),
            ("チ。-地球の運動について-の番組", 1)
        );
    }

    fn entry(term: &str, aliases: &[&str], enabled: bool) -> DictionaryEntry {
        DictionaryEntry {
            note: String::new(),
            hint: true,
            id: format!("id-{term}"),
            term: term.into(),
            aliases: aliases.iter().map(|alias| (*alias).into()).collect(),
            enabled,
            near_aliases: Vec::new(),
            near: Vec::new(),
        }
    }

    #[test]
    fn an_ordinary_word_is_replaced_only_near_the_given_words() {
        let mut opposition = entry("衝", &[], true);
        opposition.near_aliases = vec!["賞".into(), "小".into(), "上".into()];
        opposition.near = vec!["土星".into(), "木星".into()];
        let entries = [opposition, entry("皆既日食", &["回帰日食"], true)];
        for (heard, written) in [
            ("土星が賞を迎えます。", "土星が衝を迎えます。"),
            ("賞になるのは木星です。", "衝になるのは木星です。"),
            ("土星賞と回帰日食です。", "土星衝と皆既日食です。"),
            // Elsewhere it is the ordinary word.
            ("賞を受けました。", "賞を受けました。"),
            (
                "土星を見ました。賞を受けました。",
                "土星を見ました。賞を受けました。",
            ),
            ("火星が賞を迎えます。", "火星が賞を迎えます。"),
            ("土星が小を迎えます。", "土星が衝を迎えます。"),
            ("今年の土星の小", "今年の土星の衝"),
            ("土星は小だから見やすい。", "土星は衝だから見やすい。"),
            // Part of another word.
            ("土星は小さい。", "土星は小さい。"),
            ("土星の小さな衛星です。", "土星の小さな衛星です。"),
            ("土星が上がります。", "土星が上がります。"),
            (
                "土星の写真で受賞し、賞金を得た。",
                "土星の写真で受賞し、賞金を得た。",
            ),
        ] {
            assert_eq!(apply_aliases(heard, &entries).0, written);
        }
        // Too far away in a text without marks.
        let far = format!("土星{}賞です", "あ".repeat(NEAR_CHARS));
        assert_eq!(apply_aliases(&far, &entries).0, far);
    }

    #[test]
    fn an_entry_from_before_the_conditions_has_none() {
        let old = r#"{"id":"1","term":"衝","aliases":[],"enabled":true}"#;
        let read: DictionaryEntry = serde_json::from_str(old).unwrap();
        assert!(read.near_aliases.is_empty() && read.near.is_empty());
        let mut a = entry("衝", &[], true);
        a.near_aliases = vec!["賞".into()];
        let b = entry("章", &["賞"], true);
        assert_eq!(conflicting_alias(&[a, b]), Some("賞".into()));
    }

    #[test]
    fn aliases_become_terms_longest_first_in_one_pass() {
        let entries = [
            entry("VoiceWeave", &["ボイスウィーブ", "ボイス ウィーブ"], true),
            entry("音声入力アプリ", &["音声入力あぷり"], true),
            entry("入力", &["にゅうりょく"], true),
        ];
        let (text, count) = apply_aliases("ボイスウィーブは音声入力あぷりです", &entries);
        assert_eq!(text, "VoiceWeaveは音声入力アプリです");
        assert_eq!(count, 2);
        // The output of one replacement is never replaced again.
        let looping = [entry("AB", &["A"], true), entry("C", &["AB"], true)];
        assert_eq!(apply_aliases("A", &looping).0, "AB");
    }

    #[test]
    fn ascii_aliases_match_whole_words_and_disabled_entries_do_nothing() {
        let entries = [
            entry("Claude", &["AI"], true),
            entry("無効", &["テスト"], false),
        ];
        assert_eq!(
            apply_aliases("AI と MAIL と AI2", &entries).0,
            "Claude と MAIL と AI2"
        );
        assert_eq!(apply_aliases("これはテスト", &entries).0, "これはテスト");
        // Japanese aliases match inside running text, as declared.
        let japanese = [entry("議事録", &["ぎじろく"], true)];
        assert_eq!(
            apply_aliases("会議のぎじろくを", &japanese).0,
            "会議の議事録を"
        );
    }

    #[test]
    fn hints_are_enabled_unique_terms_within_the_limit() {
        let long = "長".repeat(150);
        let entries = [
            entry("VoiceWeave", &[], true),
            entry("無効", &[], false),
            entry("VoiceWeave", &[], true),
            entry(&long, &[], true),
            entry(&"後".repeat(60), &[], true),
            entry("次", &[], true),
        ];
        let hints = hints(&entries);
        assert_eq!(hints, vec!["VoiceWeave".to_owned(), long]);
        assert!(hints.iter().map(|hint| hint.chars().count()).sum::<usize>() <= HINT_CHAR_LIMIT);
    }

    #[test]
    fn one_alias_cannot_mean_two_terms() {
        let ok = [entry("A", &["x"], true), entry("A", &["x"], true)];
        assert_eq!(conflicting_alias(&ok), None);
        let bad = [entry("A", &["x"], true), entry("B", &["x"], true)];
        assert_eq!(conflicting_alias(&bad), Some("x".into()));
    }
}
