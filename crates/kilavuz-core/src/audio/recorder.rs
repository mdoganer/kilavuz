//! Microphone recording with cpal: any device format in, 16 kHz mono blocks out,
//! ended by the Endpointer.

use super::endpoint::{Endpoint, EndpointConfig, Endpointer};
use super::filter::{downmix_and_resample, HighPass};
use super::vad::{EnergyDetector, SileroDetector, SpeechDetector};
use super::{LevelStats, Recording, StopFlag};
use crate::error::CoreError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const BLOCK: usize = 800; // 50 ms at 16 kHz

pub trait Listener: Send {
    fn record(&self, stop: &StopFlag, on_level: &dyn Fn(f32)) -> Result<Recording, CoreError>;
}

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

pub struct CpalRecorder {
    device: Option<String>,
    cfg: EndpointConfig,
    vad_model: Option<PathBuf>,
}

impl CpalRecorder {
    pub fn new(device: Option<String>, cfg: EndpointConfig, vad_model: Option<PathBuf>) -> Result<CpalRecorder, CoreError> {
        Ok(CpalRecorder { device, cfg, vad_model })
    }

    fn open_device(&self) -> Result<cpal::Device, CoreError> {
        let host = cpal::default_host();
        if let Some(want) = &self.device {
            if let Ok(mut devs) = host.input_devices() {
                if let Some(d) = devs.find(|d| d.description().map(|x| x.name() == want).unwrap_or(false)) {
                    return Ok(d);
                }
            }
        }
        host.default_input_device().ok_or_else(|| CoreError::Audio("no microphone found".into()))
    }

    fn detector(&self) -> Box<dyn SpeechDetector> {
        if let Some(m) = &self.vad_model {
            match SileroDetector::new(m) {
                Ok(d) => return Box::new(d),
                Err(e) => eprintln!("[kilavuz] VAD model unavailable ({e}); using energy detector"),
            }
        }
        Box::new(EnergyDetector::new())
    }

    fn record_once(&self, stop: &StopFlag, on_level: &dyn Fn(f32)) -> Result<Recording, CoreError> {
        let device = self.open_device()?;
        let supported = device.default_input_config().map_err(|e| CoreError::Audio(e.to_string()))?;
        let channels = supported.channels();
        let rate = supported.sample_rate();
        let (tx, rx) = mpsc::channel::<Vec<f32>>();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, supported.into(), tx),
            SampleFormat::I16 => build::<i16>(&device, supported.into(), tx),
            SampleFormat::I32 => build::<i32>(&device, supported.into(), tx),
            SampleFormat::U16 => build::<u16>(&device, supported.into(), tx),
            SampleFormat::U8 => build::<u8>(&device, supported.into(), tx),
            other => return Err(CoreError::Audio(format!("unsupported mic format {other:?}"))),
        }?;
        stream.play().map_err(|e| CoreError::Audio(e.to_string()))?;

        let mut hp = HighPass::new(100.0, 16_000);
        let mut detector = self.detector();
        let mut endpointer = Endpointer::new(self.cfg);
        let mut pending: Vec<f32> = Vec::new();
        let mut samples: Vec<f32> = Vec::new();
        let mut stats = LevelStats::default();
        let deadline = std::time::Instant::now() + Duration::from_secs_f32(self.cfg.max_s + 2.0);

        'outer: loop {
            if stop.is_stopped() || std::time::Instant::now() > deadline {
                break;
            }
            let chunk = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            stats.peak_raw = chunk.iter().fold(stats.peak_raw, |m, v| m.max(v.abs()));
            pending.extend(downmix_and_resample(&chunk, channels, rate));
            while pending.len() >= BLOCK {
                let mut block: Vec<f32> = pending.drain(..BLOCK).collect();
                hp.process(&mut block);
                let speech = detector.is_speech(&block);
                let (level, threshold) = detector.levels();
                stats.loudest = stats.loudest.max(level);
                stats.threshold = threshold;
                on_level(level);
                samples.extend_from_slice(&block);
                if let Endpoint::Done { .. } = endpointer.push(speech) {
                    break 'outer;
                }
            }
        }
        drop(stream);
        Ok(Recording { samples, spoke: endpointer.spoke(), stats })
    }
}

impl Listener for CpalRecorder {
    fn record(&self, stop: &StopFlag, on_level: &dyn Fn(f32)) -> Result<Recording, CoreError> {
        let rec = self.record_once(stop, on_level)?;
        if !rec.samples.is_empty() && rec.stats.peak_raw == 0.0 && !stop.is_stopped() {
            // Exact digital silence = dead audio connection (e.g. mic was muted when opened).
            return self.record_once(stop, on_level);
        }
        Ok(rec)
    }
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, tx: mpsc::Sender<Vec<f32>>) -> Result<cpal::Stream, CoreError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                let _ = tx.send(data.iter().map(|s| s.to_sample::<f32>()).collect());
            },
            |e| eprintln!("[kilavuz] mic stream error: {e}"),
            None,
        )
        .map_err(|e| CoreError::Audio(e.to_string()))
}
