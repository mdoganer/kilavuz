//! Global hotkey. Task 4 adds the backends; this is the status the UI shows.

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HotkeyStatus {
    pub active: bool,
    pub backend: &'static str,
    pub accel: String,
    pub error: Option<String>,
}

impl HotkeyStatus {
    pub fn inactive(accel: &str) -> HotkeyStatus {
        HotkeyStatus { active: false, backend: "none", accel: accel.to_string(), error: None }
    }
}
