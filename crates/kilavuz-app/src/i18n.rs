//! UI strings for the Rust side (tray, notifications), from the same files the web UI uses.

use kilavuz_core::lang::Lang;
use serde_json::{Map, Value};
use std::sync::OnceLock;

const TR: &str = include_str!("../../../ui/locales/tr.json");
const EN: &str = include_str!("../../../ui/locales/en.json");

fn table(lang: Lang) -> &'static Map<String, Value> {
    static TABLES: OnceLock<(Map<String, Value>, Map<String, Value>)> = OnceLock::new();
    let (tr, en) = TABLES.get_or_init(|| (serde_json::from_str(TR).expect("tr.json"), serde_json::from_str(EN).expect("en.json")));
    match lang {
        Lang::Tr => tr,
        Lang::En => en,
    }
}

/// The OS language: Turkish locales give Turkish, everything else English.
pub fn system_ui_lang() -> Lang {
    match sys_locale::get_locale() {
        Some(l) if l.to_lowercase().starts_with("tr") => Lang::Tr,
        _ => Lang::En,
    }
}

/// The string for `key`; falls back to English, then to the key itself.
pub fn t(lang: Lang, key: &str) -> String {
    [table(lang), table(Lang::En)]
        .iter()
        .find_map(|m| m.get(key).and_then(Value::as_str))
        .unwrap_or(key)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kilavuz_core::lang::Lang;
    use std::collections::BTreeSet;

    fn keys(json: &str) -> BTreeSet<String> {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        v.as_object().unwrap().keys().cloned().collect()
    }

    #[test]
    fn locales_have_identical_keys() {
        assert_eq!(keys(TR), keys(EN));
        assert!(keys(EN).len() >= 40, "only {} keys", keys(EN).len());
    }

    /// Every `quote`-delimited value that follows `marker` in `text`.
    fn after(text: &str, marker: &str, quote: char) -> Vec<String> {
        text.match_indices(marker)
            // `t("` must be the function `t`, not the end of `createElement("`.
            .filter(|(i, _)| !text[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.'))
            .filter_map(|(i, _)| {
                let rest = &text[i + marker.len()..];
                rest.find(quote).map(|end| rest[..end].to_string())
            })
            .collect()
    }

    #[test]
    fn every_ui_key_exists() {
        let ui = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui");
        let mut files = vec![format!("{ui}/index.html"), format!("{ui}/popup.html")];
        // The app's own sources sit at the top of src/; subfolders hold shadcn's generated
        // components, which have no UI strings.
        for e in std::fs::read_dir(format!("{ui}/src")).unwrap() {
            let path = e.unwrap().path();
            if path.is_file() {
                files.push(path.display().to_string());
            }
        }
        let known = keys(EN);
        let mut used = BTreeSet::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            used.extend(after(&text, "data-i18n=\"", '"'));
            used.extend(after(&text, "data-i18n-placeholder=\"", '"'));
            used.extend(after(&text, "t(\"", '"'));
        }
        assert!(used.len() >= 30, "found only {} keys in the UI", used.len());
        let missing: Vec<_> = used.difference(&known).collect();
        assert!(missing.is_empty(), "missing from en.json: {missing:?}");
    }

    #[test]
    fn every_error_code_has_a_message() {
        for code in ["no_speech", "mic_silent", "not_signed_in", "harness_missing", "timeout", "busy", "other"] {
            assert!(keys(EN).contains(&format!("error.{code}")), "error.{code}");
        }
    }

    #[test]
    fn t_falls_back() {
        assert_eq!(t(Lang::Tr, "state.thinking"), "Düşünüyor");
        assert_eq!(t(Lang::En, "state.thinking"), "Thinking");
        assert_eq!(t(Lang::Tr, "no.such.key"), "no.such.key");
    }
}
