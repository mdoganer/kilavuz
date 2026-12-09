//! The instructions given to the model.

pub const BASE_PROMPT: &str = "You are a voice assistant for a video game player. Each message has a screenshot of their screen taken at the moment they asked, plus their spoken question (transcribed, so it may contain small errors). Answer in one to three short sentences, in the same language as the question, that sound natural when read aloud: no markdown, no lists, no emoji. Say what you can actually see on screen; if the screenshot does not show what is needed, say so briefly and answer from general game knowledge.";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PromptContext {
    pub game: String,
    pub notes: String,
    pub base_override: Option<String>,
    pub game_override: Option<String>,
}

pub fn system_prompt(ctx: &PromptContext) -> String {
    let mut parts = vec![ctx.base_override.clone().unwrap_or_else(|| BASE_PROMPT.to_string())];
    if !ctx.game.trim().is_empty() {
        parts.push(format!("The game is {}.", ctx.game.trim()));
    }
    if let Some(g) = &ctx.game_override {
        parts.push(g.clone());
    }
    if !ctx.notes.trim().is_empty() {
        parts.push(format!("Player notes: {}", ctx.notes.trim()));
    }
    one_line(&parts.join(" "))
}

/// Collapses all whitespace (newlines included) to single spaces. Windows cannot pass
/// newlines to `.cmd` shims, and the model does not need them.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The longest an earlier answer may be in the text history (answers are one to three sentences).
const HISTORY_ANSWER_MAX: usize = 400;

/// Earlier questions and answers of the conversation, as text. Each question goes to a fresh
/// session with only its own screenshot, and this text stands in for the earlier turns, so
/// old screenshots are never sent again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextHistory {
    /// The most exchanges kept.
    max: usize,
    turns: std::collections::VecDeque<(String, String)>,
}

impl TextHistory {
    /// History for conversations of `history_turns` questions: the `history_turns - 1` before
    /// the current one are kept.
    pub fn new(history_turns: u32) -> TextHistory {
        TextHistory { max: history_turns.saturating_sub(1) as usize, turns: Default::default() }
    }

    pub fn push(&mut self, question: &str, answer: &str) {
        if self.max == 0 {
            return;
        }
        let answer: String = one_line(answer).chars().take(HISTORY_ANSWER_MAX).collect();
        self.turns.push_back((one_line(question), answer));
        while self.turns.len() > self.max {
            self.turns.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.turns.clear();
    }

    /// `question`, after the earlier exchanges if there are any.
    pub fn with_question(&self, question: &str) -> String {
        if self.turns.is_empty() {
            return question.to_string();
        }
        let earlier: Vec<String> = self.turns.iter().map(|(q, a)| format!("Q: {q} A: {a}")).collect();
        format!(
            "Earlier in this conversation (their screenshots are not shown again): {} New question, about the screenshot attached now: {question}",
            earlier.join(" ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_history_keeps_the_last_turns() {
        let mut h = TextHistory::new(3);
        assert_eq!(h.with_question("q1"), "q1");
        h.push("q1", "a1");
        h.push("q2", "a2\nmore");
        h.push("q3", "a3");
        let t = h.with_question("q4");
        assert!(!t.contains("q1"), "{t}");
        assert!(t.contains("Q: q2 A: a2 more Q: q3 A: a3"), "{t}");
        assert!(t.ends_with("q4"));
        h.clear();
        assert_eq!(h.with_question("q5"), "q5");
    }

    #[test]
    fn text_history_off_and_long_answers() {
        let mut h = TextHistory::new(1);
        h.push("q", "a");
        assert_eq!(h.with_question("next"), "next");
        let mut h = TextHistory::new(2);
        h.push("q", &"x".repeat(1000));
        assert!(h.with_question("n").len() < 600);
    }

    #[test]
    fn system_prompt_contents() {
        let p = system_prompt(&PromptContext { game: "Elden Ring".into(), ..Default::default() });
        assert!(p.contains("Elden Ring"));
        assert!(p.contains("same language"));
        assert!(p.contains("no markdown"));
    }

    #[test]
    fn system_prompt_is_one_line() {
        // Windows refuses newlines in arguments to .cmd shims (npm installs of claude).
        let ctx = PromptContext { game: "X".into(), notes: "line one\nline two\r\nthree".into(), base_override: None, game_override: Some("a\nb".into()) };
        let p = system_prompt(&ctx);
        assert!(!p.contains('\n') && !p.contains('\r'), "{p:?}");
        assert!(p.contains("line one line two three"));
    }

    #[test]
    fn system_prompt_overrides() {
        let ctx = PromptContext {
            game: "X".into(),
            notes: "I play a mage.".into(),
            base_override: Some("Custom base.".into()),
            game_override: Some("Boss tips only.".into()),
        };
        let p = system_prompt(&ctx);
        assert!(p.starts_with("Custom base."));
        assert!(p.contains("Boss tips only.") && p.contains("I play a mage."));
        assert!(!p.contains("same language"));
    }
}
