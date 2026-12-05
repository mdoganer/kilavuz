# Game Assistant

A background voice assistant for games. Press a hotkey and ask a question out loud. It takes one
screenshot, transcribes your question on this machine, sends both to **Claude Code** (your
subscription, no API key), and reads the answer aloud.

Nothing runs between questions: no screen streaming and no per-minute cost.

## Anti-cheat safety
It runs as a separate user process. It never injects into the game, reads game memory, adds an
overlay, or sends input. Screenshots come from the KDE compositor (Spectacle), the same way
OBS or Discord capture the screen. Check each game's rules on outside help in competitive play.

## Setup
```sh
uv sync
uv run python -m piper.download_voices --download-dir models en_US-lessac-medium
.venv/bin/game-assistant install      # systemd user service, starts with your desktop
```
Then bind the hotkey: **System Settings → Keyboard → Shortcuts → Add New → Application →
"Game Assistant: Talk"**, and pick a key.

## Use
- **Hotkey**: beep, then ask. It sends when you stop talking, or when you press the key again.
  Press the key while it is talking to cut it off.
- `game-assistant game "Elden Ring"`: tell it which game you're playing.
- `game-assistant ask "what does this item do?"`: ask by typing instead of speaking.
- `game-assistant reset | stop | status`
- Logs: `journalctl --user -u game-assistant -f`

## Config
`~/.config/game-assistant/config.toml`. Settings include the model (`haiku` / `sonnet` / `opus`),
follow-up memory, whisper model/language, voice, and capture mode. `backend = "command"` runs
another harness CLI instead: `command_template = ["some-cli", "-p", "@{image} {prompt}"]`.
Run `systemctl --user restart game-assistant` after editing.

## Pipeline
hotkey → `toggle` over a Unix socket → Spectacle screenshot + mic recording (stops on silence)
→ faster-whisper (local) → one persistent `claude -p --input-format stream-json` session
(no tools, no MCP, no saved history) → Piper TTS (local) + desktop notification.

## Kılavuz Rust core (in progress)

The cross-platform rewrite lives in `crates/kilavuz-core` (design: `docs/superpowers/specs/2026-12-03-desktop-app-design.md`).
Until the desktop app exists, `kilavuz-cli` runs the whole loop from a terminal:

```sh
cargo build --release
./target/release/kilavuz-cli doctor          # microphones, models, Claude Code status
./target/release/kilavuz-cli models          # download speech models (~530 MB, checksummed)
./target/release/kilavuz-cli say "Merhaba!"  # Turkish or English voice, picked automatically
./target/release/kilavuz-cli listen          # record one question and print it
./target/release/kilavuz-cli ask "Ekranda ne var?"   # typed question about the screen
./target/release/kilavuz-cli run             # Enter = talk / send / stop, q = quit
```

AI: install the tool you want, then connect it in the app (first run shows a "Connect an AI" screen; later, Providers in settings): Claude Code (https://code.claude.com/docs/en/setup), Antigravity CLI (https://antigravity.google/download) or OpenCode (https://opencode.ai/docs/). Gemini CLI is no longer available to individual accounts. The model chip in the app picks which one answers (`"harness"` in the settings file).

Settings: `~/.config/kilavuz/settings.json` (Linux) or `%APPDATA%\kilavuz\config\settings.json` (Windows).
Tests: `cargo test --workspace`; with models downloaded, `cargo test --workspace -- --include-ignored`.

## Kılavuz desktop app (in progress)

`crates/kilavuz-app` (Tauri 2) with the web UI in `ui/`: a tray icon that changes colour by state, a global hotkey (default Ctrl+Shift+G; hold to talk, or toggle), a main window with a simple settings view in Turkish and English, and an answer popup.

```sh
cd ui
npm install
npm run tauri dev        # development build with live reload
```

On Linux the tray needs `libayatana-appindicator` (Arch: `sudo pacman -S libayatana-appindicator`; Debian/Ubuntu: `sudo apt install libayatana-appindicator3-1`).

Linux Wayland notes:
- The hotkey uses the desktop's GlobalShortcuts portal. On first start KDE asks you to approve the shortcut. To find the app, the portal needs `~/.local/share/applications/app.kilavuz.desktop.desktop`, which Kılavuz writes itself.
- With XWayland available, Kılavuz runs its windows under X11 (`GDK_BACKEND=x11`), so the popup can sit in a corner without taking focus. Set `GDK_BACKEND` yourself to override this.
