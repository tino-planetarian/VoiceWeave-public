//! Blank lines between the topics of a long transcript.

/// Texts shorter than this, or with fewer sentences, stay one paragraph. (150 / 4 / 5
/// until 2026-10-23: the user found the paragraphs too long.)
const PARAGRAPH_MIN_CHARS: usize = 100;
const PARAGRAPH_MIN_SENTENCES: usize = 3;
/// A paragraph without any topic word still ends after this many sentences, or at the
/// first sentence end past this many characters (long spoken sentences).
const PARAGRAPH_MAX_SENTENCES: usize = 3;
const PARAGRAPH_MAX_CHARS: usize = 120;
/// Sentence openings that start a new topic. A small local model placed breaks worse
/// than these words did on the same texts (2026-10-10), and rules add no wait.
const TOPIC_STARTS: [&str; 22] = [
    "まず",
    "最初に",
    "はじめに",
    "次に",
    "続いて",
    "それから",
    "あと、",
    "あとは",
    "また、",
    "さらに",
    "ところで",
    "さて",
    "一方",
    "では、",
    "なお",
    "最後に",
    "二つ目",
    "三つ目",
    "2つ目",
    "3つ目",
    "もう一つ",
    "以上",
];
/// Closing sentences of a message, set apart as their own paragraph.
const CLOSINGS: [&str; 5] = [
    "何かあれば",
    "よろしくお願い",
    "以上です",
    "お手数ですが",
    "引き続き",
];

/// Split a text into sentences after 。！？ (the marks stay with their sentence).
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        current.push(c);
        if matches!(c, '。' | '！' | '？' | '!' | '?') {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

/// Split a long transcript into paragraphs before sentences that open a new topic
/// ("まず", "次に", "ところで", "最後に" …) or close the message ("何かあれば" …), and
/// after at most `PARAGRAPH_MAX_SENTENCES` sentences. Only blank lines are added; the
/// characters never change. Returns the text and the number of breaks added.
pub fn paragraphs(text: &str) -> (String, usize) {
    let parts = sentences(text);
    if text.chars().count() < PARAGRAPH_MIN_CHARS
        || parts.len() < PARAGRAPH_MIN_SENTENCES
        || text.contains('\n')
    {
        return (text.to_owned(), 0);
    }
    let mut out = String::new();
    let mut breaks = 0;
    let mut in_paragraph = 0;
    let mut paragraph_chars = 0;
    for (index, sentence) in parts.iter().enumerate() {
        let opening = sentence.trim_start();
        let new_topic = TOPIC_STARTS
            .iter()
            .chain(CLOSINGS.iter())
            .any(|word| opening.starts_with(word));
        let full =
            in_paragraph >= PARAGRAPH_MAX_SENTENCES || paragraph_chars >= PARAGRAPH_MAX_CHARS;
        if index > 0 && (new_topic || full) {
            out = out.trim_end().to_owned();
            out.push_str("\n\n");
            out.push_str(opening);
            breaks += 1;
            in_paragraph = 1;
            paragraph_chars = opening.chars().count();
        } else {
            out.push_str(sentence);
            in_paragraph += 1;
            paragraph_chars += sentence.chars().count();
        }
    }
    (out, breaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_come_before_topic_words_and_closings() {
        let text = "今日は来週の新製品発表会の準備について話します。まず配布資料ですが、昨日の時点で八割ほどできています。残りは価格表のページだけです。次に会場の方ですが、展示用のパネルがまだ二枚足りません。これは外注先に今週中にお願いする予定です。それから当日の受付についてです。予約の人数が多いので、受付を二人に増やしたいと考えています。最後に、終わった後の片付けは全員でやりましょう。";
        let (split, breaks) = paragraphs(text);
        assert_eq!(breaks, 4);
        assert!(split.contains("話します。\n\nまず配布"));
        assert!(split.contains("だけです。\n\n次に会場"));
        assert!(split.contains("予定です。\n\nそれから当日"));
        assert!(split.contains("考えています。\n\n最後に"));
        // Only blank lines are added.
        assert_eq!(split.replace("\n\n", ""), text);
    }

    #[test]
    fn short_texts_and_texts_with_line_breaks_stay_as_they_are() {
        let short = "まず一つ目です。次に二つ目です。最後に三つ目です。";
        assert_eq!(paragraphs(short), (short.to_owned(), 0));
        let broken = format!("{}\n{}", "あ".repeat(100), "まず。次に。それから。最後に。");
        assert_eq!(paragraphs(&broken).1, 0);
    }

    #[test]
    fn a_long_run_without_topic_words_still_breaks() {
        // Three sentences per paragraph.
        let text = "これは長い話の一文目の文章です。".repeat(12);
        let (split, breaks) = paragraphs(&text);
        assert_eq!(breaks, 3);
        assert_eq!(split.replace("\n\n", ""), text);
        // Long sentences: a break at the first sentence end past 120 characters.
        let long = format!("{}です。", "あ".repeat(70)).repeat(4);
        assert_eq!(paragraphs(&long).1, 1);
    }
}
