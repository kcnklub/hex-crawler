//! Where everything on the Precipice screen goes, and what a click there means. Pure, like
//! menu.rs: render.rs draws from these rects and main.rs feeds clicks in, so they agree.

use macroquad::math::{Rect, Vec2, vec2};

use crate::gear::WARES;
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
    /// Text baselines over the market.
    pub market: Vec2,
    pub market_hint: Vec2,
    /// One tile per entry of `WARES`.
    pub wares: Vec<WareTile>,
    pub begin: Rect,
    /// Left end of the hint's baseline, beside the begin button. A phone shows no hint.
    pub hint: Vec2,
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
    pub market: f32,
    /// The scale of a buy button.
    pub buy: f32,
}

/// Text smaller than this is hard to read at arm's length.
const MIN_PHONE_TEXT: f32 = 11.0;

pub struct WareTile {
    pub tile: Rect,
    /// Where its name and what it does go.
    pub words: Rect,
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

/// In a window.
const WARES_PER_ROW: usize = 4;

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
        let column = |i: usize| i as f32 * 283.0;
        let wares = (0..WARES.len())
            .map(|i| {
                let (x, y) = (
                    column(i % WARES_PER_ROW),
                    (i / WARES_PER_ROW) as f32 * 142.0,
                );
                WareTile {
                    tile: rect(x, 366.0 + y, 271.0, 132.0),
                    words: rect(x + 12.0, 366.0 + y + 9.0, 247.0, 80.0),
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
            is_phone: false,
            sizes: Sizes {
                title: 42.0 * s,
                inset: 12.0 * s,
                portrait: 104.0 * s,
                name: 17.0 * s,
                archeotech: 34.0 * s,
                text: 14.0 * s,
                market: 24.0 * s,
                buy: 0.8 * s,
            },
        }
    }

    /// Upright, the market is under the explorers. Sideways it is beside them.
    fn phone(screen: Vec2) -> PrecipiceLayout {
        let upright = screen.y > screen.x;
        let s = match upright {
            true => (screen.x / 390.0).min(screen.y / 650.0),
            false => (screen.x / 640.0).min(screen.y / 330.0),
        }
        .clamp(0.8, 1.3);
        let (m, gap) = (10.0 * s, 6.0 * s);
        let left_w = match upright {
            true => screen.x - 2.0 * m,
            false => 0.46 * screen.x - m,
        };
        let begin_h = 44.0 * s;
        let begin = Rect::new(m, screen.y - m - begin_h, left_w, begin_h);
        let card_top = 54.0 * s;
        let card_h = match upright {
            true => 102.0 * s,
            false => (begin.y - card_top) / 2.0 - gap,
        };
        let card_w = (left_w - gap) / 2.0;
        let visitors: [Rect; PARTY_SIZE] = std::array::from_fn(|i| {
            Rect::new(
                m + (i % 2) as f32 * (card_w + gap),
                card_top + (i / 2) as f32 * (card_h + gap),
                card_w,
                card_h,
            )
        });
        let (market, wares_bottom) = match upright {
            true => (
                vec2(m, visitors[PARTY_SIZE - 1].bottom() + 21.0 * s),
                begin.y - gap,
            ),
            false => (vec2(m + left_w + 2.0 * gap, 28.0 * s), screen.y - m),
        };
        let market_hint = match upright {
            true => market + vec2(78.0 * s, 0.0),
            false => market + vec2(0.0, 18.0 * s),
        };
        let wares_top = market_hint.y + 8.0 * s;
        let ware_gap = 4.0 * s;
        let ware_h =
            ((wares_bottom - wares_top + ware_gap) / WARES.len() as f32 - ware_gap).min(56.0 * s);
        let buy_w = 80.0 * s;
        let wares = (0..WARES.len())
            .map(|i| {
                let y = wares_top + i as f32 * (ware_h + ware_gap);
                let tile = Rect::new(market.x, y, screen.x - m - market.x, ware_h);
                let buy = Rect::new(tile.right() - buy_w, y, buy_w, ware_h);
                let x = tile.x + 8.0 * s;
                let words = Rect::new(x, y + 2.0 * s, buy.x - gap - x, ware_h - 3.0 * s);
                WareTile { tile, words, buy }
            })
            .collect();
        PrecipiceLayout {
            scale: s,
            title: vec2(m, 28.0 * s),
            subtitle: vec2(m, 46.0 * s),
            visitors,
            market,
            market_hint,
            wares,
            begin,
            hint: begin.point(),
            is_phone: true,
            sizes: Sizes {
                title: 26.0 * s,
                inset: 7.0 * s,
                portrait: if upright { 48.0 } else { 44.0 } * s,
                name: 13.0 * s,
                archeotech: 20.0 * s,
                text: (12.0 * s).max(MIN_PHONE_TEXT),
                market: 18.0 * s,
                buy: 0.72 * s,
            },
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

    /// The shortest side a finger can hit.
    const MIN_TAP: f32 = 34.0;

    #[test]
    fn everything_is_on_screen_and_nothing_overlaps_at_every_size() {
        for (w, h, is_phone) in SCREENS {
            let layout = PrecipiceLayout::new(vec2(w, h), is_phone);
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
            if is_phone {
                let taps = layout.wares.iter().map(|w| w.buy).chain([layout.begin]);
                for r in taps {
                    assert!(r.h >= MIN_TAP && r.w >= MIN_TAP, "{w}x{h}: {r:?}");
                }
            }
            for (i, ware) in layout.wares.iter().enumerate() {
                assert!(
                    ware.tile.contains(ware.buy.point()) && !ware.words.overlaps(&ware.buy),
                    "{w}x{h}"
                );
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
