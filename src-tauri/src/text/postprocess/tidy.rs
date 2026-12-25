//! Marks where recognized parts meet, and the full stop at the very end.

/// Marks no sentence starts with, and doubled marks where recognized parts meet: a 、 or 。
/// at the very start or at the start of a line is dropped (the local punctuation model
/// sometimes put 。 before a part, and that part was often the first one); 、。 / 。、 / 。。
/// become 。 and 、、 becomes 、. Nothing else changes.
pub fn tidy_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        // Only 、 and 。: a fullwidth ， or ． may be the user's own (．5; review
        // 2026-12-14, C4-08).
        let line = line.trim_start_matches(['、', '。']);
        let mut last: Option<char> = None;
        for c in line.chars() {
            let mark = matches!(c, '、' | '。');
            match (last, mark) {
                (Some('、'), true) if c == '。' => {
                    out.pop();
                    out.push('。');
                }
                (Some(previous), true) if previous == '。' || previous == c => {}
                _ => out.push(c),
            }
            last = Some(if mark { c } else { ' ' });
        }
    }
    out
}

/// A transcript ending in Japanese without a mark (Parakeet often writes none there,
/// 2026-10-23), or with a 、 left by a part's pause, ends with 。. Whisper already ends with
/// one; text ending in a Latin word, a bracket or another mark is left as it is.
pub fn close_final(text: &str) -> String {
    let trimmed = text.trim_end();
    match trimmed.chars().last() {
        Some('、') => format!("{}。", &trimmed[..trimmed.len() - '、'.len_utf8()]),
        Some('\u{3041}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}') => {
            format!("{trimmed}。")
        }
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_and_doubled_marks_are_tidied() {
        assert_eq!(tidy_marks("。今日は晴れです。"), "今日は晴れです。");
        assert_eq!(tidy_marks("、。今日は"), "今日は");
        assert_eq!(
            tidy_marks("前半です。。後半です、、それと、。終わり"),
            "前半です。後半です、それと。終わり"
        );
        assert_eq!(tidy_marks("一行目。\n。二行目"), "一行目。\n二行目");
    }

    #[test]
    fn transcript_ends_with_a_full_stop() {
        assert_eq!(close_final("明日は晴れです"), "明日は晴れです。");
        assert_eq!(
            close_final("それで明日の件ですが、"),
            "それで明日の件ですが。"
        );
        assert_eq!(close_final("ジャンプ"), "ジャンプ。");
        assert_eq!(close_final("終わりです。"), "終わりです。");
        assert_eq!(close_final("聞こえますか？"), "聞こえますか？");
        assert_eq!(close_final("GitHub"), "GitHub");
        assert_eq!(close_final("「はい」"), "「はい」");
        assert_eq!(close_final(""), "");
        assert_eq!(tidy_marks("段落\n\n。次の段落"), "段落\n\n次の段落");
        assert_eq!(
            tidy_marks("ふつうの文、そのまま。"),
            "ふつうの文、そのまま。"
        );
        assert_eq!(tidy_marks(""), "");
    }
}
