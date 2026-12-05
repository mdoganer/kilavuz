# agy sign-in notes (signed-out behaviour, agy 1.5.x)

Observed on the dev machine with `agy` signed out. Not re-run by hand in Task 1,
because it would sign the owner out of their account.

## Observed

- `agy -p="hi" --output-format json` prints to **stderr**:
  1. `Authentication required. Please visit the URL to log in:`
  2. a line with two spaces and the URL:
     `https://accounts.google.com/o/oauth2/auth?access_type=offline&client_id=…&code_challenge=…&code_challenge_method=S256&prompt=consent&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback&response_type=code&scope=…&state=…`
  3. a blank line
  4. `Waiting for authentication (timeout 60s)...`
  5. `Or, paste the authorization code here and press Enter:`
- After 60 s it prints `Error: authentication interrupted.` and
  `error: authentication failed or timed out`. Stdout gets JSON
  `{"conversation_id":"","status":"ERROR","response":"","error":"authentication failed or timed out",...,"finished_reason":"error"}`
  and the exit code is 1.
- With `--input-format stream-json`, a signed-out agy fails immediately with
  `Error: authentication required. Run 'agy' to log in, then retry.` That mode
  cannot be used to log in.
- Login is stored outside `$HOME` (a fake HOME still saw agy as signed in),
  probably the OS keyring.

## Checked 2026-12-05 on a signed-out account (agy 1.5.22, Linux)

- **stdin type matters.** With stdin on a pipe, a signed-out `agy -p=hi --output-format json`
  refuses at once (`Error: authentication required. Run 'agy' to log in, then retry.`) and never
  prints the URL. With stdin on `/dev/null` it prints the URL and the paste prompt but cannot read a
  code. On a pseudo-terminal it prints the URL and reads the code from the terminal.
- **Browser sign-in alone is not enough.** The Google page ends with "paste the code into the
  application"; agy does not pick up the sign-in by itself within its 60 s wait.
- **A wrong code** on the terminal gives `Error: authentication failed: token exchange failed: oauth2:
  "invalid_grant" "Malformed auth code."` on the terminal, then the usual ERROR JSON.
- **The in-app flow works.** `start_agy` runs agy on a pseudo-terminal (portable-pty) and sends the
  pasted code with Enter (`\r`): the owner signed in from the Antigravity card with a real code
  (commit 77a9c7a).
- `/logout` only works in an interactive `agy` session; print mode refuses it.

Still open: Windows (ConPTY) has not been tried.
