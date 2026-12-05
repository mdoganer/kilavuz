//! OpenCode (`opencode run`), one process per question.
//!
//! `opencode run` talks to OpenCode's background server, so each run starts quickly. The
//! screenshot is attached with `--file`; follow-ups continue the same OpenCode session with
//! `--session` until `history_turns`, then a new one starts. Runs use the read-only `plan`
//! agent and are archived so they stay out of the user's session list.

use super::process::{command, default_extra_dirs, resolve_program, run_capture, tail};
use super::{Harness, HarnessError, HarnessStatus, ModelChoice};
use crate::prompt::{one_line, system_prompt, PromptContext};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SHOT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Free with no sign-in, and it reads images (not every OpenCode model does).
pub const DEFAULT_MODEL: &str = "opencode/nemotron-3.5-super-vl-free";

fn find_program(program: &Option<PathBuf>) -> Option<PathBuf> {
    match program {
        Some(p) if p.components().count() > 1 => p.exists().then(|| p.clone()),
        Some(p) => resolve_program(&p.to_string_lossy(), &default_extra_dirs()),
        None => resolve_program("opencode", &default_extra_dirs()),
    }
}

/// `opencode models` output: one `provider/model` id per line.
pub fn parse_models(stdout: &str) -> Vec<ModelChoice> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && !l.contains(' '))
        .map(|id| {
            let label = if id == DEFAULT_MODEL { format!("{id} (sees images)") } else { id.to_string() };
            ModelChoice { id: id.to_string(), label }
        })
        .collect()
}

/// The models OpenCode offers right now (its free models plus the signed-in providers').
/// Runs `opencode models` (about 0.2 s); empty if OpenCode is missing or fails.
pub fn list_models() -> Vec<ModelChoice> {
    let Some(program) = find_program(&None) else { return Vec::new() };
    let mut c = command(&program);
    c.arg("models");
    match run_capture(c, Duration::from_secs(10)) {
        Ok(o) if o.success => parse_models(&o.stdout),
        _ => Vec::new(),
    }
}

/// Sign-in problems reported by OpenCode, as opposed to other failures.
pub fn classify_error(text: &str) -> HarnessError {
    let t = text.to_lowercase();
    let auth = ["unauthorized", "401", "api key", "apikey", "credential", "not authenticated", "authentication", "log in", "login"];
    if auth.iter().any(|k| t.contains(k)) {
        HarnessError::NotSignedIn
    } else {
        HarnessError::Failed(tail(text, 300))
    }
}

/// What one `opencode run --format json` printed.
#[derive(Debug, Default, PartialEq)]
pub struct RunOutput {
    pub session: Option<String>,
    /// The text parts, in order.
    pub text: String,
    pub error: Option<String>,
    /// Summed over the run's steps; None if no step reported tokens.
    pub tokens: Option<super::TokenCount>,
}

/// NDJSON events: `text` parts carry the answer, `error` ends the run, every event names the session.
pub fn parse_output(stdout: &str) -> RunOutput {
    let mut out = RunOutput::default();
    let mut parts: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        if let Some(s) = v.get("sessionID").and_then(|s| s.as_str()) {
            out.session = Some(s.to_string());
        }
        match v.get("type").and_then(|t| t.as_str()) {
            Some("step_finish") => {
                if let Some(t) = v.pointer("/part/tokens") {
                    let n = |k: &str| t.pointer(k).and_then(|x| x.as_u64()).unwrap_or(0);
                    let sum = out.tokens.get_or_insert(super::TokenCount { input: 0, output: 0 });
                    sum.input += n("/input") + n("/cache/read");
                    sum.output += n("/output") + n("/reasoning");
                }
            }
            Some("text") => {
                if let Some(t) = v.pointer("/part/text").and_then(|t| t.as_str()) {
                    if !t.trim().is_empty() {
                        parts.push(t.trim().to_string());
                    }
                }
            }
            Some("error") => {
                let e = v.get("error");
                let msg = e
                    .and_then(|e| e.get("message").or_else(|| e.pointer("/data/message")))
                    .and_then(|m| m.as_str())
                    .map(str::to_string)
                    .or_else(|| e.map(|e| e.to_string()))
                    .unwrap_or_else(|| "OpenCode error".into());
                out.error = Some(msg);
            }
            _ => {}
        }
    }
    out.text = parts.join(" ");
    out
}

/// Instructions every turn (OpenCode has no system prompt flag, and they are short), then the question.
pub fn turn_text(ctx: &PromptContext, question: &str) -> String {
    one_line(&format!(
        "{} The attached image is the screenshot for this question. Do not write files, run commands or make plans. Question: {question}",
        system_prompt(ctx)
    ))
}

pub struct OpenCode {
    program: Option<PathBuf>,
    model: String,
    history_turns: u32,
    timeout: Duration,
    ctx: PromptContext,
    env: Vec<(String, String)>,
    /// The OpenCode session follow-ups go to, and how many turns it has had.
    session: Option<String>,
    turns: u32,
    /// Tokens of the last answer, until taken.
    tokens: Option<super::TokenCount>,
}

impl OpenCode {
    /// `program: None` looks for `opencode` on PATH and in the usual install folders.
    pub fn new(program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> OpenCode {
        OpenCode { program, model, history_turns, timeout, ctx, env: Vec::new(), session: None, turns: 0, tokens: None }
    }

    /// Extra environment for the child process (used by tests).
    pub fn with_env(mut self, key: &str, value: &str) -> OpenCode {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn args(&self, image: &Path, text: &str) -> Vec<String> {
        let mut a: Vec<String> = ["run", "--format", "json", "--agent", "plan", "--archived", "-m", &self.model].iter().map(|s| s.to_string()).collect();
        if let Some(s) = &self.session {
            a.extend(["-s".to_string(), s.clone()]);
        }
        a.extend(["-f".to_string(), image.to_string_lossy().into_owned(), text.to_string()]);
        a
    }

    fn run(&mut self, image: &Path, question: &str) -> Result<String, HarnessError> {
        let program = find_program(&self.program).ok_or(HarnessError::NotInstalled)?;
        if self.turns >= self.history_turns {
            self.session = None;
        }
        let workdir = crate::paths::cache_dir().join("session").join("opencode");
        std::fs::create_dir_all(&workdir).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let mut cmd = command(&program);
        cmd.args(self.args(image, &turn_text(&self.ctx, question)))
            .current_dir(&workdir)
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let out = run_capture(cmd, self.timeout)?;
        let parsed = parse_output(&out.stdout);
        self.tokens = parsed.tokens;
        if let Some(err) = parsed.error {
            self.session = None; // a broken session (e.g. a model that vanished) is not reused
            return Err(classify_error(&err));
        }
        if !out.success || parsed.text.is_empty() {
            let text = if out.stderr.trim().is_empty() { out.stdout } else { out.stderr };
            return Err(match classify_error(&text) {
                HarnessError::Failed(t) if t.is_empty() => HarnessError::Failed("OpenCode gave no answer".into()),
                e => e,
            });
        }
        if parsed.session.is_some() && parsed.session != self.session {
            self.session = parsed.session;
            self.turns = 0;
        }
        self.turns += 1;
        Ok(parsed.text)
    }
}

impl Harness for OpenCode {
    fn status(&self) -> HarnessStatus {
        let Some(program) = find_program(&self.program) else { return HarnessStatus::default() };
        let run = |arg: &str| {
            let mut c = command(&program);
            c.arg(arg).envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            run_capture(c, Duration::from_secs(10)).ok().filter(|o| o.success).map(|o| o.stdout)
        };
        let version = run("--version").map(|v| format!("OpenCode {}", v.trim().trim_start_matches("opencode").trim()));
        // OpenCode's free models need no sign-in: any model listed means it can answer.
        let signed_in = run("models").map(|m| !parse_models(&m).is_empty());
        HarnessStatus { installed: true, program: Some(program), version, signed_in }
    }

    fn models(&self) -> Vec<ModelChoice> {
        list_models()
    }

    fn set_context(&mut self, ctx: PromptContext) {
        self.ctx = ctx;
        self.session = None;
    }

    fn set_model(&mut self, model: &str) {
        self.model = model.to_string();
        self.session = None;
    }

    fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError> {
        let dir = crate::paths::cache_dir().join("opencode-shots");
        std::fs::create_dir_all(&dir).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let image = dir.join(format!("shot-{}-{}.jpg", std::process::id(), SHOT_COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::write(&image, image_jpeg).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let result = self.run(&image, question);
        let _ = std::fs::remove_file(&image);
        result
    }

    fn take_tokens(&mut self) -> Option<super::TokenCount> {
        self.tokens.take()
    }

    fn reset(&mut self) {
        self.session = None;
    }

    fn shutdown(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harness(program: Option<PathBuf>, history: u32) -> OpenCode {
        OpenCode::new(program, DEFAULT_MODEL.into(), history, Duration::from_secs(10), Default::default())
    }

    #[test]
    fn args_are_json_plan_archived_with_the_screenshot() {
        let mut h = harness(None, 4);
        let a = h.args(Path::new("/tmp/s.jpg"), "q");
        assert_eq!(a[0], "run");
        assert!(a.windows(2).any(|w| w[0] == "--format" && w[1] == "json"));
        assert!(a.windows(2).any(|w| w[0] == "--agent" && w[1] == "plan"));
        assert!(a.windows(2).any(|w| w[0] == "-m" && w[1] == DEFAULT_MODEL));
        assert!(a.contains(&"--archived".to_string()));
        assert!(!a.contains(&"-s".to_string()));
        assert_eq!(a[a.len() - 3..], ["-f".to_string(), "/tmp/s.jpg".into(), "q".into()]);
        h.session = Some("ses_1".into());
        assert!(h.args(Path::new("/tmp/s.jpg"), "q").windows(2).any(|w| w[0] == "-s" && w[1] == "ses_1"));
    }

    #[test]
    fn parses_text_session_and_errors() {
        // Real lines from opencode 2.4.4 (ids trimmed).
        let ok = r#"{"type":"step_start","sessionID":"ses_a","part":{"type":"step-start"}}
{"type":"text","sessionID":"ses_a","part":{"type":"text","text":"It shows Stray."}}
{"type":"step_finish","sessionID":"ses_a","part":{"type":"step-finish","reason":"stop"}}"#;
        assert_eq!(parse_output(ok), RunOutput { session: Some("ses_a".into()), text: "It shows Stray.".into(), error: None, tokens: None });
        let err = r#"{"type":"error","sessionID":"ses_b","error":{"type":"provider.no-route","message":"Model unavailable: opencode/nope"}}"#;
        assert_eq!(parse_output(err).error.as_deref(), Some("Model unavailable: opencode/nope"));
    }

    #[test]
    fn parses_model_list() {
        let m = parse_models("opencode/big-pickle\nopencode/nemotron-3.5-super-vl-free\n\nsome banner text\n");
        assert_eq!(m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["opencode/big-pickle", DEFAULT_MODEL]);
        assert!(m[1].label.contains("images"));
    }

    #[test]
    fn auth_errors_map_to_not_signed_in() {
        assert_eq!(classify_error("401 Unauthorized"), HarnessError::NotSignedIn);
        assert_eq!(classify_error("Missing API key for provider anthropic"), HarnessError::NotSignedIn);
        assert!(matches!(classify_error("Model unavailable: opencode/nope"), HarnessError::Failed(_)));
    }

    #[test]
    fn turn_text_is_one_line() {
        let t = turn_text(&Default::default(), "Bu ne?\nİkinci");
        assert!(!t.contains('\n') && t.ends_with("Question: Bu ne? İkinci"), "{t}");
    }

    #[test]
    fn missing_program_is_not_installed() {
        let mut h = harness(Some("/nonexistent/dir/opencode".into()), 4);
        assert_eq!(h.ask(b"jpeg", "q"), Err(HarnessError::NotInstalled));
        assert!(!h.status().installed);
    }

    /// A fake `opencode run`: answers with the session it was given (or a new one) and checks
    /// the screenshot exists; `FAKE_OPENCODE=error` fails like an unknown model.
    #[cfg(unix)]
    fn fake() -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        static FAKE: std::sync::OnceLock<(tempfile::TempDir, PathBuf)> = std::sync::OnceLock::new();
        FAKE.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("opencode");
            std::fs::write(
                &p,
                r#"#!/bin/sh
if [ "$FAKE_OPENCODE" = error ]; then
  printf '{"type":"error","sessionID":"ses_x","error":{"message":"Model unavailable: m"}}\n'; exit 1
fi
sid="ses_new_$$"; file=""
while [ $# -gt 0 ]; do
  case "$1" in -s) sid="$2"; shift ;; -f) file="$2"; shift ;; esac
  shift
done
[ -f "$file" ] || { echo "no file" >&2; exit 2; }
printf '{"type":"text","sessionID":"%s","part":{"type":"text","text":"in %s"}}\n' "$sid" "$sid"
"#,
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            for _ in 0..100 {
                match std::process::Command::new(&p).env("FAKE_OPENCODE", "error").output() {
                    Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)), // text file busy
                    _ => break,
                }
            }
            (dir, p)
        })
        .1
        .clone()
    }

    #[test]
    #[cfg(unix)]
    fn follow_ups_reuse_the_session_until_history_turns() {
        let mut h = harness(Some(fake()), 2);
        let first = h.ask(b"jpeg", "a").unwrap();
        let sid = first.trim_start_matches("in ").to_string();
        assert!(sid.starts_with("ses_new_"));
        assert_eq!(h.ask(b"jpeg", "b").unwrap(), format!("in {sid}"));
        assert_ne!(h.ask(b"jpeg", "c").unwrap(), format!("in {sid}"), "a third turn starts a new session");
        h.reset();
        assert!(h.session.is_none());
    }

    #[test]
    #[cfg(unix)]
    fn error_event_fails_and_drops_the_session() {
        let mut h = harness(Some(fake()), 4).with_env("FAKE_OPENCODE", "error");
        h.session = Some("ses_old".into());
        assert_eq!(h.ask(b"jpeg", "q"), Err(HarnessError::Failed("Model unavailable: m".into())));
        assert!(h.session.is_none());
    }
    #[test]
    fn parses_tokens() {
        let out = r#"{"type":"step_finish","sessionID":"s","part":{"type":"step-finish","tokens":{"input":100,"output":10,"reasoning":5,"cache":{"read":20,"write":0}}}}
{"type":"text","sessionID":"s","part":{"type":"text","text":"Red"}}
{"type":"step_finish","sessionID":"s","part":{"type":"step-finish","tokens":{"input":50,"output":3,"reasoning":0,"cache":{"read":0,"write":0}}}}"#;
        assert_eq!(parse_output(out).tokens, Some(crate::harness::TokenCount { input: 170, output: 18 }));
        assert_eq!(parse_output(r#"{"type":"text","sessionID":"s","part":{"type":"text","text":"x"}}"#).tokens, None);
    }

}
