//! AI harnesses: CLIs the user installed and signed in to, driven headlessly.
pub mod claude;
pub mod antigravity;
pub mod opencode;
pub mod login;
pub mod install;
pub mod session;
pub mod process;
pub mod protocol;

use crate::error::UserError;
use crate::prompt::PromptContext;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct HarnessStatus {
    pub installed: bool,
    pub program: Option<PathBuf>,
    pub version: Option<String>,
    pub signed_in: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModelChoice {
    pub id: String,
    pub label: String,
}

/// One subscription limit window as the provider reports it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageWindow {
    /// Provider's name for the window, e.g. Claude's `five_hour` or `seven_day`.
    pub kind: String,
    /// Share used, 0.0–1.0.
    pub used: f32,
    /// Unix seconds when the window resets.
    pub resets_at: i64,
    /// The provider is refusing requests in this window.
    pub limited: bool,
    /// The provider's group of models sharing this limit (Antigravity: "Gemini Models", …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Tokens one answer used. Output includes thinking/reasoning; cache reads count as input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TokenCount {
    pub input: u64,
    pub output: u64,
}

/// The latest usage reading of one harness's subscription.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    /// Harness id, e.g. `claude_code`.
    pub harness: String,
    pub windows: Vec<UsageWindow>,
    /// Unix seconds when this reading arrived.
    pub read_at: i64,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum HarnessError {
    #[error("harness not installed")]
    NotInstalled,
    #[error("not signed in")]
    NotSignedIn,
    #[error("timed out")]
    Timeout,
    #[error("{0}")]
    Failed(String),
}

impl From<HarnessError> for UserError {
    fn from(e: HarnessError) -> UserError {
        match e {
            HarnessError::NotInstalled => UserError::HarnessMissing,
            HarnessError::NotSignedIn => UserError::NotSignedIn,
            HarnessError::Timeout => UserError::Timeout,
            HarnessError::Failed(msg) => UserError::Other(msg),
        }
    }
}

pub trait Harness: Send {
    fn status(&self) -> HarnessStatus;
    fn models(&self) -> Vec<ModelChoice>;
    fn set_context(&mut self, ctx: PromptContext);
    fn set_model(&mut self, model: &str);
    fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError>;
    /// Start any background process now so the first question is fast. Default: nothing.
    fn warm(&mut self) {}
    fn reset(&mut self);
    fn shutdown(&mut self);
    /// The subscription usage seen most recently (Claude reports it with each answer). Default: none.
    fn usage(&self) -> Option<Usage> {
        None
    }
    /// The tokens of the last answer, handed over once. Default: none.
    fn take_tokens(&mut self) -> Option<TokenCount> {
        None
    }
}
pub mod command;
pub mod providers;
