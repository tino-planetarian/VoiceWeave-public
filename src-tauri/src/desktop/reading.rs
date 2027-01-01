//! How Japanese words are read (かいき for both 回帰 and 皆既), from Windows itself: nothing
//! is sent anywhere.

use crate::text::corrections::Piece;
use windows::core::HSTRING;
use windows::Globalization::JapanesePhoneticAnalyzer;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

/// `words` as Windows divides and reads them; None: it does not (no Japanese support).
/// On a thread of its own: the analyzer works only in a single-threaded apartment.
pub fn readings<const N: usize>(words: [&str; N]) -> Option<[Vec<Piece>; N]> {
    let words = words.map(HSTRING::from);
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let read = words.map(|word| reading(&word));
        CoUninitialize();
        read.iter()
            .all(Option::is_some)
            .then(|| read.map(Option::unwrap_or_default))
    })
    .join()
    .ok()
    .flatten()
}

fn reading(word: &HSTRING) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    for part in JapanesePhoneticAnalyzer::GetWords(word).ok()? {
        out.push(Piece {
            length: part.DisplayText().ok()?.to_string().chars().count(),
            sound: part.YomiText().ok()?.to_string(),
        });
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs Windows' Japanese support"]
    fn words_of_the_same_sound_read_the_same() {
        let [a, b, c] = readings(["回帰日食", "皆既日食", "注意事項"])
            .unwrap()
            .map(|pieces| pieces.into_iter().map(|p| p.sound).collect::<String>());
        assert_eq!(a, "かいきにっしょく");
        assert_eq!(a, b);
        assert_eq!(c, "ちゅういじこう");
    }

    /// The corrections a user made, with the readings Windows really gives.
    #[test]
    #[ignore = "needs Windows' Japanese support"]
    fn misheard_astronomy_words_are_found() {
        use crate::text::corrections::{find, plain};
        let found = find(
            &plain("水性や金性の東方最大理覚と西方最大理覚。"),
            &plain("水星や金星の東方最大離角と西方最大離角。"),
            &|a, b| readings([a, b]),
        );
        let found: Vec<_> = found.iter().map(|c| (&*c.alias, &*c.term)).collect();
        assert_eq!(
            found,
            [("水性", "水星"), ("金性", "金星"), ("最大理覚", "最大離角")]
        );
    }
}
