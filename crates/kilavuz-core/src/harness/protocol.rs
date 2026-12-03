//! Claude Code's stream-json protocol: one JSON object per line each way.

use base64::Engine;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Result { text: String, is_error: bool },
    Other,
}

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
    if v.get("type")?.as_str()? == "result" {
        Some(Event::Result {
            text: v.get("result").and_then(|r| r.as_str()).unwrap_or("").trim().to_string(),
            is_error: v.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false),
        })
    } else {
        Some(Event::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            Some(Event::Result { text: "452 gold".into(), is_error: false })
        );
        assert_eq!(parse_line(r#"{"type":"system","subtype":"init"}"#), Some(Event::Other));
        assert_eq!(parse_line("not json"), None);
    }
}
