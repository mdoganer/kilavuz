//! Models that are dropped when idle and loaded again when needed.
//!
//! A player may go many minutes without a question, while the speech models hold a lot of
//! memory once they have run: Whisper "small" about 740 MB, each Piper voice about 120 MB.
//! Loading again takes about a second, which `prepare` starts ahead of time (the hotkey press for
//! Whisper, the question's language for a voice) so the player rarely waits for it.

use crate::error::CoreError;
use crate::orchestrator::Stt;
use crate::settings::{LanguagePref, WhisperSize};
use crate::stt::Transcriber;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// How long a model stays loaded after it was last used.
pub const IDLE_UNLOAD: Duration = Duration::from_secs(2 * 60);
/// How often the idle time is checked.
pub const CHECK_EVERY: Duration = Duration::from_secs(30);

pub type Loader<T> = Box<dyn Fn() -> Result<Arc<T>, CoreError> + Send + Sync>;

struct Slot<T: ?Sized> {
    model: Option<Arc<T>>,
    last_used: Instant,
}

struct Shared<T: ?Sized> {
    load: Loader<T>,
    /// Held while loading, so a user waits for a load `prepare` started.
    slot: Mutex<Slot<T>>,
}

impl<T: ?Sized> Shared<T> {
    fn lock(&self) -> std::sync::MutexGuard<'_, Slot<T>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self) -> Result<Arc<T>, CoreError> {
        let mut slot = self.lock();
        slot.last_used = Instant::now();
        if let Some(m) = &slot.model {
            return Ok(m.clone());
        }
        let m = (self.load)()?;
        slot.model = Some(m.clone());
        slot.last_used = Instant::now();
        Ok(m)
    }

    /// Drops the model if unused for `idle`. True if it was dropped.
    fn unload_if_idle(&self, idle: Duration) -> bool {
        let model = {
            let mut slot = self.lock();
            if slot.model.is_none() || slot.last_used.elapsed() < idle {
                return false;
            }
            slot.model.take()
        };
        // A use still running keeps its own Arc; the memory goes when it ends.
        drop(model);
        return_free_memory();
        true
    }
}

/// Hands memory freed by a model back to the OS (glibc keeps some freed heap otherwise).
fn return_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: malloc_trim only releases free memory; it has no preconditions.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// A model of type `T`, loaded by `load` when needed and dropped after `idle` without use.
pub struct OnDemand<T: ?Sized> {
    shared: Arc<Shared<T>>,
}

impl<T: ?Sized + Send + Sync + 'static> OnDemand<T> {
    /// Loads the model now (so a missing or broken model is reported at once), then drops it
    /// after `idle` without use, checking every `check`.
    pub fn new(load: Loader<T>, idle: Duration, check: Duration) -> Result<OnDemand<T>, CoreError> {
        let first = load()?;
        let shared = Arc::new(Shared { load, slot: Mutex::new(Slot { model: Some(first), last_used: Instant::now() }) });
        let weak: Weak<Shared<T>> = Arc::downgrade(&shared);
        std::thread::Builder::new()
            .name("model-unload".into())
            .spawn(move || loop {
                std::thread::sleep(check);
                // Ends with the OnDemand.
                let Some(shared) = weak.upgrade() else { return };
                shared.unload_if_idle(idle);
            })
            .map_err(CoreError::Io)?;
        Ok(OnDemand { shared })
    }

    /// The model, loading it (and waiting) if it was dropped.
    pub fn get(&self) -> Result<Arc<T>, CoreError> {
        self.shared.get()
    }

    /// Counts as a use now: call when a long use ends, so the idle time starts from there.
    pub fn touch(&self) {
        self.shared.lock().last_used = Instant::now();
    }

    /// Starts loading the model in the background if it was dropped; never blocks.
    pub fn prepare(&self, what: &'static str) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            if let Err(e) = shared.get() {
                eprintln!("kilavuz: could not load {what}: {e}");
            }
        });
    }

    /// Whether the model is in memory now.
    pub fn loaded(&self) -> bool {
        self.shared.lock().model.is_some()
    }
}

/// Speech recognition that is dropped when idle; `prepare` reloads it on the hotkey press.
pub struct OnDemandStt(OnDemand<dyn Stt>);

impl OnDemandStt {
    pub fn new(load: Loader<dyn Stt>, idle: Duration, check: Duration) -> Result<OnDemandStt, CoreError> {
        OnDemand::new(load, idle, check).map(OnDemandStt)
    }

    /// Whisper from `model_dir`, dropped after `IDLE_UNLOAD` without a question.
    pub fn whisper(model_dir: &Path, size: WhisperSize, language: LanguagePref) -> Result<OnDemandStt, CoreError> {
        let dir = model_dir.to_path_buf();
        let load: Loader<dyn Stt> = Box::new(move || Ok(Arc::new(Transcriber::new(&dir, size, language)?) as Arc<dyn Stt>));
        OnDemandStt::new(load, IDLE_UNLOAD, CHECK_EVERY)
    }

    pub fn loaded(&self) -> bool {
        self.0.loaded()
    }
}

impl Stt for OnDemandStt {
    fn transcribe(&self, samples: &[f32]) -> Result<String, CoreError> {
        let model = self.0.get()?;
        let text = model.transcribe(samples);
        self.0.touch();
        text
    }

    fn prepare(&self) {
        self.0.prepare("speech recognition");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Echo;
    impl Stt for Echo {
        fn transcribe(&self, _: &[f32]) -> Result<String, CoreError> {
            Ok("heard".into())
        }
    }

    fn counting(loads: Arc<AtomicUsize>, delay: Duration) -> Loader<dyn Stt> {
        Box::new(move || {
            std::thread::sleep(delay);
            loads.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(Echo) as Arc<dyn Stt>)
        })
    }

    fn wait_until(f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(3), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loads_at_once_unloads_when_idle_and_reloads_on_use() {
        let loads = Arc::new(AtomicUsize::new(0));
        let stt = OnDemandStt::new(counting(loads.clone(), Duration::ZERO), Duration::from_millis(50), Duration::from_millis(10)).unwrap();
        assert!(stt.loaded());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        wait_until(|| !stt.loaded());
        assert_eq!(stt.transcribe(&[]).unwrap(), "heard");
        assert!(stt.loaded());
        assert_eq!(loads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn use_keeps_it_loaded() {
        let loads = Arc::new(AtomicUsize::new(0));
        let stt = OnDemandStt::new(counting(loads.clone(), Duration::ZERO), Duration::from_millis(150), Duration::from_millis(10)).unwrap();
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(30));
            stt.transcribe(&[]).unwrap();
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn prepare_loads_in_the_background_and_transcribe_waits_for_it() {
        let loads = Arc::new(AtomicUsize::new(0));
        let stt = OnDemandStt::new(counting(loads.clone(), Duration::from_millis(100)), Duration::from_millis(1), Duration::from_millis(5)).unwrap();
        wait_until(|| !stt.loaded());
        let t = Instant::now();
        stt.prepare();
        assert!(t.elapsed() < Duration::from_millis(50), "prepare must not block");
        std::thread::sleep(Duration::from_millis(20)); // the load is under way
        assert_eq!(stt.transcribe(&[]).unwrap(), "heard");
        assert_eq!(loads.load(Ordering::SeqCst), 2, "one load, shared by prepare and transcribe");
    }

    #[test]
    fn a_failed_first_load_is_an_error() {
        let fail: Loader<dyn Stt> = Box::new(|| Err(CoreError::Stt("missing model".into())));
        assert!(OnDemandStt::new(fail, IDLE_UNLOAD, Duration::from_secs(1)).is_err());
    }

    #[test]
    fn works_for_any_model_type() {
        let loads = Arc::new(AtomicUsize::new(0));
        let l = loads.clone();
        let m: OnDemand<String> = OnDemand::new(
            Box::new(move || {
                l.fetch_add(1, Ordering::SeqCst);
                Ok(Arc::new("voice".to_string()))
            }),
            Duration::from_millis(30),
            Duration::from_millis(5),
        )
        .unwrap();
        assert_eq!(*m.get().unwrap(), "voice");
        wait_until(|| !m.loaded());
        m.prepare("test model");
        wait_until(|| m.loaded());
        assert_eq!(loads.load(Ordering::SeqCst), 2);
    }
}
