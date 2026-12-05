//! OpenCode against the real `opencode` (online). Run with `--ignored`; `OPENCODE_TEST_MODEL`
//! picks another model (free models share a usage limit).
use kilavuz_core::harness::opencode::{list_models, OpenCode, DEFAULT_MODEL};
use kilavuz_core::harness::Harness;
use std::time::{Duration, Instant};

/// A 64×64 solid red JPEG.
fn red_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(64, 64, image::Rgb([220, 20, 20]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[test]
#[ignore = "needs opencode and network"]
fn real_opencode_sees_the_screenshot_and_follows_up() {
    let model = std::env::var("OPENCODE_TEST_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
    assert!(list_models().iter().any(|m| m.id == model), "{model} is not offered");
    let mut h = OpenCode::new(None, model, 4, Duration::from_secs(90), Default::default());
    assert_eq!(h.status().signed_in, Some(true));
    let t = Instant::now();
    let a = h.ask(&red_jpeg(), "What single colour fills this screenshot? One word.").unwrap();
    eprintln!("first: {:.1}s {a:?}", t.elapsed().as_secs_f32());
    assert!(a.to_lowercase().contains("red"), "{a}");
    let t = Instant::now();
    let b = h.ask(&red_jpeg(), "What colour did I ask you about in my previous question? One word.").unwrap();
    eprintln!("follow-up: {:.1}s {b:?}", t.elapsed().as_secs_f32());
    assert!(b.to_lowercase().contains("red"), "{b}");
}
