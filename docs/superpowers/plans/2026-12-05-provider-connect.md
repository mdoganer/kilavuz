# Provider Connect Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An end user connects Claude Code, Antigravity CLI and OpenCode from inside Kılavuz (detect → sign in → test → connected), with a terminal only for connecting an OpenCode provider.

**Architecture:** Core gets three small pieces: a provider registry with a shared harness builder and a test question, sign-in drivers that run each tool's own login and report steps through a callback, and `connected` bookkeeping in settings. The Tauri app exposes them as commands plus one `provider` UI event. The React UI renders one `ProviderCard` per provider, on a first-run Connect screen and in a Providers section of the settings drawer.

**Tech Stack:** Rust (kilavuz-core, Tauri 2 app), `tauri-plugin-opener` (new), React + shadcn UI, existing TR/EN locale JSON.

**Spec:** `docs/superpowers/specs/2026-12-05-provider-connect-design.md`

## Global Constraints

- Kılavuz never installs or updates the CLI tools.
- Never read, copy, store or proxy the tools' credentials. Only run their own login commands and pass the user's pasted code to `agy`'s stdin.
- A provider counts as connected only after a passed test: `settings.connected[id] = <unix seconds>`.
- Claude and Antigravity sign in with no terminal window. Only `opencode auth login` opens a terminal.
- Provider ids are exactly `claude_code`, `antigravity`, `opencode` (they match `HarnessKind` serde names).
- Test question: a generated 256×256 solid red JPEG plus `What colour fills this picture? One word.`. Pass = non-empty answer.
- Claude sign-in: poll `claude auth status --json` every 2 s, give up after 5 minutes.
- Antigravity sign-in: `agy -p=<ping> --output-format json`, URL read from stderr, code written to stdin. agy itself waits 60 s.
- Install-page URLs are checked at build time and never hard-coded unverified (spec Open item 2).
- Every new string exists in both `ui/locales/en.json` and `ui/locales/tr.json` (the `locales_have_identical_keys` test enforces it).
- Developer mode's custom command (`harness: command`) never sees the Connect screen.

## Review Focus

1. **Quitting the app or pressing Cancel during a sign-in** must not leave `claude auth login` or `agy` running. The login handle kills its child on cancel and on drop (Task 3 test `cancel_kills_the_login_process`).
2. **A pasted Antigravity code with spaces or newlines around it, or the whole callback URL pasted instead of the code**, must still work: trim, and take the `code` query parameter when a URL is pasted (Task 1 test `normalize_code_accepts_url_and_whitespace`).
3. **Clicking Sign in on a second card while one sign-in is running** cancels the first; only one login runs at a time (Task 5 test `second_sign_in_cancels_the_first`).
4. **Running a provider test while a voice question is in progress** must not touch the running question's harness. The test builds its own harness instance (Task 2 test `test_uses_its_own_harness`, and Task 5 wiring).
5. **No terminal emulator found on Linux** (minimal desktops): the OpenCode action shows the command with a Copy button instead of failing silently (Task 1 test `no_terminal_found_gives_none`, Task 6 UI).

---

### Task 1: Verify Antigravity's signed-out login, then add login helpers

The paste flow depends on behaviour that couldn't be re-run on the dev machine (spec Open item 1). This task checks it first.

**Files:**
- Create: `crates/kilavuz-core/src/harness/login.rs` (pure helpers only in this task)
- Modify: `crates/kilavuz-core/src/harness/mod.rs` (add `pub mod login;`)
- Create: `docs/superpowers/2026-12-05-agy-login-notes.md` (what the check found)

**Interfaces:**
- Produces:
  - `pub fn extract_auth_url(text: &str) -> Option<String>`: the first `https://accounts.google.com/` URL in `text`, up to the first whitespace.
  - `pub fn normalize_code(input: &str) -> String`: trimmed. If `input` parses as a URL with a `code` query parameter, returns that parameter.
  - `pub fn terminal_command(cmd: &[&str], env_terminal: Option<&str>, exists: &dyn Fn(&str) -> bool) -> Option<(String, Vec<String>)>`: program and args that open a terminal running `cmd`. Windows: `("cmd", ["/c","start","","cmd","/k", …cmd])`. Linux: the first existing of `$TERMINAL`, `x-terminal-emulator`, `konsole`, `gnome-terminal`, `kgx`, `xfce4-terminal`, `alacritty`, `kitty`, `xterm`, with that terminal's "run this" flag (`-e` for most; `--` for `gnome-terminal` and `kgx`).

- [ ] **Step 1: Check the signed-out flow by hand.** On a machine or a fresh OS user where `agy` is signed out, run `agy -p="hi" --output-format json` with stdin from a pipe you control (`mkfifo`, or a small Python script). Record:
  - the exact stderr lines before the URL;
  - whether writing `<code>\n` to stdin finishes the login;
  - what the success and wrong-code outputs look like;
  - whether the 60 s wait is fixed.

  Write the results to `docs/superpowers/2026-12-05-agy-login-notes.md`. **If writing the code to stdin does not work**, stop and tell the owner: per the spec, Antigravity then falls back to a terminal running `agy` (Task 3's `start_agy` becomes `terminal_command(&["agy"], …)`, and the paste UI in Task 6 is dropped).
- [ ] **Step 2: Write failing tests** in `login.rs`:

```rust
#[test] fn extracts_the_google_url() {
    let err = "Authentication required. Please visit the URL to log in:\n  https://accounts.google.com/o/oauth2/auth?a=1&b=2\n\nWaiting for authentication (timeout 60s)...";
    assert_eq!(extract_auth_url(err).as_deref(), Some("https://accounts.google.com/o/oauth2/auth?a=1&b=2"));
    assert_eq!(extract_auth_url("nothing here"), None);
}
#[test] fn normalize_code_accepts_url_and_whitespace() {
    assert_eq!(normalize_code("  4/0Abc-123 \n"), "4/0Abc-123");
    assert_eq!(normalize_code("https://antigravity.google/oauth-callback?code=4%2F0Abc&state=x"), "4/0Abc");
}
#[test] fn terminal_prefers_env_then_list() {
    let cmd = ["opencode", "auth", "login"];
    let yes = |p: &str| p == "konsole" || p == "xterm";
    assert_eq!(terminal_command(&cmd, Some("kitty"), &|p| p == "kitty"), Some(("kitty".into(), vec!["-e".into(), "opencode".into(), "auth".into(), "login".into()])));
    assert_eq!(terminal_command(&cmd, None, &yes).unwrap().0, "konsole");
}
#[test] fn no_terminal_found_gives_none() {
    assert_eq!(terminal_command(&["opencode"], None, &|_| false), None);
}
```
  Mark the two terminal tests `#[cfg(not(windows))]`, and add a `#[cfg(windows)]` test that the Windows form is `cmd /c start "" cmd /k …`.
- [ ] **Step 3: Run** `cargo test -p kilavuz-core --lib login`. Expected: compile errors / FAIL.
- [ ] **Step 4: Implement the three functions.** Parse URLs by hand; don't add a crate: split on `?` and `&`, then percent-decode `%2F`-style escapes.
- [ ] **Step 5: Run** `cargo test -p kilavuz-core --lib login`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): login helpers and agy sign-in notes`.

### Task 2: Provider registry, shared harness builder, test question

**Files:**
- Create: `crates/kilavuz-core/src/harness/providers.rs`
- Modify: `crates/kilavuz-core/src/harness/mod.rs`, `crates/kilavuz-core/src/bin/kilavuz-cli.rs` (use `build`), `crates/kilavuz-app/src/state.rs` (`harness_for` calls `build`)

**Interfaces:**
- Consumes: the existing `ClaudeCode::new`, `AntigravityCli::new`, `OpenCode::new`, `CommandHarness::new`, `Settings`, `HarnessKind`.
- Produces:
  - `#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)] #[serde(rename_all = "snake_case")] pub enum ProviderId { ClaudeCode, Antigravity, #[serde(rename = "opencode")] OpenCode }`.
  - `impl ProviderId { pub const ALL: [ProviderId; 3]; pub fn id(self) -> &'static str; pub fn name(self) -> &'static str /* "Claude Code" | "Antigravity CLI" | "OpenCode" */; pub fn program(self) -> &'static str /* claude | agy | opencode */; pub fn install_url(self) -> &'static str; pub fn kind(self) -> HarnessKind; pub fn from_kind(k: HarnessKind) -> Option<ProviderId> }`.
  - `pub fn build(s: &Settings, kind: HarnessKind, timeout: Duration) -> Box<dyn Harness>`: the one place harnesses are made. It replaces both `harness_for` bodies.
  - `pub fn sample_jpeg() -> Vec<u8>`: 256×256, RGB `[220, 20, 20]`.
  - `pub const TEST_QUESTION: &str = "What colour fills this picture? One word.";`
  - `pub fn run_test(s: &Settings, id: ProviderId, timeout: Duration) -> Result<String, HarnessError>`: builds a **fresh** harness with `build`, asks `TEST_QUESTION` with `sample_jpeg()`, shuts it down, and maps an empty answer to `Failed("empty answer")`.

- [ ] **Step 1: Failing tests** in `providers.rs`:

```rust
#[test] fn ids_match_harness_kinds() {
    for p in ProviderId::ALL { assert_eq!(ProviderId::from_kind(p.kind()), Some(p)); }
    assert_eq!(serde_json::to_string(&ProviderId::OpenCode).unwrap(), "\"opencode\"");
    assert_eq!(ProviderId::from_kind(HarnessKind::Command), None);
}
#[test] fn sample_is_a_red_jpeg() {
    let img = image::load_from_memory(&sample_jpeg()).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (256, 256));
    let p = img.get_pixel(128, 128); assert!(p[0] > 180 && p[1] < 60 && p[2] < 60);
}
```
  And, alone in its own integration test file `crates/kilavuz-core/tests/provider_test.rs` (its own process, so changing `PATH` can't race other tests):

```rust
#[test] fn test_uses_its_own_harness() {
    // Builds a fresh harness from the given provider, not the active one: with nothing on PATH,
    // testing OpenCode fails as NotInstalled even though Claude is the active harness.
    let mut s = Settings::default(); s.harness = HarnessKind::ClaudeCode;
    std::env::set_var("PATH", "/nonexistent"); std::env::set_var("HOME", "/nonexistent"); // edition 2021: safe
    assert_eq!(run_test(&s, ProviderId::OpenCode, Duration::from_secs(5)).unwrap_err(), HarnessError::NotInstalled);
}
```
- [ ] **Step 2: Run** `cargo test -p kilavuz-core --lib providers`. Expected: FAIL.
- [ ] **Step 3: Implement** the registry, `build`, `sample_jpeg` and `run_test`. Then make `kilavuz-cli`'s `harness()` and the app's `harness_for` call `build(s, s.harness, …)`.
- [ ] **Step 4: Verify the install URLs.** Open each candidate (Claude Code docs, Antigravity CLI download page, opencode.ai) and use only pages that exist today. Note them in the commit message.
- [ ] **Step 5: Run** `cargo test --workspace`. Expected: all pass (the existing harness and app tests prove the builder refactor kept behaviour).
- [ ] **Step 6: Commit** `feat(core): provider registry, shared harness builder, test question`.

### Task 3: Sign-in drivers for Claude and Antigravity

**Files:**
- Modify: `crates/kilavuz-core/src/harness/login.rs`
- Create: `crates/kilavuz-core/tests/login_drivers.rs` (shell fakes, unix only)

**Interfaces:**
- Consumes: `extract_auth_url`, `normalize_code` (Task 1); `process::command` and `process::resolve_program`.
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Serialize)] #[serde(tag = "step", content = "detail", rename_all = "snake_case")] pub enum LoginStep { Waiting, Url(String), NeedCode, SignedIn, Failed(String), Cancelled }`.
  - `pub struct LoginHandle`: `submit_code(&self, code: &str)`, `cancel(&self)`. `Drop` kills the child.
  - `pub fn start_claude(program: &Path, poll: Duration, give_up: Duration, on_step: Box<dyn Fn(LoginStep) + Send>) -> LoginHandle`: spawns `claude auth login` with no window, sends `Waiting`, then polls `<program> auth status --json` every `poll` until `loggedIn: true` (→ `SignedIn`, then kills the login process) or `give_up` (→ `Failed("timed out")`). If the login process prints an `https://` URL, also send `Url(..)` so the UI can offer "Open link again".
  - `pub fn start_agy(program: &Path, on_step: Box<dyn Fn(LoginStep) + Send>) -> LoginHandle`: spawns `<program> -p=hi --output-format json` with stdin piped. It reads stderr until `extract_auth_url` finds a URL (→ `Url(u)`, then `NeedCode`). `submit_code` writes `normalize_code(code) + "\n"`. Then it reads stdout JSON: `"status":"SUCCESS"` → `SignedIn`; anything else → `Failed(error)`. If the process exits before a code is submitted → `Failed("timed out")`.
  - The app uses the real values `poll = 2 s` and `give_up = 5 min`. Tests pass small ones.

- [ ] **Step 1: Failing tests** in `tests/login_drivers.rs`, with shell-script fakes written once per run (reuse the OnceLock + "text file busy" wait pattern from `harness/opencode.rs` tests):
  - `claude_signs_in_after_polls`: the fake's `auth status --json` returns `{"loggedIn":false}` twice, then `{"loggedIn":true}` (keep a counter in a temp file). Steps seen: `[Waiting, SignedIn]`.
  - `claude_gives_up`: the fake never logs in, `give_up = 300 ms`. The last step is `Failed("timed out")`.
  - `agy_asks_for_code_and_accepts_it`: the fake prints the auth text and a URL to stderr, reads one line, prints `{"status":"SUCCESS",...}` if the line is `good-code`. Submit `"  good-code \n"`. Steps are `[Url(..), NeedCode, SignedIn]`.
  - `agy_wrong_code_fails`: submitting `bad` makes the last step `Failed(..)`.
  - `cancel_kills_the_login_process`: start the Claude fake (which sleeps), `cancel()`. The last step is `Cancelled`, and the fake's pid file shows the process is gone within 1 s.
- [ ] **Step 2: Run** `cargo test -p kilavuz-core --test login_drivers`. Expected: FAIL.
- [ ] **Step 3: Implement** `LoginStep`, `LoginHandle`, `start_claude` and `start_agy`. Run one thread per login; a `Mutex<Option<Child>>` shared with the handle lets `cancel` and `Drop` kill it.
- [ ] **Step 4: Run** the same command. Expected: PASS. Then `cargo clippy -p kilavuz-core --all-targets`: clean.
- [ ] **Step 5: Commit** `feat(core): sign-in drivers for Claude Code and Antigravity`.

### Task 4: `connected` in settings

**Files:**
- Modify: `crates/kilavuz-core/src/settings.rs`, `ui/src/api.ts` (the `Settings` type)

**Interfaces:**
- Produces:
  - `pub connected: BTreeMap<String, i64>` on `Settings` (serde default empty).
  - `pub fn mark_connected(&mut self, id: ProviderId, now: i64)`: records the time. If it's the first connected provider and the current harness isn't connected, it also sets `harness = id.kind()`.
  - `pub fn clear_connected(&mut self, id: ProviderId)`.
  - `pub fn needs_connect(&self) -> bool`: `connected.is_empty() && harness != HarnessKind::Command`.

- [ ] **Step 1: Failing tests:** `first_connection_becomes_active` (default settings, mark `Antigravity` → `harness == Antigravity`; then mark `OpenCode` → harness is still `Antigravity`), `clear_removes_only_that_provider`, `needs_connect_skips_custom_command`, `connected_round_trips` (save/load keeps the map).
- [ ] **Step 2: Run** `cargo test -p kilavuz-core --lib settings`. Expected: FAIL.
- [ ] **Step 3: Implement**, and add `connected: Record<string, number>` to the TS `Settings` type.
- [ ] **Step 4: Run** the tests. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): connected providers in settings`.

### Task 5: App commands and the `provider` event

**Files:**
- Create: `crates/kilavuz-app/src/providers.rs` (commands plus the single running login)
- Modify: `crates/kilavuz-app/src/events.rs` (new `UiEvent::Provider`), `crates/kilavuz-app/src/main.rs` (register commands, `tauri_plugin_opener::init()`), `crates/kilavuz-app/Cargo.toml` (`tauri-plugin-opener = "2"`), `crates/kilavuz-app/capabilities/*.json` (opener permission), `crates/kilavuz-app/src/state.rs` (clear `connected` on a sign-in error), `ui/src/api.ts` (bindings and event type)

**Interfaces:**
- Consumes: `ProviderId`, `run_test`, `build` (Task 2); `start_claude`, `start_agy`, `LoginHandle`, `LoginStep`, `terminal_command` (Tasks 1 and 3); `mark_connected`, `clear_connected` (Task 4).
- Produces (Tauri commands, all returning quickly; slow work runs on threads):
  - `provider_statuses() -> Vec<ProviderDto>` (async). `ProviderDto { id: ProviderId, name, installed, version: Option<String>, signed_in: Option<bool>, connected_at: Option<i64>, install_url }`. The status of each provider is built with `build(..).status()`, running all three in parallel.
  - `provider_sign_in(id: ProviderId)`: starts the driver (Claude/Antigravity; OpenCode → error `"not needed"`), replacing any running login.
  - `provider_submit_code(code: String)`, `provider_cancel()`.
  - `provider_test(id: ProviderId)`: `run_test` on a thread. Ok → `mark_connected(id, now)`, save settings, emit `Connected(answer)`. Err → emit `Failed`; on `NotSignedIn` also `clear_connected`.
  - `provider_use(id: ProviderId)`: sets `harness = id.kind()` through the existing `apply_settings`.
  - `opencode_connect_terminal() -> Option<String>`: opens `terminal_command(&["opencode","auth","login"], …)`. Returns `None` if one opened, or the command text `"opencode auth login"` for the Copy fallback.
  - `UiEvent::Provider { id: ProviderId, step: ProviderStep }`. `ProviderStep` = the `LoginStep` variants plus `Testing` and `Connected(String)`. It serializes as `{"kind":"provider","id":"claude_code","step":"url","detail":"https://…"}`.

- [ ] **Step 1: Failing tests** in `providers.rs` (pure parts, no Tauri runtime):
  - `second_sign_in_cancels_the_first`: a `Logins` holder with `start(id, handle)`. Starting a second login calls `cancel` on the first (use a fake handle that records `cancel`).
  - `provider_event_json`: `UiEvent::Provider { id: Antigravity, step: Url("u") }` serializes to `{"kind":"provider","id":"antigravity","step":"url","detail":"u"}`.
  - In `state.rs`: `sign_in_error_clears_connected`. Feeding `Event::Error(UserError::NotSignedIn)` through the existing event handling, with `harness = ClaudeCode`, removes `claude_code` from `connected`.
- [ ] **Step 2: Run** `cargo test -p kilavuz-app`. Expected: FAIL.
- [ ] **Step 3: Implement.** Hold `Logins` in Tauri managed state. Drive URLs with `tauri_plugin_opener::OpenerExt::opener().open_url`: open the agy URL as soon as `Url` arrives, and open install pages from the UI via the opener JS API. When the main window regains focus, emit a fresh OpenCode model list (reuse `refresh_harness_status` if OpenCode is active; otherwise the UI refetches `provider_statuses`).
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets`. Expected: pass, clean.
- [ ] **Step 5: Commit** `feat(app): provider sign-in, test and use commands`.

### Task 6: UI: provider cards, Connect screen, Providers section

**Files:**
- Create: `ui/src/ProviderCard.tsx`, `ui/src/ConnectScreen.tsx`
- Modify: `ui/src/App.tsx` (show `ConnectScreen` after the models screen when `settings.needs_connect`, i.e. `Object.keys(connected).length === 0 && harness !== "command"`), `ui/src/SettingsDrawer.tsx` (Providers section above the model field), `ui/src/Subscriptions.tsx` (mark providers that aren't connected; picking one of their models opens the settings drawer at its card instead of switching), `ui/src/App.tsx` "signed out" toast (add a **Sign in** action that opens the drawer), `ui/locales/en.json`, `ui/locales/tr.json`

**Interfaces:**
- Consumes: `api.providerStatuses()`, `api.providerSignIn(id)`, `api.providerSubmitCode(code)`, `api.providerCancel()`, `api.providerTest(id)`, `api.providerUse(id)`, `api.opencodeConnectTerminal()`, and the `provider` event (Task 5). `openUrl` comes from `@tauri-apps/plugin-opener`.
- Produces: `<ProviderCard p={ProviderDto} live={ProviderStep | undefined} inSettings={boolean} />`, `<ConnectScreen statuses onDone />`.

- [ ] **Step 1: Card states.** Implement the state → line/button table from the spec's UI section exactly:
  - Not installed: **How to install** + **Check again**.
  - Signed out: **Sign in** / **Sign in with Google**.
  - Claude signing in: browser text + **Cancel**.
  - Antigravity signing in: code field + 60 s countdown + **Continue** / **Open link again** / **Cancel**.
  - Signed in: **Test**.
  - Testing: no button.
  - Connected: ✓ + the answer + **Use this** (settings only).
  - Failed: message + **Try again**.

  `Cancelled` and a sign-in `Failed("timed out")` go back to the signed-out state with no toast (spec Errors). For OpenCode, also show a **Connect a provider ↗** link. Clicking it calls `opencodeConnectTerminal()`; if that returns text, show it with a **Copy** button (Review Focus 5).
- [ ] **Step 2: Strings.** Add every card string under a `providers.` prefix in both locale files. All other strings in these files use `{name}` placeholders: keep that style.
- [ ] **Step 3: Run** `cd ui && npm run build` and `cargo test -p kilavuz-app` (the locale and `t("…")` key tests). Expected: build OK, tests pass.
- [ ] **Step 4: Commit** `feat(ui): connect screen and provider cards`.

### Task 7: Smoke test on a fresh profile, docs

**Files:**
- Modify: `docs/superpowers/2026-12-03-plan2-smoke-checklist.md` (new "Providers" section), `README.md` (Setup: "Install the AI tool you want, then connect it in the app"; drop the terminal sign-in lines)

- [ ] **Step 1: Write the checklist section**, following the spec's Testing section. Use a fresh profile: move `~/.config/kilavuz/settings.json` aside.
  1. The Connect screen appears.
  2. Claude: Sign in → the browser opens → back in the app the card shows Signed in → Test → ✓.
  3. Antigravity: the same, using the paste box.
  4. OpenCode: Test with free models → ✓. Then Connect a provider → a terminal opens → after closing it, new models appear.
  5. The main view appears.
  6. Cancel each sign-in halfway → no `claude` or `agy` processes are left (`pgrep -a claude; pgrep -a agy`).
- [ ] **Step 2: Run it on Linux.** Record the results in the checklist. Windows is to be run before release; leave it unticked and say so.
- [ ] **Step 3: Run** `cargo test --workspace -- --include-ignored` (real harness tests; free OpenCode may hit its usage limit, so note that rather than calling it a failure).
- [ ] **Step 4: Commit** `docs: provider connect smoke checklist and README setup`.
