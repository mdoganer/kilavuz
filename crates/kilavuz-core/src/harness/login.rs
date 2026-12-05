//! Signing users in to AI CLI tools: pure helpers and drivers that run each tool's own login.

use super::process::{command, run_capture, tail};
use super::session::kill_tree;
use serde::Serialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first `https://accounts.google.com/` URL in `text`, up to whitespace.
pub fn extract_auth_url(text: &str) -> Option<String> {
    find_url(text, "https://accounts.google.com/")
}

fn find_url(text: &str, prefix: &str) -> Option<String> {
    let start = text.find(prefix)?;
    let rest = &text[start..];
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

/// Trims `input`. If it is a URL with a `code` query parameter, returns that value.
pub fn normalize_code(input: &str) -> String {
    let t = input.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        if let Some((_, query)) = t.split_once('?') {
            let query = query.split('#').next().unwrap_or("");
            for pair in query.split('&') {
                if let Some(("code", v)) = pair.split_once('=') {
                    return percent_decode(v);
                }
            }
        }
    }
    t.to_string()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = s.get(i + 1..i + 3).map_or(Err(()), |h| u8::from_str_radix(h, 16).map_err(|_| ())) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Program and args that open a terminal running `cmd`, or `None` if no terminal is found.
pub fn terminal_command(
    cmd: &[&str],
    env_terminal: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> Option<(String, Vec<String>)> {
    if cfg!(windows) {
        let mut args: Vec<String> = ["/c", "start", "", "cmd", "/k"].map(String::from).into();
        args.extend(cmd.iter().map(|s| s.to_string()));
        return Some(("cmd".into(), args));
    }
    let env = env_terminal.filter(|t| !t.is_empty());
    let candidates = env.into_iter().chain([
        "x-terminal-emulator",
        "konsole",
        "gnome-terminal",
        "kgx",
        "xfce4-terminal",
        "alacritty",
        "kitty",
        "xterm",
    ]);
    for term in candidates {
        if exists(term) {
            let flag = match term {
                "gnome-terminal" | "kgx" => "--",
                // Its `-e` takes the command as one string.
                "xfce4-terminal" => "-x",
                _ => "-e",
            };
            let mut args = vec![flag.to_string()];
            args.extend(cmd.iter().map(|s| s.to_string()));
            return Some((term.to_string(), args));
        }
    }
    None
}

/// Progress of a sign-in, as sent to the UI. `SignedIn`, `Failed` and `Cancelled` end it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "step", content = "detail", rename_all = "snake_case")]
pub enum LoginStep {
    Waiting,
    Url(String),
    NeedCode,
    SignedIn,
    Failed(String),
    Cancelled,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// State shared by a sign-in's handle and its threads.
struct Shared {
    /// Feeds the thread that calls `on_step`; `None` after a terminal step or once the handle is dropped.
    steps: Mutex<Option<Sender<LoginStep>>>,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    /// A code was asked for and not yet given.
    wants_code: AtomicBool,
    code_sent: AtomicBool,
    /// Dropped to wake the polling thread and make it stop.
    stop: Mutex<Option<Sender<()>>>,
}

impl Shared {
    fn new(on_step: Box<dyn Fn(LoginStep) + Send>) -> (Arc<Shared>, std::sync::mpsc::Receiver<()>) {
        let (tx, rx) = channel();
        // Steps arrive in order on one thread, and `on_step` never runs under our locks.
        std::thread::spawn(move || rx.into_iter().for_each(on_step));
        let (stop_tx, stop_rx) = channel();
        let shared = Shared {
            steps: Mutex::new(Some(tx)),
            child: Mutex::new(None),
            stdin: Mutex::new(None),
            wants_code: AtomicBool::new(false),
            code_sent: AtomicBool::new(false),
            stop: Mutex::new(Some(stop_tx)),
        };
        (Arc::new(shared), stop_rx)
    }

    fn send(&self, step: LoginStep) {
        if let Some(tx) = lock(&self.steps).as_ref() {
            let _ = tx.send(step);
        }
    }

    /// Sends a terminal step; false (and nothing sent) if the sign-in already ended.
    fn finish(&self, step: LoginStep) -> bool {
        match lock(&self.steps).take() {
            Some(tx) => {
                let _ = tx.send(step);
                true
            }
            None => false,
        }
    }

    /// Keeps `child` so it can be killed; kills it right away if the sign-in was already stopped.
    fn adopt(&self, mut child: Child) -> bool {
        let mut slot = lock(&self.child);
        if lock(&self.stop).is_none() {
            kill_tree(&mut child);
            return false;
        }
        *slot = Some(child);
        true
    }

    /// Stops polling and kills the login process.
    fn stop(&self) {
        lock(&self.stop).take();
        if let Some(mut c) = lock(&self.child).take() {
            kill_tree(&mut c);
        }
        lock(&self.stdin).take();
    }
}

/// A running sign-in. Dropping it kills the login process without sending a step.
pub struct LoginHandle(Arc<Shared>);

impl LoginHandle {
    /// Gives the code the user pasted. Ignored unless the driver sent `NeedCode` and is still waiting.
    pub fn submit_code(&self, code: &str) {
        if lock(&self.0.steps).is_none() || !self.0.wants_code.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Some(mut stdin) = lock(&self.0.stdin).take() {
            self.0.code_sent.store(true, Ordering::SeqCst);
            let _ = stdin.write_all(format!("{}\n", normalize_code(code)).as_bytes());
            let _ = stdin.flush();
        }
    }

    /// Stops the sign-in and sends `Cancelled`; does nothing once it has ended.
    pub fn cancel(&self) {
        if self.0.finish(LoginStep::Cancelled) {
            self.0.stop();
        }
    }
}

impl Drop for LoginHandle {
    fn drop(&mut self) {
        lock(&self.0.steps).take();
        self.0.stop();
    }
}

/// A JSON object in `text`: all of it, or else its last line that is one.
fn parse_json(text: &str) -> Option<serde_json::Value> {
    let t = text.trim();
    serde_json::from_str::<serde_json::Value>(t)
        .ok()
        .or_else(|| t.lines().rev().find_map(|l| serde_json::from_str(l.trim()).ok()))
        .filter(|v| v.is_object())
}

fn claude_logged_in(program: &Path) -> bool {
    let mut c = command(program);
    c.args(["auth", "status", "--json"]);
    let out = run_capture(c, Duration::from_secs(10)).ok();
    out.and_then(|o| parse_json(&o.stdout)).and_then(|v| v.get("loggedIn")?.as_bool()) == Some(true)
}

/// Runs `claude auth login` and polls `auth status --json` every `poll` until signed in or `give_up`.
pub fn start_claude(program: &Path, poll: Duration, give_up: Duration, on_step: Box<dyn Fn(LoginStep) + Send>) -> LoginHandle {
    let (shared, stop_rx) = Shared::new(on_step);
    let (s, program) = (shared.clone(), program.to_path_buf());
    std::thread::spawn(move || {
        s.send(LoginStep::Waiting);
        let mut cmd = command(&program);
        cmd.args(["auth", "login"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                s.finish(LoginStep::Failed(e.to_string()));
                return;
            }
        };
        let pipes: [Option<Box<dyn Read + Send>>; 2] =
            [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
        if !s.adopt(child) {
            return;
        }
        let (url_sent, output) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(String::new())));
        let readers: Vec<_> = pipes
            .into_iter()
            .flatten()
            .map(|pipe| {
                let (s, url_sent, output) = (s.clone(), url_sent.clone(), output.clone());
                std::thread::spawn(move || {
                    for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                        if let Some(u) = find_url(&line, "https://") {
                            if !url_sent.swap(true, Ordering::SeqCst) {
                                s.send(LoginStep::Url(u));
                            }
                        }
                        let mut out = lock(&output);
                        out.push_str(&line);
                        out.push('\n');
                    }
                })
            })
            .collect();
        let deadline = Instant::now() + give_up;
        loop {
            // Checked before the status poll, so that poll is the final word once login has exited.
            let exited = matches!(lock(&s.child).as_mut().map(|c| c.try_wait()), Some(Ok(Some(_))));
            let step = if claude_logged_in(&program) {
                Some(LoginStep::SignedIn)
            } else if exited {
                // Let the readers drain what the process printed (bounded, in case a grandchild holds the pipes).
                let until = Instant::now() + Duration::from_secs(1);
                while readers.iter().any(|r| !r.is_finished()) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let t = tail(&lock(&output), 300);
                Some(LoginStep::Failed(if t.is_empty() { "sign-in failed".into() } else { t }))
            } else if Instant::now() >= deadline {
                Some(LoginStep::Failed("timed out".into()))
            } else {
                None
            };
            if let Some(step) = step {
                if s.finish(step) {
                    s.stop();
                }
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if !matches!(stop_rx.recv_timeout(poll.min(left)), Err(RecvTimeoutError::Timeout)) {
                return; // cancelled or dropped
            }
        }
    });
    LoginHandle(shared)
}

/// Runs `agy -p=hi --output-format json`, which asks for a code on stdin when signed out.
pub fn start_agy(program: &Path, on_step: Box<dyn Fn(LoginStep) + Send>) -> LoginHandle {
    let (shared, stop_rx) = Shared::new(on_step);
    let (s, program): (_, PathBuf) = (shared.clone(), program.to_path_buf());
    std::thread::spawn(move || {
        s.send(LoginStep::Waiting);
        let mut cmd = command(&program);
        cmd.args(["-p=hi", "--output-format", "json"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                s.finish(LoginStep::Failed(e.to_string()));
                return;
            }
        };
        let (mut stdout, stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        *lock(&s.stdin) = child.stdin.take();
        if !s.adopt(child) {
            return;
        }
        let out = std::thread::spawn(move || {
            let mut t = String::new();
            let _ = stdout.read_to_string(&mut t);
            t
        });
        let (mut err_text, mut url_shown) = (String::new(), false);
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if !url_shown {
                if let Some(u) = extract_auth_url(&line) {
                    url_shown = true;
                    s.send(LoginStep::Url(u));
                    s.wants_code.store(true, Ordering::SeqCst);
                    s.send(LoginStep::NeedCode);
                }
            }
            err_text.push_str(&line);
            err_text.push('\n');
        }
        let out = out.join().unwrap_or_default();
        // Polled, never waited on under the lock: a cancel meanwhile must be able to kill it.
        loop {
            {
                let mut slot = lock(&s.child);
                if !matches!(slot.as_mut().map(|c| c.try_wait()), Some(Ok(None))) {
                    slot.take(); // exited, or already killed and reaped by a cancel
                    break;
                }
            }
            // Wakes at once when the sign-in is stopped.
            let _ = stop_rx.recv_timeout(Duration::from_millis(20));
        }
        s.wants_code.store(false, Ordering::SeqCst);
        let json = parse_json(&out);
        let error = json.as_ref().and_then(|v| v.get("error")?.as_str()).filter(|e| !e.is_empty());
        let step = if json.as_ref().and_then(|v| v.get("status")?.as_str()) == Some("SUCCESS") {
            LoginStep::SignedIn
        } else if url_shown && !s.code_sent.load(Ordering::SeqCst) {
            LoginStep::Failed("timed out".into())
        } else if let Some(e) = error {
            LoginStep::Failed(e.to_string())
        } else {
            let t = tail(&err_text, 300);
            LoginStep::Failed(if t.is_empty() { "sign-in failed".into() } else { t })
        };
        s.finish(step);
    });
    LoginHandle(shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_google_url() {
        let err = "Authentication required. Please visit the URL to log in:\n  https://accounts.google.com/o/oauth2/auth?a=1&b=2\n\nWaiting for authentication (timeout 60s)...";
        assert_eq!(extract_auth_url(err).as_deref(), Some("https://accounts.google.com/o/oauth2/auth?a=1&b=2"));
        assert_eq!(extract_auth_url("nothing here"), None);
    }

    #[test]
    fn normalize_code_accepts_url_and_whitespace() {
        assert_eq!(normalize_code("  4/0Abc-123 \n"), "4/0Abc-123");
        assert_eq!(normalize_code("https://antigravity.google/oauth-callback?code=4%2F0Abc&state=x"), "4/0Abc");
    }

    #[cfg(not(windows))]
    #[test]
    fn terminal_prefers_env_then_list() {
        let cmd = ["opencode", "auth", "login"];
        let yes = |p: &str| p == "konsole" || p == "xterm";
        assert_eq!(
            terminal_command(&cmd, Some("kitty"), &|p| p == "kitty"),
            Some(("kitty".into(), vec!["-e".into(), "opencode".into(), "auth".into(), "login".into()]))
        );
        assert_eq!(terminal_command(&cmd, None, &yes).unwrap().0, "konsole");
        let gt = terminal_command(&cmd, None, &|p| p == "gnome-terminal").unwrap();
        assert_eq!(gt.1[0], "--");
        // xfce4-terminal's -e takes one string; -x takes the rest of the line as the command.
        let xf = terminal_command(&cmd, None, &|p| p == "xfce4-terminal").unwrap();
        assert_eq!(xf.1, ["-x", "opencode", "auth", "login"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn no_terminal_found_gives_none() {
        assert_eq!(terminal_command(&["opencode"], None, &|_| false), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_opens_cmd_start() {
        let (p, a) = terminal_command(&["agy"], None, &|_| false).unwrap();
        assert_eq!(p, "cmd");
        assert_eq!(a, ["/c", "start", "", "cmd", "/k", "agy"]);
    }
}
