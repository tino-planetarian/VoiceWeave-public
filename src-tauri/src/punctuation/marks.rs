//! Taking only the marks (、/。) from a model's answer and putting them into the
//! recognized words, which stay exactly as they were.

use crate::ollama::OllamaError;

const SENTENCE_MARKS: [char; 6] = ['、', '。', '？', '！', '?', '!'];
/// Characters no sentence or phrase starts with: a mark the model put before one is not used.
pub(super) const NEVER_STARTS: [char; 17] = [
    'っ', 'ゃ', 'ゅ', 'ょ', 'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ん', 'ー', 'を', 'ッ', 'ャ', 'ュ', 'ョ',
    'ン',
];
/// The answer must line up with this share of the original's characters to be used.
const MIN_ALIGNED_PERCENT: usize = 90;
/// Longer texts are not aligned (the table grows with the square of the length: 8 MB here).
pub(super) const MAX_ALIGN_CHARS: usize = 2000;

fn is_mark(c: char) -> bool {
    SENTENCE_MARKS.contains(&c) || c.is_whitespace()
}

/// Stretches (char ranges) of at least `min_run` characters without any mark.
pub(super) fn unmarked_runs(chars: &[char], min_run: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for index in 0..=chars.len() {
        let mark = chars
            .get(index)
            .is_none_or(|c| SENTENCE_MARKS.contains(c) || *c == '\n');
        if mark {
            if index - start >= min_run {
                out.push(start..index);
            }
            start = index + 1;
        }
    }
    out
}

/// Take only the marks (、/。) from the model's answer and put them into the original text,
/// which is otherwise kept exactly: every character, and every mark it already has.
/// - A mark is used only where the characters on both sides of it line up with the
///   original, so a word the model rewrote nearby does not move it. An answer that lines
///   up with less than 90% of the original, or adds more than 10%, is refused.
/// - 。 replaces a 、 the original has at that place; 、 goes only where it has no mark.
/// - A 。 at the very end is kept only after a polite sentence ending (a part recognized
///   while speaking may stop mid-sentence); a 、 at the end is not used.
///
/// Until 2026-12-12 the answer was typed as it was and refused if any character differed:
/// gemma3:4b rewrote a character in 10 of 24 synthetic texts, which then got no AI marks.
/// The model's characters are never used (design §9: insert marks, never rewrite words).
fn place_marks(original: &str, answer: &str) -> Result<String, OllamaError> {
    let answer = answer.trim();
    if answer.is_empty() {
        return Err(OllamaError::Empty);
    }
    let source: Vec<char> = original.chars().collect();
    let bare: Vec<char> = source.iter().copied().filter(|&c| !is_mark(c)).collect();
    // The answer's characters, and after how many of them it put each 。 and 、.
    let mut said: Vec<char> = Vec::new();
    let (mut stops, mut commas) = (Vec::new(), Vec::new());
    for c in answer.chars() {
        match c {
            '。' => stops.push(said.len()),
            '、' => commas.push(said.len()),
            c if !is_mark(c) => said.push(c),
            _ => {}
        }
    }
    if bare.is_empty() || bare.len() > MAX_ALIGN_CHARS || said.len() > MAX_ALIGN_CHARS {
        return Err(OllamaError::Changed);
    }
    let pairs = align(&said, &bare);
    let lined_up = pairs.iter().flatten().count();
    if lined_up * 100 < bare.len() * MIN_ALIGNED_PERCENT
        || (said.len() - lined_up) * 100 > bare.len() * (100 - MIN_ALIGNED_PERCENT)
    {
        return Err(OllamaError::Changed);
    }
    // A mark after `k` of the answer's characters, as "after this many of the original's".
    let place = |k: usize| -> Option<usize> {
        let end = pairs[k.checked_sub(1)?]? + 1;
        let next_lines_up = if k == said.len() {
            end == bare.len()
        } else {
            pairs[k] == Some(end)
        };
        next_lines_up.then_some(end)
    };
    let ends: Vec<usize> = stops
        .iter()
        .filter_map(|&k| place(k))
        .filter(|&end| match bare.get(end) {
            None => crate::text::postprocess::ends_politely(&bare),
            Some(next) => !NEVER_STARTS.contains(next),
        })
        .collect();
    let pauses: Vec<usize> = commas
        .iter()
        .filter_map(|&k| place(k))
        .filter(|end| {
            bare.get(*end)
                .is_some_and(|next| !NEVER_STARTS.contains(next))
        })
        .filter(|end| !ends.contains(end))
        .collect();
    let mut out = String::with_capacity(original.len() + (ends.len() + pauses.len()) * 3);
    let (mut count, mut index) = (0, 0);
    while index < source.len() {
        let c = source[index];
        out.push(c);
        index += 1;
        if is_mark(c) {
            continue;
        }
        count += 1;
        let stop = ends.contains(&count);
        if !stop && !pauses.contains(&count) {
            continue;
        }
        // The marks (and spaces) the original has here, up to its next character.
        let mut gap: Vec<char> = Vec::new();
        while index < source.len() && is_mark(source[index]) {
            gap.push(source[index]);
            index += 1;
        }
        let has_mark = gap.iter().any(|m| SENTENCE_MARKS.contains(m));
        if stop && !gap.iter().any(|m| SENTENCE_MARKS[1..].contains(m)) {
            match gap.iter().position(|&m| m == '、') {
                Some(comma) => gap[comma] = '。',
                None => out.push('。'),
            }
        } else if !stop && !has_mark {
            out.push('、');
        }
        out.extend(gap);
    }
    Ok(out)
}

/// Line up two character sequences (longest common subsequence): for each character of
/// `said`, the index of the `bare` character it matches, if any.
fn align(said: &[char], bare: &[char]) -> Vec<Option<usize>> {
    let (n, m) = (said.len(), bare.len());
    let mut table = vec![0_u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if said[i] == bare[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let mut pairs = vec![None; n];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if said[i] == bare[j] {
            pairs[i] = Some(j);
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// Line the model's answer up with the runs: one answer line a run when the model kept the
/// lines, else the whole answer against all of them. An answer cut by the deadline
/// (`done` false) is used as far as it goes.
pub(super) fn place_lines(
    runs: &[String],
    answer: &str,
    done: bool,
) -> Vec<Result<String, OllamaError>> {
    let answer = answer.trim_start();
    let cut = !done && !answer.ends_with('\n');
    let lines: Vec<&str> = answer
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let trim = |text: String| text.trim_end_matches(['、', '。']).to_owned();
    let kept_lines = if done {
        lines.len() == runs.len()
    } else {
        lines.len() <= runs.len()
    };
    let by_line: Option<Vec<Result<String, OllamaError>>> = kept_lines.then(|| {
        runs.iter()
            .enumerate()
            .map(|(index, run)| match lines.get(index) {
                None => Err(OllamaError::Timeout),
                Some(line) if cut && index + 1 == lines.len() => place_prefix(run, line).map(trim),
                Some(line) => place_marks(run, line).map(trim),
            })
            .collect()
    });
    // A line that does not match its stretch: the model joined or dropped lines, so the
    // lines are not trusted and the whole answer is lined up with all the stretches
    // instead (review 2026-12-17, A5-02/C5-05).
    if let Some(by_line) = &by_line {
        if !by_line
            .iter()
            .any(|placed| matches!(placed, Err(OllamaError::Changed)))
        {
            return by_line.clone();
        }
    }
    let joined = runs.join("\n");
    let placed = if done {
        place_marks(&joined, answer)
    } else {
        place_prefix(&joined, answer)
    };
    match placed {
        Ok(placed) => placed
            .split('\n')
            .zip(runs)
            .map(|(piece, run)| {
                let piece = trim(piece.to_owned());
                if !done && piece == *run {
                    Err(OllamaError::Timeout)
                } else {
                    Ok(piece)
                }
            })
            .collect(),
        Err(_) if by_line.is_some() => by_line.unwrap_or_default(),
        Err(error) => runs.iter().map(|_| Err(error)).collect(),
    }
}

/// The marks of an answer cut short, on as much of `original` as it covers; the rest of
/// `original` is unchanged. Timeout when it covers too little to line up.
fn place_prefix(original: &str, partial: &str) -> Result<String, OllamaError> {
    let said = partial.chars().filter(|&c| !is_mark(c)).count();
    if said < 4 {
        return Err(OllamaError::Timeout);
    }
    let mut count = 0;
    let cut = original
        .char_indices()
        .find(|&(_, c)| {
            if !is_mark(c) {
                count += 1;
            }
            count > said
        })
        .map_or(original.len(), |(index, _)| index);
    let placed = place_marks(&original[..cut], partial)?;
    // A mark the answer put at its very end may belong to a word it had not finished.
    let placed = if cut < original.len() {
        placed.trim_end_matches(['、', '。']).to_owned()
    } else {
        placed
    };
    Ok(placed + &original[cut..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmarked_runs_are_found_between_marks() {
        let chars: Vec<char> = "あいうえおかきくけこ。さしす\nたちつてとなにぬねの"
            .chars()
            .collect();
        assert_eq!(unmarked_runs(&chars, 10), vec![0..10, 15..25]);
        assert!(unmarked_runs(&chars, 11).is_empty());
    }

    #[test]
    fn stretches_take_the_marks_of_their_own_answer_line() {
        let runs = vec![
            "今日は雨だったので家にいた".to_owned(),
            "明日は晴れるらしいので出かける".to_owned(),
        ];
        // One line a stretch; a mark at a line's end is dropped (a mark follows anyway).
        let answer = "今日は雨だったので、家にいた。\n明日は晴れるらしいので、出かける。\n";
        assert_eq!(
            place_lines(&runs, answer, true),
            vec![
                Ok("今日は雨だったので、家にいた".to_owned()),
                Ok("明日は晴れるらしいので、出かける".to_owned()),
            ]
        );
        // Cut by the deadline in the second line: used as far as it goes, the rest kept.
        let answer = "今日は雨だったので、家にいた。\n明日は晴れるらしいので、出";
        assert_eq!(
            place_lines(&runs, answer, false),
            vec![
                Ok("今日は雨だったので、家にいた".to_owned()),
                Ok("明日は晴れるらしいので、出かける".to_owned()),
            ]
        );
        // Cut in the first line: the second was not reached.
        let answer = "今日は雨だったので、家";
        assert_eq!(
            place_lines(&runs, answer, false),
            vec![
                Ok("今日は雨だったので、家にいた".to_owned()),
                Err(OllamaError::Timeout),
            ]
        );
        // The model joined the lines: the whole answer is lined up with both.
        let answer = "今日は雨だったので、家にいた。明日は晴れるらしいので、出かける。";
        assert_eq!(
            place_lines(&runs, answer, true),
            vec![
                Ok("今日は雨だったので、家にいた".to_owned()),
                Ok("明日は晴れるらしいので、出かける".to_owned()),
            ]
        );
        // A rewritten line is not used; the other one is.
        let answer = "きょうはあめだったのでいえにいました。\n明日は晴れるらしいので、出かける。";
        let placed = place_lines(&runs, answer, true);
        assert_eq!(placed[0], Err(OllamaError::Changed));
        assert_eq!(placed[1], Ok("明日は晴れるらしいので、出かける".to_owned()));
        // Joined lines and cut by the deadline: the first stretch keeps its marks
        // (review 2026-12-17, A5-02).
        let answer = "今日は雨だったので、家にいた。明日は晴れるらしいので、出";
        assert_eq!(
            place_lines(&runs, answer, false),
            vec![
                Ok("今日は雨だったので、家にいた".to_owned()),
                Ok("明日は晴れるらしいので、出かける".to_owned()),
            ]
        );
    }

    #[test]
    fn an_answer_cut_short_marks_only_what_it_covered() {
        assert_eq!(
            place_prefix("今日は雨だったので家にいた", "今日は雨だったので、家"),
            Ok("今日は雨だったので、家にいた".to_owned())
        );
        // Its last mark may belong to an unfinished word: dropped.
        assert_eq!(
            place_prefix("今日は雨だったので家にいた", "今日は雨だった、"),
            Ok("今日は雨だったので家にいた".to_owned())
        );
        assert_eq!(
            place_prefix("今日は雨だった", "今日"),
            Err(OllamaError::Timeout)
        );
    }

    #[test]
    fn only_the_models_marks_are_taken_and_the_words_stay_the_originals() {
        let original = "明日の会議は四時からなので田中さんに伝えてください";
        assert_eq!(
            place_marks(
                original,
                "明日の会議は四時からなので、田中さんに伝えてください。"
            ),
            Ok("明日の会議は四時からなので、田中さんに伝えてください。".to_owned())
        );
        // A rewritten number no longer throws the answer away: its marks are used, its
        // characters are not.
        assert_eq!(
            place_marks(
                original,
                "明日の会議は4時からなので、田中さんに伝えてください。"
            ),
            Ok("明日の会議は四時からなので、田中さんに伝えてください。".to_owned())
        );
        // A mark right next to a rewritten character is not used: where it belongs is unsure.
        assert_eq!(
            place_marks("会議は四時ですそれから", "会議は4。時です。それから"),
            Ok("会議は四時です。それから".to_owned())
        );
        // An answer that lines up with less than 90% of the original is refused.
        assert_eq!(
            place_marks(original, "会議は四時から。伝えてください。"),
            Err(OllamaError::Changed)
        );
        assert_eq!(
            place_marks(
                "今日は晴れです",
                "今日は晴れていて、とても気持ちのいい一日になりそうです。"
            ),
            Err(OllamaError::Changed)
        );
        assert_eq!(place_marks("x", "  "), Err(OllamaError::Empty));
    }

    #[test]
    fn a_full_stop_replaces_the_originals_comma_and_existing_marks_stay() {
        // 。 takes the place of 、; 、 goes only where the original has no mark; the
        // original's own marks and spaces stay even when the model dropped them.
        assert_eq!(
            place_marks(
                "会議は三時からです、場所は二階ですが資料は各自で",
                "会議は三時からです。場所は二階ですが、資料は各自で"
            ),
            Ok("会議は三時からです。場所は二階ですが、資料は各自で".to_owned())
        );
        assert_eq!(
            place_marks("はい、分かりました？ では", "はい分かりました。では"),
            Ok("はい、分かりました？ では".to_owned())
        );
    }

    #[test]
    fn marks_at_the_edges_are_used_only_where_they_can_stand() {
        // Nothing before the first character; a 。 at the end only after a polite ending
        // (a part recognized while speaking may stop mid-sentence); no 、 at the end.
        assert_eq!(
            place_marks("今日は晴れです", "。今日は晴れです。"),
            Ok("今日は晴れです。".to_owned())
        );
        assert_eq!(
            place_marks(
                "資料を送りますので確認して",
                "資料を送りますので、確認して。"
            ),
            Ok("資料を送りますので、確認して".to_owned())
        );
        assert_eq!(
            place_marks("資料を送ります", "資料を送ります、"),
            Ok("資料を送ります".to_owned())
        );
        // No mark before a character no phrase starts with.
        assert_eq!(
            place_marks("行ってきますっていう", "行ってきます。っていう"),
            Ok("行ってきますっていう".to_owned())
        );
    }
}
