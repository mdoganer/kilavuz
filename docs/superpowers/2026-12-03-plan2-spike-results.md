# Plan 2 spike results (Task 1)

Machine: CachyOS, KDE Plasma 6.8.3 (KWin 6.8.3), Wayland session, 1920×1200 at scale 1.
Tauri 2.13, ashpd 0.14, xdg-desktop-portal GlobalShortcuts version 2.

## Tray
The tray icon (libayatana-appindicator) shows in the KDE system tray, and Quit exits.
libayatana prints a deprecation warning on start; it is harmless.

## Global shortcut portal (decides Task 4)
- **Without a registered app id:** KDE files the shortcut under whatever app id it derives from the process tree.
  Started from a VS Code terminal, it was filed under `com.microsoft.VSCode` (in `~/.config/kglobalshortcutsrc`: `talk=none,Ctrl+Shift+G,Talk to Kılavuz`).
  The approval dialog went unanswered, so the shortcut was saved with no key. Later runs returned at once with an empty trigger.
- **`register_host_app("app.kilavuz.desktop")`:** this fails with "App info not found" unless `~/.local/share/applications/app.kilavuz.desktop.desktop` exists **and its `Exec=` points at an existing program**. GIO drops desktop files whose binary is not found.
  With a valid Exec it registers, KDE shows the approval dialog, and the bind returns `[("talk", "Ctrl+Shift+G")]` once the user approves (4.5 s, the user's click).
- Activated/Deactivated delivery was **not verified**: the user stopped the shortcut test before a run with key presses.
- Decision for Task 4:
  - register the host app before creating the session;
  - the installed package (and a first-run step for dev builds) must provide the desktop file with a real `Exec=`;
  - the trigger string comes from the bind result;
  - the tray menu and the main window's Talk button stay as triggers that do not depend on the portal;
  - the hotkey status reports "not confirmed" until the first Activated arrives.

## Popup window (decides Task 7)
The test popup was 360×120, undecorated, transparent, always_on_top, skip_taskbar, focusable(false), and placed bottom-right. Actual geometry was read back from KWin through a KWin script, not a screenshot.

| | native Wayland (GTK) | XWayland (`GDK_BACKEND=x11`) |
|---|---|---|
| `primary_monitor()` | `None` | the monitor |
| position honoured | no (centred, 780,522) | yes (1536,1016) |
| keep above | no | yes |
| skip taskbar | no | yes |
| steals focus | **yes** | no |
| above an active fullscreen window | — | no (KWin puts the active fullscreen window above keep-above windows) |

`tauri-plugin-notification` works on both backends (`show()` → Ok; Plasma displays it).

Decision for Task 7:
- on a Linux Wayland session where XWayland is available (`DISPLAY` set), the app sets `GDK_BACKEND=x11` before Tauri starts, and the popup is used everywhere;
- without XWayland, fall back to a desktop notification;
- use `current_monitor()` or the first available monitor, never only `primary_monitor()`;
- over an exclusive fullscreen game the popup is hidden on KDE; the spoken answer still plays. Borderless-windowed games show it.
