//! User settings, stored as versioned JSON.

use crate::error::CoreError;
use crate::harness::providers::ProviderId;
use crate::lang::Lang;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SETTINGS_VERSION: u32 = 2;
/// The screenshot size before v2. Its default only: the settings screen never offered another.
const V1_MAX_IMAGE_SIDE: u32 = 1280;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LanguagePref {
    #[default]
    Auto,
    Tr,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    #[default]
    ClaudeCode,
    /// Antigravity CLI (`agy`). Reads the old Gemini CLI setting too: Gemini CLI is gone for individual accounts.
    #[serde(alias = "gemini")]
    Antigravity,
    /// OpenCode (`opencode run`).
    #[serde(rename = "opencode")]
    OpenCode,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    #[default]
    CursorMonitor,
    Primary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WhisperSize {
    #[default]
    Small,
    Base,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TalkModePref {
    #[default]
    Hold,
    Toggle,
}

pub const RECENT_GAMES_MAX: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub language: LanguagePref,
    pub ui_language: Option<Lang>,
    pub game: String,
    pub notes: String,
    pub harness: HarnessKind,
    pub claude_model: String,
    /// An `agy --model` id, used when `harness` is `antigravity`.
    pub antigravity_model: String,
    /// An `opencode run -m` id (`provider/model`), used when `harness` is `opencode`.
    pub opencode_model: String,
    pub history_turns: u32,
    pub command_template: Vec<String>,
    pub capture: CaptureMode,
    pub max_image_side: u32,
    pub whisper_model: WhisperSize,
    pub voice_tr: String,
    pub voice_en: String,
    pub silence_seconds: f32,
    pub max_record_seconds: f32,
    pub input_device: Option<String>,
    pub developer_mode: bool,
    pub models_dir: Option<PathBuf>,
    pub prompt_base: Option<String>,
    pub prompt_per_game: BTreeMap<String, String>,
    pub hotkey: String,
    pub talk_mode: TalkModePref,
    pub show_popup: bool,
    pub start_with_computer: bool,
    /// Keep questions and answers (text only) on this computer for the history view.
    pub keep_history: bool,
    /// Most recent first, at most `RECENT_GAMES_MAX`.
    pub recent_games: Vec<String>,
    /// Providers that passed a real test question: provider id -> unix seconds.
    pub connected: BTreeMap<String, i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: SETTINGS_VERSION,
            language: LanguagePref::Auto,
            ui_language: None,
            game: String::new(),
            notes: String::new(),
            harness: HarnessKind::ClaudeCode,
            claude_model: "haiku".into(),
            antigravity_model: crate::harness::antigravity::DEFAULT_MODEL.into(),
            opencode_model: crate::harness::opencode::DEFAULT_MODEL.into(),
            history_turns: 4,
            command_template: Vec::new(),
            capture: CaptureMode::CursorMonitor,
            // About 790 image tokens at 16:9 on Claude, against about 1,230 at 1280.
            max_image_side: 1024,
            whisper_model: WhisperSize::Small,
            voice_tr: "tr_TR-dfki-medium".into(),
            voice_en: "en_US-lessac-medium".into(),
            silence_seconds: 1.2,
            max_record_seconds: 15.0,
            input_device: None,
            developer_mode: false,
            models_dir: None,
            prompt_base: None,
            prompt_per_game: BTreeMap::new(),
            hotkey: "Ctrl+Shift+G".into(),
            talk_mode: TalkModePref::Hold,
            show_popup: true,
            start_with_computer: false,
            keep_history: true,
            recent_games: Vec::new(),
            connected: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Missing file gives defaults; missing keys get defaults; unknown keys are ignored.
    pub fn load(path: &Path) -> Result<Settings, CoreError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut s: Settings = serde_json::from_str(&text)?;
                s.migrate();
                Ok(s)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Brings settings saved by an older version up to date.
    fn migrate(&mut self) {
        if self.version < 2 && self.max_image_side == V1_MAX_IMAGE_SIDE {
            self.max_image_side = Settings::default().max_image_side; // the old default: smaller screenshots
        }
        self.version = SETTINGS_VERSION;
    }

    /// The model id the chosen harness uses (`command` for a custom command).
    pub fn active_model(&self) -> &str {
        match self.harness {
            HarnessKind::ClaudeCode => &self.claude_model,
            HarnessKind::Antigravity => &self.antigravity_model,
            HarnessKind::OpenCode => &self.opencode_model,
            HarnessKind::Command => "command",
        }
    }

    /// Puts `game` (trimmed) first in the recent list; empty names are ignored.
    pub fn remember_game(&mut self, game: &str) {
        let game = game.trim();
        if game.is_empty() {
            return;
        }
        self.recent_games.retain(|g| g != game);
        self.recent_games.insert(0, game.to_string());
        self.recent_games.truncate(RECENT_GAMES_MAX);
    }

    /// Records that `id` passed a test question. The first provider to connect becomes the
    /// active harness, unless a custom command is in use.
    pub fn mark_connected(&mut self, id: ProviderId, now: i64) {
        let first = self.connected.is_empty();
        self.connected.insert(id.id().to_string(), now);
        if first && self.harness != HarnessKind::Command {
            self.harness = id.kind();
        }
    }

    pub fn clear_connected(&mut self, id: ProviderId) {
        self.connected.remove(id.id());
    }

    /// True when the first-run "Connect an AI" screen should show.
    pub fn needs_connect(&self) -> bool {
        self.connected.is_empty() && self.harness != HarnessKind::Command
    }

    /// Writes atomically: temp file in the same folder, then rename.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn settings_defaults_when_file_missing() {
        let s = Settings::load(Path::new("/nonexistent/x.json")).unwrap();
        assert_eq!(s.claude_model, "haiku");
        assert_eq!(s.history_turns, 4);
        assert_eq!(s.max_image_side, 1024);
        assert_eq!(s.whisper_model, WhisperSize::Small);
    }
    #[test]
    fn v1_default_screenshot_size_moves_to_the_new_default() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        std::fs::write(&p, r#"{"version":1,"max_image_side":1280}"#).unwrap();
        let s = Settings::load(&p).unwrap();
        assert_eq!((s.version, s.max_image_side), (SETTINGS_VERSION, 1024));
        std::fs::write(&p, r#"{"version":1,"max_image_side":1600}"#).unwrap();
        assert_eq!(Settings::load(&p).unwrap().max_image_side, 1600, "a size the user chose stays");
        std::fs::write(&p, r#"{"version":2,"max_image_side":1280}"#).unwrap();
        assert_eq!(Settings::load(&p).unwrap().max_image_side, 1280, "chosen after v2: stays");
    }
    #[test]
    fn settings_roundtrip_and_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        std::fs::write(&p, r#"{"version":1,"game":"Elden Ring","unknown_key":5}"#).unwrap();
        let mut s = Settings::load(&p).unwrap();
        assert_eq!(s.game, "Elden Ring");
        assert_eq!(s.history_turns, 4);
        assert_eq!(s.antigravity_model, "gemini-4-hydrogen-low");
        s.claude_model = "sonnet".into();
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p).unwrap().claude_model, "sonnet");
    }
    #[test]
    fn antigravity_harness_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        std::fs::write(&p, r#"{"harness":"antigravity","antigravity_model":"gemini-4-neon-low"}"#).unwrap();
        let s = Settings::load(&p).unwrap();
        assert_eq!(s.harness, HarnessKind::Antigravity);
        assert_eq!(s.active_model(), "gemini-4-neon-low");
        s.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains(r#""harness": "antigravity""#));
    }
    #[test]
    fn opencode_harness_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        std::fs::write(&p, r#"{"harness":"opencode","opencode_model":"anthropic/claude-sonnet-5-5"}"#).unwrap();
        let s = Settings::load(&p).unwrap();
        assert_eq!(s.harness, HarnessKind::OpenCode);
        assert_eq!(s.active_model(), "anthropic/claude-sonnet-5-5");
        s.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains(r#""harness": "opencode""#));
    }
    #[test]
    fn old_gemini_cli_setting_becomes_antigravity() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        std::fs::write(&p, r#"{"harness":"gemini","gemini_model":"gemini-2.5-pro"}"#).unwrap();
        let s = Settings::load(&p).unwrap();
        assert_eq!(s.harness, HarnessKind::Antigravity);
        assert_eq!(s.antigravity_model, "gemini-4-hydrogen-low");
    }
    #[test]
    fn models_dir_defaults_under_data_dir() {
        let s = Settings::default();
        assert!(crate::paths::models_dir(&s).ends_with("models"));
    }
    #[test]
    fn new_settings_defaults() {
        let s = Settings::default();
        assert_eq!(s.hotkey, "Ctrl+Shift+G");
        assert_eq!(s.talk_mode, TalkModePref::Hold);
        assert!(s.show_popup);
        assert!(!s.start_with_computer);
        assert!(s.keep_history);
        assert!(s.recent_games.is_empty());
    }
    #[test]
    fn remember_game_dedupes_and_caps() {
        let mut s = Settings::default();
        for g in ["A", "B", "A", "C", "D", "E", "F", "G", "H", "I"] {
            s.remember_game(g);
        }
        assert_eq!(s.recent_games, vec!["I", "H", "G", "F", "E", "D", "C", "A"]);
        s.remember_game("  ");
        assert_eq!(s.recent_games.len(), 8);
        s.remember_game("  C ");
        assert_eq!(s.recent_games[0], "C");
        assert_eq!(s.recent_games.len(), 8);
    }
    #[test]
    fn first_connection_becomes_active() {
        let mut s = Settings::default();
        s.mark_connected(ProviderId::Antigravity, 10);
        assert_eq!(s.harness, HarnessKind::Antigravity);
        s.mark_connected(ProviderId::OpenCode, 20);
        assert_eq!(s.harness, HarnessKind::Antigravity);
        assert_eq!(s.connected["opencode"], 20);
    }
    #[test]
    fn mark_connected_keeps_custom_command() {
        let mut s = Settings { harness: HarnessKind::Command, ..Settings::default() };
        s.mark_connected(ProviderId::ClaudeCode, 5);
        assert_eq!(s.harness, HarnessKind::Command);
        assert!(s.connected.contains_key("claude_code"));
    }
    #[test]
    fn clear_removes_only_that_provider() {
        let mut s = Settings::default();
        s.mark_connected(ProviderId::ClaudeCode, 1);
        s.mark_connected(ProviderId::OpenCode, 2);
        s.clear_connected(ProviderId::ClaudeCode);
        assert_eq!(s.connected.len(), 1);
        assert!(s.connected.contains_key("opencode"));
    }
    #[test]
    fn needs_connect_skips_custom_command() {
        let mut s = Settings::default();
        assert!(s.needs_connect());
        s.harness = HarnessKind::Command;
        assert!(!s.needs_connect());
        s.harness = HarnessKind::ClaudeCode;
        s.mark_connected(ProviderId::ClaudeCode, 1);
        assert!(!s.needs_connect());
    }
    #[test]
    fn connected_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        let mut s = Settings::default();
        s.mark_connected(ProviderId::OpenCode, 42);
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p).unwrap().connected["opencode"], 42);
    }
}
