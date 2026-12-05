//! Pure helpers for signing users in to AI CLI tools.

/// The first `https://accounts.google.com/` URL in `text`, up to whitespace.
pub fn extract_auth_url(text: &str) -> Option<String> {
    let start = text.find("https://accounts.google.com/")?;
    let rest = &text[start..];
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

/// Trims `input`. If it is a URL with a `code` query parameter, returns that value.
pub fn normalize_code(input: &str) -> String {
    let t = input.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        if let Some((_, query)) = t.split_once('?') {
            let query = query.split('#').next().unwrap_or("");
            for pair in query.split('&') {
                if let Some(("code", v)) = pair.split_once('=') {
                    return percent_decode(v);
                }
            }
        }
    }
    t.to_string()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = s.get(i + 1..i + 3).map_or(Err(()), |h| u8::from_str_radix(h, 16).map_err(|_| ())) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Program and args that open a terminal running `cmd`, or `None` if no terminal is found.
pub fn terminal_command(
    cmd: &[&str],
    env_terminal: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> Option<(String, Vec<String>)> {
    if cfg!(windows) {
        let mut args: Vec<String> = ["/c", "start", "", "cmd", "/k"].map(String::from).into();
        args.extend(cmd.iter().map(|s| s.to_string()));
        return Some(("cmd".into(), args));
    }
    let env = env_terminal.filter(|t| !t.is_empty());
    let candidates = env.into_iter().chain([
        "x-terminal-emulator",
        "konsole",
        "gnome-terminal",
        "kgx",
        "xfce4-terminal",
        "alacritty",
        "kitty",
        "xterm",
    ]);
    for term in candidates {
        if exists(term) {
            let flag = if matches!(term, "gnome-terminal" | "kgx") { "--" } else { "-e" };
            let mut args = vec![flag.to_string()];
            args.extend(cmd.iter().map(|s| s.to_string()));
            return Some((term.to_string(), args));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_google_url() {
        let err = "Authentication required. Please visit the URL to log in:\n  https://accounts.google.com/o/oauth2/auth?a=1&b=2\n\nWaiting for authentication (timeout 60s)...";
        assert_eq!(extract_auth_url(err).as_deref(), Some("https://accounts.google.com/o/oauth2/auth?a=1&b=2"));
        assert_eq!(extract_auth_url("nothing here"), None);
    }

    #[test]
    fn normalize_code_accepts_url_and_whitespace() {
        assert_eq!(normalize_code("  4/0Abc-123 \n"), "4/0Abc-123");
        assert_eq!(normalize_code("https://antigravity.google/oauth-callback?code=4%2F0Abc&state=x"), "4/0Abc");
    }

    #[cfg(not(windows))]
    #[test]
    fn terminal_prefers_env_then_list() {
        let cmd = ["opencode", "auth", "login"];
        let yes = |p: &str| p == "konsole" || p == "xterm";
        assert_eq!(
            terminal_command(&cmd, Some("kitty"), &|p| p == "kitty"),
            Some(("kitty".into(), vec!["-e".into(), "opencode".into(), "auth".into(), "login".into()]))
        );
        assert_eq!(terminal_command(&cmd, None, &yes).unwrap().0, "konsole");
        let gt = terminal_command(&cmd, None, &|p| p == "gnome-terminal").unwrap();
        assert_eq!(gt.1[0], "--");
    }

    #[cfg(not(windows))]
    #[test]
    fn no_terminal_found_gives_none() {
        assert_eq!(terminal_command(&["opencode"], None, &|_| false), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_opens_cmd_start() {
        let (p, a) = terminal_command(&["agy"], None, &|_| false).unwrap();
        assert_eq!(p, "cmd");
        assert_eq!(a, ["/c", "start", "", "cmd", "/k", "agy"]);
    }
}
