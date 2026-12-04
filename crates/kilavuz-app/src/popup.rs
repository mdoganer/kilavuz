//! The answer popup: a small always-on-top window in a screen corner, or a notification.
//!
//! Plan 2 spike: native Wayland ignores the position and keep-above and steals focus, so on
//! Wayland the app runs under XWayland when it can (`use_xwayland_if_available`, called first
//! thing in `main`); without XWayland the popup becomes a desktop notification.

use crate::state::AppState;
use kilavuz_core::error::UserError;
use kilavuz_core::lang::Lang;
use kilavuz_core::orchestrator::{Event, State};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, LogicalPosition, Manager};
use tauri_plugin_notification::NotificationExt;

pub const LABEL: &str = "popup";
pub const SIZE: (u32, u32) = (360, 140);
const MARGIN: u32 = 16;
const HIDE_AFTER: Duration = Duration::from_secs(4);

/// Bottom-right inside the work area (all logical pixels).
pub fn popup_position(work_area: (i32, i32, u32, u32), size: (u32, u32), margin: u32) -> (i32, i32) {
    let (x, y, w, h) = work_area;
    (x + w as i32 - (size.0 + margin) as i32, y + h as i32 - (size.1 + margin) as i32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupMode {
    Window,
    Notification,
    Off,
}

pub fn mode(show_popup: bool, wayland_positioning_ok: bool, is_wayland: bool) -> PopupMode {
    if !show_popup {
        PopupMode::Off
    } else if is_wayland && !wayland_positioning_ok {
        PopupMode::Notification
    } else {
        PopupMode::Window
    }
}

/// On a Wayland session with XWayland, run the windows under X11 (must run before Tauri starts).
pub fn use_xwayland_if_available() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_some() && std::env::var_os("GDK_BACKEND").is_none() {
        // SAFETY: called at the start of main, before any other thread exists.
        unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    }
}

fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Windows can be placed unless GTK talks to Wayland directly.
fn wayland_positioning_ok() -> bool {
    std::env::var("GDK_BACKEND").is_ok_and(|b| b == "x11")
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct PopupContent {
    pub question: String,
    pub answer: String,
    pub error: Option<String>,
}

impl PopupContent {
    /// Updates from a loop event; true when there is something new to show.
    pub fn apply(&mut self, e: &Event, lang: Lang) -> bool {
        match e {
            Event::Heard(q) => *self = PopupContent { question: q.clone(), answer: "…".into(), error: None },
            Event::Answer { question, answer } => *self = PopupContent { question: question.clone(), answer: answer.clone(), error: None },
            Event::Error(UserError::Busy) => return false,
            Event::Error(err) => self.error = Some(err.message(lang)),
            _ => return false,
        }
        true
    }
}

static CONTENT: Mutex<PopupContent> = Mutex::new(PopupContent { question: String::new(), answer: String::new(), error: None });
/// Bumped when a turn starts, so an old "hide in 4 s" doesn't hide the new answer.
static TURN: AtomicU64 = AtomicU64::new(0);

/// Called by the event pump for every loop event.
pub fn on_event(app: &AppHandle, e: &Event) {
    let Some(st) = app.try_state::<Mutex<AppState>>() else { return };
    let (show, lang) = {
        let st = st.lock().unwrap();
        (st.settings.show_popup, st.ui_lang())
    };
    let mode = mode(show, wayland_positioning_ok(), is_wayland());
    if mode == PopupMode::Off {
        return;
    }
    match e {
        Event::State(State::Listening) => {
            TURN.fetch_add(1, Ordering::SeqCst);
        }
        Event::State(State::Idle) if mode == PopupMode::Window => {
            let turn = TURN.load(Ordering::SeqCst);
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(HIDE_AFTER);
                if TURN.load(Ordering::SeqCst) == turn {
                    hide(&app);
                }
            });
        }
        _ => {
            let content = {
                let mut c = CONTENT.lock().unwrap();
                if !c.apply(e, lang) {
                    return;
                }
                c.clone()
            };
            match mode {
                PopupMode::Window => show_window(app, &content),
                PopupMode::Notification => notify(app, &content, e),
                PopupMode::Off => {}
            }
        }
    }
}

fn show_window(app: &AppHandle, content: &PopupContent) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| app.available_monitors().ok().and_then(|m| m.into_iter().next()));
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let wa = m.work_area();
        let logical = (
            (wa.position.x as f64 / scale) as i32,
            (wa.position.y as f64 / scale) as i32,
            (wa.size.width as f64 / scale) as u32,
            (wa.size.height as f64 / scale) as u32,
        );
        let (x, y) = popup_position(logical, SIZE, MARGIN);
        let _ = w.set_position(LogicalPosition::new(x, y));
    }
    let _ = app.emit_to(LABEL, "popup", content);
    let _ = w.show();
}

fn notify(app: &AppHandle, content: &PopupContent, e: &Event) {
    // One notification per answer or error; "Heard" only fills the content.
    if !matches!(e, Event::Answer { .. } | Event::Error(_)) {
        return;
    }
    let body = content.error.clone().unwrap_or_else(|| content.answer.clone());
    let title = if content.question.is_empty() { "Kılavuz".to_string() } else { content.question.clone() };
    let _ = app.notification().builder().title(title).body(body).show();
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
}

/// The popup page asks to be hidden when clicked.
#[tauri::command]
pub fn hide_popup(app: AppHandle) {
    hide(&app);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn popup_bottom_right() {
        assert_eq!(popup_position((0, 0, 1920, 1080), (360, 140), 16), (1544, 924));
        assert_eq!(popup_position((1920, 0, 2560, 1440), (360, 140), 16), (4104, 1284));
    }
    #[test]
    fn popup_mode_rules() {
        assert_eq!(mode(false, true, false), PopupMode::Off);
        assert_eq!(mode(true, true, false), PopupMode::Window);
        assert_eq!(mode(true, false, true), PopupMode::Notification);
        assert_eq!(mode(true, true, true), PopupMode::Window);
    }
    #[test]
    fn content_follows_the_turn() {
        let mut c = PopupContent::default();
        assert!(c.apply(&Event::Heard("q?".into()), Lang::En));
        assert_eq!((c.question.as_str(), c.answer.as_str()), ("q?", "…"));
        assert!(c.apply(&Event::Answer { question: "q?".into(), answer: "a.".into() }, Lang::En));
        assert_eq!(c.answer, "a.");
        assert!(!c.apply(&Event::Error(UserError::Busy), Lang::En));
        assert!(c.apply(&Event::Error(UserError::NoSpeech), Lang::Tr));
        assert_eq!(c.error.as_deref(), Some("Anlayamadım."));
    }
}
