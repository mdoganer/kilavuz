//! Claude Code, kept running as one stream-json session.

use super::process::Output;
use super::protocol::{parse_line, user_message};
use super::session::{Dialect, Event, StreamHarness};
use super::{HarnessError, ModelChoice};
use crate::prompt::{system_prompt, PromptContext};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The models offered in the picker; ids are passed to `claude --model`.
pub fn model_choices() -> Vec<ModelChoice> {
    [("haiku", "Haiku (fastest)"), ("sonnet", "Sonnet"), ("opus", "Opus (smartest)")]
        .iter()
        .map(|(id, label)| ModelChoice { id: id.to_string(), label: label.to_string() })
        .collect()
}

/// Sign-in problems reported by Claude Code, as opposed to other failures.
pub fn classify_error(text: &str) -> HarnessError {
    let t = text.to_lowercase();
    let auth = ["login", "log in", "api key", "oauth", "unauthorized", "401", "authentication", "signed out"];
    if auth.iter().any(|k| t.contains(k)) {
        HarnessError::NotSignedIn
    } else {
        HarnessError::Failed(text.trim().to_string())
    }
}

pub struct Claude;

impl Dialect for Claude {
    const ID: &'static str = "claude_code";
    const PROGRAM: &'static str = "claude";
    const NAME: &'static str = "Claude Code";
    /// Tools off and a short system prompt: a new session costs little more than the question.
    const FRESH_PER_QUESTION: bool = true;

    fn args(&self, model: &str, ctx: &PromptContext) -> Vec<String> {
        [
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--model", model, "--tools", "", "--strict-mcp-config", "--setting-sources", "",
            "--no-session-persistence", "--system-prompt", &system_prompt(ctx),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn message(&mut self, _workdir: &Path, image_jpeg: &[u8], question: &str, _ctx: &PromptContext) -> Result<String, HarnessError> {
        Ok(user_message(image_jpeg, question))
    }

    fn parse(line: &str) -> Option<Event> {
        parse_line(line)
    }

    fn classify_error(text: &str) -> HarnessError {
        classify_error(text)
    }

    fn models() -> Vec<ModelChoice> {
        model_choices()
    }

    fn status(run: &dyn Fn(&[&str]) -> Option<Output>) -> (Option<String>, Option<bool>) {
        let stdout = |args: &[&str]| run(args).filter(|o| o.success).map(|o| o.stdout);
        let version = stdout(&["--version"]).map(|v| v.trim().to_string());
        let signed_in = stdout(&["auth", "status", "--json"])
            .and_then(|out| serde_json::from_str::<serde_json::Value>(&out).ok())
            .and_then(|v| v.get("loggedIn").and_then(|b| b.as_bool()));
        (version, signed_in)
    }
}

pub type ClaudeCode = StreamHarness<Claude>;

impl StreamHarness<Claude> {
    /// `program: None` looks for `claude` on PATH and in the usual install folders.
    pub fn new(program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> ClaudeCode {
        StreamHarness::with_dialect(Claude, program, model, history_turns, timeout, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn auth_error_maps_to_not_signed_in() {
        assert!(matches!(classify_error("Invalid API key · Please run /login"), HarnessError::NotSignedIn));
        assert!(matches!(classify_error("OAuth token has expired"), HarnessError::NotSignedIn));
        assert!(matches!(classify_error("Usage limit reached"), HarnessError::Failed(_)));
    }

    #[test]
    fn claude_args_are_locked_down() {
        let c = ClaudeCode::new(Some("claude".into()), "haiku".into(), 4, Duration::from_secs(90), Default::default());
        let a = c.args();
        for flag in ["-p", "--strict-mcp-config", "--no-session-persistence", "--verbose"] {
            assert!(a.contains(&flag.to_string()), "{flag}");
        }
        let i = a.iter().position(|x| x == "--tools").unwrap();
        assert_eq!(a[i + 1], "");
        let i = a.iter().position(|x| x == "--model").unwrap();
        assert_eq!(a[i + 1], "haiku");
        let i = a.iter().position(|x| x == "--setting-sources").unwrap();
        assert_eq!(a[i + 1], "");
        assert!(a.windows(2).any(|w| w[0] == "--input-format" && w[1] == "stream-json"));
        assert!(a.windows(2).any(|w| w[0] == "--output-format" && w[1] == "stream-json"));
    }
}
