//! Which commas end a sentence: the model judges the places the rules cannot decide.

use super::marks::NEVER_STARTS;
use crate::ollama::{self, Kind, OllamaError, Request};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Asks the model only where a sentence may end (2026-12-13, step 2 of the punctuation
/// work): small models answer a yes/no per place better and faster than they rewrite a
/// whole text, and the answer is a short list of numbers.
const PROMPT: &str = "あなたは日本語の書き起こしの文の切れ目を判断する係です。文章の中の [1] [2] のような番号は、文が終わるかもしれない「、」です。
それぞれの番号の「、」で文が終わる（「。」にするのが自然な）ときだけ、その番号を ends に入れてください。
- 文が続く場所（「〜ですが」「〜ので」「〜して」「〜けど」の後、言葉の途中など）は入れない。
- 迷ったら入れない。
JSONだけで答えてください。";

/// At most this many places are asked about at once.
const MAX_CANDIDATES: usize = 60;

/// Where a sentence may end in `chars`: a 、 after a plain ending (…た、…だ、…る、), which
/// may be a 。 the recognizer wrote as a pause (the rules already close polite endings, and
/// spaces have become 、). Returns the index of each such 、.
///
/// Places without any mark (…読んだ本が) were tried as well and dropped: the model then
/// cut noun phrases (読んだ。本が), 3 of 10 of its 。 wrong (2026-12-13, casual set).
pub(super) fn candidates_in(chars: &[char]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut sentence_start = 0;
    for (index, &c) in chars.iter().enumerate() {
        match c {
            '。' | '？' | '！' | '?' | '!' | '\n' => sentence_start = index + 1,
            // After …ので、…ですが、…て、 the model said "ends" far too often (dev set:
            // precision 0.67), so only a comma after a plain ending is asked about.
            '、' if comma_may_end(&chars[sentence_start..index]) => {
                out.push(index);
                sentence_start = index + 1;
            }
            _ => {}
        }
    }
    out.truncate(MAX_CANDIDATES);
    out
}

/// Whether the words before a comma may end a sentence: a plain ending (た だ る ね よ ん
/// う), but not a connective or an opener (…たら …ので …ただ …また).
fn comma_may_end(before: &[char]) -> bool {
    const ENDS: [char; 7] = ['た', 'だ', 'る', 'ね', 'よ', 'ん', 'う'];
    const NOT: [&str; 6] = ["たら", "ので", "ただ", "また", "あと", "まだ"];
    let Some(last) = before.last() else {
        return false;
    };
    before.len() >= 4
        && ENDS.contains(last)
        && !NOT.iter().any(|word| {
            let word: Vec<char> = word.chars().collect();
            before.ends_with(&word)
        })
}

/// The text with each candidate comma numbered, for the model: …雨だった、[1]駅まで…
fn numbered(chars: &[char], candidates: &[usize]) -> String {
    let mut out = String::with_capacity(chars.len() * 3 + candidates.len() * 5);
    for (index, &c) in chars.iter().enumerate() {
        out.push(c);
        if let Some(number) = candidates.iter().position(|&k| k == index) {
            out.push_str(&format!("[{}]", number + 1));
        }
    }
    out
}

/// Turn the candidate commas the model chose into 。. Nothing else changes; a 。 never goes
/// before a character no sentence starts with.
fn close(chars: &[char], candidates: &[usize], ends: &[usize]) -> String {
    let chosen: Vec<usize> = ends
        .iter()
        .filter_map(|&number| candidates.get(number.checked_sub(1)?).copied())
        .collect();
    chars
        .iter()
        .enumerate()
        .map(|(index, &c)| {
            let can_start = chars
                .get(index + 1)
                .is_some_and(|next| !NEVER_STARTS.contains(next));
            if c == '、' && chosen.contains(&index) && can_start {
                '。'
            } else {
                c
            }
        })
        .collect()
}

/// The text with the 、 that end a sentence made 。, by `deadline` and unless `abandoned`.
/// `load_ms` gets the time the model took to load. Ok(text unchanged) when there is
/// nothing to ask.
pub fn judge_sentence_ends(
    endpoint: &str,
    model: &str,
    text: &str,
    deadline: Instant,
    abandoned: &dyn Fn() -> bool,
    load_ms: &mut Option<u64>,
) -> Result<String, OllamaError> {
    let chars: Vec<char> = text.chars().collect();
    let candidates = candidates_in(&chars);
    if candidates.is_empty() {
        return Ok(text.to_owned());
    }
    let request = Request {
        model,
        system: PROMPT,
        user: &numbered(&chars, &candidates),
        kind: Kind::Exact {
            max_tokens: candidates.len() * 4 + 24,
            format: Some(json!({
                "type": "object",
                "properties": {"ends": {"type": "array", "items": {"type": "integer"}}},
                "required": ["ends"],
            })),
        },
    };
    let answer = ollama::ask_until(endpoint, &request, deadline, abandoned)?;
    *load_ms = answer.load_ms;
    if !answer.done {
        return Err(OllamaError::Timeout);
    }
    let answer: Value =
        serde_json::from_str(answer.content.trim()).map_err(|_| OllamaError::BadResponse)?;
    let ends: Vec<usize> = answer["ends"]
        .as_array()
        .ok_or(OllamaError::BadResponse)?
        .iter()
        .filter_map(|n| n.as_u64().map(|n| n as usize))
        .collect();
    Ok(close(&chars, &candidates, &ends))
}

/// About how long the judging of `candidates` places in a text of `chars` characters
/// takes on a GTX 1660 Ti (2026-12-14): reading the instructions and the text, then a few
/// numbers. Its answer is used only whole, so it is not asked without this much time left:
/// a judging cut by the time limit only made the user wait.
pub(super) fn judge_time(chars: usize, candidates: usize) -> Duration {
    Duration::from_millis(450 + chars as u64 * 3 + candidates as u64 * 40)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commas_after_plain_endings_are_asked_about_and_only_they_become_full_stops() {
        let text = "今日は朝から雨だった、駅まで歩いたので、靴が濡れた、たら、午後は晴れた";
        let chars: Vec<char> = text.chars().collect();
        let candidates = candidates_in(&chars);
        let around: Vec<String> = candidates
            .iter()
            .map(|&k| chars[k.saturating_sub(2)..k].iter().collect())
            .collect();
        // …ので、 is a connective; 、たら、 is too short to be a sentence.
        assert_eq!(around, ["った", "れた"]);
        assert_eq!(
            numbered(&chars, &candidates),
            "今日は朝から雨だった、[1]駅まで歩いたので、靴が濡れた、[2]たら、午後は晴れた"
        );
        assert_eq!(
            close(&chars, &candidates, &[1, 2, 7, 0]),
            "今日は朝から雨だった。駅まで歩いたので、靴が濡れた。たら、午後は晴れた"
        );
        // Never a 。 before a character no sentence starts with.
        let chars: Vec<char> = "雨が降っていた、んで傘を持った".chars().collect();
        let candidates = candidates_in(&chars);
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            close(&chars, &candidates, &[1]),
            "雨が降っていた、んで傘を持った"
        );
    }
}
