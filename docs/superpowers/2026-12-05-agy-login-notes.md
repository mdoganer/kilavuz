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

## OPEN (check in the Task 7 smoke test, by the owner)

- Whether writing `<code>\n` to stdin completes the login.
- What the success output and the wrong-code output look like.
- Whether the 60 s wait is fixed.

If the stdin paste does not work, fall back per the spec: Task 3's `start_agy`
becomes `terminal_command(&["agy"], …)` and the paste UI in Task 6 is dropped.
