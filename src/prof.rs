//! POC bench switch: per-part frame timings and cover geometry counters.

use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local! {
    static PARTS: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
    static COUNTS: RefCell<[u64; 3]> = const { RefCell::new([0; 3]) };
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

/// Draw calls, vertices, triangles.
pub fn count(verts: usize, indices: usize) {
    COUNTS.with(|c| {
        let mut c = c.borrow_mut();
        c[0] += 1;
        c[1] += verts as u64;
        c[2] += indices as u64 / 3;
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
    COUNTS.with(|c| {
        let c = c.borrow();
        let f = frames as u64;
        eprintln!(
            "  cover per frame: {} draw_mesh, {} verts, {} tris",
            c[0] / f,
            c[1] / f,
            c[2] / f
        );
    });
}

pub fn reset() {
    PARTS.with(|p| p.borrow_mut().clear());
    COUNTS.with(|c| *c.borrow_mut() = [0; 3]);
}
