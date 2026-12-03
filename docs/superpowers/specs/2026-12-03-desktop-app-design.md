# Kılavuz desktop app: design

Date: 2026-12-03 · Status: draft, awaiting approval

**Name:** Kılavuz ("guide"). Display name `Kılavuz`; ASCII `kilavuz` for the binary,
package, config and data folders; app identifier `app.kilavuz.desktop`.

## 1. Intent

Turn the working Linux prototype (Python service in `src/game_assistant/`) into a
lightweight, installable desktop app, **Kılavuz**, for **Windows and Linux** that the author uses
daily and can publish for friends.

The user presses a hotkey and asks a spoken question about the game on screen. The
app takes **one** screenshot, transcribes the question **locally**, asks an AI
**harness** that the user installed and signed in to themselves (v1: Claude Code), and
speaks the answer **locally**. Nothing streams between questions, so there's no
per-minute cost.

Two audiences, **one app**:
- **Friends (Simple mode, default):** have never opened a terminal. Everything,
  including installing and signing in to the harness, happens through buttons.
- **The author (Developer mode, a switch in Settings):** full control and visibility.

## 2. Goals
- G1. Install from one file: Windows setup `.exe`, Linux AppImage + `.deb`. Target download ≤ 30 MB; models download on first run.
- G2. A first-run wizard takes a non-technical user from install to first answer: mic check → speech models download → harness install and sign-in → hotkey → test question.
- G3. Runs in the system tray, starts with the computer (optional), idles at low CPU and RAM.
- G4. Pick harness and model, and change settings, in a GUI. Settings apply without restarting the app.
- G5. Developer mode exposes every setting, custom harness commands, per-game prompts, and a live log.
- G6. Same behaviour on Windows 10/11, Linux X11 and Linux Wayland (KDE, GNOME).
- G7. Keep the prototype's learned behaviour: high-pass mic filter, silence and hallucination rejection, a persistent harness session with bounded follow-up history, and no tools for the model.
- G8. **Turkish and English** from day one:
  - **Speech:** questions are understood and answers spoken in Turkish or English.
  - **App screens:** in Turkish and English, chosen from the OS language and changeable in Settings.

## 3. Non-goals (v1)
- Free and local AI options (Gemini CLI free tier, Ollama, etc.). Planned next. The harness design must make them a drop-in addition, but v1 ships Claude Code only (plus the Developer-mode custom command).
- macOS builds. Nothing should block it, but it isn't tested or shipped.
- An API-key backend.
- An in-game overlay, wake word, continuous listening, or reading game memory or logs.
- Accounts, telemetry, or a server of our own.

## 4. Anti-goals (a failure even if it works)
- **Anything an anti-cheat could reasonably flag:** injecting into the game, hooking its graphics, reading or writing its memory, sending input to it, or loading a driver. Capture only through the OS or compositor's normal screenshot path, in our own process.
- **Sending anything without a real question:** no screenshot leaves the machine unless speech was detected and transcribed (see the prototype's hallucination bug).
- **Using a harness's login in a way its terms don't allow:** we only drive a CLI the user installed and signed in to themselves, on their machine. We never copy, store or proxy their credentials.
- **Becoming heavy:** no bundled Python, no Electron, no always-on GPU model.
- **Requiring a terminal in Simple mode for any step.**

## 5. Constraints and facts found
- The prototype's Python env is 448 MB, which is why the core is ported to Rust.
- Claude Code CLI (verified on 2.1.x):
  - Headless: `claude -p --input-format stream-json --output-format stream-json --verbose --model <alias> --tools "" --strict-mcp-config --setting-sources "" --no-session-persistence --system-prompt <text>`. Accepts base64 image blocks; replies with a `{"type":"result"}` event. A measured question takes about 1.5–2 s on `haiku`.
  - Sign-in: `claude auth status --json` → `{"loggedIn":bool,"authMethod":...}`; `claude auth login` (opens the browser); `claude auth logout`.
  - Install: the official one-line installers (`install.sh` / `install.ps1` from claude.ai). The exact command and URLs are rechecked at build time; see section 11.
  - Model aliases: `haiku`, `sonnet`, `opus`.
- **Wayland:** apps can't register global hotkeys directly; they must use the XDG GlobalShortcuts portal (`org.freedesktop.portal.GlobalShortcuts`), and the user sees a one-time approval. Press and release events are available, which allows real push-to-talk.
- **Wayland screenshots:** go through the XDG Screenshot/ScreenCast portal, which may show a one-time permission prompt.
- **Laptop digital mics** (the author's AMD one) can have a large DC offset. A ~100 Hz high-pass filter before speech detection is required.
- **Whisper invents text on silence.** Only transcribe when speech detection found speech, and keep the phrase blocklist.

## 6. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | **Tauri 2 app, core rewritten in Rust**, UI in TypeScript | ~15–25 MB installer, one native process, best fit for "lightweight product". Cost: port ~1,200 lines of Python, and Rust maintenance. |
| B | Tauri UI + the existing Python packaged as a hidden helper | Reuses working code, but a 200–300 MB download, two runtimes, and fragile packaging on Windows. |
| C | All-Python Qt app (PySide6) | Fastest to build, but 300 MB+, slower start, less polished, DIY updater and installers. |

The user picked **A** on 2026-12-03. The Python prototype stays in the repo (`src/`) as the behavioural reference until the Rust version matches it, then moves to `legacy/`.

## 7. Architecture

One Tauri process. The Rust backend owns all logic; the web UI is only a view and talks over Tauri commands and events.

```
┌──────────────────────────── Rust (src-tauri) ────────────────────────────┐
│ hotkey ─┐                                                                │
│ tray  ──┼─► Orchestrator (state: Idle → Listening → Thinking → Speaking) │
│ UI cmd ─┘      │            │              │             │               │
│            capture       audio::rec     stt (whisper)  tts (piper)       │
│            (screenshot)  + VAD + HPF    via sherpa-onnx via sherpa-onnx  │
│                            │                                             │
│                     harness::Harness trait ── ClaudeCode | Command(dev)  │
│ settings (JSON in OS config dir)  models (download + verify)  log ring   │
└───────────────────────────────▲──────────────────────────────────────────┘
                                │ commands / events
                    ┌───────────┴───────────┐
                    │ Web UI (TS, no heavy  │  windows: Main/Settings, Wizard,
                    │ framework required)   │  small "answer" popup
                    └───────────────────────┘
```

### 7.1 Modules (Rust)
- **`orchestrator`**: the state machine, ported from `daemon.py::Assistant`.
  - Hotkey press while Idle: start the screenshot in parallel, beep, record.
  - Press while Listening (toggle mode), or release (push-to-talk mode): stop and send.
  - Press while Speaking: stop speaking.
  - Press while Thinking: ignored, with a short "busy" cue.
  - Emits state events to the UI and tray icon.
- **`capture`**: `xcap` crate (Windows GDI/DXGI, X11, Wayland via portal / wlroots).
  - Capture mode: monitor under the cursor, or primary monitor.
  - Downscale to `max_image_side` (default 1280), JPEG q80, in memory.
  - Never written to disk unless Developer mode "keep screenshots" is on.
  - Fallback: on Wayland, if `xcap` fails, call the XDG Screenshot portal through `ashpd`.
- **`audio`**: `cpal` for input and output.
  - Recorder: 50 ms blocks, high-pass filter (port of `HighPass`), and sherpa-onnx Silero VAD replacing the energy threshold. The energy-threshold code stays as a fallback.
  - Ends on 1.2 s of silence after speech, a 15 s max, or 6 s with no speech.
  - Exposes `spoke`, the levels, and a live meter for the UI.
  - Beeps are generated in code.
- **`stt`**: sherpa-onnx offline Whisper.
  - Defaults: the **multilingual** model (Turkish needs it), `small` int8 by default for Turkish accuracy, with `base` offered as the "light" choice in the wizard.
  - Language setting: Auto / Türkçe / English. Auto lets Whisper detect it; a fixed language is faster and more accurate.
  - The hallucination filter is ported from `audio.py`, with Turkish phrases added (e.g. "Altyazı M.K.", "İzlediğiniz için teşekkürler"); the list is extended from real tests.
- **`tts`**: sherpa-onnx VITS/Piper voices. Plays sentence by sentence and can be interrupted.
  - Ships a voice manifest with at least one Turkish voice (`tr_TR-dfki-medium` or `tr_TR-fahrettin-medium`) and one English voice (`en_US-lessac-medium`).
  - The voice used follows the answer's language (simple detection: Turkish-only letters / stop words), so a Turkish answer is never read by the English voice.
- **`harness`**:
  - Trait: `status() -> {installed, version, signed_in, account_label}`, `install()`, `sign_in()`, `sign_out()`, `models() -> Vec<ModelChoice>`, `ask(image_jpeg, question, ctx) -> Result<String>`, `reset()`, `shutdown()`.
  - `ClaudeCode` ports `ClaudeCodeBrain`: a persistent stream-json child process, warmed at start, restarted after `history_turns`, and retried once if it dies. 90 s timeout. Runs in an empty app-owned working directory.
  - `Command` (Developer mode only) ports `CommandBrain`: `{image}`/`{prompt}` placeholders, one process per question.
  - Free and local harnesses come later as new impls; the UI lists harnesses from a registry, not hard-coded screens.
- **`hotkey`**:
  - Windows / X11: `tauri-plugin-global-shortcut`.
  - Wayland: the GlobalShortcuts portal through `ashpd`, giving press and release events.
  - Modes: push-to-talk (hold) and toggle (press, press). Default: push-to-talk where press and release are available, otherwise toggle.
  - Detection order: `WAYLAND_DISPLAY` set → portal; else plugin.
- **`models`**: a manifest (name, URL, size, sha256) for the Whisper and Piper model files, hosted on their official sources (Hugging Face / sherpa-onnx releases). Downloads with progress, checksum verification, and resume, stored in the app data dir. Developer mode can point to a custom folder.
- **`settings`**: one JSON file in the OS config dir (`tauri-plugin-store`), versioned for migrations. Changes apply live; changing the harness or model restarts the harness session.
- **`log`**: an in-memory ring buffer plus a rolling file in the app log dir. Shows the timings, mic levels, transcript and answer from each question. Image bytes are never logged.

### 7.2 Platform behaviour
| | Windows 10/11 | Linux X11 | Linux Wayland |
|---|---|---|---|
| Hotkey | global-shortcut plugin | global-shortcut plugin | GlobalShortcuts portal (one-time approval) |
| Screenshot | xcap | xcap | xcap / Screenshot portal (may prompt once) |
| Tray | yes | yes (AppIndicator) | yes (SNI; GNOME needs the AppIndicator extension; documented) |
| Autostart | `tauri-plugin-autostart` | `.desktop` in autostart | same |
| Harness install | `install.ps1` via PowerShell, hidden window | `install.sh` via `sh` | same |
| Package | NSIS `.exe` | AppImage, `.deb` | same |

On Windows, child processes get `CREATE_NO_WINDOW` so no console windows flash.

## 8. User experience

### 8.1 First-run wizard (Simple mode)
1. **Welcome:** what it does, and that it only looks at your screen when you press the hotkey.
2. **Microphone:** pick a device. A live level meter and a "say something" check; warns if the mic is muted or silent.
3. **Language and voice:** Türkçe / English / both. Pick a voice per language (with a play-sample button) and a speech model size (Recommended / Light). Downloads the models with a progress bar.
4. **AI:** a card for Claude Code. "Needs a Claude Pro or Max subscription."
   - Not installed: **Install** button (runs the official installer, shows progress or errors).
   - Not signed in: **Sign in** button (runs `claude auth login`, which opens the browser; the app polls `auth status`).
   - Ready: ✓ and the account label.
5. **Hotkey:** press the keys you want. On Wayland this triggers the system approval dialog. Choose hold-to-talk or press-to-toggle.
6. **Try it:** "Press your hotkey and ask: *what's on my screen?*" Shows the transcript and answer.
7. **Done:** start with the computer (checkbox), then minimise to tray.

### 8.2 Main window (Simple)
```
┌ Game Assistant ─────────────────────────┐
│ ● Ready      Hold Ctrl+Shift+G to talk  │
│ Game   [ Elden Ring            ▾ ]      │
│ AI     Claude Code ✓ (haiku)  [Change]  │
│ Voice  [ Amy (en) ▾ ]  ▶                │
│ Last:  "where do I go next?"            │
│        "Head to the lift on your left…" │
│                         [Settings]      │
└─────────────────────────────────────────┘
```
- **Tray menu:** Talk / Stop · Game ▸ (recent list) · Open · Pause hotkey · Quit.
- **Tray icon colour shows state:** idle, listening, thinking, speaking, error.
- **Answers:** a small always-on-top popup near a screen corner, auto-hides after reading (can be turned off), plus spoken audio. Never an in-game overlay.

### 8.3 Settings
- **Simple:** game, hotkey + mode, AI harness + model (from `harness.models()`), voice, language, mic, start with the computer, show answer popup, Developer mode switch.
- **Developer mode adds:**
  - history turns, image max side, capture mode
  - Whisper model, VAD sensitivity, silence seconds, max record seconds
  - system prompt: base and per game, editable, with a reset to default
  - custom command harness
  - keep screenshots, model folder
  - live log panel with export
  - "Test mic" and "Test harness (sample image)" buttons

## 9. Errors and edge cases
Every failure is spoken briefly **and** shown in the popup and log:
- **Not signed in, or session expired** (`auth status` false or a harness auth error): tray turns red; "Sign in to Claude again", with a button.
- **Harness missing:** links to the wizard's AI step.
- **Rate or usage limit errors** from the harness: passed through in plain words.
- **No speech, mic muted or silent:** the prototype's three distinct messages.
- **Timeout:** 90 s, then "No answer, try again"; the session restarts.
- **Busy:** a hotkey press while Thinking gives a soft cue and is otherwise ignored.
- **A second app instance** focuses the first (`tauri-plugin-single-instance`).

## 10. Testing
- **Language:** fixture recordings in Turkish and English, including Turkish game vocabulary.
- **Rust unit tests:**
  - high-pass filter (DC removal)
  - VAD and energy decisions on recorded fixtures: silence, speech, the author's offset-mic recording
  - hallucination filter
  - stream-json parsing, using recorded transcripts of Claude Code output
  - settings migration
- **Integration:** a fake harness binary that speaks the stream-json protocol, used to test session restart, retry, timeout and history limits without a real account.
- **Manual smoke checklist per platform:** wizard end to end; hotkey in a fullscreen game; tray states; autostart.
- **CI:** GitHub Actions matrix (windows-latest, ubuntu-22.04) builds the installers on each tag.

## 11. Left to the builder
- Exact crate versions; sherpa-onnx Rust bindings (official crate vs `sherpa-rs`), whichever builds cleanly on both targets. Spike this first.
- Whether `xcap` alone works on KDE and GNOME Wayland, or the portal fallback is needed by default. Spike this first.
- UI framework: plain TS or a small one (Svelte/Solid). Keep the bundle small.
- Whether the official installer URLs or commands are still current at build time; never hard-code an unverified URL.
- Code signing for Windows (SmartScreen warnings); for friends, unsigned is acceptable in v1, and this is documented.
- Icon and branding.
- UI strings live in `locales/tr.json` and `locales/en.json` from the start; no hard-coded UI text.

## 13. Calls made without the user (check these)
- **Default hotkey:** Ctrl+Shift+G, hold-to-talk where supported, otherwise press-to-toggle.
- **Answers:** a small corner popup plus speech, never an in-game overlay.
- **Turkish speech default:** Whisper `small` multilingual; heavier, but `base` is noticeably weak for Turkish.
- **Prompt language:** the system prompt tells the model to answer in the language of the question.
- **Windows installer:** unsigned in v1 (SmartScreen will warn; documented).
- **Publishing:** GitHub Releases for downloads and the auto-updater; repo visibility and license still to be decided by the user.
- **macOS:** not built in v1.

## 12. Milestones (for the plan)
1. **Spikes:** sherpa-onnx STT, TTS and VAD in Rust on Linux + Windows; `xcap` on Wayland; GlobalShortcuts portal press and release.
2. **Core port:** audio, STT, TTS, capture, the Claude Code harness, the orchestrator, settings. Headless test binary.
3. **Tauri shell:** tray, hotkey, main window, settings, popup.
4. **Wizard and model downloads.**
5. **Developer mode:** log panel, prompts, custom command.
6. **Packaging and CI**, a Windows run-through, a README for friends.
