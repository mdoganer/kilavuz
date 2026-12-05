//! Claude Code's stream-json protocol: one JSON object per line each way.

pub use super::session::Event;
use super::UsageWindow;
use base64::Engine;
use serde_json::json;

/// One user turn (screenshot + question) as a single JSON line, without the newline.
pub fn user_message(image_jpeg: &[u8], question: &str) -> String {
    let data = base64::engine::general_purpose::STANDARD.encode(image_jpeg);
    json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}},
                {"type": "text", "text": question}
            ]
        }
    })
    .to_string()
}

pub fn parse_line(line: &str) -> Option<Event> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    match v.get("type")?.as_str()? {
        "result" => Some(Event::Result {
            text: v.get("result").and_then(|r| r.as_str()).unwrap_or("").trim().to_string(),
            is_error: v.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false),
            tokens: tokens(&v),
        }),
        "rate_limit_event" => Some(rate_limit(&v).map(Event::RateLimit).unwrap_or(Event::Other)),
        _ => Some(Event::Other),
    }
}

/// `usage`: input (plus cache reads and writes) and output tokens.
fn tokens(v: &serde_json::Value) -> Option<super::TokenCount> {
    let u = v.get("usage")?;
    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    Some(super::TokenCount {
        input: n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
        output: n("output_tokens"),
    })
}

/// `rate_limit_info.unifiedWindows`: `{"five_hour": {"utilization", "resetsAt", "status"}, ...}`.
fn rate_limit(v: &serde_json::Value) -> Option<Vec<UsageWindow>> {
    let windows = v.get("rate_limit_info")?.get("unifiedWindows")?.as_object()?;
    let out: Vec<UsageWindow> = windows
        .iter()
        .filter_map(|(kind, w)| {
            Some(UsageWindow {
                group: None,
                kind: kind.clone(),
                used: w.get("utilization")?.as_f64()?.clamp(0.0, 1.0) as f32,
                resets_at: w.get("resetsAt").and_then(|r| r.as_i64()).unwrap_or(0),
                limited: w.get("status").and_then(|s| s.as_str()) == Some("rejected"),
            })
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::TokenCount;

    #[test]
    fn rate_limit_event_gives_usage_windows() {
        // A real line from Claude Code 2.1 (ids trimmed).
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1796421000,"rateLimitType":"five_hour","overageStatus":"rejected","isUsingOverage":false,"unifiedWindows":{"five_hour":{"utilization":0.28,"resetsAt":1796421000,"status":"allowed"},"seven_day":{"utilization":0.07,"resetsAt":1796936400,"status":"allowed"}}},"session_id":"s"}"#;
        assert_eq!(
            parse_line(line),
            Some(Event::RateLimit(vec![
                UsageWindow { group: None, kind: "five_hour".into(), used: 0.28, resets_at: 1796421000, limited: false },
                UsageWindow { group: None, kind: "seven_day".into(), used: 0.07, resets_at: 1796936400, limited: false },
            ]))
        );
    }

    #[test]
    fn rate_limit_event_without_windows_is_ignored() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour"}}"#;
        assert_eq!(parse_line(line), Some(Event::Other));
    }

    #[test]
    fn rejected_window_is_marked_limited() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":1.0,"resetsAt":5,"status":"rejected"}}}}"#;
        assert_eq!(
            parse_line(line),
            Some(Event::RateLimit(vec![UsageWindow { group: None, kind: "five_hour".into(), used: 1.0, resets_at: 5, limited: true }]))
        );
    }

    #[test]
    fn user_message_roundtrips_turkish() {
        let line = user_message(b"\xff\xd8jpeg", "Işık nerede?");
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["content"][0]["source"]["media_type"], "image/jpeg");
        assert_eq!(v["message"]["content"][1]["text"], "Işık nerede?");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn parse_result_and_error() {
        assert_eq!(
            parse_line(r#"{"type":"result","result":"452 gold","is_error":false}"#),
            Some(Event::Result { text: "452 gold".into(), is_error: false, tokens: None })
        );
        assert_eq!(parse_line(r#"{"type":"system","subtype":"init"}"#), Some(Event::Other));
        assert_eq!(parse_line("not json"), None);
    }
    #[test]
    fn parse_result_reads_tokens() {
        let line = r#"{"type":"result","result":"ok","is_error":false,"usage":{"input_tokens":10,"cache_read_input_tokens":5,"cache_creation_input_tokens":1,"output_tokens":7}}"#;
        assert_eq!(parse_line(line), Some(Event::Result { text: "ok".into(), is_error: false, tokens: Some(TokenCount { input: 16, output: 7 }) }));
    }

}
