//! Claude Code, kept running as one stream-json session.

use super::process::{command, default_extra_dirs, resolve_program, run_with_timeout};
use super::protocol::{parse_line, user_message, Event};
use super::{Harness, HarnessError, HarnessStatus, ModelChoice, Usage};
use crate::prompt::{system_prompt, PromptContext};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STDERR_KEEP: usize = 4096;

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

struct Session {
    child: Child,
    stdin: Option<ChildStdin>, // taken by the writer thread while a question is being sent
    lines: Receiver<Option<String>>, // None = stdout closed
    stderr: Arc<Mutex<String>>,
}

impl Session {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stderr_tail(&self) -> String {
        self.stderr.lock().map(|s| s.trim().to_string()).unwrap_or_default()
    }

    fn kill(mut self) {
        kill_tree(&mut self.child);
    }

    fn close(mut self) {
        drop(self.stdin);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        kill_tree(&mut self.child);
    }
}

/// Kills the child and, on Windows, its children too (`claude.cmd` runs node.exe under cmd.exe).
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let mut c = command(std::path::Path::new("taskkill"));
        c.args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = c.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

enum Attempt {
    Answer(Result<String, HarnessError>),
    Died, // pipe broke or stdout closed before an answer
}

pub struct ClaudeCode {
    program: Option<PathBuf>,
    model: String,
    history_turns: u32,
    timeout: Duration,
    ctx: PromptContext,
    env: Vec<(String, String)>,
    session: Option<Session>,
    turns: u32,
    /// The last `rate_limit_event` seen.
    usage: Option<Usage>,
}

impl ClaudeCode {
    /// `program: None` looks for `claude` on PATH and in the usual install folders.
    pub fn new(program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> ClaudeCode {
        ClaudeCode { program, model, history_turns, timeout, ctx, env: Vec::new(), session: None, turns: 0, usage: None }
    }

    /// Extra environment for the child process (used by tests to steer the fake).
    pub fn with_env(mut self, key: &str, value: &str) -> ClaudeCode {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Whether a Claude Code process is currently running for this harness.
    pub fn is_running(&mut self) -> bool {
        self.session.as_mut().map(|s| s.alive()).unwrap_or(false)
    }

    pub fn args(&self) -> Vec<String> {
        [
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--model", &self.model, "--tools", "", "--strict-mcp-config", "--setting-sources", "",
            "--no-session-persistence", "--system-prompt", &system_prompt(&self.ctx),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn program_path(&self) -> Option<PathBuf> {
        match &self.program {
            Some(p) if p.components().count() > 1 => p.exists().then(|| p.clone()),
            Some(p) => resolve_program(&p.to_string_lossy(), &default_extra_dirs()),
            None => resolve_program("claude", &default_extra_dirs()),
        }
    }

    fn start(&mut self) -> Result<(), HarnessError> {
        self.stop_session();
        let program = self.program_path().ok_or(HarnessError::NotInstalled)?;
        let workdir = crate::paths::cache_dir().join("session");
        std::fs::create_dir_all(&workdir).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let mut cmd = command(&program);
        cmd.args(self.args())
            .current_dir(&workdir)
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => HarnessError::NotInstalled,
            _ => HarnessError::Failed(e.to_string()),
        })?;
        let stdin = child.stdin.take().ok_or_else(|| HarnessError::Failed("no stdin".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| HarnessError::Failed("no stdout".into()))?;
        let mut stderr_pipe = child.stderr.take().ok_or_else(|| HarnessError::Failed("no stderr".into()))?;

        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(l) => {
                        if tx.send(Some(l)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(None);
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let keep = stderr.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr_pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut s) = keep.lock() {
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if s.len() > STDERR_KEEP {
                        let cut = s.len() - STDERR_KEEP;
                        let cut = (cut..s.len()).find(|i| s.is_char_boundary(*i)).unwrap_or(s.len());
                        s.drain(..cut);
                    }
                }
            }
        });
        self.session = Some(Session { child, stdin: Some(stdin), lines, stderr });
        self.turns = 0;
        Ok(())
    }

    fn stop_session(&mut self) {
        if let Some(s) = self.session.take() {
            s.close();
        }
    }

    fn attempt(&mut self, line: &str) -> Attempt {
        let timeout = self.timeout;
        let deadline = Instant::now() + timeout;
        let Some(session) = self.session.as_mut() else { return Attempt::Died };
        let Some(mut stdin) = session.stdin.take() else { return Attempt::Died };
        // The line (a base64 screenshot) is bigger than a pipe buffer: write it on a helper
        // thread so a child that stops reading cannot block us past the timeout.
        let payload = format!("{line}\n");
        let (wtx, wrx) = mpsc::channel();
        std::thread::spawn(move || {
            let ok = stdin.write_all(payload.as_bytes()).and_then(|_| stdin.flush()).is_ok();
            let _ = wtx.send((ok, stdin));
        });
        match wrx.recv_timeout(timeout) {
            Ok((true, stdin)) => session.stdin = Some(stdin),
            Ok((false, _)) => return Attempt::Died,
            Err(_) => {
                if let Some(s) = self.session.take() {
                    s.kill(); // unblocks the writer thread with a broken pipe
                }
                return Attempt::Answer(Err(HarnessError::Timeout));
            }
        }
        let Some(session) = self.session.as_mut() else { return Attempt::Died };
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match session.lines.recv_timeout(left) {
                Ok(Some(l)) => match parse_line(&l) {
                    Some(Event::Result { text, is_error }) => {
                        self.turns += 1;
                        return Attempt::Answer(if is_error { Err(classify_error(&text)) } else { Ok(text) });
                    }
                    Some(Event::RateLimit(windows)) => {
                        let read_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                        self.usage = Some(Usage { harness: "claude_code".into(), windows, read_at });
                    }
                    _ => continue,
                },
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Attempt::Died,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(s) = self.session.take() {
                        s.kill(); // hung: no graceful wait
                    }
                    return Attempt::Answer(Err(HarnessError::Timeout));
                }
            }
        }
    }
}

impl Harness for ClaudeCode {
    fn status(&self) -> HarnessStatus {
        let Some(program) = self.program_path() else { return HarnessStatus::default() };
        let run = |args: &[&str]| {
            let mut c = command(&program);
            c.args(args).envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            run_with_timeout(c, Duration::from_secs(10))
        };
        let version = run(&["--version"]).map(|v| v.trim().to_string());
        let signed_in = run(&["auth", "status", "--json"])
            .and_then(|out| serde_json::from_str::<serde_json::Value>(&out).ok())
            .and_then(|v| v.get("loggedIn").and_then(|b| b.as_bool()));
        HarnessStatus { installed: true, program: Some(program), version, signed_in }
    }

    fn models(&self) -> Vec<ModelChoice> {
        [("haiku", "Haiku (fastest)"), ("sonnet", "Sonnet"), ("opus", "Opus (smartest)")]
            .iter()
            .map(|(id, label)| ModelChoice { id: id.to_string(), label: label.to_string() })
            .collect()
    }

    fn set_context(&mut self, ctx: PromptContext) {
        self.ctx = ctx;
        self.stop_session();
    }

    fn set_model(&mut self, model: &str) {
        self.model = model.to_string();
        self.stop_session();
    }

    fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError> {
        let line = user_message(image_jpeg, question);
        for try_no in 0..2 {
            let needs_start = match self.session.as_mut() {
                None => true,
                Some(s) => !s.alive() || self.turns >= self.history_turns,
            };
            if needs_start {
                self.start()?;
            }
            match self.attempt(&line) {
                Attempt::Answer(r) => {
                    if r.is_ok() && self.turns >= self.history_turns {
                        let _ = self.start(); // fresh session starts now, ready for the next question
                    }
                    return r;
                }
                Attempt::Died => {
                    let err = self.session.as_ref().map(|s| s.stderr_tail()).unwrap_or_default();
                    self.stop_session();
                    if try_no == 1 {
                        return Err(if err.is_empty() { HarnessError::Failed("Claude Code exited".into()) } else { classify_error(&err) });
                    }
                }
            }
        }
        unreachable!()
    }

    fn warm(&mut self) {
        if !self.is_running() {
            let _ = self.start();
        }
    }

    fn reset(&mut self) {
        self.stop_session();
    }

    fn usage(&self) -> Option<Usage> {
        self.usage.clone()
    }

    fn shutdown(&mut self) {
        self.stop_session();
    }
}

impl Drop for ClaudeCode {
    fn drop(&mut self) {
        self.stop_session();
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
