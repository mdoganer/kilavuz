# Kılavuz Plan 2: Tauri app shell Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Wrap `kilavuz-core` in a tray app for Windows and Linux. It gets a global hotkey (hold-to-talk, with the GlobalShortcuts portal on Wayland), a Simple main window, a Simple settings view, an answer popup, single instance, start-with-computer, and Turkish/English screens.

**Architecture:** A new crate, `crates/kilavuz-app`, is the Tauri 2 backend. It owns one `AppState` (settings plus an `Orchestrator` from the core), forwards orchestrator events to the UI and tray, and turns hotkey events into `Input::Press`/`Release`. The UI in `ui/` is plain TypeScript built with Vite. There is no UI framework, and it has two pages: `index.html` (main and settings views) and `popup.html`. Everything platform-specific sits behind small traits (`HotkeyBackend`) or pure functions, so it can be unit-tested; windows, tray and real hotkeys are checked by a manual smoke list.

**Tech Stack:** Tauri 2.13 (`tray-icon` feature), tauri-plugin-global-shortcut 2.4, tauri-plugin-single-instance 2.5, tauri-plugin-autostart 2.7, tauri-plugin-notification 2.8, ashpd 0.14 (Wayland portal, tokio), sys-locale, Vite 8 + TypeScript, @tauri-apps/api + @tauri-apps/cli 2.13 (npm).

**Spec:** `docs/superpowers/specs/2026-12-03-desktop-app-design.md` (sections 7, 7.2, 8.2, 8.3, 9). Builds on Plan 1 (`docs/superpowers/plans/2026-12-03-kilavuz-core.md`), branch `feat/kilavuz-core`.

**Not in this plan:** the first-run wizard, harness install and sign-in (Plan 3); Developer-mode screens (Plan 4); installers, updater and release CI (Plan 5). Plan 2 includes only a minimal "Download speech models" button, so the app is usable before the wizard exists.

## Global Constraints

- Names: window title and tray tooltip `Kılavuz`; bundle identifier `app.kilavuz.desktop`; product name `Kılavuz`; binary `kilavuz`.
- Platforms: Windows 10/11, Linux X11, Linux Wayland (KDE and GNOME). Hotkey: `tauri-plugin-global-shortcut` on Windows/X11, and the XDG GlobalShortcuts portal when `WAYLAND_DISPLAY` is set.
- Default hotkey `Ctrl+Shift+G`; default talk mode **Hold** (both backends deliver press and release); Toggle is selectable.
- Never an in-game overlay: the popup is a normal always-on-top, undecorated, non-focusable window, or a desktop notification.
- Tray icon colour by state: idle = grey `#9AA0A6`, listening = green `#34A853`, thinking = amber `#F9AB00`, speaking = blue `#4285F4`, error = red `#EA4335` (shown for 3 s, then back to the state colour).
- Every UI string lives in `ui/locales/tr.json` and `ui/locales/en.json` with identical key sets; no hard-coded UI text in TS or HTML. The UI language is `settings.ui_language`, else the OS locale (`tr*` → Turkish), else English.
- Settings changes apply without restarting the app. Model and game changes go through `Orchestrator::configure_harness` (never blocks). Mic, voice, Whisper size, language, capture and hotkey changes rebuild the affected parts while idle.
- Closing the main window hides it to the tray; only tray → Quit exits.
- Frontend bundle (JS + CSS, minified) stays under 100 KB; no UI framework.
- Plan 1 constraints still hold: nothing is sent without detected speech and a non-empty transcript; screenshots stay in memory.

## Review Focus

1. **Hotkey key auto-repeat / bouncy double press in Toggle mode** (Plan 1 deferred minor). Expect: a second press within 300 ms of the start is ignored. Test → Task 2 `toggle_press_within_300ms_is_ignored`.
2. **Settings saved while a question is running.** Expect: the save returns at once, nothing is torn down mid-question, and the rebuild happens when idle. Test → Task 3 `rebuild_waits_for_idle`.
3. **Speech models missing on first launch.** Expect: the app opens, the main window shows "Speech models needed" with a Download button, and the hotkey gives a spoken/visible hint instead of crashing. Test → Task 3 `missing_models_gives_setup_state`.
4. **The portal refuses or the user denies the shortcut on Wayland.** Expect: the main window shows "Hotkey not active" with the reason, and the Talk button in the window and tray still works. Test → Task 4 `backend_error_reported_as_status`.
5. **The microphone list is full of ALSA plugin pseudo-devices** (Plan 1 deferred minor). Expect: only real devices, plus "Default". Test → Task 3 `filter_mic_names_*`.

---

## File Structure

```
crates/kilavuz-core/src/orchestrator.rs   + serde on Event/State, toggle debounce
crates/kilavuz-core/src/error.rs          + Serialize on UserError
crates/kilavuz-core/src/harness/mod.rs    + Serialize on HarnessStatus, ModelChoice
crates/kilavuz-core/src/settings.rs       + hotkey, talk_mode, show_popup, start_with_computer, recent_games
crates/kilavuz-app/
  Cargo.toml  build.rs  tauri.conf.json
  capabilities/default.json               allowed commands/events per window
  icons/                                  app icon + tray-{idle,listening,thinking,speaking,error}.png
  src/main.rs                             builder, plugins, setup, window/close handling
  src/state.rs                            AppState, Rebuild, apply_settings, build_parts
  src/commands.rs                         #[tauri::command] fns
  src/events.rs                           UiEvent payloads, event pump thread
  src/mics.rs                             filter_mic_names
  src/hotkey/mod.rs                       Accel, parse_accelerator, HotkeyBackend, HotkeyStatus
  src/hotkey/plugin.rs                    global-shortcut plugin backend
  src/hotkey/portal.rs                    ashpd GlobalShortcuts backend (cfg linux)
  src/tray.rs                             tray icon/menu, TrayLook
  src/popup.rs                            popup window, popup_position
  src/i18n.rs                             system_ui_lang, locale parity test
ui/
  package.json  vite.config.ts  tsconfig.json
  index.html  popup.html
  src/main.ts  src/settings-view.ts  src/popup.ts  src/i18n.ts  src/api.ts  src/style.css
  locales/tr.json  locales/en.json
spikes/portal/  spikes/popup/              throwaway (Task 1), results kept in docs
```

---

### Task 1: Toolchain, scaffold, and the three spikes

**Files:**
- Create: `crates/kilavuz-app/{Cargo.toml,build.rs,tauri.conf.json,src/main.rs,capabilities/default.json,icons/}`, `ui/{package.json,vite.config.ts,tsconfig.json,index.html,src/main.ts}`, `spikes/portal/`, `spikes/popup/`, `docs/superpowers/2026-12-03-plan2-spike-results.md`
- Modify: `.gitignore` (`ui/node_modules/`, `ui/dist/`)

**Interfaces:**
- Produces: a Tauri app that opens an empty `Kılavuz` window (`npm run tauri dev` from `ui/`); spike results that decide Task 4 (portal app-id registration) and Task 7 (popup placement on Wayland).

- [ ] **Step 1: System package (user runs it).** Ask the user to run `! sudo pacman -S --needed libayatana-appindicator`. Expected: `pacman -Q libayatana-appindicator` prints a version.
- [ ] **Step 2: Scaffold.** `ui/`: `npm init -y`, then `npm i -D vite typescript @tauri-apps/cli@2.13 && npm i @tauri-apps/api@2.13`. Scripts: `dev`, `build` (`tsc --noEmit && vite build`), `tauri`. Vite multi-page inputs `index.html` and `popup.html`, `build.outDir` `dist`. `crates/kilavuz-app`: Tauri 2 crate depending on `kilavuz-core` (path) and `tauri = { version = "2.13", features = ["tray-icon"] }`; `tauri.conf.json` with `productName` `Kılavuz`, `identifier` `app.kilavuz.desktop`, `build.frontendDist` `../../ui/dist`, `build.devUrl` `http://localhost:5173`, `beforeDevCommand` `npm --prefix ../../ui run dev`, one window `main` (420×520, `visible: false`, title `Kılavuz`). Icons: generate a 512 px placeholder app icon and the five tray PNGs (32 px filled circles in the Global Constraints colours) with a small script, then `npx tauri icon`.
  Run: `cd ui && npm run tauri dev`. Expected: a window titled Kılavuz opens once `show()` is called in `setup` (temporary).
- [ ] **Step 3: Portal spike** (`spikes/portal`, tokio + ashpd 0.14). Create a GlobalShortcuts session, bind `talk` with preferred trigger `CTRL+SHIFT+g`, and print every `Activated`/`Deactivated` with timestamps. Test it twice: once as a bare binary, and once after `ashpd::register_host_app("app.kilavuz.desktop")` (or the 0.14 equivalent) with a matching `~/.local/share/applications/app.kilavuz.desktop`. Expected: the KDE approval dialog appears once, then holding Ctrl+Shift+G prints Activated, and releasing it prints Deactivated. Record which variant works, whether the approval persists across runs, and the exact trigger string KDE shows.
- [ ] **Step 4: Popup spike** (`spikes/popup`, a minimal Tauri app). A 360×120 undecorated, transparent, `always_on_top`, `skip_taskbar`, `focusable(false)` window placed with `set_position` at bottom-right of the primary monitor, with the main window focused. Expected on KDE Wayland: record whether the position is honoured, whether it steals focus, and whether it stays above a fullscreen window. Also check `tauri-plugin-notification` works. Record a decision: popup everywhere, or notification on Wayland when positioning is ignored.
- [ ] **Step 5: Tray check.** Add a temporary tray icon in `setup` with the idle PNG and a Quit item. Expected: it shows in the KDE system tray and Quit exits.
- [ ] **Step 6: Commit** — record results in `docs/superpowers/2026-12-03-plan2-spike-results.md`; `git commit -m "chore(app): Tauri scaffold and portal/popup/tray spikes"`.

---

### Task 2: Core additions: serializable events, new settings, toggle debounce

**Files:**
- Modify: `crates/kilavuz-core/src/{orchestrator.rs,error.rs,harness/mod.rs,settings.rs}`
- Test: inline tests in those files

**Interfaces:**
- Produces:
  - `#[derive(Serialize)]` with `#[serde(tag = "kind", rename_all = "snake_case")]` on `orchestrator::Event`; `State` serialized lowercase; `UserError` serialized as `{"code": "no_speech" | "mic_silent" | "not_signed_in" | "harness_missing" | "timeout" | "busy" | "other", "detail"?: String}`; `Serialize` on `HarnessStatus` and `ModelChoice`
  - `Settings` new fields: `hotkey: String` ("Ctrl+Shift+G"), `talk_mode: TalkModePref` (`Hold | Toggle`, default Hold), `show_popup: bool` (true), `start_with_computer: bool` (false), `recent_games: Vec<String>` (max 8, most recent first)
  - `Settings::remember_game(&mut self, game: &str)`
  - Orchestrator: in Toggle mode a Press while Listening within `TOGGLE_GUARD = 300 ms` of the turn's start is ignored

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn event_json_shapes() {
    assert_eq!(serde_json::to_value(Event::State(State::Listening)).unwrap(), json!({"kind":"state","state":"listening"}));
    assert_eq!(serde_json::to_value(Event::Heard("q".into())).unwrap(), json!({"kind":"heard","text":"q"}));
    assert_eq!(serde_json::to_value(Event::Answer{question:"q".into(),answer:"a".into()}).unwrap(), json!({"kind":"answer","question":"q","answer":"a"}));
    assert_eq!(serde_json::to_value(Event::Error(UserError::NotSignedIn)).unwrap(), json!({"kind":"error","error":{"code":"not_signed_in"}}));
    assert_eq!(serde_json::to_value(Event::Error(UserError::Other("x".into()))).unwrap(), json!({"kind":"error","error":{"code":"other","detail":"x"}}));
}
#[test] fn level_event_json() { assert_eq!(serde_json::to_value(Event::Level(0.5)).unwrap(), json!({"kind":"level","level":0.5})); }
#[test] fn new_settings_defaults() {
    let s = Settings::default();
    assert_eq!(s.hotkey, "Ctrl+Shift+G"); assert_eq!(s.talk_mode, TalkModePref::Hold);
    assert!(s.show_popup); assert!(!s.start_with_computer); assert!(s.recent_games.is_empty());
}
#[test] fn remember_game_dedupes_and_caps() {
    let mut s = Settings::default();
    for g in ["A","B","A","C","D","E","F","G","H","I"] { s.remember_game(g); }
    assert_eq!(s.recent_games, vec!["I","H","G","F","E","D","C","A"]);
    s.remember_game("  "); assert_eq!(s.recent_games.len(), 8);
}
#[test] fn toggle_press_within_300ms_is_ignored()   // Toggle, wait_for_stop listener: Press, Press after 50 ms → still Listening after 100 ms; Press at 400 ms → Thinking
#[test] fn hold_release_is_not_debounced()          // Hold: Press, Release after 50 ms → recording stops (spoke:false listener → Error(NoSpeech))
```
Event field names: `state`, `level`, `text`, `question`, `answer`, `error` (use `#[serde(rename = ...)]` on tuple variants via struct variants, or a hand-written `Serialize`; changing `Event`'s Rust shape is allowed if every Plan 1 test is updated with it).

- [ ] **Step 2: Run, verify they fail** — `cargo test -q -p kilavuz-core` → compile errors / assertion failures.
- [ ] **Step 3: Implement.** Store the `Instant` of each turn's start in `Inner`. Trim game names; ignore empty ones.
- [ ] **Step 4: Run** — `cargo test -q -p kilavuz-core` → all pass (Plan 1 tests included).
- [ ] **Step 5: Commit** — `git commit -m "feat(core): serializable events, shell settings, toggle debounce"`

---

### Task 3: App state, commands, event pump, mic filter

**Files:**
- Create: `crates/kilavuz-app/src/{state.rs,commands.rs,events.rs,mics.rs}`
- Modify: `crates/kilavuz-app/src/main.rs`
- Test: inline unit tests

**Interfaces:**
- Consumes: `Settings`, `Orchestrator`, `Parts`, `Event`, `models::{required, install_path, ensure}`, `list_input_devices` (core).
- Produces:
  - `mics::filter_mic_names(raw: &[String]) -> Vec<String>`. Drops names containing `Discard all samples`, `Rate Converter`, `Plugin`, `JACK`, `Open Sound System`, `PulseAudio Sound Server`, `PipeWire Sound Server`, `Default ALSA`, and names ending in `, ` or `,`. Dedupes, keeps order.
  - `state::Rebuild { None, Harness, Full }`, `state::needs_rebuild(old: &Settings, new: &Settings) -> Rebuild`. Full if `input_device | voice_tr | voice_en | whisper_model | language | capture | max_image_side | silence_seconds | max_record_seconds | models_dir | harness | command_template` differ. Harness if `claude_model | game | notes | prompt_base | prompt_per_game | history_turns` differ. Otherwise None (hotkey, talk_mode, show_popup, start_with_computer, ui_language and recent_games are handled by their own modules).
  - `state::Readiness { Ready, ModelsMissing(Vec<String>) /*model ids*/, Failed(String) }`
  - `state::AppState` (in `tauri::State<Mutex<AppState>>` plus an `Arc` for threads). It holds `settings`, `orchestrator: Option<Orchestrator>`, `readiness`, and `pending_rebuild: bool`. Methods:
    `AppState::load(app: &AppHandle) -> AppState`
    `AppState::apply_settings(&mut self, new: Settings) -> Result<(), String>` (saves; Harness → `configure_harness(set_model + set_context)`; Full → rebuild now if idle, else `pending_rebuild = true`)
    `AppState::on_idle(&mut self)` (runs a pending rebuild)
    `AppState::input(&self, input: Input)` (no orchestrator → emits `setup_needed`)
  - `state::readiness(settings: &Settings, models_dir: &Path) -> Readiness` (pure: checks `install_path` existence of `required()` models)
  - `events::UiEvent` = core `Event` JSON, plus `{"kind":"setup_needed"}`, `{"kind":"download","model":id,"done":u64,"total":u64}`, `{"kind":"hotkey","status":HotkeyStatus}`. All are emitted on the Tauri event `kilavuz://event`.
  - `events::start_pump(app: AppHandle, rx: Receiver<Event>)`: a thread forwarding each event to the UI, the tray (`tray::show_state`) and the popup (`popup::on_event`), and calling `AppState::on_idle` on `State(Idle)`.
  - Commands (all `Result<_, String>`):
    `get_settings() -> Settings`
    `save_settings(settings: Settings)`
    `get_status() -> StatusDto { state, readiness, harness: HarnessStatus, hotkey: HotkeyStatus, ui_lang: Lang, models: Vec<ModelChoice> }`
    `list_mics() -> Vec<String>`
    `talk(pressed: bool)`
    `stop()`
    `ask_text(question: String)`
    `download_models()` (spawns a thread running `ensure` for every missing model; emits `download` events, then rebuilds and emits `state`)

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn filter_mic_names_drops_alsa_plugins() {
    let raw = ["Discard all samples (playback) or generate zero samples (capture)", "Rate Converter Plugin Using Libav/FFmpeg Library",
               "PipeWire Sound Server", "HD-Audio Generic, ALC287 Analog", "HD-Audio Generic, ALC287 Analog", "acp-pdm-mach, ", "acp-pdm-mach",
               "Default ALSA Output (currently PipeWire Media Server)"].map(String::from);
    assert_eq!(filter_mic_names(&raw), vec!["HD-Audio Generic, ALC287 Analog", "acp-pdm-mach"]);
}
#[test] fn filter_mic_names_keeps_windows_names() {
    let raw = ["Microphone (Realtek(R) Audio)", "Headset Microphone (HyperX Cloud II)"].map(String::from);
    assert_eq!(filter_mic_names(&raw), raw.to_vec());
}
#[test] fn needs_rebuild_classifies() {
    let a = Settings::default();
    let mut b = a.clone(); b.claude_model = "sonnet".into(); assert_eq!(needs_rebuild(&a, &b), Rebuild::Harness);
    let mut b = a.clone(); b.game = "X".into(); assert_eq!(needs_rebuild(&a, &b), Rebuild::Harness);
    let mut b = a.clone(); b.voice_tr = "tr_TR-fahrettin-medium".into(); assert_eq!(needs_rebuild(&a, &b), Rebuild::Full);
    let mut b = a.clone(); b.input_device = Some("x".into()); assert_eq!(needs_rebuild(&a, &b), Rebuild::Full);
    let mut b = a.clone(); b.hotkey = "Ctrl+Alt+K".into(); b.show_popup = false; assert_eq!(needs_rebuild(&a, &b), Rebuild::None);
}
#[test] fn missing_models_gives_setup_state() {
    let d = tempfile::tempdir().unwrap();
    match readiness(&Settings::default(), d.path()) {
        Readiness::ModelsMissing(ids) => assert_eq!(ids.len(), 4),
        other => panic!("{other:?}"),
    }
}
#[test] fn rebuild_waits_for_idle()
// AppState built with a test constructor `AppState::with_parts(settings, parts_fn)`, where parts_fn makes
// fakes (the harness takes 300 ms). Start a question; apply_settings with a voice change → returns in
// < 50 ms, pending_rebuild == true, parts_fn call count still 1; after State(Idle) + on_idle →
// parts_fn call count 2, pending_rebuild == false.
```
`AppState::with_parts(settings: Settings, make: Box<dyn Fn(&Settings) -> Result<Parts, String> + Send>) -> (AppState, Receiver<Event>)` is the seam: production passes `build_parts` (real core parts from settings, the same wiring as `kilavuz-cli`'s `orchestrator()`), tests pass fakes. The fakes are copied from core's orchestrator tests into `crates/kilavuz-app/src/test_fakes.rs` (`#[cfg(test)]`).

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement** mics, state, events, commands. Register the commands and `AppState` in `main.rs`; start the pump in `setup`.
- [ ] **Step 4: Run** — `cargo test -q -p kilavuz-app` → pass. `cargo clippy -q -p kilavuz-app` → clean.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): app state, commands, event pump, mic filter"`

---

### Task 4: Global hotkey (plugin + Wayland portal)

**Files:**
- Create: `crates/kilavuz-app/src/hotkey/{mod.rs,plugin.rs,portal.rs}`
- Modify: `crates/kilavuz-app/src/main.rs`, `Cargo.toml` (`tauri-plugin-global-shortcut`; `ashpd` + `tokio` under `[target.'cfg(target_os = "linux")'.dependencies]`)
- Test: inline unit tests in `hotkey/mod.rs`

**Interfaces:**
- Consumes: `AppState::input`, `Settings.hotkey`, `Settings.talk_mode`, Task 1 portal spike results.
- Produces:
  - `hotkey::Accel { ctrl: bool, alt: bool, shift: bool, meta: bool, key: String /* uppercase single char or named key: F1..F24, Space, ... */ }`
  - `parse_accelerator(s: &str) -> Result<Accel, String>` (accepts `Ctrl`/`Control`, `Alt`, `Shift`, `Meta`/`Super`/`Win`/`Cmd`, case-insensitive, `+`-separated, exactly one non-modifier key, at least one modifier unless the key is F13–F24)
  - `Accel::to_plugin_string(&self) -> String` (`"CONTROL+SHIFT+KeyG"` style, as tauri-plugin-global-shortcut parses it), `Accel::to_portal_trigger(&self) -> String` (`"CTRL+SHIFT+g"`, xdg shortcuts spec), `Accel::display(&self) -> String` (`"Ctrl+Shift+G"`)
  - `HotkeyStatus { active: bool, backend: &'static str /* "plugin" | "portal" */, accel: String, error: Option<String> }` (Serialize)
  - `trait HotkeyBackend: Send { fn bind(&mut self, accel: &Accel, on_event: Arc<dyn Fn(bool /*pressed*/) + Send + Sync>) -> Result<(), String>; fn unbind(&mut self); fn name(&self) -> &'static str; }`
  - `hotkey::choose_backend(app: &AppHandle) -> Box<dyn HotkeyBackend>` (portal if `WAYLAND_DISPLAY` is set on Linux, else plugin)
  - `hotkey::install(app: &AppHandle, settings: &Settings) -> HotkeyStatus`: binds and maps pressed → `Input::Press`, released → `Input::Release` (in Toggle mode, release is ignored); emits a `hotkey` event; called at startup and when `hotkey`/`talk_mode` change in `save_settings`
  - `hotkey::set_paused(app: &AppHandle, paused: bool)` (tray "Pause hotkey": unbinds/rebinds)

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn parse_accelerator_variants() {
    let a = parse_accelerator("Ctrl+Shift+G").unwrap();
    assert!(a.ctrl && a.shift && !a.alt && !a.meta); assert_eq!(a.key, "G");
    assert_eq!(parse_accelerator("control + alt + f5").unwrap().key, "F5");
    assert!(parse_accelerator("Win+Space").unwrap().meta);
}
#[test] fn parse_accelerator_rejects() {
    assert!(parse_accelerator("G").is_err());            // no modifier
    assert!(parse_accelerator("Ctrl+Shift").is_err());   // no key
    assert!(parse_accelerator("Ctrl+G+H").is_err());     // two keys
    assert!(parse_accelerator("F13").is_ok());           // bare F13–F24 allowed
}
#[test] fn accel_formats() {
    let a = parse_accelerator("ctrl+shift+g").unwrap();
    assert_eq!(a.display(), "Ctrl+Shift+G");
    assert_eq!(a.to_portal_trigger(), "CTRL+SHIFT+g");
    assert_eq!(a.to_plugin_string(), "CONTROL+SHIFT+KeyG");
    assert_eq!(parse_accelerator("Alt+F5").unwrap().to_plugin_string(), "ALT+F5");
}
#[test] fn backend_error_reported_as_status() {
    // FailingBackend.bind returns Err("denied") → install_with(backend, accel, cb) gives
    // HotkeyStatus{active:false, error:Some("denied"), backend:"fake", accel:"Ctrl+Shift+G"}
}
#[test] fn invalid_saved_hotkey_falls_back_to_default() {
    // install_with on settings.hotkey = "Shift" → binds Ctrl+Shift+G; status.error mentions the bad value
}
```
`install_with(backend: &mut dyn HotkeyBackend, hotkey: &str, on_event) -> HotkeyStatus` is the pure-ish core of `install`, so it can be tested without Tauri.

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement** `mod.rs`; `plugin.rs` (register with `ShortcutState::Pressed`/`Released` → `on_event(true/false)`); and `portal.rs` (a tokio task: register the host app id as the spike found necessary, create a session, bind `talk` with `to_portal_trigger`, and forward `Activated` → true and `Deactivated` → false; it rebinds on `unbind` + `bind`). The portal task runs on Tauri's async runtime (`tauri::async_runtime::spawn`).
- [ ] **Step 4: Run** — `cargo test -q -p kilavuz-app hotkey` → pass.
- [ ] **Step 5: Manual check** (KDE Wayland): `npm run tauri dev`; the KDE approval appears once; holding Ctrl+Shift+G beeps (start), and releasing it beeps (end) with `[state]` events in the dev console. In a second session, set `talk_mode` Toggle in `settings.json` and check that press/press works and that a fast double press is ignored.
- [ ] **Step 6: Commit** — `git commit -m "feat(app): global hotkey with Wayland portal support"`

---

### Task 5: Tray

**Files:**
- Create: `crates/kilavuz-app/src/tray.rs`
- Modify: `crates/kilavuz-app/src/main.rs`
- Test: inline unit tests

**Interfaces:**
- Consumes: `AppState`, `hotkey::set_paused`, `Settings.recent_games`, `ui/locales/*.json` (strings embedded with `include_str!` and looked up via `i18n::t(lang, key)` from Task 6; Task 5 adds `i18n.rs` with `t` and the tray keys if Task 6 hasn't happened yet).
- Produces:
  - `tray::TrayLook { icon: &'static str /* "idle" | "listening" | "thinking" | "speaking" | "error" */, tooltip: String }`
  - `tray::look(state: State, error: bool, hotkey: &str, game: &str, lang: Lang) -> TrayLook`. Tooltip: `"Kılavuz: <state text> · <hotkey>"` plus `" · <game>"` when the game is set.
  - `tray::build(app: &AppHandle) -> tauri::Result<()>`. Menu: Talk / Stop (one item; its label follows the state) · Game ▸ (recent games, a check mark on the current one; picking one sets `settings.game`) · Open Kılavuz · Pause hotkey (check) · Quit. Left click opens the main window.
  - `tray::show_state(app: &AppHandle, look: TrayLook)` (sets the icon and tooltip; error look reverts after 3 s)

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn tray_look_per_state() {
    assert_eq!(look(State::Idle, false, "Ctrl+Shift+G", "", Lang::En).icon, "idle");
    assert_eq!(look(State::Listening, false, "Ctrl+Shift+G", "", Lang::En).icon, "listening");
    assert_eq!(look(State::Thinking, true, "Ctrl+Shift+G", "", Lang::En).icon, "error");
}
#[test] fn tray_tooltip_text() {
    assert_eq!(look(State::Idle, false, "Ctrl+Shift+G", "Elden Ring", Lang::En).tooltip, "Kılavuz: Ready · Ctrl+Shift+G · Elden Ring");
    assert_eq!(look(State::Thinking, false, "Ctrl+Shift+G", "", Lang::Tr).tooltip, "Kılavuz: Düşünüyor · Ctrl+Shift+G");
}
```
- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.** The icons are the Task 1 PNGs, embedded with `include_bytes!`.
- [ ] **Step 4: Run** — pass. Manual: the tray icon changes colour through a question; Game ▸ switches the game (check `settings.json`); Pause disables the hotkey; Quit exits.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): tray with state colours and menu"`

---

### Task 6: Main window, Simple settings view, i18n

**Files:**
- Create: `ui/index.html`, `ui/src/{main.ts,settings-view.ts,i18n.ts,api.ts,style.css}`, `ui/locales/{tr,en}.json`, `crates/kilavuz-app/src/i18n.rs`
- Modify: `crates/kilavuz-app/src/main.rs` (close → hide; `get_status` carries `ui_lang`)

**Interfaces:**
- Consumes: Task 3 commands and events.
- Produces:
  - `api.ts`: typed wrappers `getSettings`, `saveSettings`, `getStatus`, `listMics`, `talk(pressed)`, `stop`, `askText`, `downloadModels`, `onEvent(cb)` (listens on `kilavuz://event`); TS types mirroring `Settings`, `StatusDto`, `UiEvent`
  - `i18n.ts`: `setLang(lang)`, `t(key, vars?)`, `applyI18n(root)` (fills `[data-i18n]` text and `[data-i18n-placeholder]`)
  - `i18n.rs`: `system_ui_lang() -> Lang` (via `sys-locale`), `t(lang: Lang, key: &str) -> String` (reads the embedded locale JSON; falls back to English, then to the key)
  - Main view (spec §8.2 layout):
    - status line with a coloured dot and the hotkey hint ("Hold Ctrl+Shift+G to talk" / "Press Ctrl+Shift+G to talk")
    - Game field (datalist from `recent_games`; saved on change)
    - AI line: "Claude Code ✓ (haiku)" or the sign-in problem from `harness`
    - Voice dropdown for the current UI language, with a ▶ sample button (new command `say_sample(lang: Lang)` speaks a fixed sample sentence from the locale file)
    - "Last" question and answer
    - Talk button (hold = press/release; works without a hotkey)
    - Settings button
    - Banners: speech models missing → Download button with a progress bar from `download` events; hotkey inactive → reason
  - Settings view (spec §8.3 Simple): game, hotkey (a capture field: press keys → `Accel.display()`; validated by a `validate_hotkey(s) -> Result<String,String>` command), mode (Hold/Toggle), AI model (from `status.models`), voice per language, speech language (Auto/Türkçe/English), microphone (`listMics` + "Default"), start with computer, show answer popup, screen language (Auto/Türkçe/English), Developer mode switch (saved only; Plan 4 uses it). Save button → `saveSettings`; errors are shown inline.

- [ ] **Step 1: Write failing tests** (Rust, in `i18n.rs`)

```rust
#[test] fn locales_have_identical_keys() {
    let tr: serde_json::Value = serde_json::from_str(include_str!("../../../ui/locales/tr.json")).unwrap();
    let en: serde_json::Value = serde_json::from_str(include_str!("../../../ui/locales/en.json")).unwrap();
    let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(keys(&tr), keys(&en));
    assert!(keys(&en).len() >= 40);
}
#[test] fn every_ui_key_exists() {
    // scans ui/index.html and ui/src/*.ts for data-i18n="…" and t("…") keys (regex) and asserts each is in en.json
}
#[test] fn t_falls_back() {
    assert_eq!(t(Lang::Tr, "state.thinking"), "Düşünüyor");
    assert_eq!(t(Lang::Tr, "no.such.key"), "no.such.key");
}
```
- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement** the locales, i18n, api, both views and styles. Styling: system font stack, light/dark via `prefers-color-scheme`, a 420 px wide layout, and no external fonts or CDNs.
- [ ] **Step 4: Run** — `cargo test -q -p kilavuz-app i18n` → pass; `cd ui && npm run build` → no TS errors; `du -ch ui/dist/assets/*.{js,css} | tail -1` → under 100 KB.
- [ ] **Step 5: Manual check:** the window opens from the tray; the Talk button works; changing the model in Settings applies on the next question without a restart; switching the screen language to Türkçe changes all text (window + tray tooltip); closing the window hides it to the tray.
- [ ] **Step 6: Commit** — `git commit -m "feat(app): main window, settings view, Turkish/English UI"`

---

### Task 7: Answer popup

**Files:**
- Create: `ui/popup.html`, `ui/src/popup.ts`, `crates/kilavuz-app/src/popup.rs`
- Modify: `crates/kilavuz-app/tauri.conf.json` (window `popup`: 360×140, `visible: false`, `decorations: false`, `transparent: true`, `alwaysOnTop: true`, `skipTaskbar: true`, `focus: false`, `resizable: false`), `capabilities/default.json`

**Interfaces:**
- Consumes: events from the pump; `Settings.show_popup`; Task 1 popup spike decision.
- Produces:
  - `popup::popup_position(work_area: (i32, i32, u32, u32) /* x,y,w,h logical */, size: (u32, u32), margin: u32) -> (i32, i32)` (bottom-right inside the work area)
  - `popup::PopupMode { Window, Notification, Off }`; `popup::mode(show_popup: bool, wayland_positioning_ok: bool, is_wayland: bool) -> PopupMode`
  - `popup::on_event(app: &AppHandle, e: &Event)`:
    - `Heard` → show with the question and "…"
    - `Answer` → fill the answer
    - `Error` → show the localized message (not `Busy`)
    - `State(Idle)` → hide after 4 s (cancelled by a new turn)
    - Notification mode: one notification per answer or error (title = question)
  - `popup.ts` renders `{question, answer, error}` from a `popup` event; clicking the popup hides it.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn popup_bottom_right() {
    assert_eq!(popup_position((0, 0, 1920, 1080), (360, 140), 16), (1544, 924));
    assert_eq!(popup_position((1920, 0, 2560, 1440), (360, 140), 16), (4104, 1284));   // second monitor
}
#[test] fn popup_mode_rules() {
    assert_eq!(mode(false, true, false), PopupMode::Off);
    assert_eq!(mode(true, true, false), PopupMode::Window);
    assert_eq!(mode(true, false, true), PopupMode::Notification);
    assert_eq!(mode(true, true, true), PopupMode::Window);
}
```
`wayland_positioning_ok` is a constant set from the Task 1 spike result (ledger ruling).
- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — pass. Manual: during a question the popup appears bottom-right without stealing focus from a game or window, shows the answer, and hides 4 s after speaking; with "show answer popup" off, nothing appears.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): answer popup"`

---

### Task 8: Single instance, autostart, smoke checklist, README

**Files:**
- Modify: `crates/kilavuz-app/src/main.rs`, `Cargo.toml`, `README.md`
- Create: `docs/superpowers/2026-12-03-plan2-smoke-checklist.md`
- Delete: `spikes/`

**Interfaces:**
- Consumes: `Settings.start_with_computer`.
- Produces:
  - `tauri-plugin-single-instance`: a second launch shows and focuses the main window of the first
  - `tauri-plugin-autostart` (`MacosLauncher::LaunchAgent`, arg `--hidden`), enabled/disabled from `save_settings` when `start_with_computer` changes; the `--hidden` start keeps the main window closed
  - `main.rs` shows the main window on a normal start if readiness isn't Ready, or on first run (no settings file)

- [ ] **Step 1: Write failing test**

```rust
#[test] fn hidden_flag_parsing() {
    assert!(start_hidden(&["kilavuz".into(), "--hidden".into()]));
    assert!(!start_hidden(&["kilavuz".into()]));
}
```
- [ ] **Step 2: Run, verify it fails. Implement. Run → pass.**
- [ ] **Step 3: Smoke checklist** (write the file, then run it on KDE Wayland and record results in it):
  1. Fresh start, no settings → window opens, models banner (if models are moved away), and Download works.
  2. Hold-to-talk via the hotkey in a fullscreen window: tray colours, beeps, spoken answer, popup.
  3. Toggle mode, including a fast double press.
  4. Change the model and the game during a question; the next answer uses them; no freeze.
  5. Change the microphone while idle; the next question works.
  6. Türkçe screen language: window, tray tooltip, popup, spoken errors.
  7. Second launch focuses the first; close hides to the tray; Quit exits and leaves no `claude` process (`pgrep -f "claude -p"`).
  8. Start with the computer on → after log out and back in, it runs hidden in the tray.
  9. Deny the shortcut in the KDE dialog → banner shown, Talk button still works.
- [ ] **Step 4: README.** A "Desktop app (in progress)" section: `cd ui && npm install && npm run tauri dev`, and the Linux tray dependency (`libayatana-appindicator`).
- [ ] **Step 5: Final checks and commit** — `cargo test -q --workspace`, `cargo clippy -q --workspace --all-targets`, `cd ui && npm run build`; `git rm -r spikes`; `git commit -m "feat(app): single instance, autostart, smoke checklist"`
