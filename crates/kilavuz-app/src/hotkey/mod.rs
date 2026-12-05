//! Global hotkey: `tauri-plugin-global-shortcut` on Windows/X11, the XDG GlobalShortcuts
//! portal on Wayland.

pub mod plugin;
#[cfg(target_os = "linux")]
pub mod portal;
#[cfg(target_os = "linux")]
pub mod kde;

use crate::events::{emit, UiEvent};
use crate::state::AppState;
use kilavuz_core::orchestrator::Input;
use kilavuz_core::settings::{Settings, TalkModePref};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+G";

/// A press while still "down" this long after the last press counts as a new press: some
/// portals never send the release (Deactivated), which would otherwise kill the hotkey.
pub const REPRESS_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accel {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    /// Uppercase letter, digit, F1–F24, or a named key from `NAMED_KEYS`.
    pub key: String,
}

/// (display name, plugin code, xkb keysym for the portal)
const NAMED_KEYS: &[(&str, &str, &str)] = &[
    ("Space", "Space", "space"),
    ("Tab", "Tab", "Tab"),
    ("Insert", "Insert", "Insert"),
    ("Delete", "Delete", "Delete"),
    ("Home", "Home", "Home"),
    ("End", "End", "End"),
    ("PageUp", "PageUp", "Page_Up"),
    ("PageDown", "PageDown", "Page_Down"),
    ("Pause", "Pause", "Pause"),
];

fn function_key(k: &str) -> Option<u8> {
    let n: u8 = k.strip_prefix('F').or_else(|| k.strip_prefix('f'))?.parse().ok()?;
    (1..=24).contains(&n).then_some(n)
}

fn normalize_key(k: &str) -> Option<String> {
    if k.chars().count() == 1 {
        let c = k.chars().next()?.to_ascii_uppercase();
        return c.is_ascii_alphanumeric().then(|| c.to_string());
    }
    if let Some(n) = function_key(k) {
        return Some(format!("F{n}"));
    }
    NAMED_KEYS.iter().find(|(d, _, _)| d.eq_ignore_ascii_case(k)).map(|(d, _, _)| d.to_string())
}

/// `"Ctrl+Shift+G"`, case-insensitive; one key; a modifier unless the key is F13–F24.
pub fn parse_accelerator(s: &str) -> Result<Accel, String> {
    let mut a = Accel { ctrl: false, alt: false, shift: false, meta: false, key: String::new() };
    for part in s.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "" => return Err(format!("'{s}' is not a shortcut")),
            "ctrl" | "control" => a.ctrl = true,
            "alt" => a.alt = true,
            "shift" => a.shift = true,
            "meta" | "super" | "win" | "cmd" => a.meta = true,
            _ => {
                if !a.key.is_empty() {
                    return Err(format!("'{s}' has more than one key"));
                }
                a.key = normalize_key(part).ok_or_else(|| format!("'{part}' is not a supported key"))?;
            }
        }
    }
    if a.key.is_empty() {
        return Err(format!("'{s}' has no key"));
    }
    let bare_ok = function_key(&a.key).is_some_and(|n| n >= 13);
    if !(a.ctrl || a.alt || a.shift || a.meta) && !bare_ok {
        return Err(format!("'{s}' needs Ctrl, Alt, Shift or Win"));
    }
    Ok(a)
}

impl Accel {
    fn mods(&self, names: [&str; 4]) -> Vec<String> {
        [(self.ctrl, names[0]), (self.alt, names[1]), (self.shift, names[2]), (self.meta, names[3])]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, n)| n.to_string())
            .collect()
    }

    pub fn display(&self) -> String {
        let mut v = self.mods(["Ctrl", "Alt", "Shift", "Win"]);
        v.push(self.key.clone());
        v.join("+")
    }

    /// As `tauri-plugin-global-shortcut` parses it: `CONTROL+SHIFT+KeyG`.
    pub fn to_plugin_string(&self) -> String {
        let key = match self.key.chars().next() {
            _ if self.key.len() > 1 => NAMED_KEYS.iter().find(|(d, _, _)| *d == self.key).map(|(_, p, _)| p.to_string()).unwrap_or(self.key.clone()),
            Some(c) if c.is_ascii_digit() => format!("Digit{c}"),
            _ => format!("Key{}", self.key),
        };
        let mut v = self.mods(["CONTROL", "ALT", "SHIFT", "SUPER"]);
        v.push(key);
        v.join("+")
    }

    /// XDG shortcuts spec trigger: `CTRL+SHIFT+g`.
    pub fn to_portal_trigger(&self) -> String {
        let key = if self.key.len() > 1 {
            NAMED_KEYS.iter().find(|(d, _, _)| *d == self.key).map(|(_, _, x)| x.to_string()).unwrap_or(self.key.clone())
        } else {
            self.key.to_ascii_lowercase()
        };
        let mut v = self.mods(["CTRL", "ALT", "SHIFT", "LOGO"]);
        v.push(key);
        v.join("+")
    }
}

pub type OnHotkey = Arc<dyn Fn(bool /* pressed */) + Send + Sync>;

pub trait HotkeyBackend: Send {
    fn bind(&mut self, accel: &Accel, on_event: OnHotkey) -> Result<(), String>;
    fn unbind(&mut self);
    fn name(&self) -> &'static str;
    /// Opens the desktop's own dialog for choosing the key (Wayland portal only).
    fn configure(&mut self) -> Result<(), String> {
        Err("the key is set in Kılavuz on this system".into())
    }
}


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

/// Binds `hotkey` (or the default, if it doesn't parse) and reports the outcome.
/// Key auto-repeat is collapsed: `on_event` only sees changes.
pub fn install_with(backend: &mut dyn HotkeyBackend, hotkey: &str, on_event: OnHotkey) -> HotkeyStatus {
    let (accel, mut error) = match parse_accelerator(hotkey) {
        Ok(a) => (a, None),
        Err(e) => (parse_accelerator(DEFAULT_HOTKEY).expect("default parses"), Some(e)),
    };
    // (down, when it went down): collapses key auto-repeat, tolerates a missing release.
    let last = Mutex::new((false, std::time::Instant::now()));
    let dedup: OnHotkey = Arc::new(move |pressed| {
        let mut l = last.lock().unwrap();
        let repress = pressed && l.0 && l.1.elapsed() >= REPRESS_AFTER;
        if l.0 != pressed || repress {
            *l = (pressed, std::time::Instant::now());
            drop(l);
            on_event(pressed);
        }
    });
    backend.unbind();
    let active = match backend.bind(&accel, dedup) {
        Ok(()) => true,
        Err(e) => {
            error = Some(e);
            false
        }
    };
    HotkeyStatus { active, backend: backend.name(), accel: accel.display(), error }
}

/// Managed by Tauri: the bound backend and whether the tray paused it.
pub struct HotkeyManager {
    backend: Box<dyn HotkeyBackend>,
    paused: bool,
}

/// On a Linux Wayland session: KDE's own shortcut service on Plasma (no dialog, the key is set
/// in Kılavuz), otherwise the XDG portal. Everywhere else the plugin.
pub fn choose_backend(app: &AppHandle) -> Box<dyn HotkeyBackend> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if kde::available() {
            return Box::new(kde::KdeBackend::new(app.clone()));
        }
        return Box::new(portal::PortalBackend::new(app.clone()));
    }
    Box::new(plugin::PluginBackend::new(app.clone()))
}

pub fn init(app: &AppHandle) {
    app.manage(Mutex::new(HotkeyManager { backend: choose_backend(app), paused: false }));
}

/// Records and broadcasts a status (also used by the portal when it learns more later).
pub fn report(app: &AppHandle, status: HotkeyStatus) {
    if let Some(st) = app.try_state::<Mutex<AppState>>() {
        st.lock().unwrap().hotkey = status.clone();
    }
    emit(app, UiEvent::Hotkey(status));
}

/// (Re)binds from the settings: pressed → Press, released → Release (ignored in Toggle mode).
pub fn install(app: &AppHandle, settings: &Settings) -> HotkeyStatus {
    let toggle = settings.talk_mode == TalkModePref::Toggle;
    let handle = app.clone();
    let on_event: OnHotkey = Arc::new(move |pressed| {
        if !pressed && toggle {
            return;
        }
        if let Some(st) = handle.try_state::<Mutex<AppState>>() {
            st.lock().unwrap().input(if pressed { Input::Press } else { Input::Release });
        }
    });
    let mgr = app.state::<Mutex<HotkeyManager>>();
    let mut mgr = mgr.lock().unwrap();
    let status = if mgr.paused {
        HotkeyStatus::inactive(&settings.hotkey)
    } else {
        install_with(mgr.backend.as_mut(), &settings.hotkey, on_event)
    };
    drop(mgr);
    report(app, status.clone());
    status
}

/// Settings "Change in system settings": the desktop's own key dialog.
pub fn configure(app: &AppHandle) -> Result<(), String> {
    app.state::<Mutex<HotkeyManager>>().lock().unwrap().backend.configure()
}

/// On exit: frees the key, so KDE does not keep catching it while Kılavuz is closed.
pub fn shutdown(app: &AppHandle) {
    if let Some(mgr) = app.try_state::<Mutex<HotkeyManager>>() {
        mgr.lock().unwrap().backend.unbind();
    }
}

/// Tray "Pause hotkey".
pub fn set_paused(app: &AppHandle, paused: bool) {
    {
        let mgr = app.state::<Mutex<HotkeyManager>>();
        let mut mgr = mgr.lock().unwrap();
        mgr.paused = paused;
        if paused {
            mgr.backend.unbind();
        }
    }
    let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
    install(app, &settings);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn parse_accelerator_variants() {
        let a = parse_accelerator("Ctrl+Shift+G").unwrap();
        assert!(a.ctrl && a.shift && !a.alt && !a.meta);
        assert_eq!(a.key, "G");
        assert_eq!(parse_accelerator("control + alt + f5").unwrap().key, "F5");
        assert!(parse_accelerator("Win+Space").unwrap().meta);
    }

    #[test]
    fn parse_accelerator_rejects() {
        assert!(parse_accelerator("G").is_err());
        assert!(parse_accelerator("Ctrl+Shift").is_err());
        assert!(parse_accelerator("Ctrl+G+H").is_err());
        assert!(parse_accelerator("F13").is_ok());
        assert!(parse_accelerator("").is_err());
        assert!(parse_accelerator("Ctrl+Bogus").is_err());
    }

    #[test]
    fn accel_formats() {
        let a = parse_accelerator("ctrl+shift+g").unwrap();
        assert_eq!(a.display(), "Ctrl+Shift+G");
        assert_eq!(a.to_portal_trigger(), "CTRL+SHIFT+g");
        assert_eq!(a.to_plugin_string(), "CONTROL+SHIFT+KeyG");
        assert_eq!(parse_accelerator("Alt+F5").unwrap().to_plugin_string(), "ALT+F5");
        assert_eq!(parse_accelerator("Ctrl+7").unwrap().to_plugin_string(), "CONTROL+Digit7");
        assert_eq!(parse_accelerator("Super+Space").unwrap().to_portal_trigger(), "LOGO+space");
    }

    struct FakeBackend {
        fail: bool,
        bound: Vec<String>,
    }
    impl HotkeyBackend for FakeBackend {
        fn bind(&mut self, accel: &Accel, _: Arc<dyn Fn(bool) + Send + Sync>) -> Result<(), String> {
            self.bound.push(accel.display());
            if self.fail { Err("denied".into()) } else { Ok(()) }
        }
        fn unbind(&mut self) {}
        fn name(&self) -> &'static str {
            "fake"
        }
    }

    #[test]
    fn repeated_press_events_are_collapsed() {
        struct Capture(std::sync::Mutex<Option<OnHotkey>>);
        impl HotkeyBackend for &Capture {
            fn bind(&mut self, _: &Accel, cb: OnHotkey) -> Result<(), String> {
                *self.0.lock().unwrap() = Some(cb);
                Ok(())
            }
            fn unbind(&mut self) {}
            fn name(&self) -> &'static str {
                "cap"
            }
        }
        let cap = Capture(Default::default());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = seen.clone();
        install_with(&mut &cap, "Ctrl+Shift+G", Arc::new(move |p| s2.lock().unwrap().push(p)));
        let cb = cap.0.lock().unwrap().clone().unwrap();
        for p in [true, true, true, false, false, true] {
            cb(p);
        }
        assert_eq!(*seen.lock().unwrap(), vec![true, false, true]);
    }

    #[test]
    fn press_without_release_still_works_later() {
        // Some portals send Activated but never Deactivated: a later press must still get through.
        struct Capture(std::sync::Mutex<Option<OnHotkey>>);
        impl HotkeyBackend for &Capture {
            fn bind(&mut self, _: &Accel, cb: OnHotkey) -> Result<(), String> {
                *self.0.lock().unwrap() = Some(cb);
                Ok(())
            }
            fn unbind(&mut self) {}
            fn name(&self) -> &'static str {
                "cap"
            }
        }
        let cap = Capture(Default::default());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = seen.clone();
        install_with(&mut &cap, "Ctrl+Shift+G", Arc::new(move |p| s2.lock().unwrap().push(p)));
        let cb = cap.0.lock().unwrap().clone().unwrap();
        cb(true);
        std::thread::sleep(REPRESS_AFTER + std::time::Duration::from_millis(50));
        cb(true);
        assert_eq!(*seen.lock().unwrap(), vec![true, true]);
    }

    #[test]
    fn backend_error_reported_as_status() {
        let mut b = FakeBackend { fail: true, bound: vec![] };
        let st = install_with(&mut b, "Ctrl+Shift+G", Arc::new(|_| {}));
        assert_eq!(st, HotkeyStatus { active: false, backend: "fake", accel: "Ctrl+Shift+G".into(), error: Some("denied".into()) });
    }

    #[test]
    fn invalid_saved_hotkey_falls_back_to_default() {
        let mut b = FakeBackend { fail: false, bound: vec![] };
        let st = install_with(&mut b, "Shift", Arc::new(|_| {}));
        assert_eq!(b.bound, vec!["Ctrl+Shift+G"]);
        assert!(st.active);
        assert_eq!(st.accel, "Ctrl+Shift+G");
        assert!(st.error.unwrap().contains("Shift"));
    }
}
