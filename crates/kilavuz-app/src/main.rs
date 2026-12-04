#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kilavuz_app::{commands, events, hotkey, state::AppState};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, RunEvent};

fn main() {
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
        ])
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

            // Temporary tray until Task 5
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;
            TrayIconBuilder::new()
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-idle.png"))?)
                .tooltip("Kılavuz")
                .menu(&menu)
                .on_menu_event(|app, e| if e.id() == "quit" { app.exit(0) })
                .build(app)?;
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
