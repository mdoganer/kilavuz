#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kilavuz_app::state::Readiness;
use kilavuz_app::{commands, events, hotkey, popup, providers, start_hidden, state::AppState, tray, HIDDEN_FLAG};
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent};

fn main() {
    // Before anything else: a re-launch inside our own scope replaces this process.
    #[cfg(target_os = "linux")]
    kilavuz_app::scope::enter_own_scope(hotkey::portal::APP_ID);
    popup::use_xwayland_if_available();
    let hidden = start_hidden(&std::env::args().collect::<Vec<_>>());
    let app = tauri::Builder::default()
        // First: a second launch only brings the running app's window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| tray::open_main(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![HIDDEN_FLAG])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::get_status,
            commands::usage_report,
            commands::list_mics,
            commands::talk,
            commands::stop,
            commands::ask_text,
            commands::download_models,
            commands::list_voices,
            commands::say_sample,
            commands::validate_hotkey,
            commands::configure_hotkey,
            commands::list_history,
            commands::delete_history,
            commands::clear_history,
            popup::hide_popup,
            providers::provider_statuses,
            providers::provider_sign_in,
            providers::provider_submit_code,
            providers::provider_cancel,
            providers::provider_test,
            providers::provider_use,
            providers::provider_install,
            providers::opencode_connect_terminal,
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
        .setup(move |app| {
            let (mut st, rx) = AppState::load();
            let handle = app.handle().clone();
            st.set_ui_emitter(Arc::new(move |e| events::emit(&handle, e)));
            app.manage(Mutex::new(st));
            app.manage(providers::Logins::default());
            events::start_pump(app.handle().clone(), rx);
            commands::refresh_harness_status(app.handle());
            hotkey::init(app.handle());
            let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
            hotkey::install(app.handle(), &settings);

            tray::build(app.handle())?;
            let ready = app.state::<Mutex<AppState>>().lock().unwrap().readiness == Readiness::Ready;
            if !hidden || !ready {
                tray::open_main(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Kılavuz");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(st) = app.try_state::<Mutex<AppState>>() {
                st.lock().unwrap().shutdown();
            }
            // Exit does not drop managed state: kill a running sign-in's process here.
            if let Some(logins) = app.try_state::<providers::Logins>() {
                logins.shutdown();
            }
            // KDE keeps a registered key grabbed after we exit: release it.
            hotkey::shutdown(app);
        }
    });
}
