//! What the UI can call. Every command returns quickly; slow work runs on threads.

use crate::events::{emit, UiEvent};
use crate::hotkey::HotkeyStatus;
use crate::state::{harness_for, AppState, Readiness};
use kilavuz_core::error::UserError;
use kilavuz_core::harness::{antigravity, claude, opencode, process, HarnessStatus, ModelChoice, Usage};
use kilavuz_core::lang::Lang;
use kilavuz_core::models;
use kilavuz_core::orchestrator::{Event, Input, State};
use kilavuz_core::paths;
use kilavuz_core::settings::{HarnessKind, Settings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

type St<'a> = tauri::State<'a, Mutex<AppState>>;

#[derive(Debug, Clone, serde::Serialize)]
pub struct StatusDto {
    pub state: State,
    pub readiness: Readiness,
    pub harness: Option<HarnessStatus>,
    pub hotkey: HotkeyStatus,
    pub ui_lang: Lang,
    pub models: Vec<ModelChoice>,
    /// The last limit reading of each provider, keyed by harness id.
    pub usages: BTreeMap<String, Usage>,
    /// An `agy` (Antigravity CLI) command is on PATH or in the usual install folders.
    pub antigravity_installed: bool,
    /// Each provider's models, for the picker; `models` is the chosen harness's.
    pub claude_models: Vec<ModelChoice>,
    pub antigravity_models: Vec<ModelChoice>,
    /// An `opencode` command is on PATH or in the usual install folders.
    pub opencode_installed: bool,
    /// What `opencode models` lists now (free models plus signed-in providers').
    pub opencode_models: Vec<ModelChoice>,
}

#[tauri::command]
pub fn get_settings(state: St) -> Settings {
    state.lock().unwrap().settings.clone()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: St, settings: Settings) -> Result<(), String> {
    let (old, new) = {
        let mut st = state.lock().unwrap();
        let old = st.settings.clone();
        st.apply_settings(settings)?;
        (old, st.settings.clone())
    };
    if old.harness != new.harness || old.command_template != new.command_template {
        refresh_harness_status(&app);
    }
    if old.start_with_computer != new.start_with_computer {
        use tauri_plugin_autostart::ManagerExt;
        let launcher = app.autolaunch();
        let r = if new.start_with_computer { launcher.enable() } else { launcher.disable() };
        r.map_err(|e| e.to_string())?;
    }
    if old.hotkey != new.hotkey || old.talk_mode != new.talk_mode {
        crate::hotkey::install(&app, &new);
    }
    Ok(())
}

/// Async: listing OpenCode models runs a process, which must not block the main thread.
#[tauri::command(async)]
pub fn get_status(state: St) -> StatusDto {
    // Runs `opencode models`: outside the lock so a question in progress is not held up.
    let opencode_models = opencode::list_models();
    let st = state.lock().unwrap();
    let models = match st.settings.harness {
        HarnessKind::OpenCode => opencode_models.clone(),
        _ => harness_for(&st.settings).models(),
    };
    StatusDto {
        state: st.state(),
        readiness: st.readiness.clone(),
        harness: st.harness_status.clone(),
        hotkey: st.hotkey.clone(),
        ui_lang: st.ui_lang(),
        models,
        usages: st.usage.clone(),
        antigravity_installed: process::resolve_program("agy", &process::default_extra_dirs()).is_some(),
        claude_models: claude::model_choices(),
        antigravity_models: antigravity::model_choices(),
        opencode_installed: process::resolve_program("opencode", &process::default_extra_dirs()).is_some(),
        opencode_models,
    }
}

#[tauri::command]
pub fn list_mics() -> Vec<String> {
    crate::mics::list()
}

#[tauri::command]
pub fn talk(state: St, pressed: bool) {
    state.lock().unwrap().input(if pressed { Input::Press } else { Input::Release });
}

#[tauri::command]
pub fn stop(state: St) {
    state.lock().unwrap().input(Input::Stop);
}

#[tauri::command]
pub fn ask_text(state: St, question: String) {
    state.lock().unwrap().input(Input::AskText(question));
}

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

/// Downloads every missing speech model, reporting progress, then starts the loop.
#[tauri::command]
pub fn download_models(app: AppHandle, state: St) -> Result<(), String> {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Ok(()); // already running
    }
    let settings = state.lock().unwrap().settings.clone();
    std::thread::spawn(move || {
        /// Clears the flag however the thread ends, so a later click can retry.
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                DOWNLOADING.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done;
        let dir = paths::models_dir(&settings);
        let mut failed = None;
        for m in models::required(&settings) {
            if models::install_path(m, &dir).exists() {
                continue;
            }
            let last = std::cell::Cell::new(Instant::now() - Duration::from_secs(1));
            let progress = |done: u64, total: u64| {
                if last.get().elapsed() >= Duration::from_millis(200) || done == total {
                    last.set(Instant::now());
                    emit(&app, UiEvent::Download { model: m.id.to_string(), done, total });
                }
            };
            if let Err(e) = models::ensure(m, &dir, &progress) {
                failed = Some(format!("{}: {e}", m.id));
                break;
            }
        }
        let st = app.state::<Mutex<AppState>>();
        let mut st = st.lock().unwrap();
        match failed {
            Some(e) => {
                st.readiness = Readiness::Failed(e.clone());
                emit(&app, UiEvent::Core(Event::Error(UserError::Other(e))));
            }
            None => st.rebuild_checked(),
        }
        emit(&app, UiEvent::Readiness(st.readiness.clone()));
        emit(&app, UiEvent::Core(Event::State(st.state())));
    });
    Ok(())
}

/// Asks the harness CLI whether it is installed and signed in, off the UI thread.
pub fn refresh_harness_status(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let settings = app.state::<Mutex<AppState>>().lock().unwrap().settings.clone();
        let status = harness_for(&settings).status();
        app.state::<Mutex<AppState>>().lock().unwrap().harness_status = Some(status.clone());
        emit(&app, UiEvent::Harness(status));
    });
}

/// Voices the app can download for `lang` (ids like `tr_TR-dfki-medium`).
#[tauri::command]
pub fn list_voices(lang: Lang) -> Vec<String> {
    let prefix = match lang {
        Lang::Tr => "tr_",
        Lang::En => "en_",
    };
    models::MANIFEST
        .iter()
        .filter_map(|m| match m.kind {
            models::ModelKind::Voice(v) if v.starts_with(prefix) => Some(v.to_string()),
            _ => None,
        })
        .collect()
}

/// Speaks the locale's sample sentence with the chosen voice (only while idle).
#[tauri::command]
/// Plays the sample sentence in `lang`'s voice: `voice` if given (the one picked in the settings
/// drawer, maybe not saved yet), else the saved one.
pub fn say_sample(state: St, lang: Lang, voice: Option<String>) -> Result<(), String> {
    let mut settings = {
        let st = state.lock().unwrap();
        if st.state() != State::Idle {
            return Ok(());
        }
        st.settings.clone()
    };
    // Only known voice ids: the name becomes part of a model path.
    if let Some(v) = voice.filter(|v| list_voices(lang).contains(v)) {
        match lang {
            Lang::Tr => settings.voice_tr = v,
            Lang::En => settings.voice_en = v,
        }
    }
    let text = crate::i18n::t(lang, "voice.sample");
    std::thread::spawn(move || {
        /// Clears the flag however the thread ends, so a later click can retry.
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                DOWNLOADING.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done;
        let dir = paths::models_dir(&settings);
        let speaker = kilavuz_core::tts::Speaker::new(
            &dir.join(format!("vits-piper-{}", settings.voice_tr)),
            &dir.join(format!("vits-piper-{}", settings.voice_en)),
        );
        if let Ok(sp) = speaker {
            let _ = sp.speak_in(&text, lang, &kilavuz_core::audio::StopFlag::new());
        }
    });
    Ok(())
}

/// Checks a hotkey typed in settings; returns its normal spelling.
#[tauri::command]
pub fn validate_hotkey(hotkey: String) -> Result<String, String> {
    crate::hotkey::parse_accelerator(&hotkey).map(|a| a.display())
}

/// Opens the desktop's own dialog for choosing the hotkey (Wayland: KDE, GNOME).
#[tauri::command]
pub fn configure_hotkey(app: AppHandle) -> Result<(), String> {
    crate::hotkey::configure(&app)
}

/// The local question history, newest first (empty if it is unavailable).
#[tauri::command]
pub fn list_history(state: St) -> Vec<crate::history::Entry> {
    let st = state.lock().unwrap();
    st.history.as_ref().and_then(|h| h.list().ok()).unwrap_or_default()
}

#[tauri::command]
pub fn delete_history(state: St, id: i64) -> Result<(), String> {
    let st = state.lock().unwrap();
    st.history.as_ref().map(|h| h.delete(id).map_err(|e| e.to_string())).unwrap_or(Ok(()))
}

#[tauri::command]
pub fn clear_history(state: St) -> Result<(), String> {
    let st = state.lock().unwrap();
    st.history.as_ref().map(|h| h.clear().map_err(|e| e.to_string())).unwrap_or(Ok(()))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UsageReport {
    /// Limit readings per provider (Claude and Antigravity; OpenCode reports none).
    pub usage: BTreeMap<String, Usage>,
    /// Tokens Kılavuz used, per provider and model.
    pub tokens: Vec<crate::history::TokenRow>,
}

/// The saved readings and the token log; runs no tool.
#[tauri::command(async)]
pub fn usage_report(state: St) -> UsageReport {
    let st = state.lock().unwrap();
    let tokens = st.history.as_ref().and_then(|h| h.token_report(crate::history::now()).ok()).unwrap_or_default();
    UsageReport { usage: st.usage.clone(), tokens }
}
