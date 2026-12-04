//! Fake core parts for app tests (copied in spirit from core's orchestrator tests).
use kilavuz_core::audio::{LevelStats, Listener, Recording, StopFlag};
use kilavuz_core::capture::Capturer;
use kilavuz_core::error::CoreError;
use kilavuz_core::harness::{Harness, HarnessError, HarnessStatus, ModelChoice};
use kilavuz_core::orchestrator::{Parts, Stt};
use kilavuz_core::prompt::PromptContext;
use kilavuz_core::settings::Settings;
use kilavuz_core::tts::Tts;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct FakeCapturer;
impl Capturer for FakeCapturer {
    fn screenshot(&self) -> Result<Vec<u8>, CoreError> {
        Ok(vec![0xFF, 0xD8])
    }
}

struct FakeListener;
impl Listener for FakeListener {
    fn record(&self, _: &StopFlag, _: &dyn Fn(f32)) -> Result<Recording, CoreError> {
        Ok(Recording { samples: vec![0.1; 1600], spoke: true, stats: LevelStats { peak_raw: 0.5, ..Default::default() } })
    }
}

struct FakeStt;
impl Stt for FakeStt {
    fn transcribe(&self, _: &[f32]) -> Result<String, CoreError> {
        Ok("q".into())
    }
}

struct FakeHarness {
    delay: Duration,
    models: Arc<Mutex<Vec<String>>>,
}
impl Harness for FakeHarness {
    fn status(&self) -> HarnessStatus {
        HarnessStatus::default()
    }
    fn models(&self) -> Vec<ModelChoice> {
        vec![]
    }
    fn set_context(&mut self, _: PromptContext) {}
    fn set_model(&mut self, m: &str) {
        self.models.lock().unwrap().push(m.to_string());
    }
    fn ask(&mut self, _: &[u8], q: &str) -> Result<String, HarnessError> {
        std::thread::sleep(self.delay);
        Ok(format!("answer to {q}"))
    }
    fn reset(&mut self) {}
    fn shutdown(&mut self) {}
}

struct FakeTts;
impl Tts for FakeTts {
    fn speak(&self, _: &str, _: &StopFlag) -> Result<(), CoreError> {
        Ok(())
    }
}

#[derive(Clone)]
pub struct Fakes {
    pub built: Arc<AtomicUsize>,
    pub models: Arc<Mutex<Vec<String>>>,
    delay: Duration,
}

impl Fakes {
    pub fn new(harness_delay: Duration) -> Fakes {
        Fakes { built: Default::default(), models: Default::default(), delay: harness_delay }
    }

    pub fn factory(&self) -> crate::state::PartsFactory {
        let f = self.clone();
        Box::new(move |_: &Settings| {
            f.built.fetch_add(1, Ordering::SeqCst);
            Ok(Parts {
                capturer: Box::new(FakeCapturer),
                listener: Box::new(FakeListener),
                stt: Arc::new(FakeStt),
                harness: Box::new(FakeHarness { delay: f.delay, models: f.models.clone() }),
                tts: Arc::new(FakeTts),
                beeps: false,
            })
        })
    }
}
