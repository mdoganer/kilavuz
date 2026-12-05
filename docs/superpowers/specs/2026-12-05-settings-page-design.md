# Kılavuz: settings page (short design)

Date: 2026-12-05. Approved by the owner in conversation.

## Why
The owner wants settings to look like a polished desktop app (reference: `settings-reference.png`,
a two-pane settings screen): a left sidebar with search and grouped sections, and a right pane of
rounded cards whose rows have a title, a one-line grey description, and the control on the right.

## Decisions (the owner's)
- Make the main window larger instead of opening a second window.
- Settings becomes a full page inside the main window (no drawer).

## Design
- **Window:** default 960×640 (was 420×520), resizable, minimum 720×520. The talk screen keeps its
  layout, centred in the larger window.
- **Settings page:** ⚙ opens it, ← returns to the talk screen. Left: title, search box (filters rows
  by title and description, across all sections), then sections. Right: the selected section's
  title, then its rows in cards grouped under small headings.
- **Sections and rows:**
  - General: game; interface language; speech language; start with the computer; show answer popup; keep history
  - AI: the provider cards (Claude, Antigravity, OpenCode); model
  - Voice: microphone; Turkish voice (▶ sample); English voice (▶ sample)
  - Keyboard: hotkey; hold or press to talk
  - Advanced: developer mode
- **No Save button:** every change is saved and applied at once. A hotkey is validated first; an
  invalid one shows an error and is not kept.
- **Strings:** every row gets a title and a one-line description, Turkish and English.
- **Unchanged:** the history panel, the answer popup, the Connect screen, the provider cards' behaviour.

## Approaches considered
| | Approach | Trade-off |
|---|---|---|
| A | Separate Settings window | Exactly like the reference; a second window to manage. |
| B | Main window grows only while settings are open | No extra window; the size jump feels odd over a game. |
| C | Phone-style single column in the 420 px window | Fits today's window; no side-by-side layout. |
| **Chosen** | Permanently larger main window, settings as a full page in it | The owner's choice: one window, room for the two-pane layout. |

## Calls made here (check these)
- Search matches row titles and descriptions; while searching, the right pane lists matching rows
  from every section under their section names.
- Each row saves on change through the existing `save_settings` command, starting from the latest
  saved settings (as the drawer did), so a test result or tray change is never overwritten.
- Sections other than those listed are not added (no Appearance/Notifications pages).

## Left to the builder
Exact spacing and colours within the existing dark/ember look, icons for sections (lucide), the
wording of descriptions.
