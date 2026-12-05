#![cfg(unix)]
//! Sign-in drivers against shell fakes of `claude` and `agy`.

use kilavuz_core::harness::login::{start_agy, start_claude, LoginHandle, LoginStep};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// One fake for both CLIs. `$FAKE_DIR` holds per-test state; `$FAKE_MODE` picks a behaviour.
const FAKE: &str = r#"#!/bin/sh
d="$FAKE_DIR"
[ "$1" = probe ] && exit 0
if [ "$1" = auth ] && [ "$2" = login ]; then
  echo $$ > "$d/login.pid"
  [ "$FAKE_MODE" = url ] && echo "Visit https://claude.ai/oauth/authorize?code=true&x=1 to sign in"
  [ "$FAKE_MODE" = fail ] && { echo "Error: raw mode is not supported" >&2; exit 1; }
  [ "$FAKE_MODE" = quick ] && exit 0
  exec sleep 30
fi
if [ "$1" = auth ] && [ "$2" = status ]; then
  n=$(cat "$d/count" 2>/dev/null || echo 0); n=$((n+1)); echo $n > "$d/count"
  need=2; [ "$FAKE_MODE" = quick ] && need=1
  if [ "$FAKE_MODE" != never ] && [ "$FAKE_MODE" != fail ] && [ $n -gt $need ]; then
    printf '{\n  "loggedIn": true,\n  "authMethod": "claude.ai"\n}\n'
  else
    echo '{"loggedIn": false}'; exit 1
  fi
  exit 0
fi
# agy -p=hi --output-format json
echo $$ > "$d/agy.pid"
if [ "$FAKE_MODE" = signed_in ]; then
  echo '{"conversation_id":"c1","status":"SUCCESS","response":"hello"}'; exit 0
fi
if [ ! -t 0 ]; then
  # agy 1.5.22: signed out with stdin on a pipe, it refuses at once instead of asking for a code.
  echo "Error: authentication required. Run 'agy' to log in, then retry." >&2
  echo '{"conversation_id":"","status":"ERROR","response":"","error":"authentication failed or timed out"}'; exit 1
fi
echo "Authentication required. Please visit the URL to log in:" >&2
echo "  https://accounts.google.com/o/oauth2/auth?client_id=x&state=y" >&2
echo "" >&2
echo "Waiting for authentication (timeout 60s)..." >&2
echo "Or, paste the authorization code here and press Enter:" >&2
if [ "$FAKE_MODE" = ignore_hup ]; then
  # Ignores the hang-up a terminal close sends: only a hard kill ends it.
  trap '' HUP
  exec sleep 30
fi
if [ "$FAKE_MODE" = closed ]; then
  # Closes its output but keeps running: the driver is then waiting for it to exit.
  exec >&- 2>&-
  exec sleep 5
fi
if [ "$FAKE_MODE" = timeout ]; then
  echo '{"conversation_id":"","status":"ERROR","response":"","error":"authentication failed or timed out"}'; exit 1
fi
read line
echo "$line" > "$d/code"
if [ "$line" = good-code ]; then
  echo '{"conversation_id":"c2","status":"SUCCESS","response":"hello"}'
else
  echo '{"conversation_id":"","status":"ERROR","response":"","error":"invalid authorization code"}'; exit 1
fi
"#;

/// Writes an executable script, waiting out "text file busy" (another thread may have forked
/// while the file was open for writing).
fn write_script(p: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(p, body).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..100 {
        match std::process::Command::new(p).arg("probe").output() {
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
            _ => break,
        }
    }
}

fn shared_fake() -> PathBuf {
    static FAKE_BIN: std::sync::OnceLock<(tempfile::TempDir, PathBuf)> = std::sync::OnceLock::new();
    FAKE_BIN
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("fake");
            write_script(&p, FAKE);
            (dir, p)
        })
        .1
        .clone()
}

/// A per-test program: a wrapper that sets the state dir and mode, then execs the shared fake.
fn fake(mode: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("prog");
    let body = format!(
        "#!/bin/sh\nFAKE_DIR='{}' FAKE_MODE='{mode}' exec '{}' \"$@\"\n",
        dir.path().display(),
        shared_fake().display()
    );
    write_script(&p, &body);
    (dir, p)
}

fn collector() -> (Box<dyn Fn(LoginStep) + Send>, Receiver<LoginStep>) {
    let (tx, rx) = channel();
    let tx = std::sync::Mutex::new(tx);
    (Box::new(move |s| tx.lock().unwrap().send(s).unwrap_or(())), rx)
}

fn is_terminal(s: &LoginStep) -> bool {
    matches!(s, LoginStep::SignedIn | LoginStep::Failed(_) | LoginStep::Cancelled)
}

/// Steps up to and including the first terminal one; then checks nothing more arrives.
fn steps_until_done(rx: &Receiver<LoginStep>, h: Option<&LoginHandle>, code: Option<&str>) -> Vec<LoginStep> {
    let mut seen = Vec::new();
    loop {
        let s = rx.recv_timeout(Duration::from_secs(5)).expect("a step within 5 s");
        if s == LoginStep::NeedCode {
            if let (Some(h), Some(c)) = (h, code) {
                h.submit_code(c);
            }
        }
        let done = is_terminal(&s);
        seen.push(s);
        if done {
            break;
        }
    }
    assert_eq!(rx.recv_timeout(Duration::from_millis(100)).ok(), None, "no step after a terminal one");
    seen
}

const POLL: Duration = Duration::from_millis(50);

#[test]
fn claude_signs_in_after_polls() {
    let (dir, prog) = fake("ok");
    let (cb, rx) = collector();
    let _h = start_claude(&prog, POLL, Duration::from_secs(5), cb);
    assert_eq!(steps_until_done(&rx, None, None), [LoginStep::Waiting, LoginStep::SignedIn]);
    assert_eq!(std::fs::read_to_string(dir.path().join("count")).unwrap().trim(), "3");
}

#[test]
fn claude_reports_the_login_url() {
    let (_dir, prog) = fake("url");
    let (cb, rx) = collector();
    // A slower poll leaves the URL well ahead of the sign-in.
    let _h = start_claude(&prog, Duration::from_millis(200), Duration::from_secs(5), cb);
    assert_eq!(
        steps_until_done(&rx, None, None),
        [LoginStep::Waiting, LoginStep::Url("https://claude.ai/oauth/authorize?code=true&x=1".into()), LoginStep::SignedIn]
    );
}

#[test]
fn claude_gives_up() {
    let (_dir, prog) = fake("never");
    let (cb, rx) = collector();
    let start = Instant::now();
    let _h = start_claude(&prog, POLL, Duration::from_millis(300), cb);
    let steps = steps_until_done(&rx, None, None);
    assert_eq!(steps.last(), Some(&LoginStep::Failed("timed out".into())));
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn claude_login_exits_early_reports_error() {
    let (_dir, prog) = fake("fail");
    let (cb, rx) = collector();
    let start = Instant::now();
    let _h = start_claude(&prog, POLL, Duration::from_secs(30), cb);
    let steps = steps_until_done(&rx, None, None);
    match steps.last() {
        Some(LoginStep::Failed(e)) => assert!(e.contains("raw mode is not supported"), "{e}"),
        other => panic!("expected Failed, got {other:?}"),
    }
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn claude_login_exits_then_status_signed_in() {
    let (_dir, prog) = fake("quick");
    let (cb, rx) = collector();
    let _h = start_claude(&prog, POLL, Duration::from_secs(30), cb);
    assert_eq!(steps_until_done(&rx, None, None), [LoginStep::Waiting, LoginStep::SignedIn]);
}

#[test]
fn agy_asks_for_code_and_accepts_it() {
    let (_dir, prog) = fake("ok");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    assert_eq!(
        steps_until_done(&rx, Some(&h), Some("  good-code \n")),
        [
            LoginStep::Waiting,
            LoginStep::Url("https://accounts.google.com/o/oauth2/auth?client_id=x&state=y".into()),
            LoginStep::NeedCode,
            LoginStep::SignedIn
        ]
    );
}

#[test]
fn agy_wrong_code_fails() {
    let (_dir, prog) = fake("ok");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    let steps = steps_until_done(&rx, Some(&h), Some("bad"));
    assert_eq!(steps.last(), Some(&LoginStep::Failed("invalid authorization code".into())));
}

#[test]
fn agy_exits_before_code_times_out() {
    let (_dir, prog) = fake("timeout");
    let (cb, rx) = collector();
    let _h = start_agy(&prog, cb);
    let steps = steps_until_done(&rx, None, None);
    assert_eq!(steps.last(), Some(&LoginStep::Failed("timed out".into())));
}

#[test]
fn agy_already_signed_in() {
    let (_dir, prog) = fake("signed_in");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    h.submit_code("ignored");
    assert_eq!(steps_until_done(&rx, None, None), [LoginStep::Waiting, LoginStep::SignedIn]);
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().unwrap().success()
}

fn wait_for_pid(dir: &Path) -> String {
    wait_for_pid_file(dir, "login.pid")
}

fn wait_for_pid_file(dir: &Path, name: &str) -> String {
    let file = dir.join(name);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(pid) = std::fs::read_to_string(&file) {
            if !pid.trim().is_empty() {
                return pid.trim().to_string();
            }
        }
        assert!(Instant::now() < deadline, "login process never started");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn gone_within_1s(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn cancel_kills_the_login_process() {
    let (dir, prog) = fake("never");
    let (cb, rx) = collector();
    let h = start_claude(&prog, POLL, Duration::from_secs(30), cb);
    let pid = wait_for_pid(dir.path());
    assert!(alive(&pid));
    h.cancel();
    let steps = steps_until_done(&rx, None, None);
    assert_eq!(steps.last(), Some(&LoginStep::Cancelled));
    assert!(gone_within_1s(&pid), "login process still running");
    h.cancel(); // no-op after a terminal step
    assert_eq!(rx.recv_timeout(Duration::from_millis(100)).ok(), None);
}

#[test]
fn drop_kills_the_login_process_quietly() {
    let (dir, prog) = fake("never");
    let (cb, rx) = collector();
    let h = start_claude(&prog, POLL, Duration::from_secs(30), cb);
    let pid = wait_for_pid(dir.path());
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), LoginStep::Waiting);
    drop(h);
    assert!(gone_within_1s(&pid), "login process still running");
    assert_eq!(rx.recv_timeout(Duration::from_millis(200)).ok(), None);
}

/// Steps up to and including `want`.
fn steps_until(rx: &Receiver<LoginStep>, want: &LoginStep) -> Vec<LoginStep> {
    let mut seen = Vec::new();
    while seen.last() != Some(want) {
        seen.push(rx.recv_timeout(Duration::from_secs(5)).expect("a step within 5 s"));
    }
    seen
}

#[test]
fn agy_cancel_kills_it_and_sends_cancelled() {
    let (dir, prog) = fake("ok");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    let pid = wait_for_pid_file(dir.path(), "agy.pid");
    assert_eq!(steps_until(&rx, &LoginStep::NeedCode)[0], LoginStep::Waiting);
    h.cancel();
    assert_eq!(steps_until_done(&rx, None, None), [LoginStep::Cancelled]);
    assert!(gone_within_1s(&pid), "agy still running");
}

#[test]
fn agy_code_after_a_terminal_step_is_ignored() {
    let (dir, prog) = fake("timeout");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    assert_eq!(steps_until_done(&rx, None, None).last(), Some(&LoginStep::Failed("timed out".into())));
    h.submit_code("good-code");
    h.cancel();
    assert_eq!(rx.recv_timeout(Duration::from_millis(200)).ok(), None, "nothing after the terminal step");
    assert!(!dir.path().join("code").exists());
}

#[test]
fn agy_cancel_does_not_wait_for_the_process_to_exit() {
    // agy closed its output but runs on: the driver is in `wait()`. Cancel must still return
    // at once (and kill it), not block until agy exits by itself.
    let (dir, prog) = fake("closed");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    let pid = wait_for_pid_file(dir.path(), "agy.pid");
    steps_until(&rx, &LoginStep::NeedCode);
    std::thread::sleep(Duration::from_millis(300)); // let the driver reach wait()
    let (done_tx, done_rx) = channel();
    std::thread::spawn(move || {
        h.cancel();
        let _ = done_tx.send(());
    });
    assert!(done_rx.recv_timeout(Duration::from_secs(1)).is_ok(), "cancel blocked on the running agy");
    assert_eq!(steps_until_done(&rx, None, None), [LoginStep::Cancelled]);
    assert!(gone_within_1s(&pid), "agy still running");
}

#[test]
fn login_step_serializes_with_tag_and_detail() {
    assert_eq!(serde_json::to_string(&LoginStep::NeedCode).unwrap(), r#"{"step":"need_code"}"#);
    assert_eq!(serde_json::to_string(&LoginStep::Url("u".into())).unwrap(), r#"{"step":"url","detail":"u"}"#);
}

#[test]
fn agy_cancel_kills_a_process_that_ignores_hangup() {
    let (dir, prog) = fake("ignore_hup");
    let (cb, rx) = collector();
    let h = start_agy(&prog, cb);
    steps_until(&rx, &LoginStep::NeedCode);
    let pid = wait_for_pid_file(dir.path(), "agy.pid");
    let t = Instant::now();
    h.cancel();
    assert!(t.elapsed() < Duration::from_secs(3), "cancel took {:?}", t.elapsed());
    assert!(gone_within_1s(&pid), "agy {pid} still running");
}
