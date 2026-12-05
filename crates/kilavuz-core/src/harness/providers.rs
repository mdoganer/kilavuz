//! The AI providers Kılavuz can connect to: registry, the one harness builder, and the test question.
use super::antigravity::AntigravityCli;
use super::claude::ClaudeCode;
use super::command::CommandHarness;
use super::opencode::OpenCode;
use super::{Harness, HarnessError};
use crate::prompt::PromptContext;
use crate::settings::{HarnessKind, Settings};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The question every provider test asks about `sample_jpeg()`.
pub const TEST_QUESTION: &str = "What colour fills this picture? One word.";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    ClaudeCode,
    Antigravity,
    #[serde(rename = "opencode")]
    OpenCode,
}

impl ProviderId {
    pub const ALL: [ProviderId; 3] = [ProviderId::ClaudeCode, ProviderId::Antigravity, ProviderId::OpenCode];

    /// Stable id, same as the serde name and the settings value.
    pub fn id(self) -> &'static str {
        match self {
            ProviderId::ClaudeCode => "claude_code",
            ProviderId::Antigravity => "antigravity",
            ProviderId::OpenCode => "opencode",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ProviderId::ClaudeCode => "Claude Code",
            ProviderId::Antigravity => "Antigravity CLI",
            ProviderId::OpenCode => "OpenCode",
        }
    }

    /// The executable looked up on PATH.
    pub fn program(self) -> &'static str {
        match self {
            ProviderId::ClaudeCode => "claude",
            ProviderId::Antigravity => "agy",
            ProviderId::OpenCode => "opencode",
        }
    }

    pub fn install_url(self) -> &'static str {
        match self {
            ProviderId::ClaudeCode => "https://code.claude.com/docs/en/setup",
            ProviderId::Antigravity => "https://antigravity.google/download",
            ProviderId::OpenCode => "https://opencode.ai/docs/",
        }
    }

    pub fn kind(self) -> HarnessKind {
        match self {
            ProviderId::ClaudeCode => HarnessKind::ClaudeCode,
            ProviderId::Antigravity => HarnessKind::Antigravity,
            ProviderId::OpenCode => HarnessKind::OpenCode,
        }
    }

    /// `None` for the custom command harness, which is not a provider.
    pub fn from_kind(k: HarnessKind) -> Option<ProviderId> {
        match k {
            HarnessKind::ClaudeCode => Some(ProviderId::ClaudeCode),
            HarnessKind::Antigravity => Some(ProviderId::Antigravity),
            HarnessKind::OpenCode => Some(ProviderId::OpenCode),
            HarnessKind::Command => None,
        }
    }
}

/// The prompt context (game, notes, overrides) the settings describe.
pub fn prompt_context(s: &Settings) -> PromptContext {
    PromptContext {
        game: s.game.clone(),
        notes: s.notes.clone(),
        base_override: s.prompt_base.clone(),
        game_override: s.prompt_per_game.get(&s.game).cloned(),
    }
}

/// A harness of `kind` for `s`, not yet started (no process until it is asked or warmed).
pub fn build(s: &Settings, kind: HarnessKind, timeout: Duration) -> Box<dyn Harness> {
    let ctx = prompt_context(s);
    match kind {
        HarnessKind::ClaudeCode => Box::new(ClaudeCode::new(None, s.claude_model.clone(), s.history_turns, timeout, ctx)),
        HarnessKind::Antigravity => Box::new(AntigravityCli::new(None, s.antigravity_model.clone(), s.history_turns, timeout, ctx)),
        HarnessKind::OpenCode => Box::new(OpenCode::new(None, s.opencode_model.clone(), s.history_turns, timeout, ctx)),
        HarnessKind::Command => Box::new(CommandHarness::new(s.command_template.clone(), timeout, ctx)),
    }
}

/// A 256x256 solid red JPEG, the picture the test question is about.
pub fn sample_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(256, 256, image::Rgb([220, 20, 20]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).expect("encode jpeg in memory");
    out
}

/// Ask the test question of `h`, then shut it down. An empty answer is a failure.
pub fn run_test_with(mut h: Box<dyn Harness>) -> Result<String, HarnessError> {
    let answer = h.ask(&sample_jpeg(), TEST_QUESTION);
    h.shutdown();
    let answer = answer?;
    if answer.trim().is_empty() {
        return Err(HarnessError::Failed("empty answer".into()));
    }
    Ok(answer)
}

/// Test provider `id` with a fresh harness (not the active one).
pub fn run_test(s: &Settings, id: ProviderId, timeout: Duration) -> Result<String, HarnessError> {
    run_test_with(build(s, id.kind(), timeout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{HarnessStatus, ModelChoice};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Seen {
        question: String,
        image: Vec<u8>,
        shutdown: bool,
    }

    struct Fake {
        seen: Arc<Mutex<Seen>>,
        answer: &'static str,
    }

    impl Harness for Fake {
        fn status(&self) -> HarnessStatus {
            HarnessStatus::default()
        }
        fn models(&self) -> Vec<ModelChoice> {
            vec![]
        }
        fn set_context(&mut self, _: PromptContext) {}
        fn set_model(&mut self, _: &str) {}
        fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError> {
            let mut s = self.seen.lock().unwrap();
            s.question = question.to_string();
            s.image = image_jpeg.to_vec();
            Ok(self.answer.to_string())
        }
        fn reset(&mut self) {}
        fn shutdown(&mut self) {
            self.seen.lock().unwrap().shutdown = true;
        }
    }

    #[test]
    fn ids_match_harness_kinds() {
        for p in ProviderId::ALL {
            assert_eq!(ProviderId::from_kind(p.kind()), Some(p));
        }
        assert_eq!(serde_json::to_string(&ProviderId::OpenCode).unwrap(), "\"opencode\"");
        assert_eq!(ProviderId::from_kind(HarnessKind::Command), None);
    }

    #[test]
    fn sample_is_a_red_jpeg() {
        let img = image::load_from_memory(&sample_jpeg()).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (256, 256));
        let p = img.get_pixel(128, 128);
        assert!(p[0] > 180 && p[1] < 60 && p[2] < 60);
    }

    #[test]
    fn test_uses_its_own_harness() {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let h = Fake { seen: seen.clone(), answer: "Red" };
        assert_eq!(run_test_with(Box::new(h)).unwrap(), "Red");
        let s = seen.lock().unwrap();
        assert_eq!(s.question, TEST_QUESTION);
        assert_eq!(s.image, sample_jpeg());
        assert!(s.shutdown);

        let h = Fake { seen: Arc::new(Mutex::new(Seen::default())), answer: "  " };
        assert_eq!(run_test_with(Box::new(h)).unwrap_err(), HarnessError::Failed("empty answer".into()));
    }
}
