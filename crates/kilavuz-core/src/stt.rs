//! Speech-to-text with Whisper (sherpa-onnx), plus rejection of text Whisper invents on silence.

use crate::error::CoreError;
use crate::settings::{LanguagePref, WhisperSize};
use std::path::Path;

const ENGLISH_PHRASES: &[&str] = &[
    "thank you", "thanks for watching", "please leave a comment", "subscribe",
    "if you have any other questions", "see you next time", "bye",
];
const TURKISH_PHRASES: &[&str] = &[
    "altyazı mk", "izlediğiniz için teşekkürler", "abone olmayı unutmayın", "teşekkürler",
];

/// Lowercase, strip punctuation, collapse spaces. `turkish` maps İ→i and I→ı first.
fn fold(text: &str, turkish: bool) -> String {
    let mapped: String = if turkish {
        text.chars().map(|c| match c { 'İ' => 'i', 'I' => 'ı', c => c }).collect()
    } else {
        text.to_string()
    };
    mapped
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text Whisper is known to invent on silence or noise: a short (≤ 10 words) transcript that
/// starts with a known phrase and is not a question.
pub fn is_hallucination(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.ends_with('?') || trimmed.split_whitespace().count() > 10 {
        return false;
    }
    let plain = fold(trimmed, false);
    let turkish = fold(trimmed, true);
    let starts = |s: &str, p: &str| s == p || s.starts_with(&format!("{p} "));
    ENGLISH_PHRASES.iter().any(|p| starts(&plain, p))
        || TURKISH_PHRASES.iter().any(|p| starts(&turkish, p) || starts(&plain, p))
}

fn too_short(samples: &[f32]) -> bool {
    samples.len() < 4_800 // 0.3 s at 16 kHz
}

pub struct Transcriber {
    recognizer: sherpa_onnx::OfflineRecognizer,
}

// sherpa-onnx recognizers are safe to share; each call uses its own stream.
unsafe impl Send for Transcriber {}
unsafe impl Sync for Transcriber {}

impl Transcriber {
    pub fn new(model_dir: &Path, size: WhisperSize, language: LanguagePref) -> Result<Transcriber, CoreError> {
        let name = match size {
            WhisperSize::Small => "small",
            WhisperSize::Base => "base",
        };
        let dir = model_dir.join(format!("whisper-{name}"));
        let file = |f: &str| {
            let p = dir.join(format!("{name}-{f}"));
            if p.exists() { Ok(Some(p.to_string_lossy().into_owned())) } else { Err(CoreError::Stt(format!("missing model file {}", p.display()))) }
        };
        let mut c = sherpa_onnx::OfflineRecognizerConfig::default();
        c.model_config.whisper.encoder = file("encoder.int8.onnx")?;
        c.model_config.whisper.decoder = file("decoder.int8.onnx")?;
        c.model_config.whisper.task = Some("transcribe".into());
        c.model_config.whisper.tail_paddings = -1;
        c.model_config.whisper.language = match language {
            LanguagePref::Auto => None,
            LanguagePref::Tr => Some("tr".into()),
            LanguagePref::En => Some("en".into()),
        };
        c.model_config.tokens = file("tokens.txt")?;
        c.model_config.num_threads = std::thread::available_parallelism().map(|n| n.get().min(4) as i32).unwrap_or(2);
        let recognizer = sherpa_onnx::OfflineRecognizer::create(&c)
            .ok_or_else(|| CoreError::Stt("could not load Whisper".into()))?;
        Ok(Transcriber { recognizer })
    }

    /// Empty string for audio under 0.3 s or a known hallucination.
    pub fn transcribe(&self, samples_16k: &[f32]) -> Result<String, CoreError> {
        if too_short(samples_16k) {
            return Ok(String::new());
        }
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(16_000, samples_16k);
        self.recognizer.decode(&stream);
        let text = stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default();
        Ok(if is_hallucination(&text) { String::new() } else { text })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hallucination_english() {
        assert!(is_hallucination("Thank you."));
        assert!(is_hallucination("If you have any other questions, please leave a comment."));
        assert!(is_hallucination("Thanks for watching!"));
        assert!(!is_hallucination("Thank you, where is the next boss?")); // a real question: ends with "?"
        assert!(!is_hallucination("How much gold do I have?"));
    }

    #[test]
    fn hallucination_turkish_case() {
        assert!(is_hallucination("Altyazı M.K."));
        assert!(is_hallucination("ALTYAZI M.K."));
        assert!(is_hallucination("İzlediğiniz için teşekkürler."));
        assert!(is_hallucination("izlediğiniz için teşekkürler"));
        assert!(!is_hallucination("Işık nerede?"));
        assert!(!is_hallucination("Teşekkürler, boss nerede?"));
    }

    #[test]
    fn hallucination_long_text_is_kept() {
        assert!(!is_hallucination("Thank you so much, now tell me which of these three swords deals the most damage"));
    }

    #[test]
    fn short_audio_gives_empty_text_without_model() {
        // < 0.3 s never reaches the model
        assert_eq!(too_short(&vec![0.0; 4000]), true);
        assert_eq!(too_short(&vec![0.0; 4800]), false);
    }

    fn models() -> std::path::PathBuf {
        crate::paths::data_dir().join("models")
    }

    fn load_wav(p: &str) -> Vec<f32> {
        let w = sherpa_onnx::Wave::read(&format!("{}/{p}", env!("CARGO_MANIFEST_DIR"))).expect("fixture");
        assert_eq!(w.sample_rate(), 16_000);
        w.samples().to_vec()
    }

    #[test]
    #[ignore = "needs downloaded models"]
    fn transcribes_fixture_turkish() {
        let t = Transcriber::new(&models(), crate::settings::WhisperSize::Small, crate::settings::LanguagePref::Auto).unwrap();
        let text = t.transcribe(&load_wav("tests/fixtures/tr_kalan_can.wav")).unwrap();
        assert!(text.to_lowercase().contains("can"), "{text}");
    }

    #[test]
    #[ignore = "needs downloaded models"]
    fn transcribes_fixture_english() {
        let t = Transcriber::new(&models(), crate::settings::WhisperSize::Small, crate::settings::LanguagePref::En).unwrap();
        let text = t.transcribe(&load_wav("tests/fixtures/en_health.wav")).unwrap();
        assert!(text.to_lowercase().contains("health"), "{text}");
    }
}
