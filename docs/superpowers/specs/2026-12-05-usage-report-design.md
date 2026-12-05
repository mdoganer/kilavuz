# Kılavuz: usage ring for every provider and a usage report

Date: 2026-12-05. Builds on the settings page design (2026-12-05-settings-page-design.md).

## Why
The usage ring next to the question box only works for Claude. The owner wants it for every
provider, plus a usage report in settings, so they can see how close they are to being cut off and
what Kılavuz's questions cost.

## Decisions (the owner's)
- Approach A: **limits come from each tool** (account-wide: they decide when you are cut off),
  **tokens are counted by Kılavuz** from each answer (what Kılavuz used).
- A ring for every provider; a report in settings.

## What each tool reports (verified 2026-12-05)
| | Limits | Tokens per answer |
|---|---|---|
| Claude Code | `rate_limit_event` in the stream (5-hour, weekly), already parsed | `result` event `usage` (`input_tokens`, `output_tokens`, cache fields) |
| Antigravity | `agy usage --json` → `command.data.groups[]` (`name`, `description`, `buckets[]` with `window` `weekly`/5-hour, `remaining_fraction`, `reset_time` RFC 3339). Groups: "Gemini Models", "Claude and GPT models" | `result.usage` (`input_tokens`, `output_tokens`, `thinking_tokens`, `cache_read_tokens`) |
| OpenCode | none (free tier just fails with "Free usage limit reached") | `step_finish.part.tokens` (`input`, `output`, `reasoning`, `cache.read`) |

## Design

### Core
- `Harness::take_tokens(&mut self) -> Option<TokenCount>` (default `None`): the tokens of the last
  answer. `TokenCount { input: u64, output: u64 }`; output includes thinking/reasoning tokens; cache
  reads count as input. Implemented by Claude, Antigravity and OpenCode.
- The orchestrator, after each answered question, emits `Event::Tokens { harness, model, tokens }`.
- `UsageWindow` gains `group: Option<String>` (Antigravity's group name; `None` for Claude).
  `kind` stays `five_hour` / `seven_day` (agy `weekly` → `seven_day`).
- `antigravity::read_usage(program) -> Option<Usage>`: runs `agy usage --json`, maps every bucket to
  a window; `used = 1 - remaining_fraction`; `limited = remaining_fraction <= 0`.
  A `reset_time` at the Unix epoch means "no reading" → `resets_at = 0`.

### App
- Usage readings are kept per harness (`claude_code`, `antigravity`), cached on disk as today
  (`usage.json` becomes a map), and sent with the existing `usage` event.
- Antigravity limits are read only after each answered question while Antigravity is active (the owner: no timed or background reads). At start, on focus and in settings the last saved reading is shown.
  when settings' Usage section opens, and on window focus, at most once a minute.
- Token counts go to a `tokens` table in the existing local database (`at, harness, model, input,
  output`), recorded for every answered question regardless of "Save history" (numbers only, no text).
- Command `usage_report() -> UsageReport`: per provider, its limit windows (if any) and token totals
  for today, the last 7 days, and the last 7 days per model.

### UI
- **Ring** (next to the question box) shows the active provider:
  - Claude: 5-hour window used (as now).
  - Antigravity: 5-hour window of the group the selected model belongs to (Gemini models →
    "Gemini Models"; Claude/GPT models → "Claude and GPT models"); popup lists that group's windows.
  - OpenCode: an empty ring; popup: "OpenCode doesn't report limits" and tokens used today.
  - Custom command: no ring (as now for non-Claude).
- **Settings → Usage** (new section after AI): one card per provider: its limit bars with reset times
  (Antigravity: both groups), then tokens today / last 7 days, and a small per-model list for 7 days.
  A provider with nothing recorded shows "No questions yet."

## Non-goals
- Billing or cost in money. Usage outside Kılavuz in the token report (limits are account-wide
  anyway). Charts.

## Calls made here (check these)
- Token counts are kept even when "Save history" is off: they hold no text.
- Thinking/reasoning tokens are counted as output; cache reads as input.
