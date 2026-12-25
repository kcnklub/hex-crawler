//! Where everything on the Precipice screen goes, and what a click there means. Pure, like
//! menu.rs: render.rs draws from these rects and main.rs feeds clicks in, so they agree.

use macroquad::math::{Rect, Vec2, vec2};

use crate::menu::scale;
use crate::roster::PARTY_SIZE;

/// The Precipice screen, centred on a 1280x800 design.
pub struct PrecipiceLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub subtitle: Vec2,
    /// One card per explorer, in party order.
    pub visitors: [Rect; PARTY_SIZE],
    pub begin: Rect,
    /// Left end of the hint's baseline, beside the begin button.
    pub hint: Vec2,
}

impl PrecipiceLayout {
    pub fn new(screen: Vec2) -> PrecipiceLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 560.0 * s;
        let top = screen.y / 2.0 - 380.0 * s;
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(left + x * s, top + y * s, w * s, h * s);
        PrecipiceLayout {
            scale: s,
            title: vec2(left, top + 150.0 * s),
            subtitle: vec2(left, top + 180.0 * s),
            visitors: std::array::from_fn(|i| rect(i as f32 * 283.0, 210.0, 271.0, 220.0)),
            begin: rect(860.0, 460.0, 260.0, 54.0),
            hint: vec2(left, top + 493.0 * s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_on_screen_and_nothing_overlaps_at_every_size() {
        for (w, h) in [
            (1280.0, 800.0),
            (1920.0, 1000.0),
            (1000.0, 700.0),
            (800.0, 600.0),
            (700.0, 500.0),
            (2560.0, 1440.0),
        ] {
            let layout = PrecipiceLayout::new(vec2(w, h));
            let rects: Vec<Rect> = (layout.visitors.into_iter())
                .chain([layout.begin])
                .collect();
            let screen = Rect::new(0.0, 0.0, w, h);
            for (i, r) in rects.iter().enumerate() {
                assert!(screen.contains(r.point()), "{w}x{h}: {r:?}");
                assert!(r.right() <= w && r.bottom() <= h, "{w}x{h}: {r:?}");
                assert!(rects[..i].iter().all(|o| !o.overlaps(r)), "{w}x{h}: {r:?}");
            }
        }
    }
}
