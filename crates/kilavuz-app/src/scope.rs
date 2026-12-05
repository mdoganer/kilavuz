//! Linux/Wayland: run in a systemd scope named after Kılavuz, so the desktop (and its shortcut
//! portal) knows the app as `app.kilavuz.desktop` rather than as whatever launched it, such as a
//! terminal or an editor. Without this, KDE files the hotkey under the launcher's name.

use std::ffi::OsString;
use std::path::Path;

/// Set on the re-launched process so it never tries again.
pub const SCOPED_ENV: &str = "KILAVUZ_SCOPED";

/// Whether `/proc/self/cgroup` already places us in a Kılavuz app scope.
pub fn in_own_scope(cgroup: &str, app_id: &str) -> bool {
    cgroup.contains(&format!("/app-{app_id}-"))
}

/// `systemd-run` arguments that run `exe args…` in place, inside `app-<app_id>-<pid>.scope`.
pub fn scope_args(app_id: &str, pid: u32, exe: &Path, args: &[OsString]) -> Vec<OsString> {
    let mut v: Vec<OsString> = ["--user", "--scope", "--quiet", "--collect"].iter().map(OsString::from).collect();
    v.push(format!("--unit=app-{app_id}-{pid}.scope").into());
    v.push("--".into());
    v.push(exe.as_os_str().to_owned());
    v.extend(args.iter().cloned());
    v
}

/// On a Wayland session, replaces this process with itself inside its own scope (same pid,
/// `systemd-run --scope` execs the command). Does nothing if that is not possible.
pub fn enter_own_scope(app_id: &str) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        if std::env::var_os("WAYLAND_DISPLAY").is_none() || std::env::var_os(SCOPED_ENV).is_some() {
            return;
        }
        let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        if cgroup.is_empty() || in_own_scope(&cgroup, app_id) {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        // Only returns on failure (no systemd-run, no user manager): carry on unscoped.
        let err = std::process::Command::new("systemd-run")
            .args(scope_args(app_id, std::process::id(), &exe, &args))
            .env(SCOPED_ENV, "1")
            .exec();
        eprintln!("kilavuz: could not run in its own scope: {err}");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app_id;
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "app.kilavuz.desktop";

    #[test]
    fn launched_from_an_editor_is_not_own_scope() {
        let cg = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-code-1234.scope\n";
        assert!(!in_own_scope(cg, ID));
    }

    #[test]
    fn own_scope_is_recognised() {
        let cg = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-app.kilavuz.desktop-857046.scope\n";
        assert!(in_own_scope(cg, ID));
    }

    #[test]
    fn scope_args_keep_the_program_and_its_arguments() {
        let args = scope_args(ID, 42, Path::new("/opt/kilavuz"), &["--hidden".into()]);
        let s: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(s, ["--user", "--scope", "--quiet", "--collect", "--unit=app-app.kilavuz.desktop-42.scope", "--", "/opt/kilavuz", "--hidden"]);
    }
}
