# Kılavuz: connecting AI providers from the app

Date: 2026-12-05. Builds on `2026-12-03-desktop-app-design.md` (G2: first-run AI step).

## Why

Kılavuz is moving from "the author's local app" to an app other people download and install.
Today a user has to go to a terminal to sign in to Claude Code, Antigravity CLI or OpenCode, and
the app only reports "not installed" or "signed out". An end user should get from a fresh install
to a working answer with buttons, the way OpenClaw's onboarding does: detect what is there, sign
in, test with a real question, and only then call the provider connected.

## Who

People who can install a CLI tool themselves (the owner's decision: Kılavuz never installs the
tools), but should not need a terminal for anything else.

## Goals

- G1. Each provider shows one clear state and one next step: not installed → install link; signed
  out → **Sign in**; signed in → **Test**; tested → connected.
- G2. Sign-in happens inside the app for Claude and Antigravity, with no terminal window.
- G3. OpenCode works with its free models without any sign-in; connecting an OpenCode provider
  (Anthropic, OpenAI, Copilot…) is the one place a terminal opens.
- G4. A provider counts as connected only after it answered a real test question with an image.
- G5. A new user sees a "Connect an AI" screen until one provider is connected; afterwards the same
  cards live in a Providers section of the settings drawer.
- G6. Turkish and English, like the rest of the UI.

## Non-goals

- Installing or updating the CLI tools.
- Our own API-key fields or credential storage. Keys and logins stay in each tool.
- Usage or quota display for Antigravity and OpenCode (they do not report it).
- Signing out from the app (each tool's own command does that; can come later).

## Anti-goals (failure even if it works)

- Copying, storing, proxying or reading the tools' credentials. We only run the tools' own login
  commands and pass the user's own input (a pasted code) to them.
- A terminal window as the normal way to sign in to Claude or Antigravity.
- Marking a provider connected before it has answered.

## Approaches considered

| | Approach | Trade-off |
|---|---|---|
| A | Everything in the app, including an OpenCode provider form | Most polished, but copies OpenCode's dozens of provider login forms and breaks when they change. |
| B | Every Sign in button opens a terminal with the tool's own login | Simplest and always current, but a terminal pops up: the "local app" feel this work removes. |
| **C (chosen)** | In the app for Claude, Antigravity and OpenCode free models; a terminal only for connecting an OpenCode provider | One click for the providers people use; OpenCode's changing provider list stays OpenCode's problem. |

## Provider facts (verified 2026-12-05 on Linux)

| | Claude Code 2.1.335 | Antigravity CLI 1.5.22 (`agy`) | OpenCode 2.4.4 |
|---|---|---|---|
| Installed? | `claude` on PATH or usual dirs | `agy` | `opencode` |
| Signed in? | `claude auth status --json` → `loggedIn` | `agy models` lists models (exit 0) | free models always available; `opencode auth list` shows providers |
| Sign in | `claude auth login` opens the browser and waits for the callback | no login command. A signed-out `agy -p=…` prints to stderr `Authentication required. Please visit the URL to log in:` then the Google URL, then `Or, paste the authorization code here and press Enter:`, and waits 60 s | `opencode auth login [provider]` (interactive; `--method`/`--answer` exist) |
| Install page | https://docs.anthropic.com/en/docs/claude-code (recheck at build) | Antigravity CLI download page (recheck at build) | https://opencode.ai (recheck at build) |

Antigravity keeps its login outside `$HOME` (a fake `HOME` still saw it as signed in), so the
signed-out flow could not be re-run here. **Verify it on a signed-out account before building
the paste step** (see Open items).

## Design

### Core (`kilavuz-core`)

A provider registry, `harness::providers`, one entry per provider:

- `id` (`claude_code`, `antigravity`, `opencode`), display name, program name, install URL.
- `status() -> ProviderStatus { installed, version, signed_in: Option<bool> }`. This reuses each
  harness's existing `status()`, which is already there.
- `sign_in() -> SignIn`: how the app signs in:
  - Claude: `Browser`. Spawn `claude auth login` with no window. Poll `claude auth status --json`
    every 2 s until `loggedIn` or 5 minutes, then stop the process. Cancel kills it.
  - Antigravity: `CodePaste`. Spawn `agy -p=<short ping> --output-format json` with stdin piped.
    Read stderr until a `https://accounts.google.com/` URL appears and hand it to the UI. When the
    user submits a code, write it plus a newline to stdin and wait for the JSON result: `SUCCESS`
    means signed in. If agy's 60 s wait runs out first, the UI offers **Try again**, which starts
    a new process with a new URL.
  - OpenCode: `NotNeeded` for free models. A separate action, `connect_in_terminal()`, opens the
    system terminal running `opencode auth login`.
- `test(model) -> Result<String>`: one real question through the provider's harness: a bundled
  sample screenshot plus a fixed question ("What colour fills this picture? One word."). Pass =
  any non-empty answer. Show the answer so the user can see it read the image.

Sign-in and test run on background threads. The app gets progress as events:
`ProviderEvent { id, step: Waiting | Url(String) | NeedCode | SignedIn | Testing | Connected(answer) | Failed(reason) }`.

**Opening a terminal (OpenCode only):**
- Windows: `cmd /c start "" cmd /k opencode auth login`.
- Linux: the first that exists of `$TERMINAL`, `x-terminal-emulator`, `konsole`, `gnome-terminal`,
  `kgx`, `xfce4-terminal`, `alacritty`, `kitty`, `xterm`.
- If none is found: show the command with a **Copy** button.
- When the Kılavuz window regains focus, refresh OpenCode's model list.

### Settings

- `connected: BTreeMap<String, i64>`: provider id → Unix time of its last passed test. This is
  the "connected" record (G4). It is cleared for a provider when that provider reports signed out
  or fails with a sign-in error.
- The first provider to become connected is made the active harness if none is connected yet.
  Its model is the provider's default.

### UI

**Connect an AI** screen: shown in the main window when `connected` is empty, after the
speech-model download screen and in the same place. Three cards, then the usual main view once
one is connected. **Providers** section in the settings drawer: the same three cards, plus "Use
this" on connected ones.

```
┌ Connect an AI ──────────────────────────────────────┐
│ ✳ Claude          Signed in · Claude Code 2.1.335    │
│                   [ Test ]                           │
│ ✦ Antigravity     Not signed in                      │
│                   [ Sign in with Google ]            │
│ ▸ OpenCode        Free models ready                  │
│                   [ Test ]  Connect a provider ↗     │
└──────────────────────────────────────────────────────┘
```

Card states and the one button each shows:

| State | Line | Button |
|---|---|---|
| Not installed | "Not installed" | **How to install** (opens the install page) + **Check again** |
| Signed out | "Not signed in" | **Sign in** (Claude) / **Sign in with Google** (Antigravity) |
| Signing in (Claude) | "Finish signing in in your browser…" | **Cancel** |
| Signing in (Antigravity) | "Sign in in your browser, then paste the code here" + code field + 60 s countdown | **Continue**, **Open link again**, **Cancel** |
| Signed in, untested | "Signed in" | **Test** |
| Testing | "Asking a test question…" | none |
| Connected | ✓ plus the test answer, in small text | **Use this** (settings only) |
| Failed | the error in plain words | **Try again** |

The model picker chip keeps working as now. Its provider rail marks providers that aren't
connected, and picking one of their models opens that provider's card instead of switching.

### Errors

- Sign-in timeouts and cancels go back to "Not signed in" with no error toast.
- A test that fails with a sign-in error goes back to "Not signed in". Other test failures (usage
  limit, model unavailable) show the tool's message with **Try again**.
- A sign-in error during normal use clears that provider's `connected` entry. The existing
  "signed out" toast gets a **Sign in** action that opens the card.

## Testing

- Unit: URL extraction from agy's stderr; the state machine (events in, card state out);
  terminal selection order; the `connected` bookkeeping.
- Fake CLIs (the pattern `fake-claude` and the shell fakes already use):
  - `claude auth login` that "succeeds" after a few polls;
  - an `agy` that prints the auth text, reads a code from stdin, and answers `SUCCESS` or fails
    for a wrong code;
  - an `agy` that times out.
- Opt-in real tests (`--ignored`), as for the harnesses now: Test against each real signed-in tool.
- Manual smoke, added to the existing checklist: fresh profile → Connect screen → sign in to each
  → test → main view. Run on Linux and Windows.

## Open items

1. **Antigravity sign-in on a signed-out account**: confirm the stderr text and URL format, that a
   pasted code written to stdin completes the login, and whether 60 s is the only wait (or
   whether plain interactive `agy` waits longer and can be driven the same way). Needs a machine
   or OS user where agy is signed out. If stdin pasting does not work, fall back to approach B
   for Antigravity only (terminal running `agy`).
2. Exact install-page URLs for each tool, checked at build time (the old spec's rule: never
   hard-code an unverified URL).
3. Windows: `claude`/`agy`/`opencode` program names (`.exe`/`.cmd`), and that `claude auth login`
   opens the browser from a windowless process.

## Calls made in writing this (check these)

- **Existing installs** (e.g. the owner's) start with `connected` empty, so they see the Connect
  screen once. Their signed-in provider shows **Test**: one click. No silent background test,
  because that would spend a request without asking.
- **The test uses the model currently set** for that provider (its default if none is set). It
  costs one real request, which matters for OpenCode's small free allowance.
- **Developer mode's custom command** (`harness: command`) skips the Connect screen.
- **The Connect screen comes after the speech-model download**, so the test question can also be
  asked by voice later without another setup step.

## Left to the builder

The exact sample image, the wording of all strings (TR/EN), card styling within the existing
shadcn look, polling intervals within reason, and where the event plumbing lives in the app crate.
