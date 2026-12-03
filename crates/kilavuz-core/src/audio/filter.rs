//! DC/rumble removal and format conversion to 16 kHz mono.

/// Two cascaded one-pole DC blockers. Removes DC offset and low rumble (some laptop
/// digital mics output a large DC offset that drowns speech detection).
pub struct HighPass {
    r: f32,
    state: [(f32, f32); 2], // (previous input, previous output) per stage
}

impl HighPass {
    pub fn new(cutoff_hz: f32, rate: u32) -> HighPass {
        let r = (-2.0 * std::f32::consts::PI * cutoff_hz / rate as f32).exp();
        HighPass { r, state: [(0.0, 0.0); 2] }
    }

    pub fn process(&mut self, block: &mut [f32]) {
        for (px, py) in self.state.iter_mut() {
            for v in block.iter_mut() {
                let y = *v - *px + self.r * *py;
                *px = *v;
                *py = y;
                *v = y;
            }
        }
    }
}

pub const TARGET_RATE: u32 = 16_000;

/// Interleaved samples at any rate/channel count -> 16 kHz mono (linear interpolation).
pub fn downmix_and_resample(interleaved: &[f32], channels: u16, rate: u32) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    let mono: Vec<f32> = interleaved
        .chunks_exact(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    if rate == TARGET_RATE || mono.is_empty() {
        return mono;
    }
    let out_len = (mono.len() as u64 * TARGET_RATE as u64 / rate as u64) as usize;
    let step = rate as f64 / TARGET_RATE as f64;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = mono[j.min(mono.len() - 1)];
            let b = mono[(j + 1).min(mono.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn highpass_removes_dc_offset() {
        let mut hp = HighPass::new(100.0, 16_000);
        let mut x = vec![-0.25f32; 16_000];
        hp.process(&mut x);
        let tail = &x[8_000..];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!(mean.abs() < 0.001, "mean {mean}");
    }

    #[test]
    fn highpass_keeps_speech_band() {
        let mut hp = HighPass::new(100.0, 16_000);
        let mut x: Vec<f32> = (0..16_000).map(|i| (i as f32 * 2.0 * PI * 1000.0 / 16_000.0).sin()).collect();
        hp.process(&mut x);
        assert!(x[8_000..].iter().cloned().fold(0.0, f32::max) > 0.9);
    }

    #[test]
    fn highpass_state_carries_across_blocks() {
        let mut a = HighPass::new(100.0, 16_000);
        let mut b = HighPass::new(100.0, 16_000);
        let sig: Vec<f32> = (0..1600).map(|i| (i as f32 * 0.3).sin() - 0.2).collect();
        let mut whole = sig.clone();
        a.process(&mut whole);
        let mut parts = sig.clone();
        for chunk in parts.chunks_mut(800) { b.process(chunk); }
        assert!(whole.iter().zip(&parts).all(|(x, y)| (x - y).abs() < 1e-6));
    }

    #[test]
    fn downmix_and_resample_stereo_48k() {
        let input = vec![0.5f32; 48_000 * 2];
        let out = downmix_and_resample(&input, 2, 48_000);
        assert_eq!(out.len(), 16_000);
        assert!((out[100] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn downmix_and_resample_mono_44k1() {
        assert_eq!(downmix_and_resample(&vec![0.0; 44_100], 1, 44_100).len(), 16_000);
    }

    #[test]
    fn downmix_averages_channels() {
        let input = [1.0f32, 0.0].repeat(16_000); // L=1, R=0 at 16 kHz
        let out = downmix_and_resample(&input, 2, 16_000);
        assert!((out[10] - 0.5).abs() < 1e-6);
    }
}
