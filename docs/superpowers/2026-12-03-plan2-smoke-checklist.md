# Plan 2 smoke checklist (desktop app shell)

Machine: CachyOS, KDE Plasma 6.8.3, Wayland, 1920×1200. Build: `feat/kilavuz-app`, debug, `target/debug/kilavuz`.
"Auto" items were checked without a person at the keyboard (logs, D-Bus, a KWin script that reads geometry). The other items need someone at the keyboard and are **pending** until run.

| # | Check | Result |
|---|---|---|
| 1 | Fresh start, no settings → window opens; models banner when models are missing; Download works | pending (window opens on a normal start: auto) |
| 2 | Hold-to-talk with the hotkey over a fullscreen window: tray colours, beeps, spoken answer, popup | pending. The user stopped the hotkey test; portal approval was checked in the Task 1 spike |
| 3 | Toggle mode, including a fast double press | pending. The 300 ms guard is covered by `toggle_press_within_300ms_is_ignored` |
| 4 | Change the model and the game during a question; the next answer uses them; no freeze | pending. Covered by `rebuild_waits_for_idle` and `harness_change_does_not_rebuild` |
| 5 | Change the microphone while idle; the next question works | pending |
| 6 | Türkçe screen language: window, tray menu header, popup, spoken errors | pending. Locale keys checked by `locales_have_identical_keys` and `every_ui_key_exists` |
| 7 | Second launch focuses the first; close hides to the tray; Quit leaves no `claude` process | auto: a second launch exits 0 and the first keeps running; after the app exits, `pgrep -f "claude -p --input"` finds none of its processes. Close-to-tray: pending |
| 8 | Start with the computer → after logging out and in, it runs hidden in the tray | pending |
| 9 | Deny the shortcut in the KDE dialog → banner shown, Talk button still works | pending. Spike: an unanswered dialog left the shortcut with no key, which the app reports as "no key assigned" |

Findings while checking:
- The Linux tray (appindicator) has no tooltip, so the status line is the first, greyed-out tray menu item (checked over D-Bus: `Kılavuz: Ready · Ctrl+Shift+G`).
- On native Wayland, `primary_monitor()` is `None`; the popup uses the monitor under the cursor.
