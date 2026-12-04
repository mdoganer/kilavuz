//! Everything the UI hears about, on the Tauri event `kilavuz://event`.

use crate::hotkey::HotkeyStatus;
use crate::state::AppState;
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
        }
        m.end()
    }
}

pub fn emit(app: &AppHandle, e: UiEvent) {
    let _ = app.emit(EVENT_NAME, e);
}

/// Forwards the question loop's events to the UI and runs a pending rebuild when idle.
pub fn start_pump(app: AppHandle, rx: Receiver<Event>) {
    std::thread::spawn(move || {
        for e in rx {
            let idle = e == Event::State(State::Idle);
            let tray_change = match &e {
                Event::State(_) => Some(false),
                Event::Error(_) => Some(true),
                _ => None,
            };
            crate::popup::on_event(&app, &e);
            emit(&app, UiEvent::Core(e));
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
        assert_eq!(serde_json::to_value(UiEvent::Hotkey(HotkeyStatus::inactive("Ctrl+Shift+G"))).unwrap()["status"]["backend"], "none");
    }
}
