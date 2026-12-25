//! Where everything on the Precipice screen goes, and what a click there means. Pure, like
//! menu.rs: render.rs draws from these rects and main.rs feeds clicks in, so they agree.

use macroquad::math::{Rect, Vec2, vec2};

use crate::gear::WARES;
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
    /// Text baselines over the market.
    pub market: Vec2,
    pub market_hint: Vec2,
    /// One tile per entry of `WARES`.
    pub wares: Vec<WareTile>,
    pub begin: Rect,
    /// Left end of the hint's baseline, beside the begin button.
    pub hint: Vec2,
}

pub struct WareTile {
    pub tile: Rect,
    pub buy: Rect,
}

/// What a click on the Precipice screen is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecipiceHit {
    /// The explorer in this place of the party, from 0: buy for them.
    Visitor(usize),
    /// The buy button of this entry of `WARES`.
    Buy(usize),
    Begin,
}

const WARES_PER_ROW: usize = 4;

impl PrecipiceLayout {
    pub fn new(screen: Vec2) -> PrecipiceLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 560.0 * s;
        let top = screen.y / 2.0 - 380.0 * s;
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(left + x * s, top + y * s, w * s, h * s);
        let column = |i: usize| i as f32 * 283.0;
        let wares = (0..WARES.len())
            .map(|i| {
                let (x, y) = (
                    column(i % WARES_PER_ROW),
                    (i / WARES_PER_ROW) as f32 * 142.0,
                );
                WareTile {
                    tile: rect(x, 366.0 + y, 271.0, 132.0),
                    buy: rect(x + 131.0, 366.0 + y + 92.0, 130.0, 32.0),
                }
            })
            .collect();
        PrecipiceLayout {
            scale: s,
            title: vec2(left, top + 34.0 * s),
            subtitle: vec2(left, top + 62.0 * s),
            visitors: std::array::from_fn(|i| rect(column(i), 84.0, 271.0, 216.0)),
            market: vec2(left, top + 338.0 * s),
            market_hint: vec2(left + 120.0 * s, top + 338.0 * s),
            wares,
            begin: rect(860.0, 666.0, 260.0, 54.0),
            hint: vec2(left, top + 699.0 * s),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<PrecipiceHit> {
        let on = |r: &Rect| r.contains(mouse);
        if on(&self.begin) {
            return Some(PrecipiceHit::Begin);
        }
        let ware = self.wares.iter().position(|w| on(&w.buy));
        let visitor = self.visitors.iter().position(on);
        ware.map(PrecipiceHit::Buy)
            .or(visitor.map(PrecipiceHit::Visitor))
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
                .chain(layout.wares.iter().map(|w| w.tile))
                .chain([layout.begin])
                .collect();
            let screen = Rect::new(0.0, 0.0, w, h);
            for (i, r) in rects.iter().enumerate() {
                assert!(screen.contains(r.point()), "{w}x{h}: {r:?}");
                assert!(r.right() <= w && r.bottom() <= h, "{w}x{h}: {r:?}");
                assert!(rects[..i].iter().all(|o| !o.overlaps(r)), "{w}x{h}: {r:?}");
            }
            for (i, ware) in layout.wares.iter().enumerate() {
                assert!(ware.tile.contains(ware.buy.point()), "{w}x{h}");
                assert!(
                    ware.tile
                        .contains(vec2(ware.buy.right(), ware.buy.bottom()))
                );
                let hit = layout.hit(ware.buy.center());
                assert_eq!(hit, Some(PrecipiceHit::Buy(i)), "{w}x{h}");
                assert_eq!(layout.hit(ware.tile.point()), None, "only its button buys");
            }
            for (i, visitor) in layout.visitors.iter().enumerate() {
                let hit = layout.hit(visitor.center());
                assert_eq!(hit, Some(PrecipiceHit::Visitor(i)), "{w}x{h}");
            }
            let hit = layout.hit(layout.begin.center());
            assert_eq!(hit, Some(PrecipiceHit::Begin), "{w}x{h}");
        }
    }
}
