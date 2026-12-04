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
    #[test]
    fn t_falls_back() {
        assert_eq!(t(Lang::Tr, "state.thinking"), "Düşünüyor");
        assert_eq!(t(Lang::En, "state.thinking"), "Thinking");
        assert_eq!(t(Lang::Tr, "no.such.key"), "no.such.key");
    }
}
