//! KDE Plasma: registers the hotkey with KDE's own shortcut service (kglobalaccel) over D-Bus,
//! as KDE's own apps do. Unlike the portal it needs no confirmation dialog, and the key chosen
//! in Kılavuz is the key KDE uses.

use super::{report, Accel, HotkeyBackend, HotkeyStatus, OnHotkey};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

const COMPONENT: &str = "kilavuz";
const ACTION: &str = "talk";
/// kglobalaccel `setShortcutKeys` flags: SetPresent | NoAutoloading (use these keys, not saved ones).
const SET_FLAGS: u32 = 2 | 4;
pub const KEY_TAKEN: &str = "this key is already used by another shortcut";

/// The Qt key code (modifiers | key) KDE stores for `accel`.
pub fn qt_key(accel: &Accel) -> i32 {
    let key: i32 = match accel.key.as_str() {
        "Space" => 0x20,
        "Tab" => 0x0100_0001,
        "Pause" => 0x0100_0008,
        "Insert" => 0x0100_0006,
        "Delete" => 0x0100_0007,
        "Home" => 0x0100_0010,
        "End" => 0x0100_0011,
        "PageUp" => 0x0100_0016,
        "PageDown" => 0x0100_0017,
        k if k.len() > 1 => 0x0100_0030 + k[1..].parse::<i32>().unwrap_or(1) - 1, // F1–F24
        k => k.chars().next().map_or(0, |c| c as i32),                               // A–Z, 0–9
    };
    let mods = [(accel.shift, 0x0200_0000), (accel.ctrl, 0x0400_0000), (accel.alt, 0x0800_0000), (accel.meta, 0x1000_0000)];
    mods.iter().filter(|(on, _)| *on).fold(key, |k, (_, m)| k | m)
}

/// Whether kglobalaccel's answer holds a key (an empty answer: the key was refused).
pub fn has_key(reply: &[(Vec<i32>,)]) -> bool {
    reply.iter().any(|(k,)| k.iter().any(|&c| c != 0))
}

fn action_id() -> Vec<&'static str> {
    vec![COMPONENT, ACTION, "Kılavuz", "Talk to Kılavuz"]
}

async fn kglobalaccel(conn: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(conn, "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel").await
}

/// Whether KDE's shortcut service answers on this session bus.
pub fn available() -> bool {
    blocking(async {
        let conn = zbus::Connection::session().await?;
        let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
        Ok::<_, zbus::Error>(dbus.name_has_owner("org.kde.kglobalaccel".try_into()?).await?)
    })
    .and_then(|r| r.ok())
    .unwrap_or(false)
}

/// Runs `fut` to the end on its own thread (callers may be on the main thread or inside the
/// async runtime); `None` if it takes over 5 seconds.
fn blocking<T: Send + 'static>(fut: impl std::future::Future<Output = T> + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(tauri::async_runtime::block_on(fut));
    });
    rx.recv_timeout(std::time::Duration::from_secs(5)).ok()
}

pub struct KdeBackend {
    app: AppHandle,
    /// Where presses go; `None` while unbound. Shared with the signal listener.
    on_event: Arc<Mutex<Option<OnHotkey>>>,
    listening: bool,
}

impl KdeBackend {
    pub fn new(app: AppHandle) -> KdeBackend {
        KdeBackend { app, on_event: Arc::new(Mutex::new(None)), listening: false }
    }
}

impl HotkeyBackend for KdeBackend {
    fn bind(&mut self, accel: &Accel, on_event: OnHotkey) -> Result<(), String> {
        let code = qt_key(accel);
        let registered = blocking(async move {
            let conn = zbus::Connection::session().await?;
            let kga = kglobalaccel(&conn).await?;
            kga.call::<_, _, ()>("doRegister", &(action_id(),)).await?;
            let keys: Vec<(Vec<i32>,)> = vec![(vec![code, 0, 0, 0],)];
            let got: Vec<(Vec<i32>,)> = kga.call("setShortcutKeys", &(action_id(), keys, SET_FLAGS)).await?;
            let path: zbus::OwnedObjectPath = kga.call("getComponent", &(COMPONENT,)).await?;
            Ok::<_, zbus::Error>((has_key(&got), conn, path))
        })
        .ok_or("KDE's shortcut service did not answer")?
        .map_err(|e| e.to_string())?;
        let (ok, conn, path) = registered;
        if !ok {
            return Err(KEY_TAKEN.into());
        }
        *self.on_event.lock().unwrap() = Some(on_event);
        if !self.listening {
            self.listening = true;
            let (app, slot) = (self.app.clone(), self.on_event.clone());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = listen(conn, path, slot).await {
                    report(&app, HotkeyStatus { active: false, backend: "kde", accel: String::new(), error: Some(e.to_string()) });
                }
            });
        }
        Ok(())
    }

    fn unbind(&mut self) {
        if self.on_event.lock().unwrap().take().is_some() {
            // Frees the key for other apps while paused; the next bind sets it again.
            blocking(async {
                let conn = zbus::Connection::session().await?;
                kglobalaccel(&conn).await?.call::<_, _, ()>("setInactive", &(action_id(),)).await
            });
        }
    }

    fn name(&self) -> &'static str {
        "kde"
    }
}

/// Passes presses and releases of our action to whatever is bound at the time.
async fn listen(conn: zbus::Connection, path: zbus::OwnedObjectPath, slot: Arc<Mutex<Option<OnHotkey>>>) -> zbus::Result<()> {
    use futures_util::StreamExt;
    let comp = zbus::Proxy::new(&conn, "org.kde.kglobalaccel", path, "org.kde.kglobalaccel.Component").await?;
    let mut down = comp.receive_signal("globalShortcutPressed").await?;
    let mut up = comp.receive_signal("globalShortcutReleased").await?;
    loop {
        let (msg, pressed) = tokio::select! {
            Some(m) = down.next() => (m, true),
            Some(m) = up.next() => (m, false),
            else => return Ok(()),
        };
        let Ok((_, action, _)) = msg.body().deserialize::<(String, String, i64)>() else { continue };
        if action == ACTION {
            let cb = slot.lock().unwrap().clone();
            if let Some(cb) = cb {
                cb(pressed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::parse_accelerator;

    #[test]
    fn qt_codes_for_letters_digits_and_named_keys() {
        assert_eq!(qt_key(&parse_accelerator("Ctrl+Shift+G").unwrap()), 0x0400_0000 | 0x0200_0000 | 0x47);
        assert_eq!(qt_key(&parse_accelerator("Ctrl+Shift+8").unwrap()), 0x0400_0000 | 0x0200_0000 | 0x38);
        assert_eq!(qt_key(&parse_accelerator("Alt+F5").unwrap()), 0x0800_0000 | 0x0100_0034);
        assert_eq!(qt_key(&parse_accelerator("Win+Space").unwrap()), 0x1000_0000 | 0x20);
        assert_eq!(qt_key(&parse_accelerator("Ctrl+PageDown").unwrap()), 0x0400_0000 | 0x0100_0017);
        assert_eq!(qt_key(&parse_accelerator("F13").unwrap()), 0x0100_003c);
    }

    #[test]
    fn refused_key_is_an_empty_reply() {
        assert!(has_key(&[(vec![0x0600_0047, 0, 0, 0],)]));
        assert!(!has_key(&[]));
        assert!(!has_key(&[(vec![0, 0, 0, 0],)]));
    }
}
