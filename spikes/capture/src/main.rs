// Throwaway spike: list monitors, capture the primary/first one, time it.
use std::time::Instant;
fn main() {
    let t = Instant::now();
    let mons = xcap::Monitor::all().expect("monitors");
    for m in &mons {
        println!("monitor {:?} {}x{} at {},{} primary={:?}", m.name(), m.width().unwrap_or(0), m.height().unwrap_or(0), m.x().unwrap_or(0), m.y().unwrap_or(0), m.is_primary());
    }
    let m = mons.iter().find(|m| m.is_primary().unwrap_or(false)).or(mons.first()).expect("none");
    let t2 = Instant::now();
    let img = m.capture_image().expect("capture");
    println!("captured {}x{} in {:?} (list {:?})", img.width(), img.height(), t2.elapsed(), t2 - t);
    let t3 = Instant::now();
    let img = m.capture_image().expect("capture2");
    println!("second capture {}x{} in {:?}", img.width(), img.height(), t3.elapsed());
    println!("from_point(100,100): {:?}", xcap::Monitor::from_point(100, 100).map(|m| m.name().ok()));
}
