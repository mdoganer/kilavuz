//! Microphone in, speaker out, and the logic that decides when you've finished talking.
pub mod endpoint;
pub mod filter;
pub mod player;
pub mod recorder;
pub mod vad;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A shared "stop now" switch for recording and playback.
#[derive(Clone, Default)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    pub fn new() -> StopFlag {
        StopFlag::default()
    }
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LevelStats {
    pub noise: f32,
    pub threshold: f32,
    pub loudest: f32,
    /// Largest absolute raw sample before filtering. 0.0 means the mic sent digital silence.
    pub peak_raw: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Recording {
    /// 16 kHz mono, high-passed.
    pub samples: Vec<f32>,
    pub spoke: bool,
    pub stats: LevelStats,
}

pub use endpoint::{Endpoint, EndpointConfig, Endpointer};
pub use player::{beep, play, Beep};
pub use recorder::{list_input_devices, CpalRecorder, Listener};
