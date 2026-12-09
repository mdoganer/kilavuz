# Kılavuz

[![Kılavuz: a voice assistant for your PC games](.github/images/kilavuz-banner.jpg)](https://kilavuz.netlify.app/)

**Website: [kilavuz.netlify.app](https://kilavuz.netlify.app/)**

A voice assistant for games. Press a hotkey and ask a question out loud. Kılavuz takes one
screenshot, transcribes your question on your computer, sends both to an AI CLI you already use
(Claude Code, Antigravity or OpenCode, on your own subscription, no API key), and reads the
answer aloud in Turkish or English.

Nothing runs between questions: no screen streaming and no per-minute cost.

<p align="center">
  <img src=".github/images/demo-loop.gif" alt="The Kılavuz window going from Hold to talk to Listening, Thinking and then reading the answer aloud" width="440">
</p>

## Install

Download the latest version from the [Releases](../../releases/latest) page.

### Windows
1. Download the `-setup.exe` installer (or the `.msi`).
2. Run it. If Windows SmartScreen warns about an unknown publisher, choose
   **More info → Run anyway**.
3. Start **Kılavuz** from the Start menu. It runs in the system tray.

### Linux
Pick the package for your distribution:

- **Debian / Ubuntu and derivatives** (`.deb`):
  ```sh
  sudo apt install ./Kilavuz_*_amd64.deb
  ```
- **Fedora / openSUSE and derivatives** (`.rpm`):
  ```sh
  sudo dnf install ./Kilavuz-*.x86_64.rpm
  ```
- **Any distribution** (`.AppImage`):
  ```sh
  chmod +x Kilavuz_*_amd64.AppImage
  ./Kilavuz_*_amd64.AppImage
  ```

The tray icon needs the AppIndicator library. Most desktops already have it. If the icon doesn't
appear, install `libayatana-appindicator` (on Debian/Ubuntu the package is
`libayatana-appindicator3-1`).

### Connect an AI
Kılavuz uses an AI CLI signed in to your own subscription. You need at least one. If a tool
isn't installed, its card on the **Connect an AI** screen has an **Install** button that runs
the tool's official installer for your user account (no admin rights needed). On Linux this
needs `bash` and `curl`. On Windows it needs only PowerShell, which Windows includes. You can
also install a tool yourself:

- [Claude Code](https://code.claude.com/docs/en/setup)
- [Antigravity CLI](https://antigravity.google/download)
- [OpenCode](https://opencode.ai/docs/)

On first start Kılavuz shows a **Connect an AI** screen to sign in and run a test question. It
then downloads its speech models (about 530 MB, one time only). You can add or switch providers
later under **Settings → Providers**.

## Use
- **Hotkey**: Ctrl+Shift+G by default. Hold it and ask, or change it to press-to-toggle in
  settings. Press it while Kılavuz is speaking to cut it off.
- **Tray icon**: its colour shows the state: idle, listening, thinking, speaking or error.
- **Answer popup**: the answer appears in a small window in a screen corner, or as a
  notification.
- **Model chip**: picks which connected provider answers.
- **History**: your questions and answers are kept as text only (no screenshots), on your
  computer.
- **Usage**: settings shows usage and limits for each provider.

Settings are stored in:
- Windows: `%APPDATA%\kilavuz\config\settings.json`
- Linux: `~/.config/kilavuz/settings.json`

### Linux notes
- On Wayland the desktop asks you to approve the global shortcut the first time.
- If the popup steals focus or appears in the wrong place on Wayland, start Kılavuz with
  `GDK_BACKEND=x11` (this needs XWayland).

## Privacy and anti-cheat safety
- Speech-to-text (Whisper) and text-to-speech (Piper) run on your computer. Only the screenshot
  and the text of your question go to the AI provider you chose.
- Screenshots stay in memory and are never saved to disk.
- Kılavuz is a separate program. It never injects into the game, reads game memory, draws over
  the game or sends input. It captures the screen the same way streaming and chat apps do.
  Check each game's rules about outside help in competitive play.

## How it works
hotkey → screenshot + microphone recording that stops when you stop talking → speech-to-text →
the AI CLI, in one persistent session → text-to-speech + answer popup.

<p align="center">
  <img src=".github/images/how-it-works.gif" alt="The four steps: press the hotkey, ask out loud, Kılavuz sends the screenshot to your AI, Kılavuz reads the answer aloud" width="900">
</p>

<sub>Game scene: [Veloren](https://veloren.net) 0.17, screenshot from
[Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Veloren-0.17-screenshot-sunset.jpg), CC0.</sub>

## Build from source

Requirements: Rust (the version is pinned in `rust-toolchain.toml`) and Node.js. On Linux you also
need the development packages for ALSA, XCB, XRandR, D-Bus, PipeWire, GBM, EGL and Wayland, plus
`clang` and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
cd ui
npm install
npm run tauri dev        # development build with live reload
npm run tauri build      # installers in target/release/bundle/
```

### Terminal front end
`kilavuz-cli` runs the whole loop without the desktop app:

```sh
cargo build --release
./target/release/kilavuz-cli doctor                # microphones, models, AI CLI status
./target/release/kilavuz-cli models                # download the speech models
./target/release/kilavuz-cli say "Merhaba!"        # Turkish or English voice, picked automatically
./target/release/kilavuz-cli listen                # record one question and print it
./target/release/kilavuz-cli ask "Ekranda ne var?" # typed question about the screen
./target/release/kilavuz-cli run                   # Enter = talk / send / stop, q = quit
```

### Tests
```sh
cargo test --workspace                         # Rust; tests that need models are skipped
cargo test --workspace -- --include-ignored    # also run those, once the models are downloaded
cd ui && npm test                              # UI tests (Vitest)
```

### Release
Releases are built on the maintainer's machines (there is no CI build). `scripts/release.mjs`
runs the tests, builds the installers for the OS it runs on, and adds them to a draft GitHub
release (needs the [GitHub CLI](https://cli.github.com/), signed in):

```sh
node scripts/release.mjs 0.2.0   # on Linux first: sets the version, pushes, .deb .rpm .AppImage
git pull && node scripts/release.mjs 0.2.0   # then on Windows: -setup.exe and .msi
```

Then edit the draft's notes on GitHub and publish it; publishing creates the tag.

### Repository layout
```
crates/kilavuz-core/   the engine: audio, capture, speech, AI CLI harnesses, settings, kilavuz-cli
crates/kilavuz-app/    the Tauri 2 desktop app: tray, global hotkey, popup, history, providers
ui/                    the app's web UI (React, Vite, TypeScript, Tailwind), Turkish and English
```
