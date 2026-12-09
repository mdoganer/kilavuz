//! The app's live state: settings, the question loop, and whether setup is done.

use crate::events::UiEvent;
use crate::hotkey::HotkeyStatus;
use kilavuz_core::audio::{CpalRecorder, EndpointConfig};
use kilavuz_core::capture::ScreenCapturer;
use kilavuz_core::error::UserError;
use kilavuz_core::harness::providers::{self, prompt_context};
use kilavuz_core::harness::{Harness, HarnessStatus, TokenCount, Usage};
use std::collections::BTreeMap;
use kilavuz_core::lang::Lang;
use kilavuz_core::models;
use kilavuz_core::orchestrator::{Event, Input, Orchestrator, Parts, State, TalkMode};
use kilavuz_core::paths;
use kilavuz_core::settings::{HarnessKind, Settings, TalkModePref};
use kilavuz_core::ondemand::OnDemandStt;
use kilavuz_core::tts::Speaker;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

pub type PartsFactory = Box<dyn Fn(&Settings) -> Result<Parts, String> + Send>;
pub type UiEmitter = Arc<dyn Fn(UiEvent) + Send + Sync>;

pub const HARNESS_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebuild {
    None,
    Harness,
    Full,
}

/// What a settings change needs: Full = new parts (mic, voices, speech model…),
/// Harness = new model/context on the running harness, None = handled elsewhere.
pub fn needs_rebuild(old: &Settings, new: &Settings) -> Rebuild {
    let full = old.input_device != new.input_device
        || old.voice_tr != new.voice_tr
        || old.voice_en != new.voice_en
        || old.whisper_model != new.whisper_model
        || old.language != new.language
        || old.capture != new.capture
        || old.max_image_side != new.max_image_side
        || old.silence_seconds != new.silence_seconds
        || old.max_record_seconds != new.max_record_seconds
        || old.models_dir != new.models_dir
        || old.harness != new.harness
        || old.command_template != new.command_template
        || old.history_turns != new.history_turns;
    let harness = old.claude_model != new.claude_model
        || old.antigravity_model != new.antigravity_model
        || old.opencode_model != new.opencode_model
        || old.game != new.game
        || old.notes != new.notes
        || old.prompt_base != new.prompt_base
        || old.prompt_per_game != new.prompt_per_game;
    if full {
        Rebuild::Full
    } else if harness {
        Rebuild::Harness
    } else {
        Rebuild::None
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Readiness {
    Ready,
    /// Model ids still to download.
    ModelsMissing(Vec<String>),
    Failed(String),
}

pub fn readiness(settings: &Settings, models_dir: &Path) -> Readiness {
    let missing: Vec<String> = models::required(settings)
        .into_iter()
        .filter(|m| !models::install_path(m, models_dir).exists())
        .map(|m| m.id.to_string())
        .collect();
    if missing.is_empty() {
        Readiness::Ready
    } else {
        Readiness::ModelsMissing(missing)
    }
}

pub fn settings_path() -> PathBuf {
    paths::config_dir().join("settings.json")
}

/// UI and spoken-error language: the setting, else the OS locale, else English.
pub fn ui_lang(s: &Settings) -> Lang {
    s.ui_language.unwrap_or_else(crate::i18n::system_ui_lang)
}

fn talk_mode(s: &Settings) -> TalkMode {
    match s.talk_mode {
        TalkModePref::Hold => TalkMode::Hold,
        TalkModePref::Toggle => TalkMode::Toggle,
    }
}

/// A harness for `s`, not yet started (cheap: no process until it is asked or warmed).
pub fn harness_for(s: &Settings) -> Box<dyn Harness> {
    providers::build(s, s.harness, HARNESS_TIMEOUT)
}

/// The real parts, wired the same way as `kilavuz-cli`.
pub fn build_parts(s: &Settings) -> Result<Parts, String> {
    let dir = paths::models_dir(s);
    let vad = dir.join("silero_vad.onnx");
    let listener = CpalRecorder::new(s.input_device.clone(), EndpointConfig::new(s.silence_seconds, s.max_record_seconds), vad.exists().then_some(vad))
        .map_err(|e| e.to_string())?;
    // Dropped when idle and loaded again on the hotkey press: Whisper holds ~740 MB once used.
    let stt = OnDemandStt::whisper(&dir, s.whisper_model, s.language).map_err(|e| e.to_string())?;
    let tts = Speaker::new(&dir.join(format!("vits-piper-{}", s.voice_tr)), &dir.join(format!("vits-piper-{}", s.voice_en))).map_err(|e| e.to_string())?;
    Ok(Parts {
        capturer: Box::new(ScreenCapturer::new(s.capture, s.max_image_side)),
        listener: Box::new(listener),
        stt: Arc::new(stt),
        harness: harness_for(s),
        tts: Arc::new(tts),
        beeps: true,
    })
}

pub struct AppState {
    pub settings: Settings,
    /// None in tests: nothing is written to disk.
    settings_path: Option<PathBuf>,
    pub orchestrator: Option<Orchestrator>,
    pub readiness: Readiness,
    pub pending_rebuild: bool,
    pub hotkey: HotkeyStatus,
    /// Cached: asking the harness runs its CLI, which can take seconds. None until checked.
    pub harness_status: Option<HarnessStatus>,
    /// The last limit reading of each provider (keyed by harness id); kept on disk so a restart still shows it.
    pub usage: BTreeMap<String, Usage>,
    /// None in tests: nothing is written to disk.
    usage_path: Option<PathBuf>,
    /// Local question history; None if the file could not be opened (or in tests).
    pub history: Option<crate::history::History>,
    make: PartsFactory,
    events: Sender<Event>,
    ui: UiEmitter,
}

impl AppState {
    /// Test seam: builds the loop with `make`; every loop's events arrive on the one receiver.
    pub fn with_parts(settings: Settings, make: PartsFactory) -> (AppState, Receiver<Event>) {
        let (events, rx) = mpsc::channel();
        let hotkey = HotkeyStatus::inactive(&settings.hotkey);
        let mut st = AppState {
            settings,
            settings_path: None,
            orchestrator: None,
            readiness: Readiness::Ready,
            pending_rebuild: false,
            hotkey,
            harness_status: None,
            usage: BTreeMap::new(),
            usage_path: None,
            history: None,
            make,
            events,
            ui: Arc::new(|_| {}),
        };
        st.rebuild();
        (st, rx)
    }

    /// Production start: settings from disk; the loop is built only if the speech models are there.
    pub fn load() -> (AppState, Receiver<Event>) {
        let path = settings_path();
        let settings = kilavuz_core::settings::Settings::load(&path).unwrap_or_default();
        let ready = readiness(&settings, &paths::models_dir(&settings));
        let (mut st, rx) = match ready {
            Readiness::Ready => AppState::with_parts(settings, Box::new(build_parts)),
            missing => {
                let (mut st, rx) = AppState::with_parts(settings, Box::new(|_| Err("models missing".into())));
                st.readiness = missing;
                st.make = Box::new(build_parts);
                (st, rx)
            }
        };
        st.settings_path = Some(path);
        let usage_path = paths::cache_dir().join("usage.json");
        st.usage = load_usage(&usage_path);
        st.usage_path = Some(usage_path);
        st.history = crate::history::History::open(&paths::data_dir().join("history.db"))
            .map_err(|e| eprintln!("kilavuz: history unavailable: {e}"))
            .ok();
        (st, rx)
    }

    /// The question loop's events that change app state (the pump forwards them all to the UI).
    pub fn on_event(&mut self, e: &Event) {
        if wants_antigravity_usage(self.settings.harness, e) {
            self.read_antigravity_usage();
        }
        match e {
            Event::Usage(u) => self.record_usage(u.clone()),
            Event::Tokens(t) => self.record_tokens(*t),
            Event::Answer { question, answer } => self.record_answer(question, answer),
            Event::Error(UserError::NotSignedIn) => self.forget_connected(),
            _ => {}
        }
    }

    /// The active provider reported a sign-in error: it is no longer connected.
    fn forget_connected(&mut self) {
        let Some(id) = providers::ProviderId::from_kind(self.settings.harness) else { return };
        if !self.settings.connected.contains_key(id.id()) {
            return;
        }
        let mut new = self.settings.clone();
        new.clear_connected(id);
        if let Err(e) = self.apply_settings(new) {
            eprintln!("kilavuz: could not save settings: {e}");
        }
    }

    /// Saves an answered question to the local history, if the user keeps one.
    pub fn record_answer(&self, question: &str, answer: &str) {
        let (Some(h), true) = (&self.history, self.settings.keep_history) else { return };
        let model = self.settings.active_model().to_string();
        if let Err(e) = h.add(crate::history::now(), &self.settings.game, question, answer, &model) {
            eprintln!("kilavuz: could not save history: {e}");
        }
    }

    /// Keeps the newest reading and saves it (best effort: a failed write only loses the cache).
    pub fn record_usage(&mut self, usage: Usage) {
        // A slower read can finish after a newer one: keep the newest.
        if self.usage.get(&usage.harness).is_some_and(|old| old.read_at > usage.read_at) {
            return;
        }
        self.usage.insert(usage.harness.clone(), usage);
        if let Some(path) = &self.usage_path {
            save_usage(path, &self.usage);
        }
    }

    /// Logs the tokens of an answer for the usage report (numbers only, kept even without history).
    fn record_tokens(&self, t: TokenCount) {
        let Some(h) = &self.history else { return };
        let harness = serde_json::to_value(self.settings.harness).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        if let Err(e) = h.add_tokens(crate::history::now(), &harness, self.settings.active_model(), t.input, t.output) {
            eprintln!("kilavuz: could not log tokens: {e}");
        }
    }

    /// Antigravity's limits, read after each answer it gave (never on a timer). The reading comes
    /// back through the event channel, so it is stored and shown like Claude's.
    fn read_antigravity_usage(&self) {
        let events = self.events.clone();
        std::thread::spawn(move || {
            if let Some(u) = kilavuz_core::harness::antigravity::read_usage(None) {
                let _ = events.send(Event::Usage(u));
            }
        });
    }

    pub fn set_ui_emitter(&mut self, ui: UiEmitter) {
        self.ui = ui;
    }

    pub fn state(&self) -> State {
        self.orchestrator.as_ref().map(|o| o.state()).unwrap_or(State::Idle)
    }

    pub fn ui_lang(&self) -> Lang {
        ui_lang(&self.settings)
    }

    /// Saves `new`, then applies it: harness changes right away, part changes once idle.
    pub fn apply_settings(&mut self, mut new: Settings) -> Result<(), String> {
        new.remember_game(&new.game.clone());
        if let Some(p) = &self.settings_path {
            new.save(p).map_err(|e| e.to_string())?;
        }
        let old = std::mem::replace(&mut self.settings, new);
        (self.ui)(UiEvent::Settings(Box::new(self.settings.clone())));
        if let Some(o) = &self.orchestrator {
            o.set_mode(talk_mode(&self.settings));
        }
        match needs_rebuild(&old, &self.settings) {
            Rebuild::None => {}
            Rebuild::Harness => {
                if let Some(o) = &self.orchestrator {
                    let (model, ctx) = (self.settings.active_model().to_string(), prompt_context(&self.settings));
                    o.configure_harness(move |h| {
                        h.set_model(&model);
                        h.set_context(ctx);
                    });
                }
            }
            Rebuild::Full => {
                if self.state() == State::Idle {
                    self.rebuild_checked();
                } else {
                    self.pending_rebuild = true;
                }
            }
        }
        Ok(())
    }

    /// Called by the event pump on every `State(Idle)`.
    pub fn on_idle(&mut self) {
        if self.pending_rebuild && self.state() == State::Idle {
            self.rebuild_checked();
        }
    }

    /// Re-checks the models (they may have been downloaded or moved), then rebuilds.
    pub fn rebuild_checked(&mut self) {
        if self.settings_path.is_some() {
            let ready = readiness(&self.settings, &paths::models_dir(&self.settings));
            if ready != Readiness::Ready {
                self.shutdown();
                self.readiness = ready;
                self.pending_rebuild = false;
                return;
            }
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.shutdown();
        self.pending_rebuild = false;
        match (self.make)(&self.settings) {
            Ok(parts) => {
                let (o, rx) = Orchestrator::new(parts, talk_mode(&self.settings), ui_lang(&self.settings));
                let tx = self.events.clone();
                std::thread::spawn(move || {
                    for e in rx {
                        if tx.send(e).is_err() {
                            break;
                        }
                    }
                });
                self.orchestrator = Some(o);
                self.readiness = Readiness::Ready;
            }
            Err(e) => self.readiness = Readiness::Failed(e),
        }
    }

    /// Stops the harness process; the loop is dropped.
    pub fn shutdown(&mut self) {
        if let Some(o) = self.orchestrator.take() {
            o.configure_harness(|h| h.shutdown());
        }
    }

    /// Hotkey, tray and window buttons all come here.
    pub fn input(&self, input: Input) {
        match &self.orchestrator {
            Some(o) => o.handle(input),
            None => {
                if matches!(input, Input::Press | Input::AskText(_)) {
                    (self.ui)(UiEvent::SetupNeeded);
                }
            }
        }
    }
}


/// Antigravity's limits are read after each reply to a question asked with it (an answer, or an
/// error from the AI such as a limit reached), never on a timer.
fn wants_antigravity_usage(harness: HarnessKind, e: &Event) -> bool {
    harness == HarnessKind::Antigravity
        && matches!(e, Event::Answer { .. } | Event::Error(UserError::Other(_) | UserError::Timeout | UserError::NotSignedIn))
}

/// The saved readings; a file from before per-provider readings (one `Usage`) still loads.
fn load_usage(path: &Path) -> BTreeMap<String, Usage> {
    let Ok(text) = std::fs::read_to_string(path) else { return BTreeMap::new() };
    if let Ok(map) = serde_json::from_str::<BTreeMap<String, Usage>>(&text) {
        return map;
    }
    serde_json::from_str::<Usage>(&text).map(|u| [(u.harness.clone(), u)].into()).unwrap_or_default()
}

fn save_usage(path: &Path, usage: &BTreeMap<String, Usage>) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(usage) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fakes::Fakes;
    use kilavuz_core::orchestrator::{Event, Input, State};
    use kilavuz_core::settings::HarnessKind;
    use kilavuz_core::settings::Settings;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn answers_go_to_history_only_when_kept() {
        let (mut st, _rx) = AppState::with_parts(Settings { game: "Elden Ring".into(), ..Settings::default() }, Box::new(|_| Err("no parts".into())));
        st.history = Some(crate::history::History::in_memory());
        st.record_answer("where is the boss?", "north");
        st.settings.keep_history = false;
        st.record_answer("not kept", "x");
        let l = st.history.as_ref().unwrap().list().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].game.as_str(), l[0].question.as_str(), l[0].answer.as_str()), ("Elden Ring", "where is the boss?", "north"));
        assert_eq!(l[0].model, Settings::default().claude_model);
    }

    #[test]
    fn usage_map_round_trips() {
        use kilavuz_core::harness::UsageWindow;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/usage.json");
        assert!(load_usage(&path).is_empty());
        let u = Usage { harness: "claude_code".into(), windows: vec![UsageWindow { group: None, kind: "five_hour".into(), used: 0.4, resets_at: 7, limited: false }], read_at: 3 };
        let a = Usage { harness: "antigravity".into(), windows: vec![UsageWindow { group: Some("Gemini Models".into()), kind: "seven_day".into(), used: 0.1, resets_at: 9, limited: false }], read_at: 4 };
        let map: BTreeMap<String, Usage> = [(u.harness.clone(), u.clone()), (a.harness.clone(), a.clone())].into();
        save_usage(&path, &map);
        assert_eq!(load_usage(&path), map);
        std::fs::write(&path, "not json").unwrap();
        assert!(load_usage(&path).is_empty());
    }

    #[test]
    fn old_usage_file_loads() {
        // Before readings were kept per provider, the file held one Claude reading.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        std::fs::write(&path, r#"{"harness":"claude_code","windows":[{"kind":"five_hour","used":0.4,"resets_at":7,"limited":false}],"read_at":3}"#).unwrap();
        let m = load_usage(&path);
        assert_eq!(m.len(), 1);
        assert_eq!(m["claude_code"].read_at, 3);
    }

    #[test]
    fn tokens_recorded_without_history() {
        use kilavuz_core::harness::TokenCount;
        let (mut st, _rx) = AppState::with_parts(Settings { keep_history: false, ..Settings::default() }, Box::new(|_| Err("no parts".into())));
        st.history = Some(crate::history::History::in_memory());
        st.on_event(&Event::Tokens(TokenCount { input: 100, output: 7 }));
        let rows = st.history.as_ref().unwrap().token_report(crate::history::now()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].harness.as_str(), rows[0].model.as_str()), ("claude_code", Settings::default().claude_model.as_str()));
        assert_eq!(rows[0].today, TokenCount { input: 100, output: 7 });
    }

    #[test]
    fn needs_rebuild_classifies() {
        let a = Settings::default();
        let mut b = a.clone();
        b.claude_model = "sonnet".into();
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Harness);
        let mut b = a.clone();
        b.antigravity_model = "gemini-4-neon-low".into();
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Harness);
        let mut b = a.clone();
        b.harness = HarnessKind::Antigravity;
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Full);
        let mut b = a.clone();
        b.game = "X".into();
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Harness);
        let mut b = a.clone();
        b.voice_tr = "tr_TR-fahrettin-medium".into();
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Full);
        let mut b = a.clone();
        b.input_device = Some("x".into());
        assert_eq!(needs_rebuild(&a, &b), Rebuild::Full);
        let mut b = a.clone();
        b.hotkey = "Ctrl+Alt+K".into();
        b.show_popup = false;
        assert_eq!(needs_rebuild(&a, &b), Rebuild::None);
    }

    #[test]
    fn missing_models_gives_setup_state() {
        let d = tempfile::tempdir().unwrap();
        match readiness(&Settings::default(), d.path()) {
            Readiness::ModelsMissing(ids) => assert_eq!(ids.len(), 4),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rebuild_waits_for_idle() {
        let fakes = Fakes::new(Duration::from_millis(300));
        let (mut st, rx) = AppState::with_parts(Settings::default(), fakes.factory());
        assert_eq!(fakes.built.load(Ordering::SeqCst), 1);
        st.input(Input::AskText("q".into()));
        wait_for(&rx, Event::State(State::Thinking));
        let mut new = st.settings.clone();
        new.voice_tr = "tr_TR-fahrettin-medium".into();
        let t = Instant::now();
        st.apply_settings(new).unwrap();
        assert!(t.elapsed() < Duration::from_millis(50), "blocked {:?}", t.elapsed());
        assert!(st.pending_rebuild);
        assert_eq!(fakes.built.load(Ordering::SeqCst), 1);
        wait_for(&rx, Event::State(State::Idle));
        st.on_idle();
        assert_eq!(fakes.built.load(Ordering::SeqCst), 2);
        assert!(!st.pending_rebuild);
        assert_eq!(st.settings.voice_tr, "tr_TR-fahrettin-medium");
    }

    #[test]
    fn harness_change_does_not_rebuild() {
        let fakes = Fakes::new(Duration::ZERO);
        let (mut st, _rx) = AppState::with_parts(Settings::default(), fakes.factory());
        let mut new = st.settings.clone();
        new.claude_model = "sonnet".into();
        st.apply_settings(new).unwrap();
        assert_eq!(fakes.built.load(Ordering::SeqCst), 1);
        assert_eq!(*fakes.models.lock().unwrap(), vec!["sonnet"]);
    }

    #[test]
    fn apply_settings_announces_the_new_settings() {
        let fakes = Fakes::new(Duration::ZERO);
        let (mut st, _rx) = AppState::with_parts(Settings::default(), fakes.factory());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = seen.clone();
        st.set_ui_emitter(Arc::new(move |e| s2.lock().unwrap().push(serde_json::to_value(e).unwrap())));
        let mut new = st.settings.clone();
        new.game = "B".into();
        st.apply_settings(new).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["kind"], "settings");
        assert_eq!(seen[0]["settings"]["game"], "B");
    }

    #[test]
    fn input_without_orchestrator_asks_for_setup() {
        let (mut st, _rx) = AppState::with_parts(Settings::default(), Box::new(|_| Err("models missing".into())));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = seen.clone();
        st.set_ui_emitter(Arc::new(move |e| s2.lock().unwrap().push(serde_json::to_value(e).unwrap())));
        st.input(Input::Press);
        assert_eq!(*seen.lock().unwrap(), vec![serde_json::json!({"kind":"setup_needed"})]);
        assert!(matches!(st.readiness, Readiness::Failed(_)));
    }

    #[test]
    fn sign_in_error_clears_connected() {
        let fakes = Fakes::new(Duration::ZERO);
        let mut s = Settings { harness: HarnessKind::ClaudeCode, ..Settings::default() };
        s.connected.insert("claude_code".into(), 1);
        s.connected.insert("opencode".into(), 2);
        let (mut st, _rx) = AppState::with_parts(s, fakes.factory());
        st.on_event(&Event::Error(kilavuz_core::error::UserError::Timeout));
        assert_eq!(st.settings.connected.len(), 2);
        st.on_event(&Event::Error(kilavuz_core::error::UserError::NotSignedIn));
        assert!(!st.settings.connected.contains_key("claude_code"));
        assert!(st.settings.connected.contains_key("opencode"));
    }

    fn wait_for(rx: &std::sync::mpsc::Receiver<Event>, want: Event) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(e) if e == want => return,
                Ok(_) => {}
                Err(_) => panic!("timed out waiting for {want:?}"),
            }
        }
    }

    #[test]
    fn older_usage_reading_is_ignored() {
        use kilavuz_core::harness::UsageWindow;
        let (mut st, _rx) = AppState::with_parts(Settings::default(), Box::new(|_| Err("no parts".into())));
        let at = |read_at: i64, used: f32| Usage { harness: "antigravity".into(), windows: vec![UsageWindow { group: None, kind: "five_hour".into(), used, resets_at: 0, limited: false }], read_at };
        st.record_usage(at(20, 0.9));
        st.record_usage(at(10, 0.1)); // a slower, older read finishing late
        assert_eq!(st.usage["antigravity"].read_at, 20);
    }

    #[test]
    fn antigravity_limits_read_after_answer_or_error() {
        use kilavuz_core::error::UserError;
        let answer = Event::Answer { question: "q".into(), answer: "a".into() };
        let error = Event::Error(UserError::Other("Quota exhausted".into()));
        assert!(wants_antigravity_usage(HarnessKind::Antigravity, &answer));
        assert!(wants_antigravity_usage(HarnessKind::Antigravity, &error));
        assert!(!wants_antigravity_usage(HarnessKind::ClaudeCode, &answer));
        assert!(!wants_antigravity_usage(HarnessKind::Antigravity, &Event::Heard("q".into())));
        // Not a reply to a question: nothing was asked.
        assert!(!wants_antigravity_usage(HarnessKind::Antigravity, &Event::Error(UserError::NoSpeech)));
    }

}
