//! Screenshots through the OS / compositor (xcap). Kept in memory, never written to disk.

use crate::error::CoreError;
use crate::settings::CaptureMode;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::RgbaImage;

const JPEG_QUALITY: u8 = 80;

pub trait Capturer: Send {
    /// JPEG bytes of the chosen screen, longest side at most `max_side`.
    fn screenshot(&self) -> Result<Vec<u8>, CoreError>;
}

/// Shrinks to fit `max_side` (never enlarges) and encodes as JPEG quality 80.
pub fn encode_jpeg(img: &RgbaImage, max_side: u32) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let longest = w.max(h);
    let rgb = if longest > max_side {
        let scale = max_side as f64 / longest as f64;
        let (nw, nh) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
        image::DynamicImage::ImageRgba8(image::imageops::resize(img, nw, nh, FilterType::Triangle)).to_rgb8()
    } else {
        image::DynamicImage::ImageRgba8(img.clone()).to_rgb8()
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&rgb)
        .expect("JPEG encoding into memory cannot fail");
    out
}

pub struct ScreenCapturer {
    mode: CaptureMode,
    max_side: u32,
}

impl ScreenCapturer {
    pub fn new(mode: CaptureMode, max_side: u32) -> ScreenCapturer {
        ScreenCapturer { mode, max_side }
    }
}

/// Cursor position where the OS exposes it (Windows). Wayland does not; X11 is left to the
/// primary-monitor fallback.
fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(windows)]
    unsafe {
        let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        if windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) != 0 {
            return Some((p.x, p.y));
        }
    }
    None
}

fn pick_monitor(mode: CaptureMode) -> Result<xcap::Monitor, CoreError> {
    if mode == CaptureMode::CursorMonitor {
        if let Some((x, y)) = cursor_position() {
            if let Ok(m) = xcap::Monitor::from_point(x, y) {
                return Ok(m);
            }
        }
    }
    let all = xcap::Monitor::all().map_err(|e| CoreError::Capture(e.to_string()))?;
    let primary = all.iter().position(|m| m.is_primary().unwrap_or(false)).unwrap_or(0);
    all.into_iter().nth(primary).ok_or_else(|| CoreError::Capture("no screen found".into()))
}

impl Capturer for ScreenCapturer {
    fn screenshot(&self) -> Result<Vec<u8>, CoreError> {
        let monitor = pick_monitor(self.mode)?;
        let img = monitor.capture_image().map_err(|e| CoreError::Capture(e.to_string()))?;
        Ok(encode_jpeg(&img, self.max_side))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn encode_jpeg_downscales_longest_side() {
        let img = RgbaImage::from_pixel(2560, 1440, Rgba([10, 20, 30, 255]));
        let jpg = encode_jpeg(&img, 1280);
        let back = image::load_from_memory(&jpg).unwrap();
        assert_eq!((back.width(), back.height()), (1280, 720));
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn encode_jpeg_never_upscales() {
        let jpg = encode_jpeg(&RgbaImage::new(800, 600), 1280);
        assert_eq!(image::load_from_memory(&jpg).unwrap().width(), 800);
    }

    #[test]
    fn encode_jpeg_portrait() {
        let jpg = encode_jpeg(&RgbaImage::new(1440, 2560), 1280);
        let back = image::load_from_memory(&jpg).unwrap();
        assert_eq!((back.width(), back.height()), (720, 1280));
    }
}
