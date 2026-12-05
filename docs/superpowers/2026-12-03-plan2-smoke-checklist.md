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

## Providers (connect an AI from the app)

Design: `docs/superpowers/specs/2026-12-05-provider-connect-design.md`. Use a fresh profile: move `~/.config/kilavuz/settings.json` aside first. Each item is run by a person, once on Linux and once on Windows. Nothing here has been run yet.

| # | Check | Linux | Windows |
|---|---|---|---|
| P1 | Fresh profile → the Connect screen appears (after the speech-model download) | to be run by the owner | to be run by the owner |
| P2 | Claude: Sign in → the browser opens → back in the app the card shows Signed in → Test → ✓ | to be run by the owner | to be run by the owner |
| P3 | Antigravity: Sign in → URL shown → sign in in the browser → paste the code in the box → Signed in → Test → ✓ | to be run by the owner | to be run by the owner |
| P4 | OpenCode: Test with free models → ✓ (a "Free usage limit reached" answer is a quota note, not a failure). Then Connect a provider → a terminal opens → after closing it, new models appear | to be run by the owner | to be run by the owner |
| P5 | After connecting, the main view appears | to be run by the owner | to be run by the owner |
| P6 | Cancel each sign-in halfway → no `claude` or `agy` process is left (`pgrep -a claude; pgrep -a agy`) | to be run by the owner | to be run by the owner |
| P7 | Quit the app during a sign-in → no `claude` or `agy` process is left | to be run by the owner | to be run by the owner |
| P8 | Existing install (settings without `connected`) → the Connect screen shows once, and the already signed-in provider shows Test | to be run by the owner | to be run by the owner |
| P9 | Antigravity on a signed-out account (see `docs/superpowers/2026-12-05-agy-login-notes.md`): the URL appears; pasting the code completes sign-in; a wrong code shows a failure; the 60 s countdown ends in Try again | ✓ 2026-12-05: URL and paste box appear, a real code signs in (after the pseudo-terminal fix, 77a9c7a). Wrong code and countdown not tried in the app | to be run by the owner |

P9 needed `agy` on a pseudo-terminal: with a pipe for stdin it refuses to sign in. Also open for Windows: the `claude`/`agy`/`opencode` program names (`.exe`/`.cmd`), and that `claude auth login` opens the browser from a windowless process.
