//! Installing a provider's CLI with its own official installer, so the user need not do it by hand.
//!
//! Each tool is installed for the current user only (no admin rights): Claude Code and Antigravity
//! put their binary in `~/.local/bin` (Antigravity on Windows: `%LOCALAPPDATA%\agy\bin`), OpenCode
//! in `~/.opencode/bin`. Those folders are in
//! `process::default_extra_dirs`, so the tool is found right after.

use super::process::{self, default_extra_dirs, resolve_program};
use super::providers::ProviderId;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long an installer may run (they download 50–200 MB).
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The official one-line install script of `id` for this platform.
pub fn script_url(id: ProviderId) -> Option<&'static str> {
    if cfg!(windows) {
        match id {
            ProviderId::ClaudeCode => Some("https://claude.ai/install.ps1"),
            ProviderId::Antigravity => Some("https://antigravity.google/cli/install.ps1"),
            // OpenCode has no PowerShell installer: its release zip is unpacked (see `OPENCODE_WINDOWS`).
            ProviderId::OpenCode => None,
        }
    } else {
        match id {
            ProviderId::ClaudeCode => Some("https://claude.ai/install.sh"),
            ProviderId::Antigravity => Some("https://antigravity.google/cli/install.sh"),
            ProviderId::OpenCode => Some("https://opencode.ai/install"),
        }
    }
}

/// OpenCode on Windows: its official release zip (one `opencode.exe`) unpacked into
/// `~\.opencode\bin`, where its own Linux/macOS script puts it too. Needs only PowerShell.
// No double quotes: Windows argument quoting turns them into \" which PowerShell 5 may misread.
const OPENCODE_WINDOWS: &str = "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; \
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }; \
$url = 'https://github.com/anomalyco/opencode/releases/latest/download/opencode-windows-' + $arch + '.zip'; \
$dir = Join-Path $HOME '.opencode\\bin'; \
$zip = Join-Path $env:TEMP 'kilavuz-opencode.zip'; \
Write-Output ('Downloading ' + $url); \
Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip; \
New-Item -ItemType Directory -Force -Path $dir | Out-Null; \
Expand-Archive -Force -Path $zip -DestinationPath $dir; \
Remove-Item -Force $zip; \
Write-Output ('Installed to ' + $dir)";

/// The program and arguments that install `id`, given a way to find programs on this machine.
/// `None` when this machine lacks what the installer needs (bash and curl, or PowerShell).
pub fn install_command(id: ProviderId, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<(PathBuf, Vec<String>)> {
    if cfg!(windows) {
        let ps = find("powershell")?;
        let script = match script_url(id) {
            Some(url) => format!("$ProgressPreference='SilentlyContinue'; irm {url} | iex"),
            None => OPENCODE_WINDOWS.to_string(),
        };
        let args = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script];
        return Some((ps, args.map(String::from).to_vec()));
    }
    let url = script_url(id)?;
    let bash = find("bash")?;
    find("curl")?;
    // pipefail: a failed download must fail the install, not run an empty script.
    let script = format!("set -o pipefail; curl -fsSL {url} | bash");
    Some((bash, vec!["-c".into(), script]))
}

/// Whether this machine can run `id`'s installer.
pub fn can_install(id: ProviderId) -> bool {
    let dirs = default_extra_dirs();
    install_command(id, &|p| resolve_program(p, &dirs)).is_some()
}

/// Runs `id`'s installer, sending each line it prints to `on_line`. Succeeds only when the
/// installer exits cleanly and the tool can then be found; returns its path.
pub fn install(id: ProviderId, timeout: Duration, on_line: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let dirs = default_extra_dirs();
    let (program, args) = install_command(id, &|p| resolve_program(p, &dirs)).ok_or_else(|| {
        if cfg!(windows) {
            "PowerShell was not found".to_string()
        } else {
            "bash and curl are needed to install".to_string()
        }
    })?;
    let mut child = process::command(&program)
        .args(&args)
        // Installers must not stop to ask anything.
        .env("CI", "1")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start the installer: {e}"))?;

    let (tx, rx) = mpsc::channel::<String>();
    let pipe = |r: Box<dyn Read + Send>, tx: mpsc::Sender<String>| {
        std::thread::spawn(move || {
            for line in BufReader::new(r).split(b'\n').map_while(Result::ok) {
                // Progress bars redraw with \r: keep only the last frame.
                let frame = line.split(|b| *b == b'\r').rfind(|f| !f.is_empty()).unwrap_or_default();
                let line = super::login::clean_line(frame).trim().to_string();
                if !line.is_empty() && tx.send(line).is_err() {
                    break;
                }
            }
        })
    };
    let out = pipe(Box::new(child.stdout.take().expect("piped")), tx.clone());
    let err = pipe(Box::new(child.stderr.take().expect("piped")), tx);

    let start = Instant::now();
    let mut last = String::new();
    let status = loop {
        while let Ok(line) = rx.try_recv() {
            on_line(&line);
            last = line;
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the installer timed out".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = (out.join(), err.join());
    for line in rx.try_iter() {
        on_line(&line);
        last = line;
    }
    if !status.success() {
        let code = status.code().map_or_else(|| "was stopped".to_string(), |c| format!("exited with {c}"));
        return Err(if last.is_empty() { format!("the installer {code}") } else { format!("the installer {code}: {}", process::tail(&last, 200)) });
    }
    resolve_program(id.program(), &dirs).ok_or_else(|| format!("the installer finished but `{}` was not found", id.program()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(p: &str) -> Option<PathBuf> {
        Some(PathBuf::from(format!("/bin/{p}")))
    }

    #[test]
    fn every_provider_has_an_installer() {
        for id in ProviderId::ALL {
            let (prog, args) = install_command(id, &all).expect("installer");
            if cfg!(windows) {
                assert!(prog.ends_with("powershell"));
            } else {
                assert!(prog.ends_with("bash"));
                assert!(args[1].contains(script_url(id).unwrap()));
                assert!(args[1].starts_with("set -o pipefail;"));
            }
        }
    }

    #[test]
    fn missing_tools_mean_no_installer() {
        for id in ProviderId::ALL {
            assert_eq!(install_command(id, &|_| None), None);
        }
        #[cfg(not(windows))]
        assert_eq!(install_command(ProviderId::ClaudeCode, &|p| (p != "curl").then(|| PathBuf::from(p))), None);
    }

    #[test]
    fn opencode_on_windows_unpacks_its_release_zip() {
        for arch in ["x64", "arm64"] {
            let url = OPENCODE_WINDOWS.replace("' + $arch + '", arch);
            assert!(url.contains(&format!("https://github.com/anomalyco/opencode/releases/latest/download/opencode-windows-{arch}.zip")));
        }
        assert!(!OPENCODE_WINDOWS.contains('"'));
        assert!(OPENCODE_WINDOWS.contains(".opencode\\bin"));
        assert!(OPENCODE_WINDOWS.starts_with("$ErrorActionPreference='Stop';"));
    }

    #[test]
    fn urls_are_official_https() {
        for id in ProviderId::ALL {
            if let Some(u) = script_url(id) {
                assert!(u.starts_with("https://claude.ai/") || u.starts_with("https://antigravity.google/") || u.starts_with("https://opencode.ai/"), "{u}");
            }
        }
    }
}
