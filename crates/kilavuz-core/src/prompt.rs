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

#[cfg(test)]
mod tests {
    use super::*;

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
