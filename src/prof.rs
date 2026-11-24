//! POC bench switch: per-part frame timings.

use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local! {
    static PARTS: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
}

pub fn add(name: &'static str, since: Instant) {
    let d = since.elapsed();
    PARTS.with(|p| {
        let mut p = p.borrow_mut();
        match p.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) => *t += d,
            None => p.push((name, d)),
        }
    });
}

pub fn report(frames: u32, frame_times: &[f64]) {
    let avg = frame_times.iter().sum::<f64>() / frame_times.len() as f64;
    let worst = frame_times.iter().cloned().fold(0.0, f64::max);
    eprintln!(
        "frames {} avg {:.2} ms worst {:.2} ms ({:.0} fps)",
        frame_times.len(),
        avg,
        worst,
        1000.0 / avg
    );
    PARTS.with(|p| {
        for (n, t) in p.borrow().iter() {
            eprintln!(
                "  {n:<14} {:.3} ms/frame",
                t.as_secs_f64() * 1000.0 / frames as f64
            );
        }
    });
}

pub fn reset() {
    PARTS.with(|p| p.borrow_mut().clear());
}
