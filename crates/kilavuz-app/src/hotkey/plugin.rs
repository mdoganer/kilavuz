//! Windows and X11: `tauri-plugin-global-shortcut` (press and release).

use super::{Accel, HotkeyBackend, OnHotkey};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub struct PluginBackend {
    app: AppHandle,
}

impl PluginBackend {
    pub fn new(app: AppHandle) -> PluginBackend {
        PluginBackend { app }
    }
}

impl HotkeyBackend for PluginBackend {
    fn bind(&mut self, accel: &Accel, on_event: OnHotkey) -> Result<(), String> {
        self.app
            .global_shortcut()
            .on_shortcut(accel.to_plugin_string().as_str(), move |_, _, e| on_event(e.state == ShortcutState::Pressed))
            .map_err(|e| e.to_string())
    }

    fn unbind(&mut self) {
        let _ = self.app.global_shortcut().unregister_all();
    }

    fn name(&self) -> &'static str {
        "plugin"
    }
}
