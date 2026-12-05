//! Connecting AI providers: sign-in, the test question, and picking the one to use.

use crate::events::{emit, UiEvent};
use crate::state::{AppState, HARNESS_TIMEOUT};
use kilavuz_core::harness::login::{self, LoginHandle, LoginStep};
use kilavuz_core::harness::providers::{self, ProviderId};
use kilavuz_core::harness::{process, HarnessError};
use kilavuz_core::settings::Settings;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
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
    /// Bumped for each new sign-in (and at shutdown): steps of older ones are dropped.
    generation: Arc<AtomicU64>,
}

impl Logins {
    /// Starts a new generation and wraps `on_step` so it only forwards while that generation is
    /// current. Call it for a new sign-in before starting it, so the old one's late steps
    /// (its `Cancelled` too) never reach the UI.
    pub fn gated(&self, on_step: Box<dyn Fn(LoginStep) + Send>) -> Box<dyn Fn(LoginStep) + Send> {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current = self.generation.clone();
        Box::new(move |step| {
            if current.load(Ordering::SeqCst) == gen {
                on_step(step);
            }
        })
    }

    /// Makes `login` the running sign-in, cancelling (and so killing) the one before it.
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
        self.generation.fetch_add(1, Ordering::SeqCst);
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
    let on_step = logins.gated(Box::new(move |step| {
        // Claude opens the browser itself; agy only prints its link.
        if let (ProviderId::Antigravity, LoginStep::Url(u)) = (id, &step) {
            use tauri_plugin_opener::OpenerExt;
            if let Err(e) = a.opener().open_url(u, None::<&str>) {
                eprintln!("kilavuz: could not open the sign-in page: {e}");
            }
        }
        send(&a, id, step.into());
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
        if let Err(e) = saved {
            eprintln!("kilavuz: could not save settings: {e}");
        }
        send(&app, id, step);
    });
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
    let found = login::terminal_command(&OPENCODE_LOGIN, env.as_deref(), &|t| process::resolve_program(t, &dirs).is_some());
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
            logins.gated(Box::new(move |s: LoginStep| seen.lock().unwrap().push((tag, s))))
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
        let step = logins.gated(Box::new(move |s: LoginStep| s2.lock().unwrap().push(s)));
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
