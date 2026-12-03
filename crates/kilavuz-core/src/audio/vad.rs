//! Is this 50 ms block speech? Energy threshold (fallback) or Silero (sherpa-onnx).

use crate::error::CoreError;
use std::path::Path;

pub trait SpeechDetector: Send {
    /// One 50 ms block of 16 kHz mono, already high-passed.
    fn is_speech(&mut self, block_16k: &[f32]) -> bool;
    /// Loudness of the last block and the current threshold, for diagnostics.
    fn levels(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
}

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// The prototype's detector: skip 2 blocks (filter settling), learn noise from the next 6,
/// then speech = louder than max(median noise x 3, 0.01).
pub struct EnergyDetector {
    n: u32,
    noise: Vec<f32>,
    threshold: f32,
    last: f32,
}

impl EnergyDetector {
    pub fn new() -> EnergyDetector {
        EnergyDetector { n: 0, noise: Vec::new(), threshold: 0.01, last: 0.0 }
    }
}

impl Default for EnergyDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechDetector for EnergyDetector {
    fn is_speech(&mut self, block: &[f32]) -> bool {
        self.n += 1;
        self.last = rms(block);
        if self.n <= 2 {
            return false;
        }
        if self.n <= 8 {
            self.noise.push(self.last);
            let mut sorted = self.noise.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            self.threshold = (sorted[sorted.len() / 2] * 3.0).max(0.01);
            return false;
        }
        self.last > self.threshold
    }

    fn levels(&self) -> (f32, f32) {
        (self.last, self.threshold)
    }
}

const SILERO_WINDOW: usize = 512;

/// Silero VAD through sherpa-onnx. Buffers partial 512-sample windows between calls.
pub struct SileroDetector {
    vad: sherpa_onnx::VoiceActivityDetector,
    pending: Vec<f32>,
    speaking: bool,
    last: f32,
}

// The sherpa-onnx handle is only used from one thread at a time.
unsafe impl Send for SileroDetector {}

impl SileroDetector {
    pub fn new(model: &Path) -> Result<SileroDetector, CoreError> {
        let mut c = sherpa_onnx::VadModelConfig::default();
        c.silero_vad.model = Some(model.to_string_lossy().into_owned());
        c.silero_vad.threshold = 0.5;
        c.silero_vad.min_silence_duration = 0.25;
        c.silero_vad.min_speech_duration = 0.25;
        c.silero_vad.window_size = SILERO_WINDOW as i32;
        c.silero_vad.max_speech_duration = 30.0;
        c.sample_rate = 16_000;
        c.num_threads = 1;
        let vad = sherpa_onnx::VoiceActivityDetector::create(&c, 30.0)
            .ok_or_else(|| CoreError::Audio(format!("could not load VAD model {}", model.display())))?;
        Ok(SileroDetector { vad, pending: Vec::new(), speaking: false, last: 0.0 })
    }
}

impl SpeechDetector for SileroDetector {
    fn is_speech(&mut self, block: &[f32]) -> bool {
        self.last = rms(block);
        self.pending.extend_from_slice(block);
        while self.pending.len() >= SILERO_WINDOW {
            let w: Vec<f32> = self.pending.drain(..SILERO_WINDOW).collect();
            self.vad.accept_waveform(&w);
            self.speaking = self.vad.detected();
            while !self.vad.is_empty() {
                self.vad.pop(); // we only need the live flag, not the segments
            }
        }
        self.speaking
    }

    fn levels(&self) -> (f32, f32) {
        (self.last, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_detector_ignores_steady_noise() {
        let mut d = EnergyDetector::new();
        let noise: Vec<f32> = (0..800).map(|i| 0.01 * ((i * 7919 % 100) as f32 / 50.0 - 1.0)).collect();
        let speech: Vec<f32> = noise.iter().enumerate().map(|(i, n)| n + 0.3 * (i as f32 * 0.4).sin()).collect();
        for _ in 0..8 { d.is_speech(&noise); }
        assert!(!d.is_speech(&noise));
        assert!(d.is_speech(&speech));
    }

    #[test]
    fn energy_detector_learning_blocks_are_not_speech() {
        let mut d = EnergyDetector::new();
        let loud = vec![0.5f32; 800];
        for _ in 0..8 { assert!(!d.is_speech(&loud)); }
    }
}
