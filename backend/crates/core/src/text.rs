//! How texts are compared when people type them: emoji names and aliases,
//! word filters. The apps fold the same way (`@tokuly/core/text`), and both
//! are tested with the same table (`packages/core/src/text/folding.json`).

use unicode_normalization::UnicodeNormalization as _;
use wana_kana::{ConvertJapanese as _, Options};

/// Katakana the two libraries do not convert alike (wana_kana makes ヷ
/// `わ`, wanakana a code point that is no letter): kept as written.
const KEPT: std::ops::RangeInclusive<char> = '\u{30F7}'..='\u{30FA}';

/// `text` folded for comparison: compatibility forms unified (NFKC:
/// full-width `ＡＢＣ` = `ABC`, half-width `ﾈｺ` = `ネコ`), lowercase, and
/// katakana read as hiragana (wana_kana: `ネコ` = `ねこ`, `ヴ` = `ゔ`; romaji
/// and `ー` stay), so 「ネコ」, 「ﾈｺ」 and 「ねこ」 are the same word.
pub fn fold(text: &str) -> String {
    let text: String = text.nfkc().flat_map(char::to_lowercase).collect();
    let options = Options { pass_romaji: true, keep_prolonged_sound_mark: true, ..Default::default() };
    let mut folded = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(|c| KEPT.contains(&c)) {
        folded.push_str(&rest[..at].to_hiragana_with_opt(options.clone()));
        let kept = rest[at..].chars().next().unwrap_or_default();
        folded.push(kept);
        rest = &rest[at + kept.len_utf8()..];
    }
    folded.push_str(&rest.to_hiragana_with_opt(options));
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table both sides are tested with.
    #[test]
    fn the_shared_folding_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../../packages/core/src/text/folding.json")).unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert!(cases.len() >= 20);
        for case in cases {
            let (text, folded) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            assert_eq!(fold(text), folded, "{text:?}");
        }
    }
}
