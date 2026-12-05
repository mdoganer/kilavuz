//! ClaudeCode against the stream-json test double `fake-claude`.
use kilavuz_core::harness::claude::ClaudeCode;
use kilavuz_core::harness::{Harness, HarnessError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn fake(history: u32, timeout_s: u64) -> ClaudeCode {
    ClaudeCode::new(Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude"))), "haiku".into(), history, Duration::from_secs(timeout_s), Default::default())
}

#[test]
fn answers_and_counts_turns() {
    let mut h = fake(4, 10);
    assert_eq!(h.ask(b"jpg", "hi").unwrap(), "echo: hi #1");
    assert_eq!(h.ask(b"jpg", "again").unwrap(), "echo: again #2");
}

#[test]
fn resets_after_history_turns() {
    let mut h = fake(2, 10);
    h.ask(b"jpg", "a").unwrap();
    h.ask(b"jpg", "b").unwrap();
    assert!(h.ask(b"jpg", "c").unwrap().ends_with("#1"));
}

#[test]
fn recovers_when_child_dies() {
    let mut h = fake(4, 10).with_env("FAKE_CLAUDE_MODE", "die_after=1");
    assert!(h.ask(b"jpg", "a").unwrap().ends_with("#1"));
    assert_eq!(h.ask(b"jpg", "b").unwrap(), "echo: b #1");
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
    assert!((five.used - 0.2).abs() < 1e-6, "latest reading wins: {}", five.used);
    assert!(u.windows.iter().any(|w| w.kind == "seven_day"));
}

#[test]
fn reports_tokens_once() {
    let mut h = fake(4, 10);
    h.ask(b"jpg", "hi").unwrap();
    assert_eq!(h.take_tokens(), Some(kilavuz_core::harness::TokenCount { input: 12, output: 3 }));
    assert_eq!(h.take_tokens(), None);
}
