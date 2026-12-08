//! Connecting AI providers: sign-in, the test question, and picking the one to use.

use crate::events::{emit, UiEvent};
use crate::state::{AppState, HARNESS_TIMEOUT};
use kilavuz_core::harness::install;
use kilavuz_core::harness::login::{self, LoginHandle, LoginStep};
use kilavuz_core::harness::providers::{self, ProviderId};
use kilavuz_core::harness::{process, HarnessError};
use kilavuz_core::settings::{HarnessKind, Settings};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// How often Claude's sign-in checks `claude auth status`, and when it gives up.
const CLAUDE_POLL: Duration = Duration::from_secs(2);
const CLAUDE_GIVE_UP: Duration = Duration::from_secs(5 * 60);
/// Shown for the Copy fallback when no terminal could be opened.
const OPENCODE_LOGIN: [&str; 3] = ["opencode", "auth", "login"];

/// Progress of a provider's sign-in or test, as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderStep {
    Waiting,
    Url(String),
    NeedCode,
    SignedIn,
    Failed(String),
    Cancelled,
    Testing,
    /// The test answer.
    Connected(String),
    /// The installer is running; the line it printed last, if any.
    Installing(Option<String>),
    /// The installer finished and the tool was found.
    Installed,
}

impl ProviderStep {
    /// The `step` name and the optional `detail`, as they appear in the event JSON.
    pub fn parts(&self) -> (&'static str, Option<&str>) {
        match self {
            ProviderStep::Waiting => ("waiting", None),
            ProviderStep::Url(u) => ("url", Some(u)),
            ProviderStep::NeedCode => ("need_code", None),
            ProviderStep::SignedIn => ("signed_in", None),
            ProviderStep::Failed(r) => ("failed", Some(r)),
            ProviderStep::Cancelled => ("cancelled", None),
            ProviderStep::Testing => ("testing", None),
            ProviderStep::Connected(a) => ("connected", Some(a)),
            ProviderStep::Installing(line) => ("installing", line.as_deref()),
            ProviderStep::Installed => ("installed", None),
        }
    }
}

impl From<LoginStep> for ProviderStep {
    fn from(s: LoginStep) -> ProviderStep {
        match s {
            LoginStep::Waiting => ProviderStep::Waiting,
            LoginStep::Url(u) => ProviderStep::Url(u),
            LoginStep::NeedCode => ProviderStep::NeedCode,
            LoginStep::SignedIn => ProviderStep::SignedIn,
            LoginStep::Failed(r) => ProviderStep::Failed(r),
            LoginStep::Cancelled => ProviderStep::Cancelled,
        }
    }
}

/// A running sign-in, as `Logins` needs it (a trait so tests can use a fake).
pub trait Login: Send {
    fn submit_code(&self, code: &str);
    fn cancel(&self);
}

impl Login for LoginHandle {
    fn submit_code(&self, code: &str) {
        LoginHandle::submit_code(self, code)
    }
    fn cancel(&self) {
        LoginHandle::cancel(self)
    }
}

/// The one sign-in that may run at a time (Tauri managed state).
#[derive(Default)]
pub struct Logins {
    current: Mutex<Option<(ProviderId, Box<dyn Login>)>>,
    /// Per provider (in `ProviderId::ALL` order): bumped for each new sign-in to it, and for all
    /// at shutdown. Steps of that provider's older sign-ins are dropped.
    generations: Arc<[AtomicU64; 3]>,
}

impl Logins {
    /// Starts a new generation for `id` and wraps `on_step` so it only forwards while that
    /// generation is current. Call it for a new sign-in before starting it: a retry on the same
    /// card never shows the old sign-in's late steps (its `Cancelled` too). A sign-in to another
    /// provider leaves this gate open, so when it replaces this one, this card hears `Cancelled`.
    pub fn gated(&self, id: ProviderId, on_step: Box<dyn Fn(LoginStep) + Send>) -> Box<dyn Fn(LoginStep) + Send> {
        let i = ProviderId::ALL.iter().position(|p| *p == id).unwrap_or(0);
        let gen = self.generations[i].fetch_add(1, Ordering::SeqCst) + 1;
        let all = self.generations.clone();
        Box::new(move |step| {
            if all[i].load(Ordering::SeqCst) == gen {
                on_step(step);
            }
        })
    }

    /// Makes `login` the running sign-in, cancelling (and so killing) the one before it. Its
    /// `Cancelled` reaches its card only if it was for another provider (see `gated`).
    pub fn start(&self, id: ProviderId, login: Box<dyn Login>) {
        let old = self.lock().replace((id, login));
        if let Some((_, old)) = old {
            old.cancel();
        }
    }

    pub fn submit_code(&self, code: &str) {
        if let Some((_, l)) = &*self.lock() {
            l.submit_code(code);
        }
    }

    /// Cancels the running sign-in; its `Cancelled` step is shown.
    pub fn cancel(&self) {
        let cur = self.lock().take();
        if let Some((_, l)) = cur {
            l.cancel();
        }
    }

    /// At app exit: drops the running sign-in, which kills its process, with no step sent.
    pub fn shutdown(&self) {
        for g in self.generations.iter() {
            g.fetch_add(1, Ordering::SeqCst);
        }
        let cur = self.lock().take();
        drop(cur);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(ProviderId, Box<dyn Login>)>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Records a test's result in `s` and gives the step to show. A sign-in error forgets the connection.
pub fn after_test(s: &mut Settings, id: ProviderId, result: Result<String, HarnessError>, now: i64) -> ProviderStep {
    match result {
        Ok(answer) => {
            s.mark_connected(id, now);
            ProviderStep::Connected(answer)
        }
        Err(e) => {
            if e == HarnessError::NotSignedIn {
                s.clear_connected(id);
            }
            ProviderStep::Failed(e.to_string())
        }
    }
}

/// The step to show after a test: a pass that could not be saved is not connected.
pub fn test_step(step: ProviderStep, saved: Result<(), String>) -> ProviderStep {
    match saved {
        Ok(()) => step,
        Err(e) => ProviderStep::Failed(format!("could not save settings: {e}")),
    }
}

/// Whether `step` for `id` may have changed the active harness's sign-in state, so the cached
/// harness status (drawer AI line, signed-out toast) should be asked again.
pub fn refreshes_harness(id: ProviderId, step: &ProviderStep, active: HarnessKind) -> bool {
    matches!(step, ProviderStep::SignedIn | ProviderStep::Connected(_)) && id.kind() == active
}

/// Re-checks the harness status if `step` for `id` concerns the active harness.
fn refresh_if_active(app: &AppHandle, id: ProviderId, step: &ProviderStep) {
    let active = app.state::<Mutex<AppState>>().lock().unwrap().settings.harness;
    if refreshes_harness(id, step, active) {
        crate::commands::refresh_harness_status(app);
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ProviderDto {
    pub id: ProviderId,
    pub name: &'static str,
    pub installed: bool,
    pub version: Option<String>,
    pub signed_in: Option<bool>,
    /// Unix seconds of the last passed test; None if not connected.
    pub connected_at: Option<i64>,
    pub install_url: &'static str,
    /// Kılavuz can run this provider's installer here (see `provider_install`).
    pub can_install: bool,
}

fn send(app: &AppHandle, id: ProviderId, step: ProviderStep) {
    emit(app, UiEvent::Provider { id, step });
}

/// Changes the settings the way a settings save does (saved, `settings` event, harness rebuilt).
fn update_settings(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
    let state = app.state::<Mutex<AppState>>();
    let (old, new) = {
        let st = state.lock().unwrap();
        let mut new = st.settings.clone();
        change(&mut new);
        (st.settings.clone(), new)
    };
    if old == new {
        return Ok(());
    }
    crate::commands::save_settings(app.clone(), state, new)
}

/// Every provider's install and sign-in state. Async: each check runs its CLI (in parallel).
#[tauri::command(async)]
pub fn provider_statuses(app: AppHandle) -> Vec<ProviderDto> {
    let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
    std::thread::scope(|scope| {
        let checks: Vec<_> = ProviderId::ALL
            .map(|id| {
                let s = &settings;
                (id, scope.spawn(move || providers::build(s, id.kind(), HARNESS_TIMEOUT).status()))
            })
            .into();
        checks
            .into_iter()
            .map(|(id, check)| {
                let status = check.join().unwrap_or_default();
                ProviderDto {
                    id,
                    name: id.name(),
                    installed: status.installed,
                    version: status.version,
                    signed_in: status.signed_in,
                    connected_at: settings.connected.get(id.id()).copied(),
                    install_url: id.install_url(),
                    can_install: !status.installed && install::can_install(id),
                }
            })
            .collect()
    })
}

/// Starts signing in to `id`, replacing any sign-in already running. Progress comes as `provider` events.
#[tauri::command]
pub fn provider_sign_in(app: AppHandle, logins: tauri::State<Logins>, id: ProviderId) -> Result<(), String> {
    if id == ProviderId::OpenCode {
        return Err("not needed".into());
    }
    let program = process::resolve_program(id.program(), &process::default_extra_dirs()).ok_or("not installed")?;
    let a = app.clone();
    // Gated first: from here on the previous sign-in's steps are dropped.
    let on_step = logins.gated(id, Box::new(move |step| {
        // Claude opens the browser itself; agy only prints its link.
        if let (ProviderId::Antigravity, LoginStep::Url(u)) = (id, &step) {
            use tauri_plugin_opener::OpenerExt;
            if let Err(e) = a.opener().open_url(u, None::<&str>) {
                eprintln!("kilavuz: could not open the sign-in page: {e}");
            }
        }
        let step = ProviderStep::from(step);
        refresh_if_active(&a, id, &step);
        send(&a, id, step);
    }));
    let handle = match id {
        ProviderId::ClaudeCode => login::start_claude(&program, CLAUDE_POLL, CLAUDE_GIVE_UP, on_step),
        _ => login::start_agy(&program, on_step),
    };
    logins.start(id, Box::new(handle));
    Ok(())
}

#[tauri::command]
pub fn provider_submit_code(logins: tauri::State<Logins>, code: String) {
    logins.submit_code(&code);
}

#[tauri::command]
pub fn provider_cancel(logins: tauri::State<Logins>) {
    logins.cancel();
}

/// Asks `id` the test question with its own fresh harness, on a thread. Passing connects it.
#[tauri::command]
pub fn provider_test(app: AppHandle, id: ProviderId) {
    send(&app, id, ProviderStep::Testing);
    std::thread::spawn(move || {
        let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
        let result = providers::run_test(&settings, id, HARNESS_TIMEOUT);
        let mut step = ProviderStep::Testing;
        let saved = update_settings(&app, |s| step = after_test(s, id, result, crate::history::now()));
        let step = test_step(step, saved);
        refresh_if_active(&app, id, &step);
        send(&app, id, step);
    });
}

/// Providers whose installer is running, in `ProviderId::ALL` order.
static INSTALLING: Mutex<[bool; 3]> = Mutex::new([false; 3]);
/// The fewest milliseconds between two progress lines sent to the UI.
const INSTALL_LINE_GAP: Duration = Duration::from_millis(200);

/// Marks `id` as installing; false if its installer is already running.
fn begin_install(id: ProviderId) -> bool {
    let i = ProviderId::ALL.iter().position(|p| *p == id).unwrap_or(0);
    let mut busy = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    !std::mem::replace(&mut busy[i], true)
}

fn end_install(id: ProviderId) {
    let i = ProviderId::ALL.iter().position(|p| *p == id).unwrap_or(0);
    INSTALLING.lock().unwrap_or_else(|e| e.into_inner())[i] = false;
}

/// Installs `id` with its official installer, on a thread. Progress comes as `provider` events:
/// `installing` (with the installer's latest line), then `installed` or `failed`.
#[tauri::command]
pub fn provider_install(app: AppHandle, id: ProviderId) -> Result<(), String> {
    if process::resolve_program(id.program(), &process::default_extra_dirs()).is_some() {
        return Err("already installed".into());
    }
    if !begin_install(id) {
        return Err("already installing".into());
    }
    send(&app, id, ProviderStep::Installing(None));
    std::thread::spawn(move || {
        let last_sent = Mutex::new(Instant::now() - INSTALL_LINE_GAP);
        let on_line = |line: &str| {
            let mut last = last_sent.lock().unwrap();
            if last.elapsed() >= INSTALL_LINE_GAP {
                *last = Instant::now();
                send(&app, id, ProviderStep::Installing(Some(line.to_string())));
            }
        };
        let step = match install::install(id, install::INSTALL_TIMEOUT, &on_line) {
            Ok(_) => ProviderStep::Installed,
            Err(e) => {
                eprintln!("kilavuz: installing {} failed: {e}", id.name());
                ProviderStep::Failed(e)
            }
        };
        end_install(id);
        // The active harness may be the one just installed: its cached status says "not installed".
        crate::commands::refresh_harness_status(&app);
        send(&app, id, step);
    });
    Ok(())
}

/// Makes `id` the active harness.
#[tauri::command]
pub fn provider_use(app: AppHandle, id: ProviderId) -> Result<(), String> {
    update_settings(&app, |s| s.harness = id.kind())
}

/// Opens a terminal running `opencode auth login`. Returns the command to copy if none opened.
#[tauri::command]
pub fn opencode_connect_terminal() -> Option<String> {
    let dirs = process::default_extra_dirs();
    let env = std::env::var("TERMINAL").ok();
    // By full path: the terminal's PATH may lack the folder where it was found.
    let opencode = process::resolve_program(OPENCODE_LOGIN[0], &dirs);
    let opencode = opencode.as_ref().map_or(OPENCODE_LOGIN[0].into(), |p| p.to_string_lossy());
    let cmd = [&*opencode, OPENCODE_LOGIN[1], OPENCODE_LOGIN[2]];
    let found = login::terminal_command(&cmd, env.as_deref(), &|t| process::resolve_program(t, &dirs).is_some());
    let opened = found.is_some_and(|(prog, args)| {
        let path = process::resolve_program(&prog, &dirs).unwrap_or_else(|| prog.into());
        process::command(&path).args(args).spawn().is_ok()
    });
    (!opened).then(|| OPENCODE_LOGIN.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct FakeLogin {
        log: Arc<Mutex<Vec<String>>>,
        name: &'static str,
    }
    impl Login for FakeLogin {
        fn submit_code(&self, code: &str) {
            self.log.lock().unwrap().push(format!("{} code {code}", self.name));
        }
        fn cancel(&self) {
            self.log.lock().unwrap().push(format!("{} cancel", self.name));
        }
    }

    #[test]
    fn second_sign_in_cancels_the_first() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let logins = Logins::default();
        logins.start(ProviderId::ClaudeCode, Box::new(FakeLogin { log: log.clone(), name: "a" }));
        logins.start(ProviderId::Antigravity, Box::new(FakeLogin { log: log.clone(), name: "b" }));
        assert_eq!(*log.lock().unwrap(), vec!["a cancel"]);
        logins.submit_code("123");
        logins.cancel();
        assert_eq!(*log.lock().unwrap(), vec!["a cancel", "b code 123", "b cancel"]);
        logins.cancel(); // nothing running now
        assert_eq!(log.lock().unwrap().len(), 3);
    }

    #[test]
    fn superseded_login_steps_are_dropped() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let logins = Logins::default();
        let forward = |tag: &'static str| {
            let seen = seen.clone();
            logins.gated(ProviderId::ClaudeCode, Box::new(move |s: LoginStep| seen.lock().unwrap().push((tag, s))))
        };
        let a = forward("a");
        a(LoginStep::Waiting);
        logins.start(ProviderId::ClaudeCode, Box::new(FakeLogin::default()));
        let b = forward("b");
        logins.start(ProviderId::ClaudeCode, Box::new(FakeLogin::default()));
        b(LoginStep::Waiting);
        a(LoginStep::Cancelled); // the superseded login's late steps
        a(LoginStep::Url("old".into()));
        logins.cancel();
        b(LoginStep::Cancelled); // an explicit cancel of the current login still shows
        assert_eq!(
            *seen.lock().unwrap(),
            vec![("a", LoginStep::Waiting), ("b", LoginStep::Waiting), ("b", LoginStep::Cancelled)]
        );
    }

    /// Sends `Cancelled` through its own step callback when cancelled, like `LoginHandle`.
    struct StepLogin(Box<dyn Fn(LoginStep) + Send>);
    impl Login for StepLogin {
        fn submit_code(&self, _: &str) {}
        fn cancel(&self) {
            (self.0)(LoginStep::Cancelled);
        }
    }

    #[test]
    fn sign_in_on_another_card_cancels_the_old_one_visibly() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let logins = Logins::default();
        let forward = |id: ProviderId| {
            let seen = seen.clone();
            logins.gated(id, Box::new(move |s: LoginStep| seen.lock().unwrap().push((id, s))))
        };
        let claude = forward(ProviderId::ClaudeCode);
        claude(LoginStep::Waiting);
        logins.start(ProviderId::ClaudeCode, Box::new(StepLogin(claude)));
        let agy = forward(ProviderId::Antigravity);
        logins.start(ProviderId::Antigravity, Box::new(StepLogin(agy)));
        // The Claude card hears its sign-in ended; the new one is untouched.
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(ProviderId::ClaudeCode, LoginStep::Waiting), (ProviderId::ClaudeCode, LoginStep::Cancelled)]
        );
        logins.cancel();
        assert_eq!(seen.lock().unwrap().last(), Some(&(ProviderId::Antigravity, LoginStep::Cancelled)));
    }

    #[test]
    fn same_card_retry_still_hides_the_old_cancel() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let logins = Logins::default();
        let forward = |tag: &'static str| {
            let seen = seen.clone();
            logins.gated(ProviderId::Antigravity, Box::new(move |s: LoginStep| seen.lock().unwrap().push((tag, s))))
        };
        logins.start(ProviderId::Antigravity, Box::new(StepLogin(forward("a"))));
        let b = forward("b");
        logins.start(ProviderId::Antigravity, Box::new(FakeLogin::default()));
        b(LoginStep::Waiting);
        assert_eq!(*seen.lock().unwrap(), vec![("b", LoginStep::Waiting)]);
    }

    #[test]
    fn harness_status_is_rechecked_after_the_active_one_signs_in() {
        let ok = ProviderStep::Connected("Red".into());
        assert!(refreshes_harness(ProviderId::ClaudeCode, &ProviderStep::SignedIn, HarnessKind::ClaudeCode));
        assert!(refreshes_harness(ProviderId::Antigravity, &ok, HarnessKind::Antigravity));
        assert!(!refreshes_harness(ProviderId::Antigravity, &ok, HarnessKind::ClaudeCode));
        assert!(!refreshes_harness(ProviderId::ClaudeCode, &ProviderStep::Waiting, HarnessKind::ClaudeCode));
        assert!(!refreshes_harness(ProviderId::ClaudeCode, &ProviderStep::Failed("x".into()), HarnessKind::ClaudeCode));
    }

    #[test]
    fn unsaved_test_pass_is_a_failure() {
        let ok = ProviderStep::Connected("Red".into());
        assert_eq!(test_step(ok.clone(), Ok(())), ok);
        assert_eq!(
            test_step(ok, Err("disk full".into())),
            ProviderStep::Failed("could not save settings: disk full".into())
        );
        let failed = ProviderStep::Failed("timed out".into());
        assert_eq!(test_step(failed.clone(), Ok(())), failed);
    }

    struct DropLogin(Arc<Mutex<Vec<String>>>);
    impl Login for DropLogin {
        fn submit_code(&self, _: &str) {}
        fn cancel(&self) {
            self.0.lock().unwrap().push("cancel".into());
        }
    }
    impl Drop for DropLogin {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("drop".into());
        }
    }

    #[test]
    fn shutdown_drops_the_login_quietly() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let logins = Logins::default();
        let s2 = seen.clone();
        let step = logins.gated(ProviderId::Antigravity, Box::new(move |s: LoginStep| s2.lock().unwrap().push(s)));
        logins.start(ProviderId::Antigravity, Box::new(DropLogin(log.clone())));
        logins.shutdown();
        assert_eq!(*log.lock().unwrap(), vec!["drop"]); // killed by Drop, no Cancelled
        step(LoginStep::Failed("killed".into()));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn provider_event_json() {
        use serde_json::json;
        let e = UiEvent::Provider { id: ProviderId::Antigravity, step: ProviderStep::Url("u".into()) };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"antigravity","step":"url","detail":"u"}));
        let e = UiEvent::Provider { id: ProviderId::ClaudeCode, step: ProviderStep::Testing };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"claude_code","step":"testing"}));
        let e = UiEvent::Provider { id: ProviderId::OpenCode, step: ProviderStep::Connected("Red".into()) };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"opencode","step":"connected","detail":"Red"}));
        assert_eq!(ProviderStep::from(LoginStep::NeedCode), ProviderStep::NeedCode);
        let e = UiEvent::Provider { id: ProviderId::OpenCode, step: ProviderStep::Installing(Some("50%".into())) };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"opencode","step":"installing","detail":"50%"}));
        let e = UiEvent::Provider { id: ProviderId::OpenCode, step: ProviderStep::Installing(None) };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"opencode","step":"installing"}));
        let e = UiEvent::Provider { id: ProviderId::ClaudeCode, step: ProviderStep::Installed };
        assert_eq!(serde_json::to_value(e).unwrap(), json!({"kind":"provider","id":"claude_code","step":"installed"}));
    }

    #[test]
    fn one_install_per_provider_at_a_time() {
        assert!(begin_install(ProviderId::Antigravity));
        assert!(!begin_install(ProviderId::Antigravity));
        end_install(ProviderId::Antigravity);
        assert!(begin_install(ProviderId::Antigravity));
        end_install(ProviderId::Antigravity);
    }

    #[test]
    fn test_result_updates_connected() {
        let mut s = Settings::default();
        let step = after_test(&mut s, ProviderId::Antigravity, Ok("Red".into()), 42);
        assert_eq!(s.connected["antigravity"], 42);
        assert_eq!(s.harness, kilavuz_core::settings::HarnessKind::Antigravity);
        assert_eq!(step, ProviderStep::Connected("Red".into()));

        let step = after_test(&mut s, ProviderId::Antigravity, Err(HarnessError::Timeout), 50);
        assert_eq!(s.connected["antigravity"], 42);
        assert_eq!(step, ProviderStep::Failed("timed out".into()));

        let step = after_test(&mut s, ProviderId::Antigravity, Err(HarnessError::NotSignedIn), 60);
        assert!(s.connected.is_empty());
        assert_eq!(step, ProviderStep::Failed("not signed in".into()));
    }
}
