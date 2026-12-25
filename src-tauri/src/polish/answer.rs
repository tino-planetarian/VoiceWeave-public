//! From a drafting model's answer to the text that goes in.

use super::request::{DRAFT_START, TEXT_END, TEXT_START};

/// Separates the draft from the faithful transcript when both are pasted.
const ORIGINAL_HEADING: &str = "――― 元の文 ―――";

/// Remove what small models add although told not to: thinking blocks, subject and
/// salutation lines, placeholder recipients and closing formulas.
pub fn cleanup(text: &str) -> String {
    let mut text = draft_part(text).to_owned();
    while let (Some(start), Some(end)) = (text.find("<think>"), text.find("</think>")) {
        if end < start {
            break;
        }
        text.replace_range(start..end + "</think>".len(), "");
    }
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let placeholder = ["〇〇", "○○", "◯◯", "××"]
            .iter()
            .any(|mark| trimmed.starts_with(mark))
            && trimmed.ends_with('様');
        let dropped = trimmed.starts_with("件名")
            || matches!(trimmed, "拝啓" | "敬具" | "草々")
            || trimmed == TEXT_START
            || trimmed == TEXT_END
            || placeholder;
        if dropped {
            continue;
        }
        // Keep at most one blank line between paragraphs.
        if trimmed.is_empty() && lines.last().is_none_or(|last| last.trim().is_empty()) {
            continue;
        }
        lines.push(line.trim_end());
    }
    lines.join("\n").trim().to_owned()
}

/// The part between the draft marks, when the model used them (it is told to): a note
/// it wrote around the draft ("…と判断し、直します", seen 2026-10-12) is left out.
/// Without the opening mark the whole answer is the draft.
fn draft_part(answer: &str) -> &str {
    let Some(start) = answer.rfind(DRAFT_START) else {
        return answer;
    };
    let rest = &answer[start + DRAFT_START.len()..];
    match rest.find(TEXT_END) {
        Some(end) => &rest[..end],
        None => rest,
    }
}

/// What gets pasted: the draft, and below it the faithful transcript when asked.
pub fn compose(draft: &str, original: &str, append_original: bool) -> String {
    if append_original {
        format!("{draft}\n\n{ORIGINAL_HEADING}\n{original}")
    } else {
        draft.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_headers_and_closings_are_removed() {
        let raw = "<think>考え中</think>件名：再送\n\n〇〇様\n\n拝啓\n\nお世話になります。\n\n\n\n改めてお送りします。\n\n敬具";
        assert_eq!(cleanup(raw), "お世話になります。\n\n改めてお送りします。");
        // Real names and ordinary sentences stay.
        assert_eq!(
            cleanup("山田様\n\n件のご連絡です。"),
            "山田様\n\n件のご連絡です。"
        );
    }

    #[test]
    fn notes_around_the_marked_draft_are_left_out() {
        let answer = "減価償却の話ですね。「減価焼却」は聞き間違いと判断し、直します。\n【整えた文】\n今度は減価償却です。\n【ここまで】\n以上です。";
        assert_eq!(cleanup(answer), "今度は減価償却です。");
        // An answer without the marks is used as it is.
        assert_eq!(cleanup("そのままの文です。"), "そのままの文です。");
        // An opening mark without the closing one keeps what follows it.
        assert_eq!(cleanup("前置き\n【整えた文】\n本文です。"), "本文です。");
    }

    #[test]
    fn echoed_transcript_marks_are_removed() {
        let echoed = format!(
            "{TEXT_START}
確認お願いします。
{TEXT_END}"
        );
        assert_eq!(cleanup(&echoed), "確認お願いします。");
    }

    #[test]
    fn the_original_follows_the_draft_when_asked() {
        assert_eq!(compose("下書き", "元", false), "下書き");
        assert_eq!(
            compose("下書き", "元", true),
            format!("下書き\n\n{ORIGINAL_HEADING}\n元")
        );
    }
}
