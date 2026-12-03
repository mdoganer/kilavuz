//! Speaker output: play a mono buffer at any rate, and short cue beeps.

use super::StopFlag;
use crate::error::CoreError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beep {
    Start,
    End,
    Busy,
    Error,
}

/// Linear resample of mono audio between any two rates.
pub fn resample_mono(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let out_len = (x.len() as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos as usize;
            let f = (pos - j as f64) as f32;
            let a = x[j.min(x.len() - 1)];
            let b = x[(j + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// Blocks until the buffer has played or `stop` is set.
pub fn play(samples: &[f32], rate: u32, stop: &StopFlag) -> Result<(), CoreError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| CoreError::Audio("no speaker found".into()))?;
    let supported = device.default_output_config().map_err(|e| CoreError::Audio(e.to_string()))?;
    let out_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let data: Arc<Vec<f32>> = Arc::new(resample_mono(samples, rate, out_rate));
    let pos = Arc::new(AtomicUsize::new(0));
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, supported.into(), data.clone(), pos.clone(), channels),
        SampleFormat::I16 => build::<i16>(&device, supported.into(), data.clone(), pos.clone(), channels),
        SampleFormat::I32 => build::<i32>(&device, supported.into(), data.clone(), pos.clone(), channels),
        SampleFormat::U16 => build::<u16>(&device, supported.into(), data.clone(), pos.clone(), channels),
        other => return Err(CoreError::Audio(format!("unsupported speaker format {other:?}"))),
    }?;
    stream.play().map_err(|e| CoreError::Audio(e.to_string()))?;
    while pos.load(Ordering::SeqCst) < data.len() && !stop.is_stopped() {
        std::thread::sleep(Duration::from_millis(20));
    }
    // Let the device drain its last buffer.
    if !stop.is_stopped() {
        std::thread::sleep(Duration::from_millis(80));
    }
    Ok(())
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    data: Arc<Vec<f32>>,
    pos: Arc<AtomicUsize>,
    channels: usize,
) -> Result<cpal::Stream, CoreError>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream::<T, _, _>(
            config,
            move |out: &mut [T], _| {
                for frame in out.chunks_mut(channels) {
                    let i = pos.fetch_add(1, Ordering::SeqCst);
                    let v = data.get(i).copied().unwrap_or(0.0);
                    for s in frame.iter_mut() {
                        *s = v.to_sample::<T>();
                    }
                }
            },
            |e| eprintln!("[kilavuz] speaker stream error: {e}"),
            None,
        )
        .map_err(|e| CoreError::Audio(e.to_string()))
}

pub fn beep_samples(kind: Beep) -> Vec<f32> {
    let (freq, ms) = match kind {
        Beep::Start => (880.0, 90),
        Beep::End => (660.0, 90),
        Beep::Busy => (440.0, 90),
        Beep::Error => (330.0, 250),
    };
    let rate = 22_050.0;
    let n = (rate * ms as f32 / 1000.0) as usize;
    let fade = (rate * 0.005) as usize;
    (0..n)
        .map(|i| {
            let env = (i.min(n - 1 - i) as f32 / fade as f32).min(1.0);
            0.25 * env * (2.0 * std::f32::consts::PI * freq * i as f32 / rate).sin()
        })
        .collect()
}

/// Plays a short cue. Failures are ignored: a missing beep must never break a question.
pub fn beep(kind: Beep) {
    let _ = play(&beep_samples(kind), 22_050, &StopFlag::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beep_lengths_and_fades() {
        let s = beep_samples(Beep::Start);
        assert_eq!(s.len(), 1984);
        assert!(s[0].abs() < 1e-6 && s[s.len() - 1].abs() < 0.01);
        assert_eq!(beep_samples(Beep::Error).len(), 5512);
    }

    #[test]
    fn resample_mono_lengths() {
        assert_eq!(resample_mono(&vec![0.0; 22_050], 22_050, 48_000).len(), 48_000);
        assert_eq!(resample_mono(&vec![0.0; 100], 16_000, 16_000).len(), 100);
    }
}
