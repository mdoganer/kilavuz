//! Everything the UI hears about, on the Tauri event `kilavuz://event`.

use crate::hotkey::HotkeyStatus;
use crate::state::AppState;
use kilavuz_core::error::UserError;
use kilavuz_core::harness::HarnessStatus;
use kilavuz_core::orchestrator::{Event, State};
use serde::ser::SerializeMap;
use std::sync::mpsc::Receiver;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_NAME: &str = "kilavuz://event";

#[derive(Debug, Clone)]
pub enum UiEvent {
    /// The core loop's own events, with their JSON unchanged.
    Core(Event),
    SetupNeeded,
    Download { model: String, done: u64, total: u64 },
    Hotkey(HotkeyStatus),
    Harness(HarnessStatus),
    Readiness(crate::state::Readiness),
    Settings(Box<kilavuz_core::settings::Settings>),
    /// Progress of a provider's sign-in or test.
    Provider { id: kilavuz_core::harness::providers::ProviderId, step: crate::providers::ProviderStep },
}

/// Events the user must see even when the window is hidden (it is brought forward).
pub fn needs_window(e: &UiEvent) -> bool {
    matches!(e, UiEvent::SetupNeeded)
}

impl serde::Serialize for UiEvent {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        if let UiEvent::Core(e) = self {
            return e.serialize(ser);
        }
        let mut m = ser.serialize_map(None)?;
        match self {
            UiEvent::Core(_) => unreachable!(),
            UiEvent::SetupNeeded => m.serialize_entry("kind", "setup_needed")?,
            UiEvent::Download { model, done, total } => {
                m.serialize_entry("kind", "download")?;
                m.serialize_entry("model", model)?;
                m.serialize_entry("done", done)?;
                m.serialize_entry("total", total)?;
            }
            UiEvent::Hotkey(status) => {
                m.serialize_entry("kind", "hotkey")?;
                m.serialize_entry("status", status)?;
            }
            UiEvent::Harness(status) => {
                m.serialize_entry("kind", "harness")?;
                m.serialize_entry("status", status)?;
            }
            UiEvent::Readiness(r) => {
                m.serialize_entry("kind", "readiness")?;
                m.serialize_entry("readiness", r)?;
            }
            UiEvent::Settings(s) => {
                m.serialize_entry("kind", "settings")?;
                m.serialize_entry("settings", s)?;
            }
            UiEvent::Provider { id, step } => {
                m.serialize_entry("kind", "provider")?;
                m.serialize_entry("id", id)?;
                let (name, detail) = step.parts();
                m.serialize_entry("step", name)?;
                if let Some(d) = detail {
                    m.serialize_entry("detail", d)?;
                }
            }
        }
        m.end()
    }
}

pub fn emit(app: &AppHandle, e: UiEvent) {
    if needs_window(&e) {
        // e.g. the hotkey pressed before setup is done, with the window hidden behind a game
        crate::tray::open_main(app);
        std::thread::spawn(|| kilavuz_core::audio::beep(kilavuz_core::audio::Beep::Error));
    }
    let _ = app.emit(EVENT_NAME, e);
}

/// Forwards the question loop's events to the UI and runs a pending rebuild when idle.
pub fn start_pump(app: AppHandle, rx: Receiver<Event>) {
    std::thread::spawn(move || {
        for e in rx {
            let idle = e == Event::State(State::Idle);
            // Signed out mid-game: the cached harness status (drawer, toast) must say so.
            let signed_out = e == Event::Error(UserError::NotSignedIn);
            let tray_change = match &e {
                Event::State(_) => Some(false),
                Event::Error(_) => Some(true),
                _ => None,
            };
            crate::popup::on_event(&app, &e);
            if let Some(st) = app.try_state::<Mutex<AppState>>() {
                st.lock().unwrap().on_event(&e);
            }
            emit(&app, UiEvent::Core(e));
            if signed_out && app.try_state::<Mutex<AppState>>().is_some() {
                crate::commands::refresh_harness_status(&app);
            }
            if idle {
                if let Some(st) = app.try_state::<Mutex<AppState>>() {
                    st.lock().unwrap().on_idle();
                }
            }
            if let Some(error) = tray_change {
                if app.try_state::<Mutex<AppState>>().is_some() {
                    crate::tray::show_state(&app, crate::tray::current_look(&app, error));
                    crate::tray::refresh_menu(&app);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ui_event_json() {
        assert_eq!(serde_json::to_value(UiEvent::SetupNeeded).unwrap(), json!({"kind":"setup_needed"}));
        assert_eq!(
            serde_json::to_value(UiEvent::Download { model: "m".into(), done: 1, total: 2 }).unwrap(),
            json!({"kind":"download","model":"m","done":1,"total":2})
        );
        assert_eq!(serde_json::to_value(UiEvent::Core(Event::Heard("q".into()))).unwrap(), json!({"kind":"heard","text":"q"}));
        assert_eq!(
            serde_json::to_value(UiEvent::Readiness(crate::state::Readiness::Failed("x".into()))).unwrap(),
            json!({"kind":"readiness","readiness":{"kind":"failed","detail":"x"}})
        );
        assert_eq!(serde_json::to_value(UiEvent::Settings(Box::default())).unwrap()["settings"]["hotkey"], "Ctrl+Shift+G");
        assert!(needs_window(&UiEvent::SetupNeeded));
        assert!(!needs_window(&UiEvent::Core(Event::Heard("q".into()))));
        assert_eq!(serde_json::to_value(UiEvent::Hotkey(HotkeyStatus::inactive("Ctrl+Shift+G"))).unwrap()["status"]["backend"], "none");
    }
}
