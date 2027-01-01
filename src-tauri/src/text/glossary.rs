//! The user's field glossary: terms of the fields they speak about, editable in the
//! settings. It is sent with every draft
//! (the drafting model prefers these spellings) and, for plain dictation, the terms that
//! are also shown on the screen become recognition hints.

/// The starting glossary: a short example of how to write it (terms separated by 、 or
/// line breaks, one topic per line), meant to be replaced with the user's own terms.
pub const DEFAULT_TEXT: &str = "VoiceWeave、Whisper、Groq、Ollama、ChatGPT
議事録、見積書、請求書、稟議書、打ち合わせ
";

/// Upper bound for the glossary the user can keep (characters).
pub const MAX_CHARS: usize = 4_000;

pub fn default_text() -> String {
    DEFAULT_TEXT.into()
}

/// `current` with the starting glossary's terms it lacks added at the end (the user's own
/// terms and order stay). Used by the settings button that brings in new default terms.
pub fn with_defaults(current: &str) -> String {
    let have = terms(current);
    let missing: Vec<String> = terms(DEFAULT_TEXT)
        .into_iter()
        .filter(|term| !have.contains(term))
        .collect();
    if missing.is_empty() {
        return current.to_owned();
    }
    let mut out = current.trim_end().to_owned();
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&missing.join("、"));
    out
}

/// The terms of a glossary text: separated by line breaks, 、, commas or spaces; blanks
/// and duplicates dropped, order kept.
pub fn terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in text.split(['\n', '\r', '、', ',', '，', '　', ' ']) {
        let term = term.trim();
        if !term.is_empty() && !out.iter().any(|known| known == term) {
            out.push(term.to_owned());
        }
    }
    out
}

/// The glossary by topic: the terms of each line (one topic per line), blank lines and
/// duplicates dropped.
/// The worker recognizes a part again with a topic's terms when the part names the topic.
pub fn topics(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(terms)
        .filter(|line| !line.is_empty())
        .take(64)
        .collect()
}

/// Other spellings Whisper writes for glossary names, each with the glossary's spelling.
/// Measured on synthetic speech (2026-10-12, scripts/eval/eval-terms.py): without hints it
/// wrote サソリ座, 白鳥座, 大熊座, 双子座, カシオペア座 and 四分岐座 for the glossary's
/// names. Constellations also match in katakana (サソリ座) and as the head of a longer
/// name (白鳥座流星群).
const SPELLINGS: &[(&str, &[&str])] = &[
    ("おうし座", &["牡牛座"]),
    ("おひつじ座", &["牡羊座"]),
    ("ふたご座", &["双子座"]),
    ("かに座", &["蟹座"]),
    ("しし座", &["獅子座"]),
    ("おとめ座", &["乙女座"]),
    ("てんびん座", &["天秤座"]),
    ("さそり座", &["蠍座"]),
    ("いて座", &["射手座"]),
    ("やぎ座", &["山羊座"]),
    ("みずがめ座", &["水瓶座"]),
    ("うお座", &["魚座"]),
    ("はくちょう座", &["白鳥座"]),
    ("こと座", &["琴座"]),
    ("わし座", &["鷲座"]),
    ("おおぐま座", &["大熊座"]),
    ("こぐま座", &["小熊座", "子熊座"]),
    ("おおいぬ座", &["大犬座"]),
    ("こいぬ座", &["小犬座", "子犬座"]),
    ("りゅう座", &["竜座", "龍座"]),
    ("へびつかい座", &["蛇遣座", "蛇遣い座", "蛇使い座"]),
    ("へび座", &["蛇座"]),
    ("うみへび座", &["海蛇座"]),
    ("みずへび座", &["水蛇座"]),
    ("かんむり座", &["冠座"]),
    ("みなみのかんむり座", &["南の冠座", "南冠座"]),
    ("いるか座", &["海豚座"]),
    ("うさぎ座", &["兎座"]),
    ("からす座", &["烏座"]),
    ("くじら座", &["鯨座"]),
    ("はと座", &["鳩座"]),
    ("つる座", &["鶴座"]),
    ("きりん座", &["麒麟座"]),
    ("ぎょしゃ座", &["馭者座", "御者座"]),
    ("うしかい座", &["牛飼座", "牛飼い座"]),
    ("や座", &["矢座"]),
    ("ほうおう座", &["鳳凰座"]),
    ("くじゃく座", &["孔雀座"]),
    ("とかげ座", &["蜥蜴座"]),
    ("こじし座", &["小獅子座"]),
    ("いっかくじゅう座", &["一角獣座"]),
    ("みなみじゅうじ座", &["南十字座"]),
    ("みなみのうお座", &["南の魚座", "南魚座"]),
    ("さんかく座", &["三角座"]),
    ("みなみのさんかく座", &["南の三角座", "南三角座"]),
    ("おおかみ座", &["狼座"]),
    ("やまねこ座", &["山猫座"]),
    ("こぎつね座", &["小狐座"]),
    ("こうま座", &["小馬座", "子馬座"]),
    ("とびうお座", &["飛魚座"]),
    ("はえ座", &["蝿座", "蠅座"]),
    ("ぼうえんきょう座", &["望遠鏡座"]),
    ("けんびきょう座", &["顕微鏡座"]),
    ("とけい座", &["時計座"]),
    ("じょうぎ座", &["定規座"]),
    ("らしんばん座", &["羅針盤座"]),
    ("さいだん座", &["祭壇座"]),
    ("たて座", &["盾座", "楯座"]),
    ("ちょうこくしつ座", &["彫刻室座"]),
    ("ちょうこくぐ座", &["彫刻具座"]),
    ("がか座", &["画架座"]),
    ("ろくぶんぎ座", &["六分儀座"]),
    ("はちぶんぎ座", &["八分儀座"]),
    ("しぶんぎ座", &["四分儀座", "四分岐座"]),
    ("りょうけん座", &["猟犬座"]),
    ("りゅうこつ座", &["竜骨座"]),
    ("テーブルさん座", &["テーブル山座"]),
    ("ケンタウルス座", &["ケンタウロス座"]),
    ("カシオペヤ座", &["カシオペア座"]),
    ("ペガスス座", &["ペガサス座"]),
    ("ヘルクレス座", &["ヘラクレス座"]),
    (
        "ジェイムズ・ウェッブ宇宙望遠鏡",
        &[
            "ジェームズ・ウェッブ宇宙望遠鏡",
            "ジェームズ・ウェブ宇宙望遠鏡",
            "ジェイムズ・ウェブ宇宙望遠鏡",
            "ジェームズウェッブ宇宙望遠鏡",
            "ジェームズウェブ宇宙望遠鏡",
        ],
    ),
];

fn katakana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// The other spellings that become each glossary name, as dictionary entries (never hints):
/// only names the glossary holds, alone or at the head of a longer term, so a user who
/// writes 白鳥座 in the glossary, or removes a name, keeps what Whisper wrote.
pub fn spelling_entries(terms: &[String]) -> Vec<crate::text::dictionary::DictionaryEntry> {
    let holds = |name: &str| terms.iter().any(|term| term.starts_with(name));
    let mut names: Vec<(String, Vec<String>)> = Vec::new();
    for term in terms {
        if term.ends_with('座') && term != "星座" {
            names.push((term.clone(), Vec::new()));
        }
    }
    for (name, others) in SPELLINGS {
        if !holds(name) {
            continue;
        }
        let others = others.iter().map(|other| (*other).to_owned());
        match names.iter_mut().find(|(known, _)| known == name) {
            Some((_, aliases)) => aliases.extend(others),
            None => names.push(((*name).to_owned(), others.collect())),
        }
    }
    names
        .into_iter()
        .map(|(name, mut aliases)| {
            let shifted = katakana(&name);
            if shifted != name {
                aliases.push(shifted);
            }
            crate::text::dictionary::DictionaryEntry {
                id: format!("glossary-{name}"),
                term: name,
                aliases,
                enabled: true,
                note: String::new(),
                hint: false,
                near_aliases: Vec::new(),
                near: Vec::new(),
            }
        })
        .filter(|entry| !entry.aliases.is_empty())
        .collect()
}

/// `text` with other spellings of glossary names written the glossary's way.
pub fn align(text: &str, terms: &[String]) -> (String, usize) {
    crate::text::dictionary::apply_aliases(text, &spelling_entries(terms))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names the spelling table knows (it handles constellation names), to test against.
    const SPELLED: &str = "\
さそり座、はくちょう座、カシオペヤ座、うお座、みなみのうお座
しぶんぎ座流星群、ジェイムズ・ウェッブ宇宙望遠鏡
";

    /// A general field glossary, one topic per line.
    const FIELD: &str = "\
売上、経費、利益、予算、原価、粗利、売掛金、買掛金、在庫、棚卸
仕訳、勘定科目、貸方、借方、計上、減価償却、決算、監査、試算表、総勘定元帳
議事録、打ち合わせ、資料、会議室、議題、出席者、決定事項、宿題
見積書、請求書、納品書、発注書、契約書、稟議書、領収書、検収
";

    #[test]
    fn other_spellings_of_glossary_names_follow_the_glossary() {
        let terms = terms(SPELLED);
        let (text, count) = align(
            "サソリ座と白鳥座、カシオペア座、四分岐座流星群、ジェームズ・ウェブ宇宙望遠鏡",
            &terms,
        );
        assert_eq!(
            text,
            "さそり座とはくちょう座、カシオペヤ座、しぶんぎ座流星群、ジェイムズ・ウェッブ宇宙望遠鏡"
        );
        assert_eq!(count, 5);
        // The longer name wins: 南の魚座 is みなみのうお座, not 南のうお座.
        assert_eq!(align("南の魚座", &terms).0, "みなみのうお座");
        // Words that only look alike stay: no 座 after them.
        assert_eq!(
            align("サソリと白鳥とスバル", &terms).0,
            "サソリと白鳥とスバル"
        );
    }

    #[test]
    fn names_the_glossary_does_not_hold_are_left_as_written() {
        let own = vec!["白鳥座".to_owned()];
        assert_eq!(align("白鳥座とサソリ座", &own).0, "白鳥座とサソリ座");
        assert!(spelling_entries(&[]).is_empty());
    }

    #[test]
    fn the_default_glossary_is_a_short_general_example() {
        let parsed = terms(DEFAULT_TEXT);
        assert_eq!(parsed.len(), 10);
        assert!(parsed.iter().any(|term| term == "議事録"));
        assert_eq!(topics(DEFAULT_TEXT).len(), 2);
    }

    #[test]
    fn a_field_glossary_parses_into_unique_terms() {
        let parsed = terms(FIELD);
        assert!(parsed.len() > 30, "{}", parsed.len());
        let mut unique = parsed.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), parsed.len());
        assert!(FIELD.chars().count() < MAX_CHARS);
    }

    #[test]
    fn missing_default_terms_are_added_without_touching_the_users_own() {
        let merged = with_defaults("自分の商品名、議事録");
        assert!(merged.starts_with(
            "自分の商品名、議事録
"
        ));
        let parsed = terms(&merged);
        assert_eq!(parsed.iter().filter(|term| *term == "議事録").count(), 1);
        assert!(parsed.iter().any(|term| term == "稟議書"));
        assert_eq!(with_defaults(&merged), merged);
    }

    #[test]
    fn topics_are_the_lines_of_the_glossary() {
        let topics = topics(FIELD);
        assert_eq!(topics.len(), 4);
        assert!(topics
            .iter()
            .any(|line| line.contains(&"仕訳".to_owned()) && line.contains(&"計上".to_owned())));
        assert_eq!(
            super::topics("売上、経費\n\n仕訳　決算"),
            vec![vec!["売上", "経費"], vec!["仕訳", "決算"]]
        );
    }

    #[test]
    fn separators_and_blanks_are_handled() {
        assert_eq!(
            terms("売上, 経費\n\n仕訳　決算 売上"),
            vec!["売上", "経費", "仕訳", "決算"]
        );
        assert!(terms("").is_empty());
    }
}
