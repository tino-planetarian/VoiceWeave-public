//! Words nobody meant to write: a phrase the recognizer repeated over and over, the
//! closing lines it knows from subtitles, and the speaker's hesitations.

use super::MARKS;

/// A run is collapsed only when its unit repeats at least this many times in a row.
const MIN_REPEATS: usize = 4;
/// Longest repeated unit looked for, in characters.
const MAX_REPEAT_UNIT: usize = 30;

/// Collapse a phrase that Whisper wrote over and over in a row (a known decoding loop:
/// "卒がなく、卒がなく、…" fifty times for one spoken phrase, 2026-10-10) into a single
/// occurrence, and say whether anything was collapsed. Only runs of at least
/// `MIN_REPEATS` copies of a unit of 2 or more characters are touched, so ordinary
/// repetition ("はいはい", "どんどん") stays.
pub fn collapse_repeats(text: &str) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut collapsed = false;
    let mut i = 0;
    while i < chars.len() {
        // The unit that covers the most characters with MIN_REPEATS or more copies.
        let mut best: Option<(usize, usize)> = None;
        for unit in 2..=MAX_REPEAT_UNIT.min((chars.len() - i) / MIN_REPEATS) {
            let mut copies = 1;
            while i + (copies + 1) * unit <= chars.len()
                && chars[i + copies * unit..i + (copies + 1) * unit] == chars[i..i + unit]
            {
                copies += 1;
            }
            if copies >= MIN_REPEATS && best.is_none_or(|(u, c)| unit * copies > u * c) {
                best = Some((unit, copies));
            }
        }
        match best {
            Some((unit, copies)) => {
                out.extend(&chars[i..i + unit]);
                i += unit * copies;
                collapsed = true;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    (out, collapsed)
}

/// Stock closing lines Whisper writes over trailing silence (learned from video
/// subtitles). Nobody dictates them, so one standing at the very end is removed.
/// Longest first. Only these exact lines; nothing inside the text is touched.
const SUBTITLE_TAILS: [&str; 7] = [
    "最後までご視聴いただきありがとうございました",
    "最後までご視聴ありがとうございました",
    "ご視聴いただきありがとうございました",
    "チャンネル登録よろしくお願いします",
    "ご視聴ありがとうございました",
    "チャンネル登録お願いします",
    "ご清聴ありがとうございました",
];

/// Remove a stock subtitle line from the end of the text (with its trailing marks), and
/// say whether one was removed. Fast speech gives no 。 before it, so it is matched at
/// the end regardless of what precedes it. A text that is only such a line becomes empty
/// (it was silence). Design §9 exception, decided with the user on 2026-10-06.
pub fn remove_subtitle_tail(text: &str) -> (String, bool) {
    let trimmed = text.trim_end_matches(|c: char| c.is_whitespace() || MARKS.contains(&c));
    for tail in SUBTITLE_TAILS {
        if let Some(rest) = trimmed.strip_suffix(tail) {
            return (rest.trim_end().to_owned(), true);
        }
    }
    (text.to_owned(), false)
}

/// Hesitations removed by `remove_fillers`. Only unmistakable forms: "ええ" (yes),
/// "あの" (that), "まあ" (well/fairly) and "あー" (realisation) carry meaning and are
/// never listed. Longest first so "えーっと" is not read as "えー" + "っと".
const FILLERS: [&str; 9] = [
    "えーっと",
    "ええっと",
    "えーと",
    "ええと",
    "えっと",
    "あのー",
    "あのう",
    "うーん",
    "えー",
];

/// Forms that are hesitations even when Whisper writes no comma after them (fast
/// speech). Excluded on purpose: "ええと" ("ええとても" = yes + very), "あのう"
/// ("あのうさぎ" = that rabbit) and "えー" (surprise: "えー本当に").
const GLUED_FILLERS: [&str; 5] = ["えーっと", "ええっと", "えーと", "えっと", "あのー"];

const FILLER_COMMAS: [char; 3] = ['、', '，', ','];
const SENTENCE_BOUNDARIES: [char; 7] = ['、', '。', '？', '！', '?', '!', '\n'];

/// Remove hesitations that stand alone as their own phrase: at the start of the text
/// or right after punctuation, followed by their own comma ("えーと、明日は" → "明日は").
/// Fast speech often has no comma, so the unmistakable long forms in `GLUED_FILLERS`
/// also go when glued to the next word at a phrase start ("えーと明日は" → "明日は").
/// Position, not string match alone, decides (design §9); quotes and words containing
/// the same letters are kept. Off unless the user enables it.
pub fn remove_fillers(text: &str) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::with_capacity(text.len());
    let mut removed = 0;
    let mut i = 0;
    while i < chars.len() {
        let at_phrase_start = output
            .trim_end_matches([' ', '　'])
            .chars()
            .next_back()
            .is_none_or(|previous| SENTENCE_BOUNDARIES.contains(&previous));
        let filler = at_phrase_start
            .then(|| {
                FILLERS
                    .iter()
                    .map(|f| f.chars().collect::<Vec<char>>())
                    .find_map(|filler| {
                        let end = i + filler.len();
                        if end >= chars.len() || chars[i..end] != filler[..] {
                            return None;
                        }
                        if FILLER_COMMAS.contains(&chars[end]) {
                            return Some(filler.len() + 1); // with its comma
                        }
                        let glued = GLUED_FILLERS
                            .iter()
                            .any(|g| g.chars().eq(filler.iter().copied()));
                        let next = chars[end];
                        (glued && !SENTENCE_BOUNDARIES.contains(&next) && next != '」')
                            .then_some(filler.len())
                    })
            })
            .flatten();
        match filler {
            Some(length) => {
                // Drop the hesitation (and its comma) and any spaces after it.
                i += length;
                while i < chars.len() && matches!(chars[i], ' ' | '　') {
                    i += 1;
                }
                removed += 1;
            }
            None => {
                output.push(chars[i]);
                i += 1;
            }
        }
    }
    (output, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decoding_loop_collapses_to_one_occurrence() {
        let looped = format!(
            "完璧とは言わないですが、{}そんなに直していない。",
            "卒がなく、".repeat(50)
        );
        let (text, collapsed) = collapse_repeats(&looped);
        assert_eq!(
            text,
            "完璧とは言わないですが、卒がなく、そんなに直していない。"
        );
        assert!(collapsed);
    }

    #[test]
    fn ordinary_repetition_stays() {
        for spoken in [
            "はいはい、わかりました。",
            "どんどん進めます。",
            "ままま、いいか。",
            "あああ",
        ] {
            assert_eq!(collapse_repeats(spoken), (spoken.to_owned(), false));
        }
        // Three copies are below the threshold.
        let three = "同じ話、同じ話、同じ話、で終わり";
        assert_eq!(collapse_repeats(three), (three.to_owned(), false));
    }

    #[test]
    fn stock_closing_lines_at_the_end_are_removed() {
        assert_eq!(
            remove_subtitle_tail("漢字変換がおかしくなっていましたご視聴ありがとうございました"),
            ("漢字変換がおかしくなっていました".to_owned(), true)
        );
        assert_eq!(
            remove_subtitle_tail("確認してください。ご視聴ありがとうございました。"),
            ("確認してください。".to_owned(), true)
        );
        assert_eq!(
            remove_subtitle_tail("ご視聴ありがとうございました"),
            (String::new(), true)
        );
        assert_eq!(
            remove_subtitle_tail("以上です。チャンネル登録よろしくお願いします！"),
            ("以上です。".to_owned(), true)
        );
    }

    #[test]
    fn the_same_words_elsewhere_or_ordinary_endings_stay() {
        for kept in [
            "ご視聴ありがとうございましたと書かれた字幕を消したい",
            "本日はご参加ありがとうございました。",
            "ありがとうございました。",
            "",
        ] {
            assert_eq!(
                remove_subtitle_tail(kept),
                (kept.to_owned(), false),
                "{kept}"
            );
        }
    }

    #[test]
    fn standalone_hesitations_are_removed_with_their_comma() {
        let cases = [
            (
                "えーと、明日の会議は三時からです。",
                "明日の会議は三時からです。",
            ),
            ("えー、えっと、資料を共有します", "資料を共有します"),
            (
                "確認しました。あのー、一点だけ質問です",
                "確認しました。一点だけ質問です",
            ),
            ("うーん、それは難しいですね", "それは難しいですね"),
            ("資料は、えーっと、明日送ります", "資料は、明日送ります"),
            ("えーと明日の会議は三時からです", "明日の会議は三時からです"),
            (
                "確認しました。えっとそれから資料です",
                "確認しました。それから資料です",
            ),
            ("あのー一点だけ質問です", "一点だけ質問です"),
        ];
        for (raw, expected) in cases {
            assert_eq!(remove_fillers(raw).0, expected, "{raw}");
        }
        assert_eq!(remove_fillers("えー、えっと、資料").1, 2);
    }

    #[test]
    fn meaningful_words_and_glued_fillers_are_kept() {
        // Design §9 regression examples and words that only look like fillers.
        for raw in [
            "あの山を見てください",
            "その案はまあまあ良いと思う",
            "まあ、いいか",
            "ええ、そうです",
            "あー、そういうことか",
            "あの、すみません",
            "ええとても良いですね",
            "あのうさぎを見て",
            "えー本当にそうなんですか",
            "うーん難しいですね",
            "明日はえーと三時です",
            "「えーと、」と彼は言った",
            "「えーと」と彼は言った",
            "こえー、と叫んだ",
            "えー",
        ] {
            assert_eq!(remove_fillers(raw).0, raw, "{raw}");
        }
    }

    #[test]
    fn filler_removal_only_deletes_whole_fillers_and_their_commas() {
        let raw = "えーと、まず、あのー、資料を、えー、確認します。うーん、以上です";
        let (out, removed) = remove_fillers(raw);
        assert_eq!(out, "まず、資料を、確認します。以上です");
        assert_eq!(removed, 4);
    }
}
