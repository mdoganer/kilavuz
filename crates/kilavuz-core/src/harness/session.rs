//! A harness CLI driven over stream-json: one JSON object per line each way.
//! Claude Code and Antigravity CLI share this; a `Dialect` says how each one talks.
//!
//! How a conversation is kept depends on the CLI (`Dialect::FRESH_PER_QUESTION`):
//! - fresh: each question goes to a new process with only its own screenshot, and the earlier
//!   questions and answers come along as text (`TextHistory`), so old screenshots are never sent
//!   again. Best when the CLI's fixed prompt is small (Claude Code with its tools off).
//! - continued: one process takes `history_turns` questions. Best when every new session costs a
//!   lot that a follow-up gets from the provider's cache instead (Antigravity: a new session
//!   costs about 15k uncached tokens, a follow-up about 5k).
//!
//! Either way the next process starts as soon as one is used up, so it is ready for the next question.

use super::process::{command, default_extra_dirs, resolve_program, Output};
use super::{Harness, HarnessError, HarnessStatus, ModelChoice, TokenCount, Usage, UsageWindow};
use crate::prompt::{PromptContext, TextHistory};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STDERR_KEEP: usize = 4096;

/// What one output line means to the session.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The turn is over.
    Result { text: String, is_error: bool, tokens: Option<TokenCount> },
    /// The subscription's limit windows (5-hour, weekly…).
    RateLimit(Vec<UsageWindow>),
    Other,
}

/// How one CLI is started and spoken to.
pub trait Dialect: Send + 'static {
    /// Harness id in `Usage`, e.g. `claude_code`.
    const ID: &'static str;
    /// Program looked up on PATH when none is given.
    const PROGRAM: &'static str;
    /// Shown when the program exits without saying why.
    const NAME: &'static str;
    /// Every question in a new process, with the conversation as text (see the module doc).
    const FRESH_PER_QUESTION: bool;
    /// The usage of each result is the session's running total, not that answer's own.
    const CUMULATIVE_USAGE: bool = false;

    fn args(&self, model: &str, ctx: &PromptContext) -> Vec<String>;
    /// One user turn as a JSON line (no newline). May write files into `workdir`, the
    /// session's working folder; `finish_turn` is called once the answer is in.
    fn message(&mut self, workdir: &Path, image_jpeg: &[u8], question: &str, ctx: &PromptContext) -> Result<String, HarnessError>;
    fn finish_turn(&mut self, _workdir: &Path) {}
    fn parse(line: &str) -> Option<Event>;
    /// Sign-in problems, as opposed to other failures.
    fn classify_error(text: &str) -> HarnessError;
    fn models() -> Vec<ModelChoice>;
    /// Version and sign-in state; `run` runs the program with the harness's environment
    /// (None: it could not be started or timed out).
    fn status(run: &dyn Fn(&[&str]) -> Option<Output>) -> (Option<String>, Option<bool>);
}

struct Session {
    /// Shared with the stdout reader, which reaps the process if it ends on its own.
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>, // taken by the writer thread while a question is being sent
    lines: Receiver<Option<String>>, // None = stdout closed
    stderr: Arc<Mutex<String>>,
}

impl Session {
    fn alive(&mut self) -> bool {
        matches!(lock_child(&self.child).try_wait(), Ok(None))
    }

    fn stderr_tail(&self) -> String {
        self.stderr.lock().map(|s| s.trim().to_string()).unwrap_or_default()
    }

    fn kill(self) {
        kill_tree(&mut lock_child(&self.child));
    }

    fn close(self) {
        drop(self.stdin);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if !matches!(lock_child(&self.child).try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        kill_tree(&mut lock_child(&self.child));
    }
}

fn lock_child(m: &Mutex<Child>) -> std::sync::MutexGuard<'_, Child> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// After stdout closes the process has usually exited: reap it within a moment, so a session that
/// ends on its own (e.g. a signed-out agy) does not linger as a zombie until the next question.
fn reap_soon(child: &Mutex<Child>) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !matches!(lock_child(child).try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Kills the child and, on Windows, its children too (`claude.cmd` runs node.exe under cmd.exe).
pub(super) fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let mut c = command(Path::new("taskkill"));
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

pub struct StreamHarness<D: Dialect> {
    dialect: D,
    program: Option<PathBuf>,
    model: String,
    timeout: Duration,
    ctx: PromptContext,
    env: Vec<(String, String)>,
    session: Option<Session>,
    /// Questions a process takes before a fresh one starts, when not `FRESH_PER_QUESTION`.
    history_turns: u32,
    /// Questions the running process has had.
    turns: u32,
    /// The conversation so far, as text (used when `FRESH_PER_QUESTION`).
    history: TextHistory,
    /// The running process's usage total so far (for `CUMULATIVE_USAGE`).
    session_tokens: Option<TokenCount>,
    /// The last rate-limit reading seen.
    usage: Option<Usage>,
    /// Tokens of the last answer, until taken.
    tokens: Option<TokenCount>,
}

impl<D: Dialect> StreamHarness<D> {
    /// `program: None` looks for `D::PROGRAM` on PATH and in the usual install folders.
    pub fn with_dialect(dialect: D, program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> Self {
        let history = TextHistory::new(history_turns);
        StreamHarness {
            dialect,
            program,
            model,
            timeout,
            ctx,
            env: Vec::new(),
            session: None,
            history_turns,
            turns: 0,
            history,
            session_tokens: None,
            usage: None,
            tokens: None,
        }
    }

    /// Questions one process takes.
    fn session_len(&self) -> u32 {
        if D::FRESH_PER_QUESTION {
            1
        } else {
            self.history_turns.max(1)
        }
    }

    /// Extra environment for the child process (used by tests to steer fakes).
    pub fn with_env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Whether the CLI process is currently running for this harness.
    pub fn is_running(&mut self) -> bool {
        self.session.as_mut().map(|s| s.alive()).unwrap_or(false)
    }

    pub fn args(&self) -> Vec<String> {
        self.dialect.args(&self.model, &self.ctx)
    }

    fn program_path(&self) -> Option<PathBuf> {
        match &self.program {
            Some(p) if p.components().count() > 1 => p.exists().then(|| p.clone()),
            Some(p) => resolve_program(&p.to_string_lossy(), &default_extra_dirs()),
            None => resolve_program(D::PROGRAM, &default_extra_dirs()),
        }
    }

    fn workdir() -> PathBuf {
        crate::paths::cache_dir().join("session").join(D::ID)
    }

    fn start(&mut self) -> Result<(), HarnessError> {
        self.stop_session();
        let program = self.program_path().ok_or(HarnessError::NotInstalled)?;
        let workdir = Self::workdir();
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

        let child = Arc::new(Mutex::new(child));
        let (tx, lines) = mpsc::channel();
        let watched = child.clone();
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
            reap_soon(&watched);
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
        self.session_tokens = None;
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
        // The line (a base64 screenshot for Claude) can be bigger than a pipe buffer: write it on
        // a helper thread so a child that stops reading cannot block us past the timeout.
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
                Ok(Some(l)) => match D::parse(&l) {
                    Some(Event::Result { text, is_error, tokens }) => {
                        self.turns += 1;
                        self.tokens = if D::CUMULATIVE_USAGE { self.answer_tokens(tokens) } else { tokens };
                        return Attempt::Answer(if is_error { Err(D::classify_error(&text)) } else { Ok(text) });
                    }
                    Some(Event::RateLimit(windows)) => {
                        let read_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                        self.usage = Some(Usage { harness: D::ID.into(), windows, read_at });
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

    /// This answer's share of a running total: the total minus the one before it.
    fn answer_tokens(&mut self, total: Option<TokenCount>) -> Option<TokenCount> {
        let total = total?;
        let before = self.session_tokens.replace(total).unwrap_or(TokenCount { input: 0, output: 0 });
        Some(TokenCount { input: total.input.saturating_sub(before.input), output: total.output.saturating_sub(before.output) })
    }

    fn turn(&mut self, line: &str) -> Result<String, HarnessError> {
        let len = self.session_len();
        for try_no in 0..2 {
            let needs_start = match self.session.as_mut() {
                None => true,
                Some(s) => !s.alive() || self.turns >= len,
            };
            if needs_start {
                self.start()?;
            }
            match self.attempt(line) {
                Attempt::Answer(r) => {
                    if r.is_ok() && self.turns >= len {
                        let _ = self.start(); // fresh process starts now, ready for the next question
                    }
                    return r;
                }
                Attempt::Died => {
                    let err = self.session.as_ref().map(|s| s.stderr_tail()).unwrap_or_default();
                    self.stop_session();
                    if try_no == 1 {
                        return Err(if err.is_empty() { HarnessError::Failed(format!("{} exited", D::NAME)) } else { D::classify_error(&err) });
                    }
                }
            }
        }
        unreachable!()
    }
}

impl<D: Dialect> Harness for StreamHarness<D> {
    fn status(&self) -> HarnessStatus {
        let Some(program) = self.program_path() else { return HarnessStatus::default() };
        let run = |args: &[&str]| {
            let mut c = command(&program);
            c.args(args).envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            super::process::run_capture(c, Duration::from_secs(10)).ok()
        };
        let (version, signed_in) = D::status(&run);
        HarnessStatus { installed: true, program: Some(program), version, signed_in }
    }

    fn models(&self) -> Vec<ModelChoice> {
        D::models()
    }

    fn set_context(&mut self, ctx: PromptContext) {
        self.ctx = ctx;
        self.history.clear(); // another game or other notes: a new conversation
        self.stop_session();
    }

    fn set_model(&mut self, model: &str) {
        self.model = model.to_string();
        self.stop_session();
    }

    fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError> {
        let workdir = Self::workdir();
        std::fs::create_dir_all(&workdir).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let text = if D::FRESH_PER_QUESTION { self.history.with_question(question) } else { question.to_string() };
        let line = self.dialect.message(&workdir, image_jpeg, &text, &self.ctx)?;
        let result = self.turn(&line);
        self.dialect.finish_turn(&workdir);
        if let (true, Ok(answer)) = (D::FRESH_PER_QUESTION, &result) {
            self.history.push(question, answer);
        }
        result
    }

    fn warm(&mut self) {
        if !self.is_running() {
            let _ = self.start();
        }
    }

    fn reset(&mut self) {
        self.history.clear();
        self.stop_session();
    }

    fn usage(&self) -> Option<Usage> {
        self.usage.clone()
    }

    fn take_tokens(&mut self) -> Option<TokenCount> {
        self.tokens.take()
    }

    fn shutdown(&mut self) {
        self.stop_session();
    }
}

impl<D: Dialect> Drop for StreamHarness<D> {
    fn drop(&mut self) {
        self.stop_session();
    }
}
