//! Wayland: the XDG GlobalShortcuts portal (KDE, GNOME 48+).
//!
//! KDE files a shortcut under the app id the portal derives for the process. Unregistered
//! processes get their parent's id (e.g. a terminal's), so the app registers
//! `app.kilavuz.desktop` first. That needs a desktop file whose `Exec` exists (spike, Plan 2 Task 1).

use super::{report, Accel, HotkeyBackend, HotkeyStatus, OnHotkey};
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, ConfigureShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::CreateSessionOptions;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tokio::sync::{mpsc, OnceCell};

pub const APP_ID: &str = "app.kilavuz.desktop";
const SHORTCUT_ID: &str = "talk";
/// Shown when the desktop holds the shortcut but no key is set for it.
pub const NO_KEY: &str = "no key assigned in system settings";

enum Cmd {
    /// Open the desktop's own dialog for choosing the key.
    Configure,
}

/// The status for the key the desktop reports (`""` or `"none"`: no key set).
pub fn portal_status(accel: &Accel, trigger: &str) -> HotkeyStatus {
    let t = trigger.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("none") {
        HotkeyStatus { active: false, backend: "portal", accel: accel.display(), error: Some(NO_KEY.into()) }
    } else {
        HotkeyStatus { active: true, backend: "portal", accel: t.to_string(), error: None }
    }
}

static REGISTERED: OnceCell<Result<(), String>> = OnceCell::const_new();

pub struct PortalBackend {
    app: AppHandle,
    /// To the running session; dropping it ends the session.
    cmds: Option<mpsc::UnboundedSender<Cmd>>,
}

impl PortalBackend {
    pub fn new(app: AppHandle) -> PortalBackend {
        PortalBackend { app, cmds: None }
    }
}

impl HotkeyBackend for PortalBackend {
    /// Returns at once; approval and failures arrive later as `hotkey` events.
    fn bind(&mut self, accel: &Accel, on_event: OnHotkey) -> Result<(), String> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.cmds = Some(tx);
        let (app, accel) = (self.app.clone(), accel.clone());
        tauri::async_runtime::spawn(async move {
            if let Err(e) = run(&app, &accel, on_event, rx).await {
                report(&app, HotkeyStatus { active: false, backend: "portal", accel: accel.display(), error: Some(e) });
            }
        });
        Ok(())
    }

    fn unbind(&mut self) {
        self.cmds = None;
    }

    fn configure(&mut self) -> Result<(), String> {
        let cmds = self.cmds.as_ref().ok_or("the hotkey is paused")?;
        cmds.send(Cmd::Configure).map_err(|_| "the shortcut session has ended".to_string())
    }

    fn name(&self) -> &'static str {
        "portal"
    }
}

async fn run(app: &AppHandle, accel: &Accel, on_event: OnHotkey, mut cmds: mpsc::UnboundedReceiver<Cmd>) -> Result<(), String> {
    let registered = REGISTERED
        .get_or_init(|| async {
            ensure_desktop_entry().map_err(|e| format!("desktop entry: {e}"))?;
            ashpd::register_host_app(APP_ID.try_into().map_err(|e| format!("{e:?}"))?).await.map_err(|e| e.to_string())
        })
        .await;
    if let Err(e) = registered {
        // Still usable: KDE files the shortcut under a derived app id.
        eprintln!("kilavuz: portal app registration failed: {e}");
    }
    let err = |e: ashpd::Error| e.to_string();
    let gs = GlobalShortcuts::new().await.map_err(err)?;
    let session = gs.create_session(CreateSessionOptions::default()).await.map_err(err)?;
    let shortcut = NewShortcut::new(SHORTCUT_ID, "Talk to Kılavuz").preferred_trigger(accel.to_portal_trigger().as_str());
    let bound = gs.bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default()).await.map_err(err)?.response().map_err(err)?;
    // The desktop keeps the key the user chose there; a preferred trigger only counts the first time.
    let trigger = bound.shortcuts().iter().find(|s| s.id() == SHORTCUT_ID).map(|s| s.trigger_description().to_string()).unwrap_or_default();
    report(app, portal_status(accel, &trigger));
    let mut act = gs.receive_activated().await.map_err(err)?;
    let mut deact = gs.receive_deactivated().await.map_err(err)?;
    let mut changed = gs.receive_shortcuts_changed().await.map_err(err)?;
    loop {
        tokio::select! {
            Some(a) = act.next() => if a.shortcut_id() == SHORTCUT_ID { on_event(true) },
            Some(d) = deact.next() => if d.shortcut_id() == SHORTCUT_ID { on_event(false) },
            Some(c) = changed.next() => {
                if let Some(s) = c.shortcuts().iter().find(|s| s.id() == SHORTCUT_ID) {
                    report(app, portal_status(accel, s.trigger_description()));
                }
            }
            cmd = cmds.recv() => match cmd {
                Some(Cmd::Configure) => {
                    if let Err(e) = gs.configure_shortcuts(&session, None, ConfigureShortcutsOptions::default()).await {
                        report(app, HotkeyStatus { active: false, backend: "portal", accel: accel.display(), error: Some(format!("could not open system settings: {e}")) });
                    }
                }
                None => break,
            },
            else => break,
        }
    }
    let _ = session.close().await;
    Ok(())
}

/// The portal needs `<APP_ID>.desktop` with an `Exec` that exists. Packages install one into
/// /usr/share/applications; otherwise (dev builds, AppImage) write it for the current binary.
fn ensure_desktop_entry() -> std::io::Result<()> {
    let name = format!("{APP_ID}.desktop");
    let system = ["/usr/share/applications", "/usr/local/share/applications"].iter().any(|d| Path::new(d).join(&name).exists());
    if system {
        return Ok(());
    }
    let dir = dirs_data_home().join("applications");
    let exe = std::env::current_exe()?;
    let path = dir.join(&name);
    let want = desktop_entry(&exe);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(want.as_str()) {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, want)?;
    }
    Ok(())
}

fn dirs_data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
}

fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Kılavuz\nComment=Voice assistant for games\nExec={}\nIcon=audio-input-microphone\nCategories=Utility;\nNoDisplay=true\n",
        exe.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigned_key_is_active() {
        let a = crate::hotkey::parse_accelerator("Ctrl+Shift+8").unwrap();
        assert_eq!(portal_status(&a, "Ctrl+Shift+G"), HotkeyStatus { active: true, backend: "portal", accel: "Ctrl+Shift+G".into(), error: None });
    }

    #[test]
    fn no_key_asks_to_set_one() {
        let a = crate::hotkey::parse_accelerator("Ctrl+Shift+8").unwrap();
        for none in ["", "none", "  "] {
            let st = portal_status(&a, none);
            assert!(!st.active);
            assert_eq!(st.error.as_deref(), Some(NO_KEY));
        }
    }
}
