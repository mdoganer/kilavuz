//! Turkish / English detection for picking a voice and message language.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Tr,
    En,
}

const TURKISH_LETTERS: &str = "çğıöşüÇĞİÖŞÜ";
const TURKISH_WORDS: &[&str] = &[
    "bu", "ne", "nasıl", "nerede", "neden", "kaç", "mı", "mi", "mu", "mü", "ve", "için", "var",
    "yok", "şu", "hangi",
];

/// Turkish if the text has Turkish-only letters or a common Turkish word; otherwise English.
pub fn detect(text: &str) -> Lang {
    if text.chars().any(|c| TURKISH_LETTERS.contains(c)) {
        return Lang::Tr;
    }
    let is_tr_word = |w: &str| TURKISH_WORDS.contains(&w.to_lowercase().as_str());
    if text.split(|c: char| !c.is_alphanumeric()).any(is_tr_word) {
        Lang::Tr
    } else {
        Lang::En
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detect_turkish_and_english() {
        assert_eq!(detect("Kalan canım ne kadar?"), Lang::Tr);
        assert_eq!(detect("Bu eşyayı nereden bulurum"), Lang::Tr);
        assert_eq!(detect("bu ne"), Lang::Tr);
        assert_eq!(detect("How much gold do I have?"), Lang::En);
        assert_eq!(detect(""), Lang::En);
    }
}
