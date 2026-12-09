//! Speech output with Piper voices (sherpa-onnx), one Turkish and one English.

use crate::audio::{play, StopFlag};
use crate::error::CoreError;
use crate::lang::{detect, Lang};
use crate::ondemand::{OnDemand, CHECK_EVERY, IDLE_UNLOAD};
use std::path::Path;
use std::sync::Arc;

const MAX_SPEECH_CHARS: usize = 600;

pub trait Tts: Send + Sync {
    /// Speaks `text` in the voice matching its language; returns early when `stop` is set.
    fn speak(&self, text: &str, stop: &StopFlag) -> Result<(), CoreError>;
    /// Something in `lang` will likely be spoken soon: get its voice ready, without blocking.
    /// Default: nothing.
    fn prepare(&self, _lang: Lang) {}
}

/// Splits on . ! ? followed by whitespace, except an abbreviation like "Lv. 5".
pub fn split_sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    for i in 0..chars.len() {
        if !matches!(chars[i], '.' | '!' | '?') {
            continue;
        }
        let at_end = i + 1 == chars.len();
        if !at_end && !chars[i + 1].is_whitespace() {
            continue; // 3.5, M.K.
        }
        if chars[i] == '.' && !at_end {
            let word_len = chars[start..i].iter().rev().take_while(|c| c.is_alphabetic()).count();
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if word_len > 0 && word_len <= 3 && next.is_some_and(|c| c.is_ascii_digit()) {
                continue; // "Lv. 5"
            }
        }
        let s: String = chars[start..=i].iter().collect();
        if !s.trim().is_empty() {
            out.push(s.trim().to_string());
        }
        start = i + 1;
    }
    let rest: String = chars[start..].iter().collect();
    if !rest.trim().is_empty() {
        out.push(rest.trim().to_string());
    }
    out
}

/// Removes markdown so symbols are not read aloud, and caps the length at a sentence end.
pub fn clean_for_speech(text: &str) -> String {
    // [label](url) -> label
    let mut no_links = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        match (rest[open..].find("]("), rest[open..].find(')')) {
            (Some(mid), Some(close)) if mid < close => {
                no_links.push_str(&rest[..open]);
                no_links.push_str(&rest[open + 1..open + mid]);
                rest = &rest[open + close + 1..];
            }
            _ => {
                no_links.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    no_links.push_str(rest);

    let mut parts: Vec<String> = Vec::new();
    for line in no_links.lines() {
        let mut l = line.trim();
        for marker in ["- ", "* ", "• "] {
            if let Some(x) = l.strip_prefix(marker) {
                l = x;
            }
        }
        if let Some((num, x)) = l.split_once(". ") {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                l = x;
            }
        }
        let l: String = l.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '#')).collect();
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if !l.is_empty() {
            parts.push(l);
        }
    }
    let mut joined = String::new();
    for p in parts {
        if !joined.is_empty() {
            if !joined.ends_with(['.', '!', '?', ':', ',']) {
                joined.push('.');
            }
            joined.push(' ');
        }
        joined.push_str(&p);
    }

    if joined.chars().count() <= MAX_SPEECH_CHARS {
        return joined;
    }
    let capped: String = joined.chars().take(MAX_SPEECH_CHARS).collect();
    match capped.rfind(['.', '!', '?']) {
        Some(end) => capped[..=end].to_string(),
        None => format!("{}.", capped.trim_end()),
    }
}

struct Voice(sherpa_onnx::OfflineTts);
unsafe impl Send for Voice {}
unsafe impl Sync for Voice {}

/// The two voices, each dropped after `IDLE_UNLOAD` without use (about 120 MB each once used)
/// and loaded again when needed; `Tts::prepare` loads one ahead of time.
pub struct Speaker {
    tr: OnDemand<Voice>,
    en: OnDemand<Voice>,
}

fn load_voice(dir: &Path) -> Result<Voice, CoreError> {
    let onnx = std::fs::read_dir(dir)
        .map_err(|e| CoreError::Tts(format!("voice folder {}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|x| x == "onnx"))
        .ok_or_else(|| CoreError::Tts(format!("no .onnx voice in {}", dir.display())))?;
    let s = |p: &Path| Some(p.to_string_lossy().into_owned());
    let mut c = sherpa_onnx::OfflineTtsConfig::default();
    c.model.vits.model = s(&onnx);
    c.model.vits.tokens = s(&dir.join("tokens.txt"));
    c.model.vits.data_dir = s(&dir.join("espeak-ng-data"));
    c.model.vits.noise_scale = 0.667;
    c.model.vits.noise_scale_w = 0.8;
    c.model.vits.length_scale = 1.0;
    c.model.num_threads = 2;
    sherpa_onnx::OfflineTts::create(&c)
        .map(Voice)
        .ok_or_else(|| CoreError::Tts(format!("could not load voice {}", onnx.display())))
}

impl Speaker {
    /// Loads both voices now, so a missing one is reported at once.
    pub fn new(voice_tr: &Path, voice_en: &Path) -> Result<Speaker, CoreError> {
        let on_demand = |dir: &Path| {
            let dir = dir.to_path_buf();
            OnDemand::new(Box::new(move || load_voice(&dir).map(Arc::new)), IDLE_UNLOAD, CHECK_EVERY)
        };
        Ok(Speaker { tr: on_demand(voice_tr)?, en: on_demand(voice_en)? })
    }

    fn voice(&self, lang: Lang) -> &OnDemand<Voice> {
        match lang {
            Lang::Tr => &self.tr,
            Lang::En => &self.en,
        }
    }

    /// One sentence (or short text) to mono samples and their sample rate.
    pub fn synthesize(&self, text: &str, lang: Lang) -> Result<(Vec<f32>, u32), CoreError> {
        let slot = self.voice(lang);
        let voice = slot.get()?;
        let gc = sherpa_onnx::GenerationConfig { speed: 1.0, sid: 0, ..Default::default() };
        let audio = voice
            .0
            .generate_with_config(text, &gc, None::<fn(&[f32], f32) -> bool>)
            .ok_or_else(|| CoreError::Tts(format!("could not speak {text:?}")))?;
        slot.touch();
        Ok((audio.samples().to_vec(), audio.sample_rate() as u32))
    }
}

impl Speaker {
    /// Speaks `text` in `lang`'s voice, whatever the text looks like. Used where the language is
    /// known: the English sample says "Kılavuz", whose `ı` would make `detect` pick Turkish.
    pub fn speak_in(&self, text: &str, lang: Lang, stop: &StopFlag) -> Result<(), CoreError> {
        let text = clean_for_speech(text);
        for sentence in split_sentences(&text) {
            if stop.is_stopped() {
                break;
            }
            let (samples, rate) = self.synthesize(&sentence, lang)?;
            if stop.is_stopped() {
                break;
            }
            play(&samples, rate, stop)?;
        }
        Ok(())
    }
}

impl Tts for Speaker {
    fn speak(&self, text: &str, stop: &StopFlag) -> Result<(), CoreError> {
        self.speak_in(text, detect(&clean_for_speech(text)), stop)
    }

    fn prepare(&self, lang: Lang) {
        self.voice(lang).prepare("the voice");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_sentences_basic() {
        assert_eq!(split_sentences("Go left. Then jump! Ready?"), vec!["Go left.", "Then jump!", "Ready?"]);
        assert_eq!(split_sentences("HP 37/120, yani %31."), vec!["HP 37/120, yani %31."]);
        assert_eq!(split_sentences("Lv. 5 boss"), vec!["Lv. 5 boss"]);
    }

    #[test]
    fn split_sentences_keeps_decimals_and_trims() {
        assert_eq!(split_sentences("  You have 3.5 seconds. Run!  "), vec!["You have 3.5 seconds.", "Run!"]);
        assert!(split_sentences("   ").is_empty());
    }

    #[test]
    fn clean_for_speech_strips_markdown() {
        assert_eq!(clean_for_speech("**Go** to the `lift` #now"), "Go to the lift now");
        assert_eq!(clean_for_speech("- first\n- second"), "first. second");
        assert_eq!(clean_for_speech("See [map](http://x.y)"), "See map");
    }

    #[test]
    fn clean_for_speech_caps_length() {
        let long = "Word. ".repeat(400);
        let c = clean_for_speech(&long);
        assert!(c.chars().count() <= 600);
        assert!(c.ends_with('.'));
    }

    #[test]
    fn clean_for_speech_keeps_turkish() {
        assert_eq!(clean_for_speech("**Işığı** aç, sonra İleri git."), "Işığı aç, sonra İleri git.");
    }

    #[test]
    #[ignore = "needs downloaded models"]
    fn synthesizes_both_languages() {
        let m = crate::paths::data_dir().join("models");
        let s = Speaker::new(&m.join("vits-piper-tr_TR-dfki-medium"), &m.join("vits-piper-en_US-lessac-medium")).unwrap();
        let tr = s.synthesize("Merhaba, ben Kılavuz.", crate::lang::Lang::Tr).unwrap();
        let en = s.synthesize("Hello, I am Kilavuz.", crate::lang::Lang::En).unwrap();
        assert!(tr.0.len() > 10_000 && en.0.len() > 10_000);
        assert_eq!(tr.1, 22_050);
    }
}
