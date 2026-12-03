//! Internal errors and the user-facing messages (Turkish + English).

use crate::lang::Lang;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("settings error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("audio: {0}")]
    Audio(String),
    #[error("speech recognition: {0}")]
    Stt(String),
    #[error("speech output: {0}")]
    Tts(String),
    #[error("screenshot: {0}")]
    Capture(String),
    #[error("harness: {0}")]
    Harness(String),
    #[error("download: {0}")]
    Download(String),
}

/// Problems the user is told about, out loud and in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserError {
    NoSpeech,
    MicSilent,
    NotSignedIn,
    HarnessMissing,
    Timeout,
    Busy,
    Other(String),
}

impl UserError {
    pub fn message(&self, lang: Lang) -> String {
        let (tr, en) = match self {
            UserError::NoSpeech => ("Anlayamadım.", "Didn't catch that."),
            UserError::MicSilent => (
                "Mikrofondan ses gelmiyor. Ses ayarlarından mikrofonu kontrol et.",
                "The microphone is silent. Check your microphone in sound settings.",
            ),
            UserError::NotSignedIn => (
                "Claude oturumun kapanmış. Kılavuz'dan tekrar giriş yap.",
                "You're signed out of Claude. Sign in again from Kılavuz.",
            ),
            UserError::HarnessMissing => (
                "Yapay zekâ aracı kurulu değil. Kılavuz'un kurulum adımını aç.",
                "The AI tool isn't installed. Open Kılavuz setup.",
            ),
            UserError::Timeout => ("Cevap gelmedi, tekrar dene.", "No answer, try again."),
            UserError::Busy => ("Hâlâ düşünüyorum.", "Still thinking."),
            UserError::Other(msg) => return match lang {
                Lang::Tr => format!("Hata: {msg}"),
                Lang::En => format!("Error: {msg}"),
            },
        };
        match lang {
            Lang::Tr => tr.to_string(),
            Lang::En => en.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    #[test]
    fn user_errors_have_both_languages() {
        for e in [UserError::NoSpeech, UserError::MicSilent, UserError::NotSignedIn,
                  UserError::HarnessMissing, UserError::Timeout, UserError::Busy] {
            assert!(!e.message(Lang::Tr).is_empty());
            assert!(!e.message(Lang::En).is_empty());
            assert_ne!(e.message(Lang::Tr), e.message(Lang::En));
        }
    }
}
