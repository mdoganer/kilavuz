# Usage Ring and Report Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A usage ring for every provider and a Usage section in settings: limits from each tool, tokens counted by Kılavuz.

**Architecture:** Each harness reports the tokens of its last answer (`take_tokens`); the question loop emits them as `Event::Tokens`, and the app writes them to a `tokens` table. Antigravity limits come from `agy usage --json`, parsed into the existing `Usage`/`UsageWindow` (plus a `group`). The app keeps one usage reading per harness and serves a `usage_report` command; the UI ring and the settings section read from those.

**Tech Stack:** Rust (kilavuz-core, Tauri app, rusqlite), React + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-05-usage-report-design.md`

## Global Constraints

- Limits come from each tool; tokens are counted by Kılavuz from each answer.
- `TokenCount { input: u64, output: u64 }`: output includes thinking/reasoning tokens; cache reads count as input.
- Claude tokens: `result.usage` (`input_tokens` + `cache_read_input_tokens` + `cache_creation_input_tokens` → input; `output_tokens` → output). Antigravity: `result.usage` (`input_tokens` + `cache_read_tokens` → input; `output_tokens` + `thinking_tokens` → output). OpenCode: sum of `step_finish.part.tokens` (`input` + `cache.read` → input; `output` + `reasoning` → output).
- Antigravity limits: `agy usage --json` → `command.data.groups[].buckets[]`; `window` `weekly` → kind `seven_day`, otherwise `five_hour`; `used = 1 - remaining_fraction`; `limited = remaining_fraction <= 0`; a `reset_time` at the Unix epoch → `resets_at = 0` ("no reading"). `group = Some(group.name)`.
- Antigravity limits are read at most once a minute: at app start, after each answered question while Antigravity is active, when Settings → Usage opens, and on window focus.
- Token rows are recorded for every answered question regardless of "Save history" (numbers only).
- Ring: Claude → 5-hour window; Antigravity → 5-hour window of the selected model's group (`gemini-*` → "Gemini Models", otherwise the group whose name starts with "Claude"); OpenCode → empty ring, popup "OpenCode doesn't report limits" + tokens today; command → no ring.
- Settings → Usage section after AI: one card per provider: limit bars with reset times, tokens today / last 7 days, per-model list for 7 days; "No questions yet." when empty. Strings in both locales.

## Review Focus

1. **Antigravity not installed or signed out**: `read_usage` returns `None` quietly; the ring stays empty, no error toast (Task 2 test `read_usage_failure_is_none`).
2. **An old `usage.json`** holding a single Claude `Usage` (before this change) must still load (Task 3 test `old_usage_file_loads`).
3. **Tokens recorded with "Save history" off** (Task 3 test `tokens_recorded_without_history`).
4. **A selected Antigravity model in no known group** (new codenames): ring falls back to the first group with a reading (Task 4 test `groupFor falls back`).
5. **Epoch reset times** never show "resets 1970" (Task 2 test asserts `resets_at == 0`; Task 4 UI shows no reset line for 0, as today).

---

### Task 1: Tokens from each harness, `Event::Tokens`

**Files:** Modify `crates/kilavuz-core/src/harness/{mod.rs,session.rs,protocol.rs,claude.rs,antigravity.rs,opencode.rs}`, `crates/kilavuz-core/src/orchestrator.rs`, `crates/kilavuz-core/src/bin/fake-claude.rs` (emit a `usage` in its result).

**Interfaces:**
- Produces: `pub struct TokenCount { pub input: u64, pub output: u64 }` (Clone, Copy, Debug, PartialEq, Serialize, Deserialize) in `harness/mod.rs`; `Harness::take_tokens(&mut self) -> Option<TokenCount>` (default `None`); `session::Event::Result { text, is_error, tokens: Option<TokenCount> }`; `opencode::RunOutput.tokens: Option<TokenCount>`; `orchestrator::Event::Tokens(TokenCount)`, serialized `{"kind":"tokens","tokens":{"input":…,"output":…}}`, emitted right after `Event::Usage` (before `Answer`) when the harness had tokens.

- [ ] **Step 1: Failing tests:** `protocol::parse_result_reads_tokens` (a Claude result line with `"usage":{"input_tokens":10,"cache_read_input_tokens":5,"cache_creation_input_tokens":1,"output_tokens":7}` → `tokens: Some(TokenCount{input:16,output:7})`); `antigravity::parses_tokens` (real agy result line with `usage` input 10984, output 27, thinking 24, cache_read 0 → `{input:10984, output:51}`); `opencode::parses_tokens` (two `step_finish` lines with `tokens` → summed); `orchestrator::tokens_event_follows_usage` (fake harness returning `Some(TokenCount{input:1,output:2})` from `take_tokens` → events contain `Event::Tokens(..)` before `Answer`); `claude_harness.rs::reports_tokens` (fake-claude result with usage → `take_tokens()` is `Some` once, then `None`).
- [ ] **Step 2: Run** `cargo test -p kilavuz-core`. Expected: FAIL (fields and methods missing).
- [ ] **Step 3: Implement.** `StreamHarness` stores the tokens of the last `Result` and `take_tokens` hands them over once; `OpenCode` likewise from `RunOutput`.
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets`. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat(core): token counts from each harness`.

### Task 2: Antigravity limits

**Files:** Modify `crates/kilavuz-core/src/harness/{mod.rs,antigravity.rs}` and every `UsageWindow { .. }` literal (add `group: None`).

**Interfaces:**
- Produces: `UsageWindow.group: Option<String>` (serde default, skipped when `None`); `antigravity::parse_usage(json: &str) -> Option<Vec<UsageWindow>>`; `antigravity::read_usage(program: Option<&Path>) -> Option<Usage>` (runs `agy usage --json` with a 15 s timeout via `run_capture`; `Usage { harness: "antigravity", windows, read_at: now }`; `None` on any failure).

- [ ] **Step 1: Failing tests** in `antigravity.rs`: `parse_usage_maps_groups_and_buckets` using the real output (store it as a const: two groups, Gemini weekly 0.9828… reset `2026-12-11T21:07:25Z`, Gemini 5h, Claude/GPT weekly and 5h at 1.0 with epoch reset) → 4 windows; Gemini weekly is `kind "seven_day"`, `used ≈ 0.0171`, `resets_at == 1797023245`, `group == Some("Gemini Models")`; Claude/GPT ones have `resets_at == 0`, `used == 0.0`; `parse_usage_rejects_garbage` (`"not json"` → `None`); `read_usage_failure_is_none` (`read_usage(Some(Path::new("/nonexistent/agy")))` → `None`).
- [ ] **Step 2: Run** `cargo test -p kilavuz-core --lib antigravity`. Expected: FAIL.
- [ ] **Step 3: Implement.** Parse RFC 3339 by hand (`YYYY-MM-DDTHH:MM:SSZ` → Unix seconds; no new crate).
- [ ] **Step 4: Run** `cargo test --workspace`, clippy. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat(core): Antigravity limits from agy usage`.

### Task 3: App: per-harness usage, token log, report command

**Files:** Modify `crates/kilavuz-app/src/{state.rs,history.rs,commands.rs,events.rs,main.rs}`, `ui/src/api.ts`.

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces:
  - `AppState.usage: BTreeMap<String, Usage>` (keyed by `Usage.harness`); `usage.json` holds that map; a file holding a single `Usage` still loads (into the map under its own `harness`).
  - `History::add_tokens(at, harness, model, input, output)` and `History::token_report(now) -> Vec<TokenRow>` where `TokenRow { harness, model, today: TokenCount, week: TokenCount }` (today = since local midnight; week = last 7×24 h). Table `tokens(at INTEGER, harness TEXT, model TEXT, input INTEGER, output INTEGER)`. The `History` is opened even when "Save history" is off; only entries respect that setting.
  - On `Event::Tokens(t)`: `add_tokens(now, settings.harness id, settings.active_model(), t.input, t.output)`.
  - `refresh_antigravity_usage(app)`: throttled to once per 60 s; runs `read_usage` on a thread; stores + emits the existing `usage` event. Called at startup, after an answer when `harness == antigravity`, from `usage_report`, and on main-window focus.
  - Command `usage_report() -> UsageReport { usage: BTreeMap<String, Usage>, tokens: Vec<TokenRow> }` (async).
  - `StatusDto.usage` becomes `usages: BTreeMap<String, Usage>`; TS types updated.

- [ ] **Step 1: Failing tests:** `old_usage_file_loads`, `usage_map_round_trips`, `tokens_recorded_without_history` (keep_history false → a `Tokens` event still adds a row), `token_report_splits_today_and_week` (rows at now, now−2 days, now−8 days → today has 1, week has 2, the 8-day row is excluded), `throttle_allows_once_a_minute` (a pure `Throttle::ready(now)`).
- [ ] **Step 2: Run** `cargo test -p kilavuz-app`. Expected: FAIL.
- [ ] **Step 3: Implement**, register `usage_report`, call the refresh where listed.
- [ ] **Step 4: Run** `cargo test --workspace`, clippy, `cd ui && npm run build`. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat(app): usage per provider, token log, usage report`.

### Task 4: UI: ring for every provider, Settings → Usage

**Files:** Create `ui/src/usage.ts` (+ `usage.test.ts`), `ui/src/settings/UsageSection.tsx`. Modify `ui/src/Subscriptions.tsx`, `ui/src/App.tsx`, `ui/src/settings/rows.tsx` (section `usage` after `ai`), `ui/src/settings/SettingsPage.tsx`, locales.

**Interfaces:**
- Produces: `groupFor(model: string, windows: api.UsageWindow[]): string | null` (gemini-* → "Gemini Models"; otherwise the group starting with "Claude"; falls back to the first group that has windows); `ringWindows(harness: api.Harness, settings: api.Settings, usages): api.UsageWindow[]`; `<UsageRing settings status />` shown for every provider except `command`; `<UsageSection />` loading `api.usageReport()` when shown.

- [ ] **Step 1: Failing tests** (`usage.test.ts`): `groupFor` picks Gemini for `gemini-4-hydrogen-low`, Claude/GPT for `claude-sonnet-5-5-low`, falls back to the first group for an unknown id; `ringWindows` returns `[]` for opencode and the right group's windows for antigravity.
- [ ] **Step 2: Run** `cd ui && npx vitest run`. Expected: FAIL.
- [ ] **Step 3: Implement** the ring changes (popup title is the provider name; OpenCode popup: `subs.no_limits` + tokens today from the report) and `UsageSection` (cards per provider, bars like the ring popup's `WindowRow`, "Today" / "Last 7 days" token lines, per-model list, `usage.none` when empty). Add the section id `usage` (icon `GaugeIcon`) to `SECTIONS`; it renders `UsageSection` instead of rows. New strings in both locales.
- [ ] **Step 4: Run** `npx vitest run && npm run build`, `cargo test -p kilavuz-app` (locale keys). Then run the app and check the ring for Claude and Antigravity, and Settings → Usage, with a screenshot of the Kılavuz window only.
- [ ] **Step 5: Commit** `feat(ui): usage ring for every provider, usage report in settings`.
