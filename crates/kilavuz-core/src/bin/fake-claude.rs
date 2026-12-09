//! Test double for Claude Code's headless stream-json mode. Not shipped to users.
//! FAKE_CLAUDE_MODE: (unset) echo | die_after=N | die_once=<file> | hang | auth_error | noread
//! FAKE_CLAUDE_USAGE=cumulative: usage is the session's running total (like agy).
//! die_once: if <file> does not exist, create it and exit before answering (the next process answers).
use std::io::{BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|a| a == "--version").unwrap_or(false) {
        println!("9.9.9 (fake)");
        return;
    }
    if args.len() >= 2 && args[0] == "auth" && args[1] == "status" {
        println!(r#"{{"loggedIn":true,"authMethod":"fake"}}"#);
        return;
    }
    let mode = std::env::var("FAKE_CLAUDE_MODE").unwrap_or_default();
    if mode == "noread" {
        std::thread::sleep(std::time::Duration::from_secs(3600)); // never reads stdin
        return;
    }
    if let Some(marker) = mode.strip_prefix("die_once=") {
        if std::fs::OpenOptions::new().write(true).create_new(true).open(marker).is_ok() {
            return;
        }
    }
    let cumulative = std::env::var("FAKE_CLAUDE_USAGE").as_deref() == Ok("cumulative");
    let die_after: Option<u32> = mode.strip_prefix("die_after=").and_then(|n| n.parse().ok());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut turns = 0u32;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if v["type"] != "user" {
            continue;
        }
        turns += 1;
        writeln!(out, r#"{{"type":"system","subtype":"init"}}"#).unwrap();
        // Like Claude Code 2.1: subscription windows before the result; 10% more per turn.
        let used = f64::from(turns) / 10.0;
        let rl = serde_json::json!({"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{
            "five_hour":{"utilization":used,"resetsAt":1_800_000_000i64,"status":"allowed"},
            "seven_day":{"utilization":used / 4.0,"resetsAt":1_800_500_000i64,"status":"allowed"}}}});
        writeln!(out, "{rl}").unwrap();
        let result = match mode.as_str() {
            "hang" => {
                std::thread::sleep(std::time::Duration::from_secs(3600));
                return;
            }
            "auth_error" => serde_json::json!({"type":"result","is_error":true,"result":"OAuth token has expired"}),
            _ => {
                let q = v["message"]["content"][1]["text"].as_str().unwrap_or("");
                // Each answer uses 10 + 2 (cached) in, 3 out; cumulative reports the running total.
                let n = u64::from(if cumulative { turns } else { 1 });
                serde_json::json!({"type":"result","is_error":false,"result":format!("echo: {q} #{turns}"),"usage":{"input_tokens":10 * n,"cache_read_input_tokens":2 * n,"output_tokens":3 * n}})
            }
        };
        writeln!(out, "{result}").unwrap();
        out.flush().unwrap();
        if die_after == Some(turns) {
            return;
        }
    }
}
