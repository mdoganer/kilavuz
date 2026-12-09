//! ClaudeCode against the stream-json test double `fake-claude`.
use kilavuz_core::harness::claude::{Claude, ClaudeCode};
use kilavuz_core::harness::process::Output;
use kilavuz_core::harness::session::{Dialect, Event, StreamHarness};
use kilavuz_core::harness::{Harness, HarnessError, ModelChoice, TokenCount};
use kilavuz_core::prompt::PromptContext;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn fake(history: u32, timeout_s: u64) -> ClaudeCode {
    ClaudeCode::new(Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude"))), "haiku".into(), history, Duration::from_secs(timeout_s), Default::default())
}

#[test]
fn every_question_is_a_fresh_session_with_text_history() {
    let mut h = fake(4, 10);
    assert_eq!(h.ask(b"jpg", "hi").unwrap(), "echo: hi #1");
    // A new process (#1 again): the earlier screenshot is not sent, the exchange comes as text.
    let again = h.ask(b"jpg", "again").unwrap();
    assert!(again.contains("Q: hi A: echo: hi #1"), "{again}");
    assert!(again.ends_with("now: again #1"), "{again}");
}

#[test]
fn history_keeps_turns_before_the_current_one() {
    let mut h = fake(2, 10);
    h.ask(b"jpg", "a").unwrap();
    h.ask(b"jpg", "b").unwrap();
    let c = h.ask(b"jpg", "c").unwrap();
    // (The fake echoes its whole prompt, so b's answer itself mentions a.)
    assert!(c[c.find("Q: ").unwrap()..].starts_with("Q: b A: "), "{c}");
    h.reset();
    assert_eq!(h.ask(b"jpg", "d").unwrap(), "echo: d #1");
}

#[test]
fn recovers_when_child_dies() {
    // The first process exits without answering; the question is sent again to a new one.
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("died");
    let mut h = fake(4, 10).with_env("FAKE_CLAUDE_MODE", &format!("die_once={}", marker.display()));
    assert_eq!(h.ask(b"jpg", "a").unwrap(), "echo: a #1");
    assert!(marker.exists());
}

#[test]
fn times_out_on_hang() {
    let mut h = fake(4, 1).with_env("FAKE_CLAUDE_MODE", "hang");
    let t = Instant::now();
    assert_eq!(h.ask(b"jpg", "a"), Err(HarnessError::Timeout));
    assert!(t.elapsed() < Duration::from_secs(3));
}

#[test]
fn maps_auth_error() {
    let mut h = fake(4, 10).with_env("FAKE_CLAUDE_MODE", "auth_error");
    assert_eq!(h.ask(b"jpg", "a"), Err(HarnessError::NotSignedIn));
}

#[test]
fn status_reports_signed_in() {
    let s = fake(4, 10).status();
    assert!(s.installed);
    assert!(s.version.unwrap().contains("fake"));
    assert_eq!(s.signed_in, Some(true));
}

#[test]
fn missing_program_is_not_installed() {
    let mut h = ClaudeCode::new(Some(PathBuf::from("/nonexistent/dir/claude")), "haiku".into(), 4, Duration::from_secs(5), Default::default());
    assert_eq!(h.ask(b"jpg", "a"), Err(HarnessError::NotInstalled));
    assert!(!h.status().installed);
}

#[test]
fn turkish_question_round_trips() {
    let mut h = fake(4, 10);
    assert_eq!(h.ask(b"jpg", "Işık nerede?").unwrap(), "echo: Işık nerede? #1");
}

#[test]
fn warm_starts_session_before_first_question() {
    let mut h = fake(4, 10);
    assert!(!h.is_running());
    h.warm();
    assert!(h.is_running());
    assert_eq!(h.ask(b"jpg", "a").unwrap(), "echo: a #1");
}

#[test]
fn restarts_ahead_after_history_limit() {
    let mut h = fake(1, 10);
    h.ask(b"jpg", "a").unwrap();
    assert!(h.is_running(), "next session should already be starting");
    assert_eq!(h.ask(b"jpg", "b").unwrap(), "echo: b #1");
}

#[test]
fn timeout_covers_a_child_that_stops_reading() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut h = fake(4, 1).with_env("FAKE_CLAUDE_MODE", "noread");
        let big = vec![0u8; 2_000_000]; // larger than any pipe buffer
        let _ = tx.send(h.ask(&big, "a"));
    });
    let r = rx.recv_timeout(Duration::from_secs(5)).expect("ask() blocked past its timeout");
    assert_eq!(r, Err(HarnessError::Timeout));
}

#[test]
fn usage_comes_from_rate_limit_events() {
    let mut h = fake(4, 10);
    assert_eq!(h.usage(), None);
    h.ask(b"jpg", "a").unwrap();
    h.ask(b"jpg", "b").unwrap();
    let u = h.usage().expect("usage after an answer");
    assert_eq!(u.harness, "claude_code");
    let five = u.windows.iter().find(|w| w.kind == "five_hour").unwrap();
    // Each question is a new fake process, which reports 10% after its one question.
    assert!((five.used - 0.1).abs() < 1e-6, "{}", five.used);
    assert!(u.windows.iter().any(|w| w.kind == "seven_day"));
}

#[test]
fn reports_tokens_once() {
    let mut h = fake(4, 10);
    h.ask(b"jpg", "hi").unwrap();
    assert_eq!(h.take_tokens(), Some(kilavuz_core::harness::TokenCount { input: 12, output: 3 }));
    assert_eq!(h.take_tokens(), None);
}

/// Claude's protocol, but kept like Antigravity: continued sessions, running-total usage.
struct Continued;

impl Dialect for Continued {
    const ID: &'static str = "continued";
    const PROGRAM: &'static str = "claude";
    const NAME: &'static str = "Continued";
    const FRESH_PER_QUESTION: bool = false;
    const CUMULATIVE_USAGE: bool = true;

    fn args(&self, model: &str, ctx: &PromptContext) -> Vec<String> {
        Claude.args(model, ctx)
    }
    fn message(&mut self, w: &Path, image: &[u8], q: &str, ctx: &PromptContext) -> Result<String, HarnessError> {
        Claude.message(w, image, q, ctx)
    }
    fn parse(line: &str) -> Option<Event> {
        Claude::parse(line)
    }
    fn classify_error(text: &str) -> HarnessError {
        Claude::classify_error(text)
    }
    fn models() -> Vec<ModelChoice> {
        Vec::new()
    }
    fn status(run: &dyn Fn(&[&str]) -> Option<Output>) -> (Option<String>, Option<bool>) {
        Claude::status(run)
    }
}

fn continued(history: u32) -> StreamHarness<Continued> {
    let program = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude")));
    StreamHarness::with_dialect(Continued, program, "haiku".into(), history, Duration::from_secs(10), Default::default())
        .with_env("FAKE_CLAUDE_USAGE", "cumulative")
}

#[test]
fn continued_sessions_last_history_turns_without_text_history() {
    let mut h = continued(2);
    assert_eq!(h.ask(b"jpg", "a").unwrap(), "echo: a #1");
    assert_eq!(h.ask(b"jpg", "b").unwrap(), "echo: b #2", "same process, question sent as is");
    assert_eq!(h.ask(b"jpg", "c").unwrap(), "echo: c #1", "a new session after history_turns");
}

#[test]
fn running_total_usage_becomes_each_answers_own() {
    let mut h = continued(4);
    let own = TokenCount { input: 12, output: 3 };
    for q in ["a", "b", "c"] {
        h.ask(b"jpg", q).unwrap();
        assert_eq!(h.take_tokens(), Some(own), "question {q}");
    }
}
