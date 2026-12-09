//! The question loop: hotkey press → screenshot + listen → transcribe → ask → speak.

use crate::audio::{beep, Beep, Listener, StopFlag};
use crate::capture::Capturer;
use crate::error::{CoreError, UserError};
use crate::harness::{Harness, TokenCount, Usage};
use crate::lang::Lang;
use crate::tts::Tts;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub trait Stt: Send + Sync {
    fn transcribe(&self, samples: &[f32]) -> Result<String, CoreError>;
    /// A question is starting: get ready to transcribe, without blocking. Default: nothing.
    fn prepare(&self) {}
}

impl Stt for crate::stt::Transcriber {
    fn transcribe(&self, samples: &[f32]) -> Result<String, CoreError> {
        crate::stt::Transcriber::transcribe(self, samples)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Idle,
    Listening,
    Thinking,
    Speaking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Press,
    Release,
    Stop,
    AskText(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkMode {
    Hold,
    Toggle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    State(State),
    Level(f32),
    Heard(String),
    Answer { question: String, answer: String },
    Error(UserError),
    /// The harness's latest subscription usage, sent with each answer when it has one.
    Usage(Usage),
    /// Tokens the last answer used, when the harness reports them.
    Tokens(TokenCount),
}

/// JSON for the UI: `{"kind": "state"|"level"|"heard"|"answer"|"error"|"usage", ...}`.
impl serde::Serialize for Event {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = ser.serialize_map(None)?;
        match self {
            Event::State(st) => {
                m.serialize_entry("kind", "state")?;
                m.serialize_entry("state", st)?;
            }
            Event::Level(l) => {
                m.serialize_entry("kind", "level")?;
                m.serialize_entry("level", l)?;
            }
            Event::Heard(t) => {
                m.serialize_entry("kind", "heard")?;
                m.serialize_entry("text", t)?;
            }
            Event::Answer { question, answer } => {
                m.serialize_entry("kind", "answer")?;
                m.serialize_entry("question", question)?;
                m.serialize_entry("answer", answer)?;
            }
            Event::Error(e) => {
                m.serialize_entry("kind", "error")?;
                m.serialize_entry("error", e)?;
            }
            Event::Tokens(t) => {
                m.serialize_entry("kind", "tokens")?;
                m.serialize_entry("tokens", t)?;
            }
            Event::Usage(u) => {
                m.serialize_entry("kind", "usage")?;
                m.serialize_entry("usage", u)?;
            }
        }
        m.end()
    }
}

/// In Toggle mode, a second Press this soon after the turn started is a key bounce.
pub const TOGGLE_GUARD: std::time::Duration = std::time::Duration::from_millis(300);

pub struct Parts {
    pub capturer: Box<dyn Capturer + Send>,
    pub listener: Box<dyn Listener + Send>,
    pub stt: Arc<dyn Stt>,
    pub harness: Box<dyn Harness>,
    pub tts: Arc<dyn Tts + Send + Sync>,
    pub beeps: bool,
}

type HarnessChange = Box<dyn FnOnce(&mut dyn Harness) + Send>;

struct Inner {
    state: Mutex<State>,
    mode: Mutex<TalkMode>,
    ui_lang: Lang,
    events: Sender<Event>,
    capturer: Arc<Mutex<Box<dyn Capturer + Send>>>,
    listener: Mutex<Box<dyn Listener + Send>>,
    stt: Arc<dyn Stt>,
    harness: Mutex<Box<dyn Harness>>,
    pending: Mutex<Vec<HarnessChange>>,
    tts: Arc<dyn Tts + Send + Sync>,
    beeps: bool,
    rec_stop: StopFlag,
    speak_stop: StopFlag,
    cancelled: AtomicBool,
    turn_started: Mutex<std::time::Instant>,
    /// The language of the last question: its voice is readied when the next one starts.
    last_lang: Mutex<Lang>,
}

pub struct Orchestrator {
    inner: Arc<Inner>,
}

impl Orchestrator {
    pub fn new(mut parts: Parts, mode: TalkMode, ui_lang: Lang) -> (Orchestrator, Receiver<Event>) {
        parts.harness.warm();
        let (events, rx) = mpsc::channel();
        let inner = Inner {
            state: Mutex::new(State::Idle),
            mode: Mutex::new(mode),
            ui_lang,
            events,
            capturer: Arc::new(Mutex::new(parts.capturer)),
            listener: Mutex::new(parts.listener),
            stt: parts.stt,
            harness: Mutex::new(parts.harness),
            pending: Mutex::new(Vec::new()),
            tts: parts.tts,
            beeps: parts.beeps,
            rec_stop: StopFlag::new(),
            speak_stop: StopFlag::new(),
            cancelled: AtomicBool::new(false),
            turn_started: Mutex::new(std::time::Instant::now()),
            last_lang: Mutex::new(ui_lang),
        };
        (Orchestrator { inner: Arc::new(inner) }, rx)
    }

    pub fn state(&self) -> State {
        *self.inner.state.lock().unwrap()
    }

    pub fn set_mode(&self, mode: TalkMode) {
        *self.inner.mode.lock().unwrap() = mode;
    }

    /// Runs `f` on the harness and waits for it; blocks while a question is running.
    /// Prefer `configure_harness` from UI code.
    pub fn with_harness(&self, f: impl FnOnce(&mut dyn Harness)) {
        let mut h = self.inner.harness.lock().unwrap();
        f(h.as_mut());
    }

    /// Changes the harness (model, game context, shutdown) without waiting: applied now if
    /// no question is running, otherwise right before the next question.
    pub fn configure_harness(&self, f: impl FnOnce(&mut dyn Harness) + Send + 'static) {
        match self.inner.harness.try_lock() {
            Ok(mut h) => f(h.as_mut()),
            Err(_) => self.inner.pending.lock().unwrap().push(Box::new(f)),
        }
    }

    /// Never blocks: slow work happens on a worker thread.
    pub fn handle(&self, input: Input) {
        let inner = &self.inner;
        let mode = *inner.mode.lock().unwrap();
        let mut state = inner.state.lock().unwrap();
        match (*state, input) {
            (State::Idle, Input::Press) => {
                *state = State::Listening;
                inner.emit(Event::State(State::Listening));
                inner.rec_stop.reset();
                inner.speak_stop.reset();
                inner.cancelled.store(false, Ordering::SeqCst);
                *inner.turn_started.lock().unwrap() = std::time::Instant::now();
                let w = self.inner.clone();
                std::thread::spawn(move || w.voice_turn());
            }
            (State::Idle, Input::AskText(q)) if !q.trim().is_empty() => {
                *state = State::Thinking;
                inner.emit(Event::State(State::Thinking));
                inner.speak_stop.reset();
                let w = self.inner.clone();
                std::thread::spawn(move || w.text_turn(q));
            }
            (State::Listening, Input::Press) if mode == TalkMode::Toggle => {
                if inner.turn_started.lock().unwrap().elapsed() >= TOGGLE_GUARD {
                    inner.rec_stop.stop();
                }
            }
            (State::Listening, Input::Release) if mode == TalkMode::Hold => inner.rec_stop.stop(),
            (State::Listening, Input::Stop) => {
                inner.cancelled.store(true, Ordering::SeqCst);
                inner.rec_stop.stop();
            }
            (State::Thinking, Input::Press) | (State::Thinking, Input::AskText(_)) => {
                inner.emit(Event::Error(UserError::Busy));
                if inner.beeps {
                    std::thread::spawn(|| beep(Beep::Busy));
                }
            }
            (State::Speaking, Input::Press) | (State::Speaking, Input::Stop) => inner.speak_stop.stop(),
            _ => {}
        }
    }
}

impl Inner {
    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }

    fn set_state(&self, s: State) {
        *self.state.lock().unwrap() = s;
        self.emit(Event::State(s));
    }

    fn voice_turn(self: Arc<Self>) {
        // Loads speech recognition while the player talks, if it was dropped when idle, and the
        // voice of the language the player used last (errors before the question is known are
        // spoken in the UI language: usually the same).
        self.stt.prepare();
        self.tts.prepare(*self.last_lang.lock().unwrap());
        let cap = self.capturer.clone();
        let shot = std::thread::spawn(move || cap.lock().unwrap().screenshot());
        if self.beeps {
            beep(Beep::Start);
        }
        let events = self.events.clone();
        let recording = self.listener.lock().unwrap().record(&self.rec_stop, &|level| {
            let _ = events.send(Event::Level(level));
        });
        if self.beeps {
            beep(Beep::End);
        }
        if self.cancelled.load(Ordering::SeqCst) {
            self.set_state(State::Idle);
            return;
        }
        let recording = match recording {
            Ok(r) => r,
            Err(e) => return self.fail(UserError::Other(e.to_string())),
        };
        if !recording.spoke {
            let err = if recording.stats.peak_raw < 0.002 { UserError::MicSilent } else { UserError::NoSpeech };
            return self.fail(err);
        }
        self.set_state(State::Thinking);
        let question = match self.stt.transcribe(&recording.samples) {
            Ok(q) if !q.trim().is_empty() => q.trim().to_string(),
            Ok(_) => return self.fail(UserError::NoSpeech),
            Err(e) => return self.fail(UserError::Other(e.to_string())),
        };
        self.emit(Event::Heard(question.clone()));
        self.expect_language(&question);
        match shot.join() {
            Ok(Ok(image)) => self.answer(&image, question),
            Ok(Err(e)) => self.fail(UserError::Other(e.to_string())),
            Err(_) => self.fail(UserError::Other("screenshot failed".into())),
        }
    }

    fn text_turn(self: Arc<Self>, question: String) {
        self.expect_language(&question);
        let shot = self.capturer.lock().unwrap().screenshot();
        match shot {
            Ok(image) => self.answer(&image, question),
            Err(e) => self.fail(UserError::Other(e.to_string())),
        }
    }

    /// The answer comes in the question's language: load its voice while the AI thinks.
    fn expect_language(&self, question: &str) {
        let lang = crate::lang::detect(question);
        *self.last_lang.lock().unwrap() = lang;
        self.tts.prepare(lang);
    }

    fn answer(&self, image: &[u8], question: String) {
        let (result, usage, tokens) = {
            let mut h = self.harness.lock().unwrap();
            for change in self.pending.lock().unwrap().drain(..) {
                change(h.as_mut());
            }
            let result = h.ask(image, &question);
            (result, h.usage(), h.take_tokens())
        };
        // Also after a failure: a "limit reached" answer still carries the new reading.
        if let Some(u) = usage {
            self.emit(Event::Usage(u));
        }
        if let Some(t) = tokens {
            self.emit(Event::Tokens(t));
        }
        match result {
            Ok(answer) => {
                self.emit(Event::Answer { question, answer: answer.clone() });
                self.set_state(State::Speaking);
                if let Err(e) = self.tts.speak(&answer, &self.speak_stop) {
                    self.emit(Event::Error(UserError::Other(e.to_string())));
                }
                self.set_state(State::Idle);
            }
            Err(e) => self.fail(e.into()),
        }
    }

    /// Reports an error: event, error beep, the message spoken in the UI language, then Idle.
    fn fail(&self, err: UserError) {
        self.emit(Event::Error(err.clone()));
        if self.beeps {
            beep(Beep::Error);
        }
        self.set_state(State::Speaking);
        let _ = self.tts.speak(&err.message(self.ui_lang), &self.speak_stop);
        self.set_state(State::Idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{LevelStats, Listener, Recording, StopFlag};
    use crate::capture::Capturer;
    use crate::error::{CoreError, UserError};
    use crate::harness::{Harness, HarnessError, HarnessStatus, ModelChoice, TokenCount, Usage, UsageWindow};
    use crate::lang::Lang;
    use crate::prompt::PromptContext;
    use crate::tts::Tts;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::Receiver;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Clone, Default)]
    struct FakeCapturer { calls: Arc<AtomicUsize>, at: Arc<Mutex<Option<Instant>>> }
    impl Capturer for FakeCapturer {
        fn screenshot(&self) -> Result<Vec<u8>, CoreError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.at.lock().unwrap() = Some(Instant::now());
            Ok(vec![0xFF, 0xD8])
        }
    }

    #[derive(Clone)]
    struct FakeListener { rec: Recording, wait_for_stop: bool, delay: Duration, calls: Arc<AtomicUsize>, done_at: Arc<Mutex<Option<Instant>>> }
    impl FakeListener {
        fn speech() -> Self { Self::with(Recording { samples: vec![0.1; 16_000], spoke: true, stats: LevelStats { peak_raw: 0.5, ..Default::default() } }) }
        fn with(rec: Recording) -> Self { FakeListener { rec, wait_for_stop: false, delay: Duration::ZERO, calls: Default::default(), done_at: Default::default() } }
    }
    impl Listener for FakeListener {
        fn record(&self, stop: &StopFlag, on_level: &dyn Fn(f32)) -> Result<Recording, CoreError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            on_level(0.1);
            let start = Instant::now();
            if self.wait_for_stop {
                while !stop.is_stopped() && start.elapsed() < Duration::from_secs(3) { std::thread::sleep(Duration::from_millis(5)); }
            }
            std::thread::sleep(self.delay);
            *self.done_at.lock().unwrap() = Some(Instant::now());
            Ok(self.rec.clone())
        }
    }

    struct FakeStt(String);
    impl Stt for FakeStt {
        fn transcribe(&self, _: &[f32]) -> Result<String, CoreError> { Ok(self.0.clone()) }
    }

    #[derive(Clone, Default)]
    struct FakeHarness { questions: Arc<Mutex<Vec<String>>>, results: Arc<Mutex<Vec<Result<String, HarnessError>>>>, delay: Duration, models: Arc<Mutex<Vec<String>>>, usage: Option<Usage>, tokens: Option<TokenCount> }
    impl Harness for FakeHarness {
        fn status(&self) -> HarnessStatus { HarnessStatus::default() }
        fn models(&self) -> Vec<ModelChoice> { vec![] }
        fn set_context(&mut self, _: PromptContext) {}
        fn set_model(&mut self, m: &str) { self.models.lock().unwrap().push(m.to_string()); }
        fn ask(&mut self, _: &[u8], q: &str) -> Result<String, HarnessError> {
            self.questions.lock().unwrap().push(q.to_string());
            std::thread::sleep(self.delay);
            let mut r = self.results.lock().unwrap();
            if r.is_empty() { Ok(format!("answer to {q}")) } else { r.remove(0) }
        }
        fn reset(&mut self) {}
        fn shutdown(&mut self) {}
        fn usage(&self) -> Option<Usage> { self.usage.clone() }
        fn take_tokens(&mut self) -> Option<TokenCount> { self.tokens.take() }
    }

    #[derive(Clone, Default)]
    struct FakeTts { spoken: Arc<Mutex<Vec<String>>>, long: bool, stopped: Arc<Mutex<bool>>, prepared: Arc<Mutex<Vec<Lang>>> }
    impl Tts for FakeTts {
        fn speak(&self, text: &str, stop: &StopFlag) -> Result<(), CoreError> {
            self.spoken.lock().unwrap().push(text.to_string());
            if self.long {
                let t = Instant::now();
                while !stop.is_stopped() && t.elapsed() < Duration::from_secs(3) { std::thread::sleep(Duration::from_millis(5)); }
                *self.stopped.lock().unwrap() = stop.is_stopped();
            }
            Ok(())
        }
        fn prepare(&self, lang: Lang) { self.prepared.lock().unwrap().push(lang); }
    }

    struct Rig { cap: FakeCapturer, lis: FakeListener, har: FakeHarness, tts: FakeTts }
    impl Rig {
        fn new() -> Rig { Rig { cap: Default::default(), lis: FakeListener::speech(), har: Default::default(), tts: Default::default() } }
        fn start(&self, stt: &str, mode: TalkMode) -> (Orchestrator, Receiver<Event>) {
            Orchestrator::new(Parts {
                capturer: Box::new(self.cap.clone()),
                listener: Box::new(self.lis.clone()),
                stt: Arc::new(FakeStt(stt.into())),
                harness: Box::new(self.har.clone()),
                tts: Arc::new(self.tts.clone()),
                beeps: false,
            }, mode, Lang::En)
        }
    }

    /// Collects events until `pred` matches one; panics after `timeout`.
    fn wait_for(rx: &Receiver<Event>, pred: impl Fn(&Event) -> bool, timeout: Duration) -> Vec<Event> {
        let deadline = Instant::now() + timeout;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(e) => { let hit = pred(&e); seen.push(e); if hit { return seen; } }
                Err(_) => panic!("timed out; events so far: {seen:?}"),
            }
        }
    }
    fn is_state(s: State) -> impl Fn(&Event) -> bool { move |e| *e == Event::State(s) }
    fn non_level(ev: Vec<Event>) -> Vec<Event> { ev.into_iter().filter(|e| !matches!(e, Event::Level(_))).collect() }
    const T: Duration = Duration::from_secs(3);

    fn expected_happy() -> Vec<Event> {
        vec![
            Event::State(State::Listening),
            Event::State(State::Thinking),
            Event::Heard("q".into()),
            Event::Answer { question: "q".into(), answer: "answer to q".into() },
            Event::State(State::Speaking),
            Event::State(State::Idle),
        ]
    }

    #[test]
    fn voices_are_readied_before_they_are_needed() {
        let rig = Rig::new();
        // UI language English; the player asks in Turkish twice.
        let (o, rx) = rig.start("Canım ne kadar kaldı?", TalkMode::Hold);
        for _ in 0..2 {
            o.handle(Input::Press);
            wait_for(&rx, is_state(State::Listening), T);
            o.handle(Input::Release);
            wait_for(&rx, is_state(State::Idle), T);
        }
        // Press: the last language (at first the UI's); heard: the question's.
        assert_eq!(*rig.tts.prepared.lock().unwrap(), vec![Lang::En, Lang::Tr, Lang::Tr, Lang::Tr]);
        o.handle(Input::AskText("What is my health?".into()));
        wait_for(&rx, is_state(State::Idle), T);
        assert_eq!(rig.tts.prepared.lock().unwrap().last(), Some(&Lang::En));
    }

    #[test]
    fn happy_path_toggle() {
        let mut rig = Rig::new();
        rig.lis.wait_for_stop = true;
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        let mut ev = wait_for(&rx, is_state(State::Listening), T);
        std::thread::sleep(TOGGLE_GUARD);
        o.handle(Input::Press);
        ev.extend(wait_for(&rx, is_state(State::Idle), T));
        assert_eq!(non_level(ev), expected_happy());
        assert_eq!(*rig.har.questions.lock().unwrap(), vec!["q"]);
        assert_eq!(*rig.tts.spoken.lock().unwrap(), vec!["answer to q"]);
    }

    #[test]
    fn happy_path_hold() {
        let mut rig = Rig::new();
        rig.lis.wait_for_stop = true;
        let (o, rx) = rig.start("q", TalkMode::Hold);
        o.handle(Input::Press);
        let mut ev = wait_for(&rx, is_state(State::Listening), T);
        o.handle(Input::Press); // ignored while holding
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(o.state(), State::Listening);
        o.handle(Input::Release);
        ev.extend(wait_for(&rx, is_state(State::Idle), T));
        assert_eq!(non_level(ev), expected_happy());
    }

    #[test]
    fn usage_is_reported_before_the_answer() {
        let mut rig = Rig::new();
        let usage = Usage { harness: "claude_code".into(), windows: vec![UsageWindow { group: None, kind: "five_hour".into(), used: 0.3, resets_at: 9, limited: false }], read_at: 1 };
        rig.har.usage = Some(usage.clone());
        let (o, rx) = rig.start("q", TalkMode::Hold);
        o.handle(Input::Press);
        let mut ev = wait_for(&rx, is_state(State::Listening), T);
        o.handle(Input::Release);
        ev.extend(wait_for(&rx, is_state(State::Idle), T));
        let ev = non_level(ev);
        let u = ev.iter().position(|e| *e == Event::Usage(usage.clone())).expect("usage event");
        let a = ev.iter().position(|e| matches!(e, Event::Answer { .. })).unwrap();
        assert!(u < a);
    }

    #[test]
    fn usage_event_json() {
        let usage = Usage { harness: "claude_code".into(), windows: vec![UsageWindow { group: None, kind: "five_hour".into(), used: 0.5, resets_at: 9, limited: false }], read_at: 1 };
        assert_eq!(
            serde_json::to_value(Event::Usage(usage)).unwrap(),
            serde_json::json!({"kind":"usage","usage":{"harness":"claude_code","read_at":1,"windows":[{"kind":"five_hour","used":0.5,"resets_at":9,"limited":false}]}})
        );
    }

    #[test]
    fn silence_never_reaches_harness() {
        let mut rig = Rig::new();
        rig.lis = FakeListener::with(Recording { samples: vec![0.0; 96_000], spoke: false, stats: LevelStats { peak_raw: 0.3, ..Default::default() } });
        let (o, rx) = rig.start("hallucinated", TalkMode::Toggle);
        o.handle(Input::Press);
        let ev = wait_for(&rx, is_state(State::Idle), T);
        assert!(ev.contains(&Event::Error(UserError::NoSpeech)));
        assert!(rig.har.questions.lock().unwrap().is_empty());
    }

    #[test]
    fn mic_silent_detected() {
        let mut rig = Rig::new();
        rig.lis = FakeListener::with(Recording { samples: vec![0.0; 96_000], spoke: false, stats: LevelStats::default() });
        let (o, rx) = rig.start("x", TalkMode::Toggle);
        o.handle(Input::Press);
        let ev = wait_for(&rx, is_state(State::Idle), T);
        assert!(ev.contains(&Event::Error(UserError::MicSilent)));
        assert!(rig.har.questions.lock().unwrap().is_empty());
    }

    #[test]
    fn empty_transcript_never_reaches_harness() {
        let rig = Rig::new();
        let (o, rx) = rig.start("", TalkMode::Toggle);
        o.handle(Input::Press);
        let ev = wait_for(&rx, is_state(State::Idle), T);
        assert!(ev.contains(&Event::Error(UserError::NoSpeech)));
        assert!(rig.har.questions.lock().unwrap().is_empty());
    }

    #[test]
    fn press_while_thinking_is_busy() {
        let mut rig = Rig::new();
        rig.har.delay = Duration::from_millis(300);
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        let mut ev = wait_for(&rx, is_state(State::Thinking), T);
        for _ in 0..3 { o.handle(Input::Press); }
        ev.extend(wait_for(&rx, is_state(State::Idle), T));
        assert_eq!(rig.har.questions.lock().unwrap().len(), 1);
        assert!(ev.contains(&Event::Error(UserError::Busy)));
        assert_eq!(rig.lis.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn press_while_speaking_stops_speech() {
        let mut rig = Rig::new();
        rig.tts.long = true;
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Speaking), T);
        let t = Instant::now();
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Idle), T);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert!(*rig.tts.stopped.lock().unwrap());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.lis.calls.load(Ordering::SeqCst), 1);
        assert_eq!(o.state(), State::Idle);
    }

    #[test]
    fn harness_error_is_reported_and_recovers() {
        let rig = Rig::new();
        rig.har.results.lock().unwrap().extend([Err(HarnessError::NotSignedIn), Ok("fine".to_string())]);
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        let ev = wait_for(&rx, is_state(State::Idle), T);
        assert!(ev.contains(&Event::Error(UserError::NotSignedIn)));
        assert!(rig.tts.spoken.lock().unwrap()[0].contains("signed out"));
        o.handle(Input::Press);
        let ev = wait_for(&rx, is_state(State::Idle), T);
        assert!(ev.contains(&Event::Answer { question: "q".into(), answer: "fine".into() }));
    }

    #[test]
    fn ask_text_skips_recording() {
        let rig = Rig::new();
        let (o, rx) = rig.start("unused", TalkMode::Toggle);
        o.handle(Input::AskText("typed?".into()));
        wait_for(&rx, is_state(State::Idle), T);
        assert_eq!(rig.lis.calls.load(Ordering::SeqCst), 0);
        assert_eq!(*rig.har.questions.lock().unwrap(), vec!["typed?"]);
        assert_eq!(rig.cap.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn screenshot_taken_at_press_time() {
        let mut rig = Rig::new();
        rig.lis.delay = Duration::from_millis(200);
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Idle), T);
        assert_eq!(rig.cap.calls.load(Ordering::SeqCst), 1);
        let shot = rig.cap.at.lock().unwrap().unwrap();
        let heard = rig.lis.done_at.lock().unwrap().unwrap();
        assert!(shot < heard);
    }

    #[test]
    fn configure_harness_never_waits_for_a_question() {
        let mut rig = Rig::new();
        rig.har.delay = Duration::from_millis(500);
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Thinking), T);
        let t = Instant::now();
        o.configure_harness(|h| h.set_model("sonnet"));
        assert!(t.elapsed() < Duration::from_millis(100), "blocked {:?}", t.elapsed());
        wait_for(&rx, is_state(State::Idle), T);
        o.handle(Input::AskText("again".into()));
        wait_for(&rx, is_state(State::Idle), T);
        assert_eq!(*rig.har.models.lock().unwrap(), vec!["sonnet"]);
    }

    #[test]
    fn configure_harness_applies_now_when_idle() {
        let rig = Rig::new();
        let (o, _rx) = rig.start("q", TalkMode::Toggle);
        o.configure_harness(|h| h.set_model("opus"));
        assert_eq!(*rig.har.models.lock().unwrap(), vec!["opus"]);
    }

    #[test]
    fn empty_typed_question_sends_nothing() {
        let rig = Rig::new();
        let (o, _rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::AskText("   ".into()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(rig.cap.calls.load(Ordering::SeqCst), 0);
        assert_eq!(o.state(), State::Idle);
    }

    #[test]
    fn stop_while_listening_cancels() {
        let mut rig = Rig::new();
        rig.lis.wait_for_stop = true;
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Listening), T);
        o.handle(Input::Stop);
        wait_for(&rx, is_state(State::Idle), T);
        assert!(rig.har.questions.lock().unwrap().is_empty());
    }
    #[test]
    fn event_json_shapes() {
        use serde_json::json;
        assert_eq!(serde_json::to_value(Event::State(State::Listening)).unwrap(), json!({"kind":"state","state":"listening"}));
        assert_eq!(serde_json::to_value(Event::Heard("q".into())).unwrap(), json!({"kind":"heard","text":"q"}));
        assert_eq!(serde_json::to_value(Event::Answer { question: "q".into(), answer: "a".into() }).unwrap(), json!({"kind":"answer","question":"q","answer":"a"}));
        assert_eq!(serde_json::to_value(Event::Error(UserError::NotSignedIn)).unwrap(), json!({"kind":"error","error":{"code":"not_signed_in"}}));
        assert_eq!(serde_json::to_value(Event::Error(UserError::Other("x".into()))).unwrap(), json!({"kind":"error","error":{"code":"other","detail":"x"}}));
    }

    #[test]
    fn level_event_json() {
        assert_eq!(serde_json::to_value(Event::Level(0.5)).unwrap(), serde_json::json!({"kind":"level","level":0.5}));
    }

    #[test]
    fn toggle_press_within_300ms_is_ignored() {
        let mut rig = Rig::new();
        rig.lis.wait_for_stop = true;
        let (o, rx) = rig.start("q", TalkMode::Toggle);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Listening), T);
        std::thread::sleep(Duration::from_millis(50));
        o.handle(Input::Press); // a bounce: ignored
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(o.state(), State::Listening);
        std::thread::sleep(Duration::from_millis(250));
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Thinking), T);
    }

    #[test]
    fn hold_release_is_not_debounced() {
        let mut rig = Rig::new();
        rig.lis = FakeListener::with(Recording { samples: vec![], spoke: false, stats: LevelStats { peak_raw: 0.3, ..Default::default() } });
        rig.lis.wait_for_stop = true;
        let (o, rx) = rig.start("q", TalkMode::Hold);
        o.handle(Input::Press);
        wait_for(&rx, is_state(State::Listening), T);
        std::thread::sleep(Duration::from_millis(50));
        let t = Instant::now();
        o.handle(Input::Release);
        let ev = wait_for(&rx, |e| matches!(e, Event::Error(_)), T);
        assert!(ev.contains(&Event::Error(UserError::NoSpeech)));
        assert!(t.elapsed() < Duration::from_secs(1), "release took {:?}", t.elapsed());
    }
    #[test]
    fn tokens_event_follows_usage() {
        let mut rig = Rig::new();
        rig.har.tokens = Some(TokenCount { input: 1, output: 2 });
        let (o, rx) = rig.start("q", TalkMode::Hold);
        o.handle(Input::Press);
        let mut ev = wait_for(&rx, is_state(State::Listening), T);
        o.handle(Input::Release);
        ev.extend(wait_for(&rx, is_state(State::Idle), T));
        let ev = non_level(ev);
        let k = ev.iter().position(|e| *e == Event::Tokens(TokenCount { input: 1, output: 2 })).expect("tokens event");
        let a = ev.iter().position(|e| matches!(e, Event::Answer { .. })).unwrap();
        assert!(k < a);
        assert_eq!(serde_json::to_value(Event::Tokens(TokenCount { input: 1, output: 2 })).unwrap(), serde_json::json!({"kind":"tokens","tokens":{"input":1,"output":2}}));
    }

}
