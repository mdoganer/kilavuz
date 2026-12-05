#![cfg(target_os = "linux")]
//! A harness session that ends on its own is reaped, not left as a zombie until the next question.
//! Alone in its own test binary: other tests' children would blur the zombie count.

use kilavuz_core::harness::claude::ClaudeCode;
use kilavuz_core::harness::Harness;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Zombie children of this test process.
fn zombie_children() -> Vec<String> {
    let me = std::process::id().to_string();
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("stat")).ok())
        .filter(|stat| {
            // pid (comm) state ppid ...: comm may hold spaces, so split after the last ')'.
            let rest: Vec<&str> = stat.rsplit_once(") ").map(|(_, r)| r.split(' ').collect()).unwrap_or_default();
            rest.first() == Some(&"Z") && rest.get(1) == Some(&me.as_str())
        })
        .collect()
}

#[test]
fn a_session_that_exits_on_its_own_is_reaped() {
    // `true` ignores the session arguments and exits at once, like agy refusing a signed-out start.
    let mut h = ClaudeCode::new(Some(PathBuf::from("/bin/true")), "haiku".into(), 4, Duration::from_secs(5), Default::default());
    h.warm();
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until && !zombie_children().is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(zombie_children(), Vec::<String>::new());
}
