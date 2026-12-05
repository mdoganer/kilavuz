# Settings Page Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A larger main window and a two-pane settings page (sidebar with search and sections, cards of title/description/control rows) that saves each change at once.

**Architecture:** Settings rows are declared once as data (`ui/src/settings/rows.tsx`: id, section, string keys, a control renderer). A pure `filterRows` does search. `SettingsPage` renders the sidebar and the selected section (or search results) in cards, and replaces `SettingsDrawer`, which is deleted. Changes go through one `useApplySetting` hook that merges a patch into the freshly saved settings and calls `save_settings`.

**Tech Stack:** React + TypeScript + shadcn (existing), Tauri 2 config, vitest (new dev dependency, for the pure search function only).

**Spec:** `docs/superpowers/specs/2026-12-05-settings-page-design.md`

## Global Constraints

- Main window: default 960×640, resizable, minimum 720×520. The popup window is unchanged.
- Sections, in order, and their rows exactly as the spec lists them: General (game, interface language, speech language, start with the computer, show answer popup, keep history); AI (provider cards, model); Voice (microphone, Turkish voice with ▶ sample, English voice with ▶ sample); Keyboard (hotkey, hold or press to talk); Advanced (developer mode).
- No Save button: every change is saved and applied at once; a hotkey is validated with `api.validateHotkey` first, and an invalid one shows an error toast and is not kept.
- Every save starts from `api.getSettings()` (the latest saved copy) and applies only the changed keys, so `connected`, tray game changes and test results are never overwritten.
- Every row has a title and a one-line description in both `ui/locales/en.json` and `ui/locales/tr.json` (keys `settings.row.<id>.title`, `settings.row.<id>.desc`; sections `settings.section.<id>`). The `locales_have_identical_keys` and `t("…")` key tests in `crates/kilavuz-app/src/i18n.rs` must pass.
- Unchanged: history panel, answer popup, Connect screen, provider card behaviour (reuse `ProviderCard`/`useProviders` as they are).
- Look: the existing dark/ember style; section icons from `lucide-react`.

## Review Focus

1. **Typing in a text field (game, hotkey)** must not save on every keystroke (each save can rebuild the AI harness): text rows save on blur or Enter (Task 2 check `text rows save on blur/Enter`).
2. **An invalid hotkey** shows the error and the field returns to the saved hotkey (Task 2 manual check).
3. **A search with no matches** shows a "No settings match" line, not an empty pane (Task 1 test `filterRows returns [] for no match` + Task 2 empty state).
4. **Changing the interface language** re-renders the page in the new language at once (Task 2 manual check).
5. **`openProvider(id)`** (toasts, model picker) opens the page on the AI section with that provider's card scrolled into view (Task 2 manual check).

---

### Task 1: Row model, search, strings

**Files:**
- Create: `ui/src/settings/rows.tsx`, `ui/src/settings/search.ts`, `ui/src/settings/search.test.ts`
- Modify: `ui/package.json` (devDependency `vitest`, script `"test": "vitest run"`), `ui/locales/en.json`, `ui/locales/tr.json`

**Interfaces:**
- Produces:
  - `export type SectionId = "general" | "ai" | "voice" | "keyboard" | "advanced";` and `export const SECTIONS: { id: SectionId; icon: LucideIcon }[]` (in order).
  - `export interface RowDef { id: string; section: SectionId; render: (ctx: RowCtx) => React.ReactNode; wide?: boolean }`. Title and description are `t(\`settings.row.${id}.title\`)` / `.desc`. `wide` rows (the provider cards) span the card instead of title-left/control-right.
  - `export interface RowCtx { settings: api.Settings; status: api.StatusDto; apply: (patch: Partial<api.Settings>) => Promise<void>; lists: { mics: string[]; tr: string[]; en: string[] } }`.
  - `export const ROWS: RowDef[]`, with ids `game, ui_language, speech_language, start_with_computer, show_popup, keep_history, providers, model, mic, voice_tr, voice_en, hotkey, talk_mode, developer_mode`.
  - `export function filterRows(rows: { id: string; section: string }[], query: string, text: (id: string) => string): { id: string; section: string }[]` in `search.ts`: case-insensitive, Turkish-aware (`toLocaleLowerCase("tr")`), matches on `text(id)` (title + " " + description); an empty or whitespace query returns `[]`.

- [ ] **Step 1: Add vitest and write the failing tests** in `ui/src/settings/search.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { filterRows } from "./search";
const rows = [{ id: "hotkey", section: "keyboard" }, { id: "voice_tr", section: "voice" }];
const text = (id: string) => ({ hotkey: "Kısayol Basılı tut", voice_tr: "Türkçe ses Okuma sesi" })[id]!;
describe("filterRows", () => {
  it("matches title or description, case-insensitive, Turkish-aware", () => {
    expect(filterRows(rows, "KISAYOL", text).map((r) => r.id)).toEqual(["hotkey"]);
    expect(filterRows(rows, "okuma", text).map((r) => r.id)).toEqual(["voice_tr"]);
  });
  it("returns [] for an empty query or no match", () => {
    expect(filterRows(rows, "   ", text)).toEqual([]);
    expect(filterRows(rows, "zzz", text)).toEqual([]);
  });
});
```
- [ ] **Step 2: Run** `cd ui && npx vitest run`. Expected: FAIL (module not found).
- [ ] **Step 3: Implement** `search.ts`, then `rows.tsx` (controls reuse the existing ones: `Input`, `Select`-based `Choice`, `Switch`, the voice ▶ sample button, `ProviderCard` list for `providers`; move `Choice`/`Field`-free helpers out of `SettingsDrawer.tsx` as needed). Add all `settings.section.*` and `settings.row.<id>.title/.desc` strings in both locales; reuse wording of the existing `settings.*` labels for titles, write new one-line descriptions, and add `settings.search` ("Search settings…") and `settings.no_match` ("No settings match").
- [ ] **Step 4: Run** `cd ui && npx vitest run && npm run build` and `cargo test -p kilavuz-app`. Expected: tests pass, build OK, locale tests pass.
- [ ] **Step 5: Commit** `feat(ui): settings rows, search and strings`.

### Task 2: Settings page, save on change, larger window

**Files:**
- Create: `ui/src/settings/SettingsPage.tsx`, `ui/src/settings/SettingRow.tsx`, `ui/src/settings/useApplySetting.ts`
- Modify: `ui/src/App.tsx` (render `SettingsPage` instead of `SettingsDrawer`; `openProvider` opens the page on `ai` and scrolls to `provider-card-<id>`), `crates/kilavuz-app/tauri.conf.json` (main window `width: 960, height: 640, minWidth: 720, minHeight: 520, resizable: true`)
- Delete: `ui/src/SettingsDrawer.tsx`

**Interfaces:**
- Consumes: `SECTIONS`, `ROWS`, `RowCtx`, `filterRows` (Task 1); `useProviders`, `ProviderCard` (existing).
- Produces:
  - `export function useApplySetting(onSaved: () => Promise<void>): (patch: Partial<api.Settings>) => Promise<void>`: `next = { ...(await api.getSettings()), ...patch }`; if `patch.hotkey` is set, `next.hotkey = await api.validateHotkey(patch.hotkey)` (rejects → `toast.error`, nothing saved, returns); `await api.saveSettings(next)`; if `patch.ui_language !== undefined` call `setLang`; `await onSaved()`. Errors → `toast.error(String(err))`.
  - `<SettingsPage settings status onBack onSaved focusSection?: SectionId focusProvider?: api.ProviderId | null />`.
  - `<SettingRow title desc control wide? />`: a row inside a rounded card (`rounded-xl border bg-card/40`), title in `text-sm font-medium`, description in `text-xs text-muted-foreground`, control right-aligned; rows separated by a border.

- [ ] **Step 1: Build `SettingRow` and `SettingsPage`.** Sidebar ~240 px: ← back button and title `settings.title`, search `Input` with a search icon, then `SECTIONS` as buttons (icon + `settings.section.<id>`), selected one highlighted. Pane: section title (`text-2xl font-semibold`), then that section's rows in one card; while the search box is non-empty, show `filterRows` results grouped under their section names, or `settings.no_match`. The pane scrolls; the sidebar stays.
- [ ] **Step 2: Text rows save on blur or Enter** (game, hotkey): keep a local draft per text row and call `apply` only on blur/Enter, and only if the value changed; the hotkey field keeps the existing key-capture behaviour from `SettingsDrawer` and reverts to the saved hotkey if `apply` fails. Selects and switches call `apply` immediately.
- [ ] **Step 3: Wire `App.tsx`:** ⚙ shows the page in place of the talk view (header hidden while it is open); `openProvider(id)` sets section `ai` + `focusProvider` and opens the page; delete `SettingsDrawer.tsx` and its import. Set the window sizes in `tauri.conf.json`.
- [ ] **Step 4: Verify:** `cd ui && npx vitest run && npm run build`, `cargo test --workspace`, `cargo clippy --workspace --all-targets` (clean). Then run the app (`npm run tauri dev` in `ui/`), open ⚙ and check, with a screenshot (`spectacle -b -n -a -o <file>`):
  - the window opens at 960×640 and cannot be made smaller than 720×520;
  - the page matches the spec's layout, each section shows its rows, search filters across sections and shows "No settings match";
  - changing a switch or select saves at once (reopen settings: kept), the game saves on blur, an invalid hotkey is refused and reverts, the interface language changes the page at once;
  - a "Sign in" toast action opens the AI section at the right provider card.
- [ ] **Step 5: Commit** `feat(ui): two-pane settings page, larger main window`.
