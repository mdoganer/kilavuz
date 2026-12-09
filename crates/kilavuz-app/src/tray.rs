//! Tray icon: colour by state, tooltip, and the menu.

use crate::i18n::t;
use crate::state::AppState;
use kilavuz_core::lang::Lang;
use kilavuz_core::orchestrator::{Input, State};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const ERROR_SHOWN_FOR: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
pub struct TrayLook {
    /// "idle" | "listening" | "thinking" | "speaking" | "error"
    pub icon: &'static str,
    pub tooltip: String,
}

pub fn look(state: State, error: bool, hotkey: &str, game: &str, lang: Lang) -> TrayLook {
    let key = match state {
        State::Idle => "idle",
        State::Listening => "listening",
        State::Thinking => "thinking",
        State::Speaking => "speaking",
    };
    let mut tooltip = format!("Kılavuz: {} · {hotkey}", t(lang, &format!("state.{key}")));
    if !game.trim().is_empty() {
        tooltip.push_str(&format!(" · {}", game.trim()));
    }
    TrayLook { icon: if error { "error" } else { key }, tooltip }
}

/// The first action item: (locale key, enabled).
pub fn talk_item(state: State) -> (&'static str, bool) {
    match state {
        State::Idle => ("tray.talk", true),
        State::Listening | State::Speaking => ("tray.stop", true),
        State::Thinking => ("state.thinking", false),
    }
}

fn icon_bytes(name: &str) -> &'static [u8] {
    match name {
        "listening" => include_bytes!("../icons/tray-listening.png"),
        "thinking" => include_bytes!("../icons/tray-thinking.png"),
        "speaking" => include_bytes!("../icons/tray-speaking.png"),
        "error" => include_bytes!("../icons/tray-error.png"),
        _ => include_bytes!("../icons/tray-idle.png"),
    }
}

const TRAY_ID: &str = "kilavuz";

/// Bumped on every look change, so a pending "error → back to normal" doesn't undo a newer look.
static LOOK_GEN: AtomicU64 = AtomicU64::new(0);

/// The look for the app's current state.
pub fn current_look(app: &AppHandle, error: bool) -> TrayLook {
    let st = app.state::<Mutex<AppState>>();
    let st = st.lock().unwrap();
    look(st.state(), error, &st.hotkey.accel, &st.settings.game, st.ui_lang())
}

pub fn show_state(app: &AppHandle, l: TrayLook) {
    let gen = LOOK_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    if let Ok(img) = Image::from_bytes(icon_bytes(l.icon)) {
        let _ = tray.set_icon(Some(img));
    }
    let _ = tray.set_tooltip(Some(&l.tooltip));
    if l.icon == "error" {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(ERROR_SHOWN_FOR);
            if LOOK_GEN.load(Ordering::SeqCst) == gen {
                show_state(&app, current_look(&app, false));
            }
        });
    }
}

/// Checked state of "Pause hotkey", kept here because the menu is rebuilt.
static PAUSED: Mutex<bool> = Mutex::new(false);

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let (state, lang, games, current) = {
        let st = app.state::<Mutex<AppState>>();
        let st = st.lock().unwrap();
        (st.state(), st.ui_lang(), st.settings.recent_games.clone(), st.settings.game.clone())
    };
    // Linux tray icons (appindicator) have no tooltip, so the status line is also the menu's header.
    let status = MenuItem::with_id(app, "status", current_look(app, false).tooltip, false, None::<&str>)?;
    let (talk_key, talk_enabled) = talk_item(state);
    let talk = MenuItem::with_id(app, "talk", t(lang, talk_key), talk_enabled, None::<&str>)?;
    let game = Submenu::with_id(app, "game", t(lang, "tray.game"), true)?;
    if games.is_empty() {
        game.append(&MenuItem::with_id(app, "game-none", t(lang, "tray.no_games"), false, None::<&str>)?)?;
    }
    for (i, g) in games.iter().enumerate() {
        game.append(&CheckMenuItem::with_id(app, format!("game:{i}"), g, true, *g == current, None::<&str>)?)?;
    }
    let open = MenuItem::with_id(app, "open", t(lang, "tray.open"), true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "pause", t(lang, "tray.pause"), true, *PAUSED.lock().unwrap(), None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t(lang, "tray.quit"), true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    Menu::with_items(app, &[&status, &talk, &sep()?, &game, &open, &pause, &sep()?, &quit])
}

/// Rebuilds the menu (labels follow the state, language and recent games).
pub fn refresh_menu(app: &AppHandle) {
    if let (Some(tray), Ok(m)) = (app.tray_by_id(TRAY_ID), menu(app)) {
        let _ = tray.set_menu(Some(m));
    }
}

/// The main window's label.
pub const MAIN: &str = "main";

/// Shows the main window, building it if it is not open. Closing it destroys it (see `main.rs`):
/// its web page took 200–400 MB, which a tray app need not hold while the player games.
pub fn open_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, MAIN, tauri::WebviewUrl::App("index.html".into()))
        .title("Kılavuz")
        .inner_size(960.0, 640.0)
        .min_inner_size(720.0, 520.0)
        .resizable(true)
        .focused(true)
        .build();
    if let Err(e) = built {
        eprintln!("kilavuz: could not open the window: {e}");
    }
}

fn on_menu(app: &AppHandle, e: MenuEvent) {
    let id = e.id().as_ref();
    match id {
        "talk" => {
            let st = app.state::<Mutex<AppState>>();
            let st = st.lock().unwrap();
            // A tray click can't be held: Press starts, the silence detector ends the question.
            st.input(if st.state() == State::Idle { Input::Press } else { Input::Stop });
        }
        "open" => open_main(app),
        "pause" => {
            let paused = {
                let mut p = PAUSED.lock().unwrap();
                *p = !*p;
                *p
            };
            crate::hotkey::set_paused(app, paused);
        }
        "quit" => app.exit(0),
        _ => {
            if let Some(i) = id.strip_prefix("game:").and_then(|n| n.parse::<usize>().ok()) {
                let st = app.state::<Mutex<AppState>>();
                let mut st = st.lock().unwrap();
                if let Some(g) = st.settings.recent_games.get(i).cloned() {
                    let mut s = st.settings.clone();
                    s.game = g;
                    let _ = st.apply_settings(s);
                }
            }
        }
    }
    refresh_menu(app);
    show_state(app, current_look(app, false));
}

pub fn build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let l = current_look(app, false);
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(icon_bytes(l.icon))?)
        .tooltip(&l.tooltip)
        .menu(&menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                open_main(tray.app_handle());
            }
        })
        .build(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kilavuz_core::lang::Lang;
    use kilavuz_core::orchestrator::State;
    #[test]
    fn tray_look_per_state() {
        assert_eq!(look(State::Idle, false, "Ctrl+Shift+G", "", Lang::En).icon, "idle");
        assert_eq!(look(State::Listening, false, "Ctrl+Shift+G", "", Lang::En).icon, "listening");
        assert_eq!(look(State::Speaking, false, "Ctrl+Shift+G", "", Lang::En).icon, "speaking");
        assert_eq!(look(State::Thinking, true, "Ctrl+Shift+G", "", Lang::En).icon, "error");
    }
    #[test]
    fn talk_item_follows_state() {
        assert_eq!(talk_item(State::Idle), ("tray.talk", true));
        assert_eq!(talk_item(State::Listening), ("tray.stop", true));
        assert_eq!(talk_item(State::Speaking), ("tray.stop", true));
        // Nothing can stop a question being answered, so don't offer it.
        assert_eq!(talk_item(State::Thinking), ("state.thinking", false));
    }
    #[test]
    fn tray_tooltip_text() {
        assert_eq!(look(State::Idle, false, "Ctrl+Shift+G", "Elden Ring", Lang::En).tooltip, "Kılavuz: Ready · Ctrl+Shift+G · Elden Ring");
        assert_eq!(look(State::Thinking, false, "Ctrl+Shift+G", "", Lang::Tr).tooltip, "Kılavuz: Düşünüyor · Ctrl+Shift+G");
    }
}
