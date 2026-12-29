//! Where everything on the Precipice screen goes, and what a click there means. Pure, like
//! menu.rs: render.rs draws from these rects and main.rs feeds clicks in, so they agree.

use macroquad::math::{Rect, Vec2, vec2};

use crate::menu::scale;
use crate::roster::PARTY_SIZE;

/// The Precipice screen. A window centres a 1280x800 design; a phone fills its screen.
pub struct PrecipiceLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub subtitle: Vec2,
    /// One card per explorer, in party order.
    pub visitors: [Rect; PARTY_SIZE],
    pub begin: Rect,
    /// Left end of the hint's baseline, beside the begin button. `None` on a phone, which has no
    /// keys to hint at.
    pub hint: Option<Vec2>,
    pub is_phone: bool,
    pub sizes: Sizes,
}

/// How big the words and pictures are, in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub title: f32,
    /// From a card's edge to what is on it.
    pub inset: f32,
    pub portrait: f32,
    pub name: f32,
    pub archeotech: f32,
    pub text: f32,
}

/// Text smaller than this is hard to read at arm's length.
const MIN_PHONE_TEXT: f32 = 11.0;

impl PrecipiceLayout {
    /// `is_phone` as `HudLayout::is_phone` says.
    pub fn new(screen: Vec2, is_phone: bool) -> PrecipiceLayout {
        match is_phone {
            true => PrecipiceLayout::phone(screen),
            false => PrecipiceLayout::window(screen),
        }
    }

    fn window(screen: Vec2) -> PrecipiceLayout {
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
            hint: Some(vec2(left, top + 493.0 * s)),
            is_phone: false,
            sizes: Sizes {
                title: 42.0 * s,
                inset: 12.0 * s,
                portrait: 104.0 * s,
                name: 17.0 * s,
                archeotech: 34.0 * s,
                text: 15.0 * s,
            },
        }
    }

    /// Upright, the explorers are two to a row. Sideways they share one row.
    fn phone(screen: Vec2) -> PrecipiceLayout {
        let upright = screen.y > screen.x;
        let s = match upright {
            true => (screen.x / 390.0).min(screen.y / 650.0),
            false => (screen.x / 640.0).min(screen.y / 330.0),
        }
        .clamp(0.8, 1.3);
        let (m, gap) = (10.0 * s, 8.0 * s);
        let columns = if upright { 2 } else { PARTY_SIZE };
        let card_w = (screen.x - 2.0 * m - (columns - 1) as f32 * gap) / columns as f32;
        let card_h = if upright { 140.0 } else { 150.0 } * s;
        let begin_w = if upright {
            screen.x - 2.0 * m
        } else {
            260.0 * s
        };
        let begin_h = 46.0 * s;
        PrecipiceLayout {
            scale: s,
            title: vec2(m, 28.0 * s),
            subtitle: vec2(m, 46.0 * s),
            visitors: std::array::from_fn(|i| {
                let (column, row) = (i % columns, i / columns);
                Rect::new(
                    m + column as f32 * (card_w + gap),
                    56.0 * s + row as f32 * (card_h + gap),
                    card_w,
                    card_h,
                )
            }),
            begin: Rect::new(
                screen.x - m - begin_w,
                screen.y - m - begin_h,
                begin_w,
                begin_h,
            ),
            hint: None,
            is_phone: true,
            sizes: Sizes {
                title: 26.0 * s,
                inset: 7.0 * s,
                portrait: 48.0 * s,
                name: 13.0 * s,
                archeotech: 20.0 * s,
                text: (12.0 * s).max(MIN_PHONE_TEXT),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows, then phones upright and sideways, from the smallest iPhone up.
    const SCREENS: [(f32, f32, bool); 13] = [
        (1280.0, 800.0, false),
        (1920.0, 1000.0, false),
        (1000.0, 700.0, false),
        (800.0, 600.0, false),
        (700.0, 500.0, false),
        (2560.0, 1440.0, false),
        (320.0, 568.0, true),
        (360.0, 600.0, true),
        (390.0, 664.0, true),
        (430.0, 740.0, true),
        (568.0, 320.0, true),
        (667.0, 320.0, true),
        (844.0, 340.0, true),
    ];

    #[test]
    fn everything_is_on_screen_and_nothing_overlaps_at_every_size() {
        for (w, h, is_phone) in SCREENS {
            let layout = PrecipiceLayout::new(vec2(w, h), is_phone);
            let rects: Vec<Rect> = (layout.visitors.into_iter())
                .chain([layout.begin])
                .collect();
            let screen = Rect::new(0.0, 0.0, w, h);
            for (i, r) in rects.iter().enumerate() {
                assert!(screen.contains(r.point()), "{w}x{h}: {r:?}");
                assert!(r.right() <= w && r.bottom() <= h, "{w}x{h}: {r:?}");
                assert!(rects[..i].iter().all(|o| !o.overlaps(r)), "{w}x{h}: {r:?}");
            }
            if is_phone {
                assert!(layout.begin.h >= 36.0, "{w}x{h}: a finger can tap it");
            }
        }
    }
}
