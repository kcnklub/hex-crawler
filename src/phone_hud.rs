//! Where each HUD part sits on a phone. Held upright, the hand is along the bottom. Held
//! sideways, it is a rail down the right, because height is what is short. Both use the same
//! parts at the same sizes, and nothing in the hand ever rises over the board. Pure.

use macroquad::math::{Rect, Vec2, vec2};

use crate::hud::{
    HandCards, HandLift, HudLayout, PlaqueGrid, Reading, StatsLayout, StatsTable, TextSpot,
    TileColumns, TopText, TurnStrip,
};

/// Text smaller than this is hard to read at arm's length.
const MIN_TEXT: f32 = 11.0;
const MIN_SCALE: f32 = 0.82;
const MAX_SCALE: f32 = 1.3;

/// From the hand's edge to its parts, and between two cards held upright, at scale 1.
const PAD: f32 = 10.0;
const CARD_GAP: f32 = 6.0;
/// The dice at scale 1: four action dice over five Destiny dice, both rows this wide.
const DICE_W: f32 = 224.0;
const DIE_W: f32 = 50.0;
const DESTINY_DIE: f32 = 40.0;

/// The parts the two ways of holding the phone place differently.
struct Parts {
    scale: f32,
    top_bar: Rect,
    top_text: TopText,
    turns: TurnStrip,
    hand: Rect,
    stage: Rect,
    /// The top left of the first action die, and how tall those dice are.
    dice: Vec2,
    die_h: f32,
    destiny_y: f32,
    medallion: Rect,
    name: Rect,
    destiny_label: Vec2,
    destiny_count_right: f32,
    /// Where an opened ability card's rules show: over the portrait and the Destiny count.
    facts: Rect,
    /// The ability cards and End Turn fill this.
    cards: PlaqueGrid,
}

pub fn portrait(screen: Vec2, log_open: bool) -> HudLayout {
    let s = (screen.x / 390.0)
        .min(screen.y / 600.0)
        .clamp(MIN_SCALE, MAX_SCALE);
    let pad = PAD * s;
    let top_bar = Rect::new(0.0, 0.0, screen.x, 84.0 * s);
    let hand_h = 228.0 * s;
    let hand = Rect::new(0.0, screen.y - hand_h, screen.x, hand_h);
    let baseline = 15.0 * s;
    let card = vec2(40.0, 57.6) * s;
    let dice = vec2(pad, hand.y + 12.0 * s);
    let die_h = 50.0 * s;
    let destiny_y = dice.y + die_h + 8.0 * s;
    let explorer_x = pad + (DICE_W + 14.0) * s;
    let explorer_right = screen.x - pad;
    let medallion = Rect::new(explorer_x, dice.y + 4.0 * s, 44.0 * s, 44.0 * s);
    let name_x = medallion.right() + 10.0 * s;
    let parts = Parts {
        scale: s,
        top_bar,
        top_text: TopText {
            round: TextSpot {
                at: vec2(pad, baseline),
                size: 15.0 * s,
            },
            encounter: None,
            threat: TextSpot {
                at: vec2(84.0 * s, baseline),
                size: 12.0 * s,
            },
            rule_y: None,
            turn: Some(TextSpot {
                at: vec2(screen.x - pad, baseline),
                size: 13.0 * s,
            }),
        },
        turns: TurnStrip {
            first: Rect::new(8.0 * s, top_bar.h - 5.0 * s - card.y, card.x, card.y),
            step: 46.0 * s,
            right: screen.x - 2.0 * s,
        },
        hand,
        stage: Rect::new(0.0, top_bar.h, screen.x, (hand.y - top_bar.h).max(1.0)),
        dice,
        die_h,
        destiny_y,
        medallion,
        name: Rect::new(
            name_x,
            medallion.y - 4.0 * s,
            explorer_right - name_x,
            44.0 * s,
        ),
        destiny_label: vec2(explorer_x - 4.0 * s, destiny_y + 25.0 * s),
        destiny_count_right: explorer_right,
        facts: Rect::new(
            explorer_x - 4.0 * s,
            dice.y - 18.0 * s,
            explorer_right - explorer_x + 4.0 * s,
            116.0 * s,
        ),
        cards: PlaqueGrid {
            area: Rect::new(pad, hand.y + 120.0 * s, screen.x - 2.0 * pad, 100.0 * s),
            gap: CARD_GAP * s,
            columns: 3,
            full_columns: 4,
        },
    };
    phone(screen, parts, log_open)
}

pub fn landscape(screen: Vec2, log_open: bool) -> HudLayout {
    let s = (screen.y / 340.0)
        .min(screen.x / 560.0)
        .clamp(MIN_SCALE, MAX_SCALE);
    let pad = PAD * s;
    let hand_w = (DICE_W + 2.0 * PAD) * s;
    let hand = Rect::new(screen.x - hand_w, 0.0, hand_w, screen.y);
    let top_bar = Rect::new(0.0, 0.0, hand.x, 60.0 * s);
    let card = vec2(38.0, 54.7) * s;
    let x = hand.x + pad;
    let cards_h = 142.0 * s;
    let cards = Rect::new(x, screen.y - 6.0 * s - cards_h, DICE_W * s, cards_h);
    let die_h = 46.0 * s;
    let destiny_y = cards.y - 5.0 * s - DESTINY_DIE * s;
    let dice = vec2(x, destiny_y - 5.0 * s - die_h);
    let face = 56.0 * s;
    let explorer_y = (dice.y - 4.0 * s - face) / 2.0;
    let medallion = Rect::new(x + 5.0 * s, explorer_y, face, face);
    let name_x = medallion.right() + 12.0 * s;
    let parts = Parts {
        scale: s,
        top_bar,
        top_text: TopText {
            round: TextSpot {
                at: vec2(pad, 20.0 * s),
                size: 15.0 * s,
            },
            encounter: Some(TextSpot {
                at: vec2(pad, 37.0 * s),
                size: 12.0 * s,
            }),
            threat: TextSpot {
                at: vec2(pad, 52.0 * s),
                size: 12.0 * s,
            },
            rule_y: None,
            turn: None,
        },
        turns: TurnStrip {
            first: Rect::new(84.0 * s, 3.0 * s, card.x, card.y),
            step: 44.0 * s,
            right: hand.x - 2.0 * s,
        },
        hand,
        stage: Rect::new(0.0, top_bar.h, hand.x, screen.y - top_bar.h),
        dice,
        die_h,
        destiny_y,
        medallion,
        name: Rect::new(name_x, medallion.y, cards.right() - name_x, 30.0 * s),
        destiny_label: vec2(name_x, medallion.bottom()),
        destiny_count_right: name_x + 110.0 * s,
        facts: Rect::new(x, 6.0 * s, DICE_W * s, dice.y - 16.0 * s),
        cards: PlaqueGrid {
            area: cards,
            gap: 4.0 * s,
            columns: 2,
            full_columns: 2,
        },
    };
    phone(screen, parts, log_open)
}

fn phone(screen: Vec2, parts: Parts, log_open: bool) -> HudLayout {
    let s = parts.scale;
    let stage = parts.stage;
    let margin = 8.0 * s;
    let log_tab = Rect::new(
        stage.right() - margin - 56.0 * s,
        stage.bottom() - margin - 38.0 * s,
        56.0 * s,
        38.0 * s,
    );
    let feed_h = 54.0 * s;
    let feed = Rect::new(
        stage.x + margin,
        stage.bottom() - 44.0 * s - feed_h,
        log_tab.x - stage.x - 2.0 * margin,
        feed_h,
    );
    let drawer = Rect::new(
        stage.x + margin,
        stage.y + margin,
        stage.w - 2.0 * margin,
        log_tab.y - 2.0 * margin - stage.y,
    );
    let tile = Rect::new(stage.x + margin, stage.y + margin, 156.0 * s, 38.0 * s);
    let tile_step = tile.size() + Vec2::splat(5.0 * s);
    HudLayout {
        screen,
        scale: s,
        min_text: MIN_TEXT,
        tap_margin: 3.0 * s,
        plate_scale: 0.77,
        log_scale: 0.8 * s,
        stage,
        top_bar: parts.top_bar,
        top_text: parts.top_text,
        turns: parts.turns,
        hand: parts.hand,
        medallion: parts.medallion,
        name: Some(parts.name),
        dice: std::array::from_fn(|i| {
            Rect::new(
                parts.dice.x + i as f32 * 58.0 * s,
                parts.dice.y,
                DIE_W * s,
                parts.die_h,
            )
        }),
        cards: HandCards::Plaques {
            grid: parts.cards,
            facts: parts.facts,
        },
        destiny: std::array::from_fn(|i| {
            Rect::new(
                parts.dice.x + i as f32 * 46.0 * s,
                parts.destiny_y,
                DESTINY_DIE * s,
                DESTINY_DIE * s,
            )
        }),
        destiny_label: parts.destiny_label,
        destiny_count_right: parts.destiny_count_right,
        end_button: parts.cards.places(0).1,
        help: None,
        log_tab,
        feed,
        feed_lines: 3,
        prompt: Some(Rect::new(
            feed.x,
            stage.bottom() - 40.0 * s,
            feed.w,
            28.0 * s,
        )),
        reading: Reading::Nothing,
        log: log_open.then_some(drawer),
        lift: HandLift::default(),
        paying: Default::default(),
        tiles: TileColumns {
            first: tile,
            step: tile_step,
            rows: ((feed.y - tile.y) / tile_step.y) as usize,
        },
        gear: Default::default(),
        free: false,
    }
}

/// How many counts the stats show for each kind of unit.
pub const STATS_COUNTS: usize = 10;
/// The row of portraits over an upright stats table, at the layout's scale.
pub const STATS_FACES: f32 = 54.0;

/// The finished encounter's stats, over everything under the top bar. Held upright, each kind of
/// unit is a column, so every count fits side by side. Held sideways, each is a row and the
/// tables scroll. `explorers` and `enemies` are how many kinds of each there are.
pub fn stats(hud: &HudLayout, explorers: usize, enemies: usize) -> StatsLayout {
    let s = hud.scale;
    let upright = hud.screen.y > hud.screen.x;
    let m = 6.0 * s;
    let pad = 10.0 * s;
    let top = hud.top_bar.bottom() + m;
    let room = hud.screen.y - top;
    let (x, w) = (m + pad, hud.screen.x - 2.0 * (m + pad));
    let right = x + w;
    let arrow = 44.0;
    let close = Rect::new(right - 72.0 * s, top + pad, 72.0 * s, 38.0 * s);
    let (steps, body) = match upright {
        true => {
            let y = close.bottom() + 8.0 * s;
            (Rect::new(x, y, w, arrow), y + arrow + 8.0 * s)
        }
        false => {
            let steps_w = 200.0 * s;
            let y = close.center().y - arrow / 2.0;
            let steps = Rect::new(close.x - 16.0 * s - steps_w, y, steps_w, arrow);
            (steps, steps.bottom() + 4.0 * s)
        }
    };
    let arrows = [
        Rect::new(steps.x, steps.y, arrow, arrow),
        Rect::new(steps.right() - arrow, steps.y, arrow, arrow),
    ];
    let facts_h = if upright { 48.0 } else { 26.0 } * s;
    let facts = Rect::new(x, body, w, facts_h);
    let y = facts.bottom() + 4.0 * s;
    let (name_w, explorers, enemies) = if upright {
        let name_w = 100.0 * s;
        let gap = 6.0 * s;
        let column_w = (w - name_w - gap) / (explorers + enemies) as f32;
        let spare = top + room - m - pad - y - STATS_FACES * s;
        let row_h = (spare / STATS_COUNTS as f32).clamp(24.0 * s, 38.0 * s);
        let h = STATS_FACES * s + STATS_COUNTS as f32 * row_h;
        let columns = |x: f32, n: usize| {
            (0..n)
                .map(|i| Rect::new(x + i as f32 * column_w, y, column_w, h))
                .collect()
        };
        let enemies_x = x + name_w + explorers as f32 * column_w + gap;
        let explorers = StatsTable {
            head: Rect::new(x, y, name_w, h),
            rows: columns(x + name_w, explorers),
        };
        let enemies = StatsTable {
            head: Rect::new(enemies_x, y, 0.0, h),
            rows: columns(enemies_x, enemies),
        };
        (name_w, explorers, enemies)
    } else {
        let name_w = 120.0 * s;
        // Narrow columns wrap "Destiny dice used" to three lines.
        let column_w = (w - name_w) / STATS_COUNTS as f32;
        let head_h = if column_w < 64.0 * s { 40.0 } else { 30.0 } * s;
        let row_h = 24.0 * s;
        let table = |y: f32, n: usize| StatsTable {
            head: Rect::new(x, y, w, head_h),
            rows: (0..n)
                .map(|i| Rect::new(x, y + head_h + i as f32 * row_h, w, row_h))
                .collect(),
        };
        let below = y + head_h + explorers as f32 * row_h + 8.0 * s;
        (name_w, table(y, explorers), table(below, enemies))
    };
    let last = [&enemies, &explorers]
        .into_iter()
        .find_map(|t| t.rows.last())
        .map_or(y, |r| r.bottom());
    let h = last + pad - top;
    // A card too tall for the screen runs off its bottom edge.
    let max_scroll = (h + m - room).max(0.0);
    let h = if max_scroll > 0.0 { room + pad } else { h };
    StatsLayout {
        card: Rect::new(m, top, hud.screen.x - 2.0 * m, h),
        scale: 0.75 * s,
        close,
        tabs: Vec::new(),
        arrows: Some(arrows),
        facts,
        name_w,
        explorers,
        enemies,
        upright,
        max_scroll,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::MAX_ABILITIES;
    use crate::board::Board;
    use crate::encounter::{Encounter, Kind, Unit};
    use crate::gear::MAX_HAND;
    use crate::hex::Hex;
    use crate::hud::{HudForm, HudHit};
    use crate::rng::doubles::Zero;

    /// The room a phone browser leaves, upright and sideways, from the smallest iPhone up.
    const PHONES: [(f32, f32); 7] = [
        (320.0, 568.0),
        (360.0, 600.0),
        (390.0, 664.0),
        (430.0, 740.0),
        (568.0, 320.0),
        (667.0, 320.0),
        (844.0, 340.0),
    ];
    const MIN_TAP: f32 = 36.0;

    fn phones() -> impl Iterator<Item = HudLayout> {
        PHONES
            .into_iter()
            .map(|(w, h)| HudLayout::for_input(vec2(w, h), true, Reading::Nothing))
    }

    fn inside(outer: Rect, r: Rect) -> bool {
        let slack = 0.01;
        r.x >= outer.x - slack
            && r.y >= outer.y - slack
            && r.right() <= outer.right() + slack
            && r.bottom() <= outer.bottom() + slack
    }

    #[test]
    fn only_a_finger_on_a_small_screen_gets_a_phone_form() {
        let of = |w, h, touching| HudForm::of(vec2(w, h), touching);
        assert_eq!(of(390.0, 664.0, true), HudForm::Portrait);
        assert_eq!(of(844.0, 340.0, true), HudForm::Landscape);
        assert_eq!(of(744.0, 1133.0, true), HudForm::Desktop, "a small tablet");
        for (w, h) in PHONES {
            assert_eq!(of(w, h, false), HudForm::Desktop, "{w}x{h} with a mouse");
        }
    }

    #[test]
    fn every_part_of_the_hand_is_inside_it_apart_from_the_rest_and_big_enough_to_tap() {
        let hands = [MAX_ABILITIES, MAX_HAND].map(|n| HandLift::settled(&vec![false; n]));
        for hud in phones().flat_map(|hud| hands.map(|hand| hud.with_lift(hand))) {
            let size = hud.screen;
            let HandCards::Plaques { facts, .. } = hud.cards else {
                panic!("{size}: a phone shows plaques")
            };
            let mut taps: Vec<Rect> = hud.dice.into_iter().chain(hud.destiny).collect();
            taps.extend(hud.ability_cards());
            taps.push(hud.end_button);
            let mut parts = taps.clone();
            parts.extend([hud.medallion, hud.name.unwrap()]);
            for (i, a) in parts.iter().enumerate() {
                assert!(inside(hud.hand, *a), "{size}: {a:?} in the hand");
                for b in &parts[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{size}: {a:?} overlaps {b:?}");
                }
            }
            taps.push(hud.log_tab);
            for r in &taps {
                let short = r.w.min(r.h) + 2.0 * hud.tap_margin;
                assert!(short >= MIN_TAP, "{size}: {r:?} takes a {short} px tap");
            }
            for r in &taps {
                assert!(
                    facts.intersect(*r).is_none(),
                    "{size}: the rules cover {r:?}"
                );
            }
            assert!(facts.y >= hud.hand.y - 6.1 * hud.scale, "{size}");
            let over_board = [hud.log_tab, hud.feed, hud.prompt.unwrap()];
            for (i, a) in over_board.iter().enumerate() {
                assert!(inside(hud.stage, *a), "{size}: {a:?} over the board");
                for b in &over_board[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{size}: {a:?} overlaps {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_tile_for_every_kind_of_gear_or_for_the_free_action_fits_over_the_board() {
        use crate::gear::WARES;
        for hud in phones() {
            let size = hud.screen;
            let mut gear = [None; WARES.len()];
            let one_use = WARES.into_iter().filter(|g| !g.is_lasting());
            for (tile, kind) in gear.iter_mut().zip(one_use) {
                *tile = Some(kind);
            }
            let hud = HudLayout { gear, ..hud };
            let tiles = hud.gear_tiles();
            assert_eq!(tiles.len(), 5);
            let free = HudLayout { free: true, ..hud };
            assert!(free.gear_tiles().is_empty(), "{size}: they make way");
            assert_eq!(free.free_tile(), Some(tiles[0]), "{size}");
            for (i, r) in tiles.iter().enumerate() {
                assert!(inside(hud.stage, *r), "{size}: {r:?} over the board");
                assert!(r.h + 2.0 * hud.tap_margin >= MIN_TAP, "{size}: {r:?}");
                let rest = tiles[i + 1..].iter();
                for other in rest.chain([&hud.feed, &hud.log_tab]).chain(&hud.prompt) {
                    assert!(r.intersect(*other).is_none(), "{size}: {r:?} {other:?}");
                }
            }
        }
    }

    #[test]
    fn the_board_keeps_about_half_the_screen_or_more() {
        for hud in phones() {
            let (board, screen) = (hud.stage.w * hud.stage.h, hud.screen.x * hud.screen.y);
            assert!(board > 0.48 * screen, "{}: {}", hud.screen, board / screen);
            for part in [hud.top_bar, hud.hand] {
                assert!(hud.stage.intersect(part).is_none_or(|r| r.w * r.h < 1.0));
            }
        }
    }

    #[test]
    fn no_ability_card_leaves_the_hand_even_when_it_can_be_played() {
        use crate::hud::AbilityState::Ready;
        for hud in phones() {
            let raise = hud.raised_cards(5, &[Ready; 5], Some(1));
            let cards = hud.with_lift(HandLift::settled(&raise)).ability_cards();
            assert_eq!(cards.len(), 5);
            for card in cards {
                assert!(inside(hud.hand, card), "{}: {card:?}", hud.screen);
            }
        }
    }

    #[test]
    fn a_tap_in_the_gap_between_two_parts_never_ends_the_turn() {
        for hud in phones() {
            let hud = hud.with_lift(HandLift::settled(&[false; 5]));
            let end = hud.end_button;
            assert_eq!(hud.hit(end.center()), Some(HudHit::EndButton));
            let beside = vec2(end.x - 1.0, end.center().y);
            assert_ne!(hud.hit(beside), Some(HudHit::EndButton), "{}", hud.screen);
            let die = hud.dice[1];
            let beside = vec2(die.x - 0.9 * hud.tap_margin, die.center().y);
            assert_eq!(hud.hit(beside), hud.hit(die.center()), "{}", hud.screen);
        }
    }

    #[test]
    fn the_initiative_cards_fit_the_top_bar_whoever_is_left() {
        for n in [2, 7, 9] {
            let units = (0..n)
                .map(|i| Unit::new(i + 1, Kind::Explorer, Hex::from_offset(1 + i as i32, 1)))
                .collect();
            let encounter = Encounter::with_units(Board::dungeon(), units, &mut Zero);
            for hud in phones() {
                let cards: Vec<Rect> = hud
                    .initiative_cards(&encounter)
                    .map(|(_, _, r)| r)
                    .collect();
                assert_eq!(cards.len(), n as usize);
                for (i, r) in cards.iter().enumerate() {
                    assert!(inside(hud.top_bar, *r), "{} of {n}: {r:?}", hud.screen);
                    assert!(cards[i + 1..].iter().all(|c| c.x > r.right()));
                }
            }
        }
    }
}
