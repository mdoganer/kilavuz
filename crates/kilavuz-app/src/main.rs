#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Task 1 tray check (temporary)
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;
            TrayIconBuilder::new()
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-idle.png"))?)
                .tooltip("Kılavuz")
                .menu(&menu)
                .on_menu_event(|app, e| if e.id() == "quit" { app.exit(0) })
                .build(app)?;
            let main = app.get_webview_window("main").unwrap();
            main.show()?;
            main.set_focus()?;

            // Task 1 popup spike (temporary)
            println!("SPIKE primary_monitor is_some={}", main.primary_monitor()?.is_some());
            let mon = main.current_monitor()?.or(main.available_monitors()?.into_iter().next()).expect("no monitor");
            let (w, h) = (360.0, 120.0);
            let scale = mon.scale_factor();
            let want = PhysicalPosition::new(
                mon.position().x + mon.size().width as i32 - ((w + 24.0) * scale) as i32,
                mon.position().y + mon.size().height as i32 - ((h + 64.0) * scale) as i32,
            );
            let popup = WebviewWindowBuilder::new(app, "popup", WebviewUrl::App("popup.html".into()))
                .title("Kılavuz popup")
                .inner_size(w, h)
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .focusable(false)
                .visible(false)
                .build()?;
            popup.set_position(want)?;
            popup.show()?;
            println!("SPIKE monitor {:?} @ {:?} scale {scale}", mon.size(), mon.position());
            println!("SPIKE wanted popup at {want:?}");
            let p2 = popup.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                println!("SPIKE tauri reports popup outer_position {:?}", p2.outer_position());
            });
            let r = app.notification().builder().title("Kılavuz").body("Notification test / Bildirim testi").show();
            println!("SPIKE notification: {r:?}");
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Kılavuz");
}
