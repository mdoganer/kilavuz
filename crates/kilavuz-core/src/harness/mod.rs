//! AI harnesses: CLIs the user installed and signed in to, driven headlessly.
pub mod claude;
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
}
pub mod command;
