//! Antigravity CLI (`agy`), kept running as one stream-json session.
//!
//! Its stream-json input takes text blocks only, so each screenshot is written to the session's
//! working folder and named in the message as `@file`; the agent opens it with its file tool.
//! The session runs in plan mode with the terminal sandboxed: it reads, it does not change things.

use super::process::Output;
use super::session::{Dialect, Event, StreamHarness};
use super::{HarnessError, ModelChoice, Usage, UsageWindow};
use crate::prompt::{one_line, system_prompt, PromptContext};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SHOT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The fastest model in our measurements (about 6–8 s for a first question with a screenshot).
pub const DEFAULT_MODEL: &str = "gemini-4-hydrogen-low";

/// The models offered in the picker; ids are passed to `agy --model` (see `agy models`).
pub fn model_choices() -> Vec<ModelChoice> {
    [
        ("gemini-4-hydrogen-low", "Hydrogen Low (fastest)"),
        ("gemini-4-hydrogen-medium", "Hydrogen Medium"),
        ("gemini-4-carbon-low", "Carbon Low"),
        ("gemini-4-carbon-medium", "Carbon Medium"),
        ("gemini-4-neon-low", "Neon Low"),
        ("gemini-4-neon-high", "Neon High"),
    ]
    .iter()
    .map(|(id, label)| ModelChoice { id: id.to_string(), label: label.to_string() })
    .collect()
}

/// Sign-in problems reported by Antigravity CLI, as opposed to other failures.
pub fn classify_error(text: &str) -> HarnessError {
    let t = text.to_lowercase();
    let auth = ["authentication", "sign in", "log in", "login", "unauthenticated", "oauth", "401"];
    if auth.iter().any(|k| t.contains(k)) {
        HarnessError::NotSignedIn
    } else {
        HarnessError::Failed(super::process::tail(text, 300))
    }
}

/// `[text](url)` becomes `text`, and `*`/`_`/`` ` `` emphasis marks go: answers are read aloud.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after.find("](").and_then(|close| after[close + 2..].find(')').map(|end| (close, close + 2 + end))) {
            Some((close, end)) if !after[..close].contains('[') => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace(['*', '`'], "").replace("__", "").trim().to_string()
}

/// `usage` of a result: input (plus cache reads) and output (plus thinking) tokens.
fn tokens(r: &serde_json::Value) -> Option<super::TokenCount> {
    let u = r.get("usage")?;
    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    Some(super::TokenCount { input: n("input_tokens") + n("cache_read_tokens"), output: n("output_tokens") + n("thinking_tokens") })
}

/// `{"event":"result","result":{"status":"SUCCESS","response":…,"error":…}}` ends a turn.
pub fn parse_line(line: &str) -> Option<Event> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("event")?.as_str()? != "result" {
        return Some(Event::Other);
    }
    let r = v.get("result")?;
    let ok = r.get("status").and_then(|s| s.as_str()) == Some("SUCCESS");
    let field = |k: &str| r.get(k).and_then(|s| s.as_str()).unwrap_or("").trim().to_string();
    Some(if ok {
        Event::Result { text: plain(&field("response")), is_error: false, tokens: tokens(r) }
    } else {
        let err = field("error");
        Event::Result { text: if err.is_empty() { "Antigravity CLI error".into() } else { err }, is_error: true, tokens: tokens(r) }
    })
}

/// The text of one turn: instructions every time (the CLI has no system prompt flag, and a
/// restarted session must not lose them), then the screenshot and the question.
pub fn turn_text(ctx: &PromptContext, image_name: &str, question: &str) -> String {
    one_line(&format!(
        "{} The screenshot for this question is the image file @{image_name} in your working folder: open it before answering. \
         Do not write files, run commands or make plans, and do not mention files or links in your answer. Question: {question}",
        system_prompt(ctx)
    ))
}

#[derive(Default)]
pub struct Agy {
    /// The screenshot of the turn in progress, removed when it ends.
    shot: Option<PathBuf>,
}

impl Dialect for Agy {
    const ID: &'static str = "antigravity";
    const PROGRAM: &'static str = "agy";
    const NAME: &'static str = "Antigravity CLI";
    /// Measured with agy 1.5.22: a new session costs about 15k uncached tokens (agent prompt,
    /// opening the screenshot), a follow-up about 5k plus cache reads. So conversations continue.
    const FRESH_PER_QUESTION: bool = false;
    /// agy's `usage` is the session's running total.
    const CUMULATIVE_USAGE: bool = true;

    fn args(&self, model: &str, _ctx: &PromptContext) -> Vec<String> {
        ["--input-format", "stream-json", "--output-format", "stream-json", "--model", model, "--mode", "plan", "--sandbox", "-p="]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn message(&mut self, workdir: &Path, image_jpeg: &[u8], question: &str, ctx: &PromptContext) -> Result<String, HarnessError> {
        let name = format!("shot-{}-{}.jpg", std::process::id(), SHOT_COUNTER.fetch_add(1, Ordering::SeqCst));
        let path = workdir.join(&name);
        std::fs::write(&path, image_jpeg).map_err(|e| HarnessError::Failed(e.to_string()))?;
        self.shot = Some(path);
        let text = turn_text(ctx, &name, question);
        Ok(serde_json::json!({
            "event": "user",
            "message": {"role": "user", "content": [{"type": "text", "text": text}]}
        })
        .to_string())
    }

    fn finish_turn(&mut self, _workdir: &Path) {
        if let Some(p) = self.shot.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    fn parse(line: &str) -> Option<Event> {
        parse_line(line)
    }

    fn classify_error(text: &str) -> HarnessError {
        classify_error(text)
    }

    fn models() -> Vec<ModelChoice> {
        model_choices()
    }

    /// `agy models` lists models only when signed in (about a second, over the network).
    fn status(run: &dyn Fn(&[&str]) -> Option<Output>) -> (Option<String>, Option<bool>) {
        let version = run(&["--version"]).filter(|o| o.success).map(|o| format!("Antigravity CLI {}", o.stdout.trim()));
        let signed_in = run(&["models"]).and_then(|o| {
            if o.success && !o.stdout.trim().is_empty() {
                Some(true)
            } else if classify_error(&format!("{} {}", o.stdout, o.stderr)) == HarnessError::NotSignedIn {
                Some(false)
            } else {
                None // offline or another failure: unknown
            }
        });
        (version, signed_in)
    }
}

/// Unix seconds of an RFC 3339 UTC time (`YYYY-MM-DDTHH:MM:SSZ`, optional fraction).
fn unix_seconds(t: &str) -> Option<i64> {
    let (date, time) = t.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut h = time.split(':').map(|x| x.split('.').next()?.parse::<i64>().ok());
    let (hh, mm, ss) = (h.next()??, h.next()??, h.next()??);
    // Days since 1970-01-01 (proleptic Gregorian; Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

/// Limit windows from `agy usage --json`: one per bucket of every model group.
pub fn parse_usage(json: &str) -> Option<Vec<UsageWindow>> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let groups = v.pointer("/command/data/groups")?.as_array()?;
    let mut out = Vec::new();
    for g in groups {
        let name = g.get("name").and_then(|n| n.as_str()).map(str::to_string);
        for b in g.get("buckets").and_then(|b| b.as_array()).into_iter().flatten() {
            let Some(left) = b.get("remaining_fraction").and_then(|r| r.as_f64()) else { continue };
            let kind = if b.get("window").and_then(|w| w.as_str()) == Some("weekly") { "seven_day" } else { "five_hour" };
            // The Unix epoch means "no reading" (a group not used yet).
            let resets_at = b.get("reset_time").and_then(|r| r.as_str()).and_then(unix_seconds).filter(|t| *t > 0).unwrap_or(0);
            out.push(UsageWindow {
                kind: kind.into(),
                used: (1.0 - left).clamp(0.0, 1.0) as f32,
                resets_at,
                limited: left <= 0.0,
                group: name.clone(),
            });
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The account's Antigravity limits, from `agy usage --json`; None if agy is missing, signed out or fails.
pub fn read_usage(program: Option<&Path>) -> Option<Usage> {
    let program = match program {
        Some(p) => p.exists().then(|| p.to_path_buf())?,
        None => super::process::resolve_program("agy", &super::process::default_extra_dirs())?,
    };
    let mut c = super::process::command(&program);
    c.args(["usage", "--json"]);
    let out = super::process::run_capture(c, Duration::from_secs(15)).ok()?;
    let windows = parse_usage(&out.stdout)?;
    let read_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    Some(Usage { harness: "antigravity".into(), windows, read_at })
}

pub type AntigravityCli = StreamHarness<Agy>;

impl StreamHarness<Agy> {
    /// `program: None` looks for `agy` on PATH and in the usual install folders.
    pub fn new(program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> AntigravityCli {
        StreamHarness::with_dialect(Agy::default(), program, model, history_turns, timeout, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_stream_json_plan_mode_sandboxed() {
        let a = AntigravityCli::new(None, DEFAULT_MODEL.into(), 4, Duration::from_secs(5), Default::default()).args();
        assert!(a.windows(2).any(|w| w[0] == "--input-format" && w[1] == "stream-json"));
        assert!(a.windows(2).any(|w| w[0] == "--output-format" && w[1] == "stream-json"));
        assert!(a.windows(2).any(|w| w[0] == "--model" && w[1] == DEFAULT_MODEL));
        assert!(a.windows(2).any(|w| w[0] == "--mode" && w[1] == "plan"));
        assert!(a.contains(&"--sandbox".to_string()));
        // `-p` with a separate empty value would swallow the next flag as its prompt.
        assert_eq!(a.last().unwrap(), "-p=");
    }

    #[test]
    fn parses_success_error_and_other_lines() {
        // Real lines from agy 1.5.20 (ids trimmed).
        let ok = r#"{"event":"result","result":{"conversation_id":"c","status":"SUCCESS","response":"[shot.jpg](file:///tmp/shot.jpg) shows *Stray*.\n","duration_seconds":3.0,"num_turns":1}}"#;
        assert_eq!(parse_line(ok), Some(Event::Result { text: "shot.jpg shows Stray.".into(), is_error: false, tokens: None }));
        let err = r#"{"event":"result","result":{"conversation_id":"","status":"ERROR","response":"","error":"authentication failed or timed out","finished_reason":"error"}}"#;
        assert_eq!(parse_line(err), Some(Event::Result { text: "authentication failed or timed out".into(), is_error: true, tokens: None }));
        assert_eq!(parse_line(r#"{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"PONG"}}"#), Some(Event::Other));
        assert_eq!(parse_line("not json"), None);
    }

    #[test]
    fn auth_errors_map_to_not_signed_in() {
        assert_eq!(classify_error("authentication failed or timed out"), HarnessError::NotSignedIn);
        assert_eq!(classify_error("Error: Please sign in to view available models."), HarnessError::NotSignedIn);
        assert!(matches!(classify_error("Model x not found in available models"), HarnessError::Failed(_)));
    }

    #[test]
    fn plain_strips_markdown_links_and_emphasis() {
        assert_eq!(plain("See [the map](file:///a.jpg) and **run** `now`."), "See the map and run now.");
        assert_eq!(plain("a [b] c (d)"), "a [b] c (d)");
        assert_eq!(plain("Işık [solda](x)"), "Işık solda");
    }

    #[test]
    fn turn_text_names_the_screenshot_and_is_one_line() {
        let t = turn_text(&Default::default(), "shot-1.jpg", "Bu ne?\nİkinci");
        assert!(!t.contains('\n'));
        assert!(t.contains("@shot-1.jpg") && t.ends_with("Question: Bu ne? İkinci"), "{t}");
    }

    #[test]
    fn message_writes_the_screenshot_and_finish_removes_it() {
        let d = tempfile::tempdir().unwrap();
        let mut agy = Agy::default();
        let line = agy.message(d.path(), b"jpeg", "q", &Default::default()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["event"], "user");
        let text = v["message"]["content"][0]["text"].as_str().unwrap();
        let name = text.split('@').nth(1).unwrap().split(' ').next().unwrap();
        assert_eq!(std::fs::read(d.path().join(name)).unwrap(), b"jpeg");
        agy.finish_turn(d.path());
        assert!(!d.path().join(name).exists());
    }

    #[test]
    fn model_choices_include_the_default() {
        assert!(model_choices().iter().any(|m| m.id == DEFAULT_MODEL));
    }
    #[test]
    fn parses_tokens() {
        // A real agy 1.5.22 result line (ids trimmed).
        let line = r#"{"event":"result","result":{"conversation_id":"c","status":"SUCCESS","response":"PONG\n","duration_seconds":3.0,"num_turns":1,"usage":{"input_tokens":10984,"output_tokens":27,"thinking_tokens":24,"cache_read_tokens":0,"total_tokens":11011}}}"#;
        let Some(Event::Result { tokens, .. }) = parse_line(line) else { panic!("no result") };
        assert_eq!(tokens, Some(crate::harness::TokenCount { input: 10984, output: 51 }));
    }


    /// `agy usage --json` from agy 1.5.22 (descriptions shortened).
    const USAGE: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"…","command":{"name":"usage","data":{"description":"…","groups":[{"name":"Gemini Models","description":"Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9828967452049255,"reset_time":"2026-12-11T21:07:25Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.984037458896637,"reset_time":"2026-12-05T13:18:30Z"}]},{"name":"Claude and GPT models","description":"…","buckets":[{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"},{"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"}]}]}}}"#;

    #[test]
    fn parse_usage_maps_groups_and_buckets() {
        let w = parse_usage(USAGE).expect("windows");
        assert_eq!(w.len(), 4);
        let weekly = &w[0];
        assert_eq!((weekly.kind.as_str(), weekly.group.as_deref()), ("seven_day", Some("Gemini Models")));
        assert!((weekly.used - 0.0171).abs() < 0.001, "{}", weekly.used);
        assert_eq!(weekly.resets_at, 1797023245);
        assert!(!weekly.limited);
        assert_eq!((w[1].kind.as_str(), w[1].resets_at), ("five_hour", 1796476710));
        assert_eq!((w[3].group.as_deref(), w[3].used, w[3].resets_at), (Some("Claude and GPT models"), 0.0, 0));
    }

    #[test]
    fn parse_usage_rejects_garbage() {
        assert_eq!(parse_usage("not json"), None);
        assert_eq!(parse_usage(r#"{"status":"ERROR","error":"authentication failed or timed out"}"#), None);
    }

    #[test]
    fn read_usage_failure_is_none() {
        assert_eq!(read_usage(Some(Path::new("/nonexistent/dir/agy"))), None);
    }

}
