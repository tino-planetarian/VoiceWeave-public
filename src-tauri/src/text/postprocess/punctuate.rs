//! Conservative punctuation for fast, unbroken speech.
//!
//! Whisper punctuates from pauses, so a fast speaker gets long runs with no marks.
//! This inserts only `、` and `。` at high-confidence meaning boundaries inside such
//! runs. It never changes, removes or reorders a character, never touches text that
//! already carries punctuation, and leaves anything ambiguous alone.
//! Invariant (tested): removing every `、` and `。` from the result gives the input
//! with the same marks removed.

use super::MARKS;

/// Only runs this long without a mark are candidates; short runs read fine as they are.
const MIN_RUN_CHARS: usize = 24;
/// No fragment shorter than this is created before a mark, and enough text must follow.
const MIN_BEFORE: usize = 8;
const MIN_AFTER: usize = 6;
/// A sentence closed at a polite ending may be this short (お疲れ様です, はい了解です):
/// openings are short, and 8 left the first sentence of many texts without 。 (2026-12-13).
const MIN_SENTENCE: usize = 4;

/// Endings that can close a sentence, followed (without a pause) by a sentence opener.
const SENTENCE_ENDINGS: [&str; 12] = [
    "ください",
    "お願いします",
    "ましょう",
    "でしょう",
    "ですね",
    "ますね",
    "ですよ",
    "ますよ",
    "ません",
    "ました",
    "でした",
    "です",
];
const SENTENCE_ENDINGS_EXTRA: [&str; 1] = ["ます"];

/// Words that open a new sentence, with the follow-on that must not be glued to them.
const OPENERS: [(&str, &[char]); 20] = [
    ("まずは", &[]),
    ("まず", &['は', 'い']),
    ("それから", &[]),
    ("そして", &[]),
    ("次に", &[]),
    ("さらに", &[]),
    ("しかし", &[]),
    ("ただし", &[]),
    ("ところで", &[]),
    ("ちなみに", &[]),
    ("最後に", &[]),
    ("最初に", &[]),
    ("その後", &['ろ']),
    ("つまり", &[]),
    ("また", &['は', 'も', 'ず', 'た']),
    // Spoken openings after a polite ending (…と思いますなので、…; the user, 2026-12-13).
    // なのではないか, なのであれば, なのでしょう, なのでも (A4-02).
    ("なので", &['す', 'は', 'あ', 'し', 'も']),
    ("なのに", &[]),
    // だからといって, だからこそ (review 2026-12-14, A4-02).
    ("だから", &['と', 'こ']),
    ("それで", &['も', 'は']),
    // でもう一つ, でもっと, でもし, でもと (A4-02).
    ("でも", &['あ', 'い', 'な', 'う', 'っ', 'し', 'と']),
];

/// Clause connectives that take a comma, with next characters that show the word is not
/// really a connective here (sentence-final particles, `のです`, `のでは`, ...).
const CONNECTIVES: [(&str, &[char]); 12] = [
    ("のですが", &['ね', 'よ', 'な', 'わ', 'の', 'っ']),
    ("ですが", &['ね', 'よ', 'な', 'わ', 'の', 'っ']),
    ("ますが", &['ね', 'よ', 'な', 'わ', 'の', 'っ']),
    ("でしたが", &['ね', 'よ', 'な', 'わ', 'の', 'っ']),
    ("ましたが", &['ね', 'よ', 'な', 'わ', 'の', 'っ']),
    ("ですけど", &['ね', 'よ', 'な', 'わ', 'も', 'の']),
    ("ますけど", &['ね', 'よ', 'な', 'わ', 'も', 'の']),
    ("ですから", &['ね', 'よ', 'な', 'こ', 'そ']),
    ("ますから", &['ね', 'よ', 'な', 'こ', 'そ']),
    ("ですし", &['ょ', 'ね', 'よ']),
    ("ますし", &['ょ', 'ね', 'よ']),
    ("ので", &['す', 'は', 'も']),
];

/// The next character shows that a polite ending runs on instead of closing the sentence
/// (…ですが, …ますので, …でしたら, …ませんか, …ですね, …ですって, …ですとか).
const RUNS_ON: [char; 21] = [
    'か', 'が', 'け', 'の', 'と', 'ね', 'よ', 'な', 'わ', 'し', 'も', 'ら', 'で', 'は', 'っ', 'ー',
    'ん', 'を', 'に', 'へ', 'や',
];
/// A particle right before ます shows it is not the polite ending (利用者がますます増える).
const NOT_BEFORE_MASU: [char; 10] = ['が', 'を', 'は', 'も', 'に', 'で', 'と', 'へ', 'の', 'や'];
/// Verbs whose plain form ends in ます (目を覚ます, 冷ます): not the polite ending (A4-02).
const MASU_VERBS: [char; 7] = ['覚', '冷', '済', '澄', '醒', '励', '悩'];
/// At least this much must follow a full stop made from a polite ending alone, so a short
/// afterthought (…お願いします本当に) is not cut off as a sentence of its own.
const MIN_AFTER_SENTENCE: usize = 4;

/// Whether the characters before `end` finish with a polite sentence ending (です, ました,
/// ください …), and not with ます glued to a particle.
fn polite_ending_at(chars: &[char], end: usize) -> bool {
    SENTENCE_ENDINGS
        .iter()
        .chain(SENTENCE_ENDINGS_EXTRA.iter())
        .any(|ending| {
            let len = ending.chars().count();
            ends_with_at(chars, end, ending)
                && !(*ending == "ます"
                    && end > len
                    && (NOT_BEFORE_MASU.contains(&chars[end - len - 1])
                        || MASU_VERBS.contains(&chars[end - len - 1])
                        // ますます (review 2026-12-14, A4-02)
                        || ends_with_at(chars, end - len, "ます")))
        })
}

/// After a comma the next word is a new phrase (よろしく, なお, しかし …), so it runs on only
/// when nothing follows, a lone sentence-final particle does (…です、ね), or a word that
/// only continues a sentence (…ます ので, …です か, …なんです って; review 2026-12-14,
/// A4-02/C4-08).
fn runs_on_after_comma(chars: &[char], start: usize) -> bool {
    const CONTINUES: [&str; 6] = ["ので", "のに", "って", "けど", "けれど", "から"];
    // Characters no word starts with (small kana, ん, ー, を).
    const NO_WORD_STARTS: [char; 17] = [
        'っ', 'ゃ', 'ゅ', 'ょ', 'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ん', 'ー', 'を', 'ッ', 'ャ', 'ュ',
        'ョ', 'ン',
    ];
    let alone = |at: usize| {
        chars
            .get(at)
            .is_none_or(|next| MARKS.contains(next) || next.is_whitespace())
    };
    match chars.get(start) {
        None => true,
        Some(c) if c.is_whitespace() => true,
        Some(c) if NO_WORD_STARTS.contains(c) => true,
        Some('ね' | 'よ' | 'な' | 'わ') => alone(start + 1),
        // …です か / …ですか？ / …ですかも, not かなり or 価格
        Some('か') => alone(start + 1) || matches!(chars.get(start + 1), Some('ら' | 'も' | 'ね')),
        Some(_) => CONTINUES
            .iter()
            .any(|word| starts_with_at(chars, start, word)),
    }
}

/// Whether a text (without marks) finishes with a polite sentence ending.
pub fn ends_politely(chars: &[char]) -> bool {
    polite_ending_at(chars, chars.len())
}

/// Whether text continuing at `start` shows the ending before it runs on.
fn runs_on_at(chars: &[char], start: usize) -> bool {
    match chars.get(start) {
        None => true,
        Some(c) if RUNS_ON.contains(c) => true,
        // くださいませ
        Some('ま') => chars.get(start + 1) == Some(&'せ'),
        Some(_) => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProcessedText {
    pub raw: String,
    pub text: String,
    /// Fixed rule identifiers that fired, never any content.
    pub rules: Vec<&'static str>,
}

fn ends_with_at(chars: &[char], end: usize, word: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    end >= word.len() && chars[end - word.len()..end] == word[..]
}

fn starts_with_at(chars: &[char], start: usize, word: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    start + word.len() <= chars.len() && chars[start..start + word.len()] == word[..]
}

/// Punctuate one mark-free run. Returns the run with marks inserted. In a short run
/// (`commas` false) only sentences are closed; commas need the long run's context.
/// `sentence_start`: the run begins a sentence (not after a 、 or a pause in one; review
/// 2026-12-14, A4-02: …ですが、でもう一つ became でも、う一つ).
fn punctuate_run(
    chars: &[char],
    commas: bool,
    sentence_start: bool,
    rules: &mut Vec<&'static str>,
) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(chars.len() + 8);
    // Where the current fragment began, and whether it begins a sentence (a sentence's
    // start or right after an inserted full stop), the only place an opener takes a comma.
    let mut fragment_start = 0_usize;
    let mut sentence_start = sentence_start;
    for i in 0..=chars.len() {
        if i > 0 && i < chars.len() {
            let before = i - fragment_start;
            let after = chars.len() - i;
            let next = chars[i];
            if sentence_start && commas {
                if let Some((word, blocked)) = OPENERS.iter().find(|(word, _)| {
                    starts_with_at(chars, fragment_start, word)
                        && fragment_start + word.chars().count() == i
                }) {
                    let _ = word;
                    if !blocked.contains(&next) && after >= 2 {
                        out.push('、');
                        rules.push("punct.opening_comma");
                        sentence_start = false;
                    }
                }
            }
            if before >= MIN_SENTENCE {
                // A polite ending closes the sentence when a sentence opener follows, or
                // when what follows shows no sign of running on (2026-12-12: the user found
                // long texts left without any 。).
                let opener_follows = OPENERS.iter().any(|(word, blocked)| {
                    let len = word.chars().count();
                    starts_with_at(chars, i, word)
                        && chars.get(i + len).is_some_and(|c| !blocked.contains(c))
                        && after >= len + 2
                });
                let closes_sentence = polite_ending_at(chars, i)
                    && (opener_follows || (after >= MIN_AFTER_SENTENCE && !runs_on_at(chars, i)));
                if closes_sentence {
                    out.push('。');
                    rules.push("punct.sentence_break");
                    fragment_start = i;
                    sentence_start = true;
                } else if commas
                    && before >= MIN_BEFORE
                    && after >= MIN_AFTER
                    && CONNECTIVES.iter().any(|(word, blocked)| {
                        ends_with_at(chars, i, word) && !blocked.contains(&next)
                    })
                {
                    out.push('、');
                    rules.push("punct.clause_comma");
                    fragment_start = i;
                    sentence_start = false;
                }
            }
        }
        if i < chars.len() {
            out.push(chars[i]);
        }
    }
    out
}

/// Japanese letters (kana, kanji, the long-vowel mark): a space between two of them is a
/// pause the recognizer wrote as a space instead of a mark. Not the kana-block symbols
/// (・ ゛ ゜ ゠; review 2026-12-14, A4-02: 「・ 項目」 became 「・、項目」).
fn is_japanese(c: char) -> bool {
    matches!(
        c,
        '\u{3041}'..='\u{3096}'
            | 'ゝ'
            | 'ゞ'
            | '\u{30A1}'..='\u{30FA}'
            | '\u{30FC}'..='\u{30FE}'
            | '\u{3400}'..='\u{9FFF}'
            | '々'
    )
}

/// Insert punctuation into unmarked runs, and close sentences left open with a comma or a
/// space. Marks already in the text stay where they are; what changes:
/// - in a long run (24+ characters without a mark), 、 and 。 at confident boundaries;
/// - in any run, 。 after a polite ending (…です, …ました) when the next words do not run
///   on (2026-12-13: short opening sentences and runs between commas kept no 。);
/// - a 、 right after a polite ending becomes 。 (…です、それから; 2026-12-12);
/// - a space between Japanese letters becomes 。 after a polite ending, otherwise 、, and a
///   space next to a mark is dropped (2026-12-13: the recognizer writes pauses as spaces,
///   and a space or a Latin word used to keep the whole run from being punctuated).
///
/// Spaces next to Latin letters or digits (F8 で) stay. Letters never change.
pub fn punctuate(raw: &str) -> ProcessedText {
    let mut rules = Vec::new();
    let mut result = String::with_capacity(raw.len() + 16);
    let mut run: Vec<char> = Vec::new();
    let flush = |run: &mut Vec<char>, result: &mut String, rules: &mut Vec<&'static str>| {
        if run.iter().any(|&c| is_japanese(c)) {
            let commas = run.len() >= MIN_RUN_CHARS;
            let sentence_start = result
                .chars()
                .last()
                .is_none_or(|c| matches!(c, '。' | '？' | '！' | '?' | '!' | '\n'));
            result.extend(punctuate_run(run, commas, sentence_start, rules));
        } else {
            result.extend(run.iter());
        }
        run.clear();
    };
    // Whether the text so far ends with a polite ending (looking past nothing but letters).
    let ends_politely_here = |result: &str| {
        // The longest ending (お願いします) and the character before ます fit in 8.
        let mut before: Vec<char> = result.chars().rev().take(8).collect();
        before.reverse();
        polite_ending_at(&before, before.len())
    };
    let all: Vec<char> = raw.chars().collect();
    let mut index = 0;
    while index < all.len() {
        let c = all[index];
        if c.is_whitespace() && c != '\n' {
            let gap_end = (index..all.len())
                .find(|&k| !all[k].is_whitespace() || all[k] == '\n')
                .unwrap_or(all.len());
            let previous = run.last().copied().or_else(|| result.chars().last());
            let next = all.get(gap_end).copied();
            let is_mark_or_letter =
                |c: Option<char>| c.is_some_and(|c| MARKS.contains(&c) || is_japanese(c));
            if is_mark_or_letter(previous) && is_mark_or_letter(next) {
                let between_letters =
                    previous.is_some_and(is_japanese) && next.is_some_and(is_japanese);
                flush(&mut run, &mut result, &mut rules);
                if between_letters {
                    if ends_politely_here(&result) && !runs_on_after_comma(&all, gap_end) {
                        result.push('。');
                        rules.push("punct.space_to_full_stop");
                    } else {
                        result.push('、');
                        rules.push("punct.space_to_comma");
                    }
                } else {
                    rules.push("punct.space_dropped");
                }
                index = gap_end;
                continue;
            }
            run.push(c);
        } else if MARKS.contains(&c) || c == '\n' {
            flush(&mut run, &mut result, &mut rules);
            if c == '、' && ends_politely_here(&result) && !runs_on_after_comma(&all, index + 1) {
                result.push('。');
                rules.push("punct.comma_to_full_stop");
            } else {
                result.push(c);
            }
        } else {
            run.push(c);
        }
        index += 1;
    }
    flush(&mut run, &mut result, &mut rules);
    ProcessedText {
        raw: raw.to_owned(),
        text: result,
        rules,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tidy_marks;
    use super::*;

    fn text(raw: &str) -> String {
        punctuate(raw).text
    }

    fn without_marks(s: &str) -> String {
        s.chars().filter(|c| !MARKS.contains(c)).collect()
    }

    /// Marks added, and spaces turned into marks or dropped, are the only changes.
    fn letters(s: &str) -> String {
        s.chars()
            .filter(|c| !MARKS.contains(c) && !c.is_whitespace())
            .collect()
    }

    // Evaluation set. Inputs are synthetic spoken-style Japanese, never recorded speech.
    #[test]
    fn evaluation_cases_insert_only_at_confident_boundaries() {
        let cases = [
            (
                "明日の午後に新しい企画の打ち合わせがありますので資料は事前に共有しておきますから確認をお願いしますそれから会議室の予約も忘れずに入れておいてください",
                "明日の午後に新しい企画の打ち合わせがありますので、資料は事前に共有しておきますから、確認をお願いします。それから、会議室の予約も忘れずに入れておいてください",
            ),
            (
                "このプログラムは音声を録音してからテキストに変換して現在開いているアプリに貼り付ける機能を持っていますがうまく動かない場合はログを確認してください",
                "このプログラムは音声を録音してからテキストに変換して現在開いているアプリに貼り付ける機能を持っていますが、うまく動かない場合はログを確認してください",
            ),
            (
                "まず入力ファイルを読み込んで次に不要な行を削除してから結果を新しいファイルに保存するスクリプトを書いてほしいです",
                "まず、入力ファイルを読み込んで次に不要な行を削除してから結果を新しいファイルに保存するスクリプトを書いてほしいです",
            ),
            (
                "まずはログを確認してそれから設定ファイルを開いて問題の行を探してみてください",
                "まずは、ログを確認してそれから設定ファイルを開いて問題の行を探してみてください",
            ),
            // Already punctuated by Whisper: marks are kept and short runs left alone.
            (
                "今日はいい天気ですね。会議は三時からです。",
                "今日はいい天気ですね。会議は三時からです。",
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(text(raw), expected);
        }
    }

    #[test]
    fn an_opener_at_the_start_gets_a_comma_and_a_follow_on_sentence_is_closed() {
        assert_eq!(
            text("それから会議室の予約も忘れずに入れておいてくださいありがとうございますまた来週の資料も共有してください"),
            "それから、会議室の予約も忘れずに入れておいてください。ありがとうございます。また、来週の資料も共有してください"
        );
    }

    #[test]
    fn a_polite_ending_closes_the_sentence_unless_the_next_words_run_on() {
        assert_eq!(
            text("昨日の打ち合わせの件で連絡しました資料は共有フォルダーに置いてありますお手すきの際にご確認ください"),
            "昨日の打ち合わせの件で連絡しました。資料は共有フォルダーに置いてあります。お手すきの際にご確認ください"
        );
        // …ですが / …ますので / …でしたら / …ませんか / …ですね / …ですって / くださいませ
        for raw in [
            "この部分は前回の資料と同じですが数字だけ新しくなっています",
            "この部分は前回の資料と同じ形にしますので数字だけ確認してください",
            "この部分が前回の資料と同じでしたら数字だけ確認してください",
            "この部分を前回の資料と同じ形にしませんか数字だけ変えればよいです",
            "この部分は前回の資料と同じなのですってさっき聞きました",
            "この部分は前回の資料と同じ形でお送りくださいませ数字は新しく",
        ] {
            let out = text(raw);
            assert!(!out.contains('。'), "{out}");
        }
        // ます glued to a particle is not the polite ending (利用者がますます増える).
        let out = text("このアプリを使っている利用者がますます増えているので対応を考えたいです");
        assert!(!out.contains("ます。"), "{out}");
        assert!(!text("夜中に目を覚ます音がしたので確認しに行きました").contains("ます。"));
        // A short afterthought is not cut off as a sentence of its own.
        assert_eq!(
            text("まずいことになりましたのでどうにかしてくださいお願いします本当に"),
            "まずいことになりましたので、どうにかしてください。お願いします本当に"
        );
    }

    #[test]
    fn a_comma_after_a_polite_ending_becomes_a_full_stop() {
        let processed = punctuate("会議は三時からです、場所は二階の会議室です、資料は各自でお持ちください、よろしくお願いします。");
        assert_eq!(
            processed.text,
            "会議は三時からです。場所は二階の会議室です。資料は各自でお持ちください。よろしくお願いします。"
        );
        assert!(processed.rules.contains(&"punct.comma_to_full_stop"));
        // Not when the sentence runs on, not after other words, and not at the very end.
        for raw in [
            "資料は送りますが、確認は来週です、ね",
            "えーと、会議は三時から、場所は二階",
            "会議は三時からです、",
        ] {
            assert_eq!(punctuate(raw).text, raw);
        }
    }

    #[test]
    fn ambiguous_words_are_left_alone() {
        let cases = [
            // 短い文: 触らない
            "今日はいい天気ですが明日は雨です",
            // 「のでは」「のです」は接続ではない
            "それは問題ないのではないかと思いますがどうでしょうかね",
            "これは知らなかったのですねそれにしても驚きましたよ本当に",
            // 「または」は接続詞「また」ではない
            "AではなくBまたはCを選んでくださいという意味ではありません",
            // 「まずい」「その後ろ」「なおす」は接続詞ではない
            "まずいことになりましたのでどうにかしてくださいお願いします本当に",
            "その後ろにある棚の上のものを全部下ろしてほしいのですがお願いできますか",
            "なおすところは全部で三つありますのでよく見て確認してください",
            // 文末助詞が続く「ますがね」
            "それもそうですがねやっぱり実際に試してみないと分かりません",
        ];
        for raw in cases {
            let out = text(raw);
            assert!(
                !out.contains("のでは、") && !out.contains("また、は") && !out.contains("がね、"),
                "{out}"
            );
            assert!(
                !out.contains("ので、は") && !out.contains("ので、す"),
                "{out}"
            );
            assert!(
                !out.contains("または、") && !out.contains("また、は"),
                "{out}"
            );
            assert!(
                !out.contains("まず、い") && !out.contains("後、ろ") && !out.contains("なお、す"),
                "{out}"
            );
        }
        assert_eq!(
            text("今日はいい天気ですが明日は雨です"),
            "今日はいい天気ですが明日は雨です"
        );
    }

    #[test]
    fn short_sentences_spaces_latin_words_and_spoken_openers_are_handled() {
        // A short opening sentence, and a run between commas, are closed too.
        assert_eq!(
            text("お疲れ様です田中ですこの前の件ですが資料を送りましたので確認をお願いします"),
            "お疲れ様です。田中です。この前の件ですが、資料を送りましたので、確認をお願いします"
        );
        assert_eq!(
            text("はい了解です明日の会議は十時からです場所はいつもの会議室です"),
            "はい了解です。明日の会議は十時からです。場所はいつもの会議室です"
        );
        assert_eq!(
            text("お疲れ様です田中です、先日の件"),
            "お疲れ様です。田中です。先日の件"
        );
        // A pause written as a space: 。 after a polite ending, 、 elsewhere.
        assert_eq!(
            text("悪くはないと思いますが ただし内容も見てもらっているんです で見てもらうと分かります"),
            "悪くはないと思いますが、ただし内容も見てもらっているんです。で見てもらうと分かります"
        );
        // A space next to a mark goes; one next to a Latin word or digits stays.
        assert_eq!(
            text("確認しました。 次は資料です"),
            "確認しました。次は資料です"
        );
        assert_eq!(text("F8 で録音します"), "F8 で録音します");
        // A Latin word no longer keeps the whole run from being punctuated.
        assert_eq!(
            text("AIで句読点をつけてもらっていますなのでそこは安心してください"),
            "AIで句読点をつけてもらっています。なので、そこは安心してください"
        );
        // なので after a polite ending starts a sentence; なのです does not.
        assert_eq!(
            text("結構抜けたままになっていると思いますなので対処を考えてください"),
            "結構抜けたままになっていると思います。なので、対処を考えてください"
        );
        let out = text("この部分は前回の資料と同じですなので数字だけ確認してください");
        assert!(out.contains("です。なので、"), "{out}");
        // Text without Japanese is left alone.
        assert_eq!(
            text("this is a test of the rules"),
            "this is a test of the rules"
        );
    }

    /// Review 2026-12-14, A4-02 and C4-08: no mark inside a word or a running sentence.
    #[test]
    fn marks_do_not_cut_words_or_running_sentences() {
        for (raw, never) in [
            ("資料を送ります ので確認してください", "ます。"),
            ("会議は三時からです か", "です。"),
            ("そうなんです って言われました", "です。"),
            ("そう思います、けど少し心配です", "ます。"),
            (
                "確認しましたでもう一つ気になる点があるので見てもらえますか",
                "でも、",
            ),
            (
                "でもっとよく見ると違いがあるのでもう一度確認してみてください",
                "でも、",
            ),
            (
                "それはなのではないかと思うので一度確認してもらえると助かります",
                "なので、",
            ),
            (
                "だからといってすぐに変えるわけにもいかないので少し様子を見ます",
                "だから、",
            ),
            ("・ 項目の一覧を見てください", "・、"),
        ] {
            let out = text(raw);
            assert!(!out.contains(never), "{raw} → {out}");
            assert_eq!(
                out.replace(['、', '。'], "").replace(' ', ""),
                raw.replace(['、', '。', ' '], "")
            );
        }
        // An opener after a 、 is inside a sentence: no comma after it.
        assert!(
            !text("資料は確認しましたが、でもう少し時間をくださいとのことでした")
                .contains("でも、")
        );
        // A new phrase after a polite ending and a pause still closes the sentence.
        assert_eq!(
            text("送ります よろしくお願いします"),
            "送ります。よろしくお願いします"
        );
        assert_eq!(text("三時からです 価格は後で"), "三時からです。価格は後で");
        // The user's own fullwidth marks stay.
        assert_eq!(tidy_marks("．５の値"), "．５の値");
    }

    #[test]
    fn only_marks_are_ever_added_and_rules_are_fixed_ids() {
        let inputs = [
            "明日の午後に新しい企画の打ち合わせがありますので資料は事前に共有しておきますから確認をお願いしますそれから会議室の予約も忘れずに入れておいてください",
            "最初に環境を整えますしその後に依存関係を入れてからビルドしますがうまくいかなければログを見てくださいなお原因が分からなければ教えてください",
            "それでは始めますので準備ができたら合図をお願いしますまずは入力を確認します",
            "",
            "あ",
        ];
        for raw in inputs {
            let processed = punctuate(raw);
            assert_eq!(without_marks(&processed.text), without_marks(raw));
            assert_eq!(processed.raw, raw);
            assert!(processed
                .rules
                .iter()
                .all(|rule| rule.starts_with("punct.")));
            // Idempotent: running again on its own output changes nothing.
            assert_eq!(punctuate(&processed.text).text, processed.text);
        }
    }

    #[test]
    fn random_text_through_dictionary_and_punctuation_never_panics_or_rewrites() {
        // Release builds abort on panic, so post-processing must not panic at all
        // (design §9 wants the raw text kept if a rule fails). A deterministic
        // generator mixes the alphabets, marks and edge characters seen in speech.
        use crate::text::dictionary::apply_aliases;
        use crate::text::dictionary::DictionaryEntry;
        const PIECES: [&str; 24] = [
            "です",
            "ます",
            "ので",
            "ですが",
            "それから",
            "まず",
            "また",
            "は",
            "が",
            "、",
            "。",
            "AI",
            "MAIL",
            "x",
            " ",
            "\n",
            "😀",
            "ｱ",
            "の",
            "ください",
            "？",
            "!",
            "\u{0}",
            "\u{301}",
        ];
        let entries = [
            DictionaryEntry {
                note: String::new(),
                hint: true,
                near_aliases: Vec::new(),
                near: Vec::new(),
                id: "1".into(),
                term: "Claude".into(),
                aliases: vec!["AI".into(), "ですが".into()],
                enabled: true,
            },
            DictionaryEntry {
                note: String::new(),
                hint: true,
                near_aliases: Vec::new(),
                near: Vec::new(),
                id: "2".into(),
                term: "".into(),
                aliases: vec!["の".into(), "".into()],
                enabled: true,
            },
        ];
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        for _ in 0..3000 {
            let mut raw = String::new();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let length = (state % 60) as usize;
            for _ in 0..length {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                raw.push_str(PIECES[(state % PIECES.len() as u64) as usize]);
            }
            let (replaced, _) = apply_aliases(&raw, &entries);
            let processed = punctuate(&replaced);
            // Punctuation only ever adds marks (or turns spaces into them).
            assert_eq!(letters(&processed.text), letters(&replaced));
        }
    }

    #[test]
    fn existing_marks_survive_exactly() {
        let raw = "えーと、明日の件ですがよろしくお願いします。それから資料は共有済みです？はい！";
        let out = punctuate(raw).text;
        for mark in ['、', '。', '？', '！'] {
            assert!(out.matches(mark).count() >= raw.matches(mark).count());
        }
        assert_eq!(without_marks(&out), without_marks(raw));
    }
}
