#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kilavuz_app::{commands, events, hotkey, popup, state::AppState, tray};
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent};

fn main() {
    popup::use_xwayland_if_available();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::get_status,
            commands::list_mics,
            commands::talk,
            commands::stop,
            commands::ask_text,
            commands::download_models,
            commands::list_voices,
            commands::say_sample,
            commands::validate_hotkey,
            popup::hide_popup,
        ])
        .on_window_event(|window, event| {
            // Closing the main window hides it to the tray; only tray → Quit exits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let (mut st, rx) = AppState::load();
            let handle = app.handle().clone();
            st.set_ui_emitter(Arc::new(move |e| events::emit(&handle, e)));
            app.manage(Mutex::new(st));
            events::start_pump(app.handle().clone(), rx);
            commands::refresh_harness_status(app.handle());
            hotkey::init(app.handle());
            let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
            hotkey::install(app.handle(), &settings);

            tray::build(app.handle())?;
            app.get_webview_window("main").unwrap().show()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Kılavuz");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(st) = app.try_state::<Mutex<AppState>>() {
                st.lock().unwrap().shutdown();
            }
        }
    });
}
