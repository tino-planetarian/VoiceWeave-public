//! Words the user corrected by hand in a text this app had typed, as suggestions for the
//! dictionary. Pure text work: `pipeline::watch` reads the text box.
//!
//! Most changes to a text are not misheard words, so little passes: a katakana, Latin or
//! kanji word of three characters or more, written in place of another short word, with the
//! text around it left as it was. A word rewritten into another of the same script must
//! still resemble it, a kanji word in how it is read (回帰日食, 皆既日食), or be no word at all
//! (最大理覚 for 最大離角). The user registers each suggestion with a button, or not.
//!
//! A shorter kanji word (賞 for 衝) is an ordinary word as well: it passes only with the same
//! sound, and is to be replaced only near the words that stood around it (土星).

use super::candidates::{alignment, Candidate};
use super::dictionary::{is_kanji, sentence_around};

/// Texts longer than this (characters) are not compared, as for the drafts.
pub const MAX_CHARS: usize = 2_500;
/// Shorter texts are too easily found by chance.
pub const MIN_CHARS: usize = 4;
/// Characters kept on either side of the typed text, to find it again.
const ANCHOR: usize = 30;
const MIN_WORD: usize = 3;
const MAX_WORD: usize = 30;
/// More places changed than this: the text was rewritten, not corrected.
const MAX_CHANGES: usize = 6;
const MAX_FOUND: usize = 3;
/// Kanji words up to this length are taken with the words around them.
const MAX_SHORT: usize = 2;
const MAX_CLUES: usize = 2;

/// The text with what differs between text boxes left out: line breaks, and the invisible
/// characters web pages add; a no-break space is a space.
pub fn plain(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| {
            !matches!(
                c,
                '\r' | '\n' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' | '\u{fffc}'
            )
        })
        .map(|c| if c == '\u{a0}' { ' ' } else { c })
        .collect()
}

/// Where the typed text stands in its text box.
pub struct Place {
    typed: Vec<char>,
    start: usize,
    before: Vec<char>,
    after: Vec<char>,
}

fn positions<'a>(text: &'a [char], part: &'a [char]) -> impl Iterator<Item = usize> + 'a {
    text.windows(part.len())
        .enumerate()
        .filter(move |(_, window)| *window == part)
        .map(|(index, _)| index)
}

impl Place {
    /// The place of `typed` in the box's text; the last one when it is there more than once.
    pub fn find(typed: &[char], shown: &[char]) -> Option<Self> {
        if !(MIN_CHARS..=MAX_CHARS).contains(&typed.len()) {
            return None;
        }
        let start = positions(shown, typed).last()?;
        let end = start + typed.len();
        Some(Self {
            typed: typed.to_vec(),
            start,
            before: shown[start.saturating_sub(ANCHOR)..start].to_vec(),
            after: shown[end..(end + ANCHOR).min(shown.len())].to_vec(),
        })
    }

    /// What stands in that place now. None: the text is gone (sent, or deleted).
    pub fn now(&self, shown: &[char]) -> Option<Vec<char>> {
        let from = if self.before.is_empty() {
            0
        } else {
            positions(shown, &self.before)
                .map(|at| at + self.before.len())
                .min_by_key(|at| at.abs_diff(self.start))?
        };
        let rest = &shown[from..];
        let to = if self.after.is_empty() {
            // The user may have written on after it.
            rest.len().min(self.typed.len() * 2 + 200)
        } else {
            positions(rest, &self.after).next()?
        };
        let text = &rest[..to];
        if text == self.typed {
            return Some(text.to_vec());
        }
        if text.is_empty() || text.len() > MAX_CHARS * 2 {
            return None;
        }
        // Less than two fifths of it left: something else (an empty box's prompt, say).
        let kept = alignment(&self.typed, text).iter().flatten().count();
        (kept * 5 >= self.typed.len() * 2).then(|| text.to_vec())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Katakana,
    Latin,
    Kanji,
    Other,
}

fn script(c: char) -> Script {
    match c {
        'ァ'..='ヺ' | 'ー' => Script::Katakana,
        'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' | '+' | '#' => Script::Latin,
        c if is_kanji(c) => Script::Kanji,
        _ => Script::Other,
    }
}

/// The only script of `word`; None: mixed, or one that is no name.
fn only_script(word: &[char]) -> Option<Script> {
    let mut letters = word.iter().filter(|c| **c != ' ');
    let first = script(*letters.next()?);
    (first != Script::Other && letters.all(|c| script(*c) == first)).then_some(first)
}

/// One changed place: the characters from..to in each text.
#[derive(Clone, Copy)]
struct Change {
    old: (usize, usize),
    new: (usize, usize),
}

fn changes(old: &[char], new: &[char]) -> Vec<Change> {
    let map = alignment(old, new);
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let ends = map
        .iter()
        .enumerate()
        .filter_map(|(at, from)| from.map(|from| (from, at)))
        .chain(std::iter::once((old.len(), new.len())));
    for (from, at) in ends {
        if from > i || at > j {
            out.push(Change {
                old: (i, from),
                new: (j, at),
            });
        }
        (i, j) = (from + 1, at + 1);
    }
    out
}

/// The change widened to the whole word around it: only the wrong character of a word is
/// changed, but the word is what is registered.
fn whole_word(mut change: Change, old: &[char], new: &[char]) -> Change {
    let edge = |text: &[char], (from, to): (usize, usize), last: bool| {
        (from < to).then(|| script(text[if last { to - 1 } else { from }]))
    };
    let first = [edge(old, change.old, false), edge(new, change.new, false)];
    let last = [edge(old, change.old, true), edge(new, change.new, true)];
    let joins = |c: char, sides: &[Option<Script>; 2]| {
        script(c) != Script::Other && sides.contains(&Some(script(c)))
    };
    while change.old.0 > 0
        && change.new.0 > 0
        && old[change.old.0 - 1] == new[change.new.0 - 1]
        && joins(old[change.old.0 - 1], &first)
    {
        change.old.0 -= 1;
        change.new.0 -= 1;
    }
    while change.old.1 < old.len()
        && change.new.1 < new.len()
        && old[change.old.1] == new[change.new.1]
        && joins(old[change.old.1], &last)
    {
        change.old.1 += 1;
        change.new.1 += 1;
    }
    change
}

fn trimmed(mut word: &[char]) -> &[char] {
    while let [' ' | '　', rest @ ..] = word {
        word = rest;
    }
    while let [rest @ .., ' ' | '　'] = word {
        word = rest;
    }
    word
}

/// One of the words a compound is made of: its length in characters, and how it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub length: usize,
    pub sound: String,
}

/// Two words, divided and read; None when that is not known.
pub type Readings<'a> = &'a dyn Fn(&str, &str) -> Option<[Vec<Piece>; 2]>;

/// The readings of two words as a whole.
fn sounds(wrong: &[char], right: &[char], readings: Readings) -> Option<[Vec<char>; 2]> {
    let text = |word: &[char]| word.iter().collect::<String>();
    let read = |pieces: Vec<Piece>| pieces.iter().flat_map(|p| p.sound.chars()).collect();
    readings(&text(wrong), &text(right)).map(|both| both.map(read))
}

/// How many characters of `a` are left in `b`, and the longer length.
fn in_common(a: &[char], b: &[char]) -> (usize, usize) {
    let same = alignment(a, b).iter().flatten().count();
    (same, a.len().max(b.len()))
}

/// Recognition takes one kanji word for another that sounds like it. Without the readings,
/// only a word of the same length with a third of it changed passes.
fn sounds_alike(wrong: &[char], right: &[char], readings: Readings) -> bool {
    if let Some([a, b]) = sounds(wrong, right, readings) {
        let (same, longest) = in_common(&a, &b);
        return same * 5 >= longest * 4;
    }
    let (same, longest) = in_common(wrong, right);
    wrong.len() == right.len() && (longest - same) * 3 <= longest
}

fn is_misheard(wrong: &[char], right: &[char], readings: Readings) -> bool {
    let fits = |word: &[char]| (MIN_WORD..=MAX_WORD).contains(&word.len());
    if !fits(wrong) || !fits(right) {
        return false;
    }
    // Replaced later inside the right word itself, or undoing it.
    let within = |part: &[char], whole: &[char]| whole.windows(part.len()).any(|w| w == part);
    if (wrong.len() <= right.len() && within(wrong, right))
        || (right.len() <= wrong.len() && within(right, wrong))
    {
        return false;
    }
    let Some(to) = only_script(right) else {
        return false;
    };
    // Only a number changed.
    if !right.iter().any(|c| c.is_alphabetic()) {
        return false;
    }
    // The wrong spelling is one word too: no punctuation, and hiragana only by itself, not
    // the particles and endings of a phrase.
    let word = |c: &char| *c == ' ' || script(*c) != Script::Other;
    let hiragana = |c: &char| ('ぁ'..='ゖ').contains(c) || *c == 'ー';
    if !wrong.iter().all(word) && !wrong.iter().all(hiragana) {
        return false;
    }
    if only_script(wrong) != Some(to) {
        // Heard as another script ("クロード" for "Claude"): but not a phrase cut short.
        return wrong.len() <= right.len() * 2 + 2;
    }
    if to == Script::Kanji {
        return sounds_alike(wrong, right, readings);
    }
    let lower =
        |word: &[char]| -> Vec<char> { word.iter().map(char::to_ascii_lowercase).collect() };
    let (same, longest) = in_common(&lower(wrong), &lower(right));
    same * 2 >= longest
}

/// A short kanji word taken for another of the same sound: 賞 for 衝, 設計 for 赤経. Only
/// with the readings known.
fn is_short_homophone(wrong: &[char], right: &[char], readings: Readings) -> bool {
    let fits = |word: &[char]| {
        (1..=MAX_SHORT).contains(&word.len()) && only_script(word) == Some(Script::Kanji)
    };
    if !fits(wrong) || !fits(right) {
        return false;
    }
    sounds(wrong, right, readings).is_some_and(|[a, b]| {
        let (same, longest) = in_common(&a, &b);
        a == b || (longest >= 4 && same * 4 >= longest * 3)
    })
}

/// The part of a kanji compound in which a word was heard as characters that make none
/// (最大理覚 in 東方最大理覚, for 最大離角): such characters have no reading to compare, and
/// replacing them harms no other word. With the word beside it, as two characters alone
/// could stand across two words (理覚 in 心理覚醒).
fn heard_as_no_word(wrong: &[char], right: &[char], readings: Readings) -> Option<(usize, usize)> {
    let kanji = |word: &[char]| only_script(word) == Some(Script::Kanji);
    if wrong.len() != right.len()
        || !(MIN_WORD..=MAX_WORD).contains(&right.len())
        || !kanji(wrong)
        || !kanji(right)
    {
        return None;
    }
    let differs = |at: &usize| wrong[*at] != right[*at];
    let first = (0..right.len()).find(differs)?;
    let last = (0..right.len()).rfind(differs)?;
    if right[first..=last]
        .iter()
        .any(|c| "一二三四五六七八九十百千".contains(*c))
    {
        return None;
    }
    let text = |word: &[char]| word.iter().collect::<String>();
    let [heard, meant] = readings(&text(wrong), &text(right))?.map(|pieces| {
        let mut at = 0;
        pieces
            .iter()
            .map(|piece| {
                at += piece.length;
                (at - piece.length, at)
            })
            .collect::<Vec<_>>()
    });
    let place = meant
        .iter()
        .position(|(from, to)| *from <= first && last < *to && to - from >= 2)?;
    let (from, to) = meant[place];
    if !(from..to).all(|at| heard.contains(&(at, at + 1))) {
        return None;
    }
    let whole = if place > 0 {
        (meant[place - 1].0, to)
    } else {
        (from, meant.get(place + 1).map_or(to, |next| next.1))
    };
    let changed = (whole.0..whole.1).filter(differs).count();
    let length = whole.1 - whole.0;
    (length >= MIN_WORD && changed * 2 <= length).then_some(whole)
}

/// Words that stand near anything and tell nothing of the subject.
const EVERYDAY: &[&str] = &[
    "今日", "明日", "昨日", "今年", "来年", "去年", "昨年", "今月", "来月", "先月", "今週", "来週",
    "先週", "今回", "前回", "次回", "今夜", "今晩", "毎日", "毎年", "最近", "最初", "最後", "午前",
    "午後", "時間", "時期", "自分", "場合", "予定", "確認", "全部", "一番",
];

/// The names and terms nearest to from..to in its sentence, the nearest first.
fn clues(text: &[char], from: usize, to: usize) -> Vec<String> {
    let (before, after) = sentence_around(text, from, to);
    let words = |part: &[char]| -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (at, c) in part.iter().enumerate() {
            match out.last_mut() {
                Some((_, end)) if *end == at && script(part[at - 1]) == script(*c) => *end += 1,
                _ => out.push((at, at + 1)),
            }
        }
        out
    };
    let mut found: Vec<(usize, String)> = Vec::new();
    for (part, is_before) in [(before, true), (after, false)] {
        for (start, end) in words(part) {
            let word = &part[start..end];
            let long_enough = match script(word[0]) {
                Script::Kanji => word.len() >= 2,
                Script::Katakana | Script::Latin => word.len() >= 3,
                Script::Other => false,
            };
            let text: String = word.iter().collect();
            if long_enough
                && word.iter().any(|c| c.is_alphabetic())
                && !EVERYDAY.contains(&text.as_str())
                && !found.iter().any(|(_, known)| *known == text)
            {
                let away = if is_before { part.len() - end } else { start };
                found.push((away, text));
            }
        }
    }
    found.sort_by_key(|(away, _)| *away);
    found.truncate(MAX_CLUES);
    found.into_iter().map(|(_, word)| word).collect()
}

/// The words corrected between the typed text and what the user left of it.
pub fn find(typed: &[char], left: &[char], readings: Readings) -> Vec<Candidate> {
    if typed.len() > MAX_CHARS || left.len() > MAX_CHARS * 2 || typed == left {
        return Vec::new();
    }
    let changed = changes(typed, left);
    if changed.len() > MAX_CHANGES {
        return Vec::new();
    }
    let mut words: Vec<Change> = Vec::new();
    for change in changed {
        let change = whole_word(change, typed, left);
        match words.last_mut() {
            // Two characters of one word.
            Some(last) if change.old.0 < last.old.1 || change.new.0 < last.new.1 => {
                last.old.1 = last.old.1.max(change.old.1);
                last.new.1 = last.new.1.max(change.new.1);
            }
            _ => words.push(change),
        }
    }
    let mut out: Vec<Candidate> = Vec::new();
    for Change { old, new } in words {
        let (mut wrong, mut right) = (trimmed(&typed[old.0..old.1]), trimmed(&left[new.0..new.1]));
        let near = if is_misheard(wrong, right, readings) {
            Vec::new()
        } else if is_short_homophone(wrong, right, readings) {
            let near = clues(left, new.0, new.1);
            if near.is_empty() {
                continue;
            }
            near
        } else if let Some((from, to)) = heard_as_no_word(wrong, right, readings) {
            (wrong, right) = (&wrong[from..to], &right[from..to]);
            Vec::new()
        } else {
            continue;
        };
        let candidate = Candidate {
            term: right.iter().collect(),
            alias: wrong.iter().collect(),
            near,
        };
        if !out.iter().any(|known| known.alias == candidate.alias) {
            out.push(candidate);
        }
    }
    out.truncate(MAX_FOUND);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(typed: &str, left: &str) -> Vec<(String, String)> {
        found_with(typed, left, &|_, _| None)
    }

    fn found_with(typed: &str, left: &str, readings: Readings) -> Vec<(String, String)> {
        find(&plain(typed), &plain(left), readings)
            .into_iter()
            .map(|candidate| (candidate.alias, candidate.term))
            .collect()
    }

    /// Words divided by "/", each with its reading after "=".
    fn pieces(word: &str) -> Vec<Piece> {
        word.split('/')
            .map(|piece| {
                let (text, sound) = piece.split_once('=').unwrap();
                Piece {
                    length: text.chars().count(),
                    sound: sound.to_owned(),
                }
            })
            .collect()
    }

    /// Two words of one piece each, by their readings.
    fn whole(words: [&str; 2], read: impl Fn(&str) -> &'static str) -> Option<[Vec<Piece>; 2]> {
        Some(words.map(|word| pieces(&format!("{word}={}", read(word)))))
    }

    fn one(alias: &str, term: &str) -> Vec<(String, String)> {
        vec![(alias.into(), term.into())]
    }

    #[test]
    fn a_corrected_name_is_found_as_a_whole_word() {
        let cases = [
            (
                "今日はクロードの使い方です。",
                "今日はClaudeの使い方です。",
                "クロード",
                "Claude",
            ),
            // One character of the word was changed.
            (
                "ボイスウィーブを開きます。",
                "ボイスウェーブを開きます。",
                "ボイスウィーブ",
                "ボイスウェーブ",
            ),
            (
                "設備の減価焼却を計上します。",
                "設備の減価償却を計上します。",
                "減価焼却",
                "減価償却",
            ),
            (
                "cloudに聞いてみます。",
                "Claudeに聞いてみます。",
                "cloud",
                "Claude",
            ),
            (
                "githubに上げます。",
                "GitHubに上げます。",
                "github",
                "GitHub",
            ),
            // The right name has a space.
            (
                "次はクロードコードで直します。",
                "次はClaude Codeで直します。",
                "クロードコード",
                "Claude Code",
            ),
            (
                "くろーどに頼みます。",
                "Claudeに頼みます。",
                "くろーど",
                "Claude",
            ),
        ];
        for (typed, left, alias, term) in cases {
            assert_eq!(found(typed, left), one(alias, term), "{typed}");
        }
    }

    #[test]
    fn a_kanji_word_is_judged_by_its_sound() {
        let readings = |a: &str, b: &str| {
            let read = |word: &str| match word {
                "回帰日食" | "皆既日食" => "かいきにっしょく",
                "確認事項" => "かくにんじこう",
                "注意事項" => "ちゅういじこう",
                "第一回" => "だいいっかい",
                "第二回" => "だいにかい",
                other => panic!("{other}"),
            };
            whole([a, b], read)
        };
        let found = |typed, left| found_with(typed, left, &readings);
        assert_eq!(
            found("来年の回帰日食を見ます。", "来年の皆既日食を見ます。"),
            one("回帰日食", "皆既日食")
        );
        assert!(found("確認事項を送ります。", "注意事項を送ります。").is_empty());
        // Close in writing, but another word.
        assert!(found("第一回を開きます。", "第二回を開きます。").is_empty());
    }

    /// Divided and read as Windows does.
    #[test]
    fn characters_that_make_no_word_are_taken_with_the_word_beside_them() {
        let readings = |a: &str, b: &str| {
            Some([a, b].map(|word| {
                pieces(match word {
                    "東方最大理覚" => "東方=とうほう/最大=さいだい/理=り/覚=さとる",
                    "東方最大離角" => "東方=とうほう/最大=さいだい/離角=りかく",
                    "西方最大理覚" => "西方=せいほう/最大=さいだい/理=り/覚=さとる",
                    "西方最大離角" => "西方=せいほう/最大=さいだい/離角=りかく",
                    "第一回" => "第=だい/一=いち/回=かい",
                    "第二回" => "第=だい/二=に/回=かい",
                    "会議室" => "会議室=かいぎしつ",
                    "会議場" => "会議場=かいぎじょう",
                    "確認事項" => "確認=かくにん/事項=じこう",
                    "注意事項" => "注意=ちゅうい/事項=じこう",
                    other => panic!("{other}"),
                })
            }))
        };
        let found = |typed, left| found_with(typed, left, &readings);
        assert_eq!(
            found(
                "東方最大理覚と西方最大理覚です。",
                "東方最大離角と西方最大離角です。"
            ),
            one("最大理覚", "最大離角")
        );
        for (typed, left) in [
            ("第一回です。", "第二回です。"),
            ("会議室です。", "会議場です。"),
            ("確認事項です。", "注意事項です。"),
        ] {
            assert!(found(typed, left).is_empty(), "{typed}");
        }
    }

    #[test]
    fn a_short_word_comes_with_the_words_around_it() {
        let readings = |a: &str, b: &str| {
            let read = |word: &str| match word {
                "賞" | "衝" => "しょう",
                "設計" => "せっけい",
                "赤経" => "せきけい",
                "本" => "ほん",
                "会議" => "かいぎ",
                "会社" => "かいしゃ",
                other => panic!("{other}"),
            };
            whole([a, b], read)
        };
        let near = |typed: &str, left: &str| -> Vec<(String, String, Vec<String>)> {
            find(&plain(typed), &plain(left), &readings)
                .into_iter()
                .map(|found| (found.alias, found.term, found.near))
                .collect()
        };
        let one = |alias: &str, term: &str, near: &[&str]| {
            let near = near.iter().map(|word| (*word).to_owned()).collect();
            vec![(alias.to_owned(), term.to_owned(), near)]
        };
        assert_eq!(
            near("来月、土星が賞を迎えます。", "来月、土星が衝を迎えます。"),
            one("賞", "衝", &["土星"])
        );
        assert_eq!(
            near("この星の設計と赤緯です。", "この星の赤経と赤緯です。"),
            one("設計", "赤経", &["赤緯"])
        );
        // Nothing around it says when, another sentence does not count, another sound.
        assert!(near("これは賞です。", "これは衝です。").is_empty());
        assert!(near("土星です。これは賞です。", "土星です。これは衝です。").is_empty());
        assert!(near("土星の賞です。", "土星の本です。").is_empty());
        assert!(near("土星の会議です。", "土星の会社です。").is_empty());
    }

    #[test]
    fn several_names_are_found_and_what_was_written_on_is_not() {
        assert_eq!(
            found(
                "クロードとオラマを使います。",
                "ClaudeとOllamaを使います。あとで結果を送ります。",
            ),
            vec![
                ("クロード".to_owned(), "Claude".to_owned()),
                ("オラマ".to_owned(), "Ollama".to_owned()),
            ]
        );
    }

    #[test]
    fn other_changes_are_not_suggested() {
        for (typed, left) in [
            // Nothing changed, something added, something deleted.
            ("明日の会議です。", "明日の会議です。"),
            ("明日の会議です。", "明日の10時の会議です。"),
            ("えっと明日の会議です。", "明日の会議です。"),
            // Punctuation, particles, numbers, short words.
            ("資料を送ります。", "資料を送ります！"),
            ("資料を送ります。", "資料は送ります。"),
            ("会議は1230です。", "会議は1530です。"),
            ("これは賞です。", "これは衝です。"),
            ("設計を見ます。", "赤経を見ます。"),
            // Another word, not a misheard one.
            ("ミーティングを開きます。", "カンファレンスを開きます。"),
            ("確認事項を送ります。", "注意事項を送ります。"),
            ("打ち合わせをします。", "会議をします。"),
            // The right word holds the wrong one: it would be replaced in itself.
            ("サーバを直します。", "サーバーを直します。"),
            // A phrase cut down to a name.
            (
                "この前お話しした新しい道具を使います。",
                "この前Codexを使います。",
            ),
        ] {
            assert!(found(typed, left).is_empty(), "{typed} -> {left}");
        }
    }

    #[test]
    fn a_rewritten_text_gives_nothing() {
        assert!(found(
            "クロードを使うと、とても早く、しかも簡単に、文章が、きれいに、書けると、思います。",
            "Claudeなら、早くて、簡単で、文も、整って、書ける、でしょう？",
        )
        .is_empty());
    }

    #[test]
    fn the_text_is_found_again_between_what_was_there() {
        let shown = plain("前の行です。\r\nクロードを使います。\n次の行です。");
        let typed = plain("クロードを使います。");
        let place = Place::find(&typed, &shown).unwrap();
        assert_eq!(place.now(&shown).as_deref(), Some(&typed[..]));
        // The text above grew, and the word was corrected.
        let later = plain("ずっと前の行。前の行です。Claudeを使います。次の行です。");
        assert_eq!(place.now(&later), Some(plain("Claudeを使います。")));
        // Another text box, or an emptied one.
        assert_eq!(place.now(&plain("別の欄")), None);
    }

    #[test]
    fn a_sent_message_is_gone_and_not_a_correction() {
        let typed = plain("クロードを使います。");
        let place = Place::find(&typed, &typed).unwrap();
        assert_eq!(place.now(&[]), None);
        assert_eq!(place.now(&plain("メッセージを入力")), None);
        // Written on after it.
        assert_eq!(
            place.now(&plain("Claudeを使います。よろしく。")),
            Some(plain("Claudeを使います。よろしく。"))
        );
    }

    #[test]
    fn the_last_of_two_same_texts_is_followed_and_short_ones_are_not() {
        let shown = plain("同じ文です。同じ文です。");
        assert_eq!(
            Place::find(&plain("同じ文です。"), &shown).unwrap().start,
            6
        );
        assert!(Place::find(&plain("はい"), &plain("はい")).is_none());
    }
}
