//! HUD geometry, click and wheel resolution, the log's scroll, and whether each of the active
//! explorer's abilities is usable now. Pure: no drawing, no device reads.

use std::ops::Range;

use macroquad::input::KeyCode;
use macroquad::math::{Rect, Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::ability::{Effect, EffectFacts, Facts, MAX_ABILITIES, Target};
use crate::attack::Chance;
use crate::enemy::Card;
use crate::game::{AbilityUse, DESTINY_DICE, DieRef, Game, Turn, stats};
use crate::rng::Rng;
use crate::roster::MAX_ACTION_DICE;
use crate::view::{Canvas, Pick, View};

/// Everything the HUD occupies, derived from the live window size and whether the log is open.
/// Drawing and hit-testing both read these rects, so they cannot disagree. Design size is
/// 1280x800 (`scale == 1`).
#[derive(Clone, Copy, Debug)]
pub struct HudLayout {
    pub screen: Vec2,
    pub scale: f32,
    /// The initiative strip across the top.
    pub top_bar: Rect,
    /// The "?" key cap at the right of the top bar. Hovering it shows the controls.
    pub help_key: Rect,
    /// Where the controls show while the help key is hovered or held.
    pub help: Rect,
    /// The shown explorer's sheet: the left column under the top bar.
    pub sheet: Rect,
    /// The strip in the explorer's colour at the top of the sheet, and the portrait on it.
    pub header: Rect,
    pub portrait: Rect,
    pub dice: [Rect; MAX_ACTION_DICE],
    pub destiny: [Rect; DESTINY_DICE],
    /// Baseline of the Destiny label, left of the pool.
    pub destiny_label: Vec2,
    /// What the ability rows fill; see `ability_rows`.
    pub abilities: Rect,
    pub end_button: Rect,
    pub log_open: bool,
    /// The log column, or, folded, the thin tab at the right edge.
    pub log: Rect,
    /// The log's header. A click folds or unfolds the log. Folded, it is the whole tab.
    pub log_tab: Rect,
    /// Where the log's rows go, `log_step` apart, above a strip for the cue that newer rows
    /// are below. Empty when folded.
    pub log_body: Rect,
    pub log_step: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudHit {
    Die(DieRef),
    EndButton,
    /// The log's header: a click folds or unfolds the log.
    LogTab,
    /// The log: the wheel scrolls it, and a click does nothing.
    Log,
    /// The "?" key cap: hovering it shows the controls.
    Help,
    /// Bars and the sheet: swallow the click so it never reaches the board.
    Chrome,
}

/// The sheet's width at scale 1.
const SHEET_W: f32 = 330.0;
const LOG_W: f32 = 260.0;
const FOLDED_LOG_W: f32 = 28.0;

impl HudLayout {
    pub fn new(screen: Vec2, log_open: bool) -> HudLayout {
        let s = scale(screen);
        let pad = 14.0 * s;
        let top_bar = Rect::new(0.0, 0.0, screen.x, 72.0 * s);
        let key = 30.0 * s;
        let help_key = Rect::new(screen.x - 16.0 * s - key, (top_bar.h - key) / 2.0, key, key);
        let sheet = Rect::new(0.0, top_bar.h, SHEET_W * s, screen.y - top_bar.h);
        let header = Rect::new(sheet.x, sheet.y, sheet.w, 84.0 * s);
        let portrait = Rect::new(pad, header.y + 10.0 * s, 64.0 * s, 64.0 * s);
        let die = 58.0 * s;
        let dice_y = header.bottom() + 16.0 * s;
        let dice =
            std::array::from_fn(|i| Rect::new(pad + i as f32 * (die + 10.0 * s), dice_y, die, die));
        let small = 30.0 * s;
        let destiny_y = dice_y + die + 12.0 * s;
        let destiny = std::array::from_fn(|i| {
            let x = pad + 92.0 * s + i as f32 * (small + 8.0 * s);
            Rect::new(x, destiny_y, small, small)
        });
        let end_button = Rect::new(
            pad,
            screen.y - pad - 46.0 * s,
            sheet.w - 2.0 * pad,
            46.0 * s,
        );
        let abilities_y = destiny_y + small + 18.0 * s;
        let abilities = Rect::new(
            pad,
            abilities_y,
            sheet.w - 2.0 * pad,
            end_button.y - 12.0 * s - abilities_y,
        );
        let below_bar = screen.y - top_bar.h;
        let (log, log_tab, log_body) = if log_open {
            let log = Rect::new(screen.x - LOG_W * s, top_bar.h, LOG_W * s, below_bar);
            let tab = Rect::new(log.x, log.y, log.w, 34.0 * s);
            let body = Rect::new(
                log.x + 12.0 * s,
                tab.bottom() + 8.0 * s,
                log.w - 24.0 * s,
                log.bottom() - tab.bottom() - 40.0 * s,
            );
            (log, tab, body)
        } else {
            let tab = Rect::new(
                screen.x - FOLDED_LOG_W * s,
                top_bar.h,
                FOLDED_LOG_W * s,
                below_bar,
            );
            (tab, tab, Rect::new(tab.x, tab.y, 0.0, 0.0))
        };
        let help_w = 420.0 * s;
        let help = Rect::new(
            help_key.right() - help_w,
            top_bar.bottom() + 8.0 * s,
            help_w,
            236.0 * s,
        );
        HudLayout {
            screen,
            scale: s,
            top_bar,
            help_key,
            help,
            sheet,
            header,
            portrait,
            dice,
            destiny,
            destiny_label: vec2(pad, destiny_y + 21.0 * s),
            abilities,
            end_button,
            log_open,
            log,
            log_tab,
            log_body,
            log_step: 19.0 * s,
        }
    }

    /// How many log rows the log shows.
    pub fn log_rows(&self) -> usize {
        (self.log_body.h / self.log_step).max(0.0) as usize
    }

    /// The part of the window left for the 3D picture: between the sheet and the log, under the
    /// top bar.
    pub fn canvas(&self) -> Canvas {
        let top = self.top_bar.bottom();
        let left = self.sheet.right();
        Canvas {
            size: self.screen,
            stage: Rect::new(left, top, self.log.x - left, self.screen.y - top),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<HudHit> {
        if let Some(i) = self.dice.iter().position(|r| r.contains(mouse)) {
            return Some(HudHit::Die(DieRef::Own(i)));
        }
        if let Some(i) = self.destiny.iter().position(|r| r.contains(mouse)) {
            return Some(HudHit::Die(DieRef::Destiny(i)));
        }
        [
            (self.end_button, HudHit::EndButton),
            (self.log_tab, HudHit::LogTab),
            (self.help_key, HudHit::Help),
            (self.log, HudHit::Log),
            (self.top_bar, HudHit::Chrome),
            (self.sheet, HudHit::Chrome),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(mouse))
        .map(|(_, hit)| hit)
    }

    /// Splits this frame's wheel between the log and the camera: over the log it scrolls the
    /// log by whole rows (positive is toward older lines) and the camera gets none of it.
    pub fn split_wheel(&self, cursor: Vec2, wheel: f32) -> (i32, f32) {
        if self.hit(cursor) == Some(HudHit::Log) {
            ((wheel * LOG_ROWS_PER_NOTCH).round() as i32, 0.0)
        } else {
            (0, wheel)
        }
    }

    /// The turns the initiative bar shows, in round order, each with its index in the round
    /// and its card's rect. A turn whose units are all gone is not shown and takes no room.
    pub fn initiative_cards<'a>(
        &self,
        game: &'a Game,
    ) -> impl Iterator<Item = (usize, Turn, Rect)> + 'a {
        let s = self.scale;
        game.round
            .order
            .iter()
            .enumerate()
            .filter(|&(_, &turn)| !game.members(turn).is_empty())
            .enumerate()
            .map(move |(slot, (i, &turn))| {
                let x = 124.0 * s + slot as f32 * 58.0 * s;
                (i, turn, Rect::new(x, 8.0 * s, 50.0 * s, 56.0 * s))
            })
    }

    /// The enemy card behind the initiative card under `mouse`, with that card's rect.
    pub fn hovered_enemy(&self, game: &Game, mouse: Vec2) -> Option<(&'static Card, Rect)> {
        let (_, turn, rect) = self
            .initiative_cards(game)
            .find(|(_, _, r)| r.contains(mouse))?;
        let card = stats(game.members(turn).first()?.kind).card()?;
        Some((card, rect))
    }

    /// The front and back of the hovered enemy's card, side by side just under the top bar,
    /// starting at the hovered initiative card's left edge but kept on screen.
    pub fn enemy_card_popup(&self, anchor: Rect) -> [Rect; 2] {
        let s = self.scale;
        let (face, gap, m) = (vec2(440.0, 660.0) * s, 10.0 * s, 10.0 * s);
        let width = 2.0 * face.x + gap;
        let x = anchor.x.min(self.screen.x - m - width).max(m);
        let y = self.top_bar.bottom() + 4.0 * s;
        [
            Rect::new(x, y, face.x, face.y),
            Rect::new(x + face.x + gap, y, face.x, face.y),
        ]
    }
}

/// The scale every screen shares: 1 at 1280x800, kept between 0.6 and 1.6.
pub fn scale(screen: Vec2) -> f32 {
    (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6)
}

/// Where one ability sits on a sheet: its header line (key, name, cost), then its detail
/// lines. An attack has one line per range band, then a line of tags. A move or a heal says
/// all it has on the header line.
#[derive(Clone, Debug, PartialEq)]
pub struct AbilityRow {
    pub rect: Rect,
    pub header: Rect,
    pub bands: Vec<Rect>,
    /// The attack's damage, volleys and torrent.
    pub tags: Option<Rect>,
}

/// The ability rows for `facts`, top to bottom from the top of `area`, as wide as it.
pub fn ability_rows(area: Rect, facts: &[Facts], s: f32) -> Vec<AbilityRow> {
    let (header_h, line_h, gap) = (30.0 * s, 21.0 * s, 8.0 * s);
    let mut y = area.y;
    facts
        .iter()
        .map(|f| {
            let top = y;
            let header = Rect::new(area.x, y, area.w, header_h);
            y += header_h;
            let mut line = || {
                let r = Rect::new(area.x, y, area.w, line_h);
                y += line_h;
                r
            };
            let (bands, tags) = match &f.effect {
                EffectFacts::Attack(a) => {
                    let bands = a.bands.iter().map(|_| line()).collect();
                    (bands, Some(line()))
                }
                EffectFacts::Move { .. } | EffectFacts::Heal { .. } => (Vec::new(), None),
            };
            let rect = Rect::new(area.x, top, area.w, y - top + 3.0 * s);
            y += gap + 3.0 * s;
            AbilityRow {
                rect,
                header,
                bands,
                tags,
            }
        })
        .collect()
}

const LOG_ROWS_PER_NOTCH: f32 = 3.0;

/// How far the log is scrolled, counted in wrapped rows up from the newest. At 0 it follows new
/// lines; scrolled up, it keeps showing the same lines as new ones arrive below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogScroll {
    rows_up: usize,
    /// The log's wrapped row count when `update` last saw it.
    total_rows: usize,
}

impl LogScroll {
    /// Once per frame, before drawing, with the log's wrapped row count and how many rows the
    /// log window shows.
    pub fn update(&mut self, total_rows: usize, window_rows: usize) {
        if self.rows_up > 0 && total_rows > self.total_rows {
            self.rows_up += total_rows - self.total_rows;
        }
        self.total_rows = total_rows;
        self.rows_up = self.rows_up.min(total_rows.saturating_sub(window_rows));
    }

    /// Positive scrolls toward older lines. `update` keeps it inside the log.
    pub fn scroll(&mut self, rows: i32) {
        self.rows_up = self.rows_up.saturating_add_signed(rows as isize);
    }

    pub fn rows_up(&self) -> usize {
        self.rows_up
    }
}

/// The wrapped rows the log window shows: `window_rows` of them ending `rows_up` above the
/// newest, kept inside the log.
pub fn visible_log_rows(total_rows: usize, window_rows: usize, rows_up: usize) -> Range<usize> {
    let end = total_rows - rows_up.min(total_rows.saturating_sub(window_rows));
    end.saturating_sub(window_rows)..end
}

/// The round number of a log line that opens a round, which the log draws as a rule.
pub fn log_round(line: &str) -> Option<u32> {
    line.strip_prefix("-- Round ")?
        .strip_suffix(" --")?
        .parse()
        .ok()
}

/// Whether one of the active explorer's abilities can be used with the selected die right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbilityState {
    NoDieSelected,
    /// The selected die is below the ability's cost.
    TooLow,
    /// The die pays, but nothing is in reach.
    NoTarget,
    Ready,
}

/// One state per loadout slot of the active explorer, in loadout order. Empty outside an
/// explorer's activation. `uses` is `game.uses()`.
pub fn ability_states(game: &Game, uses: &[AbilityUse]) -> Vec<AbilityState> {
    let Some(loadout) = game.active_loadout() else {
        return Vec::new();
    };
    let die = game.selected_value();
    (loadout.abilities().iter().enumerate())
        .map(|(slot, ability)| match die {
            None => AbilityState::NoDieSelected,
            Some(value) if !ability.can_pay(value) => AbilityState::TooLow,
            Some(_) if uses.iter().any(|u| u.ability == slot) => AbilityState::Ready,
            Some(_) => AbilityState::NoTarget,
        })
        .collect()
}

/// The key to hold while clicking to use that loadout slot's ability instead of the default one,
/// and its label.
pub const ABILITY_KEYS: [(KeyCode, &str); MAX_ABILITIES] = [
    (KeyCode::Z, "Z"),
    (KeyCode::X, "X"),
    (KeyCode::C, "C"),
    (KeyCode::V, "V"),
    (KeyCode::B, "B"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    SelectDie(DieRef),
    EndActivation,
    Use(AbilityUse),
}

impl Command {
    pub fn apply(self, game: &mut Game, rng: &mut impl Rng) {
        // Invalid commands are ignored; the highlights already show what is legal.
        match self {
            Command::SelectDie(die) => game.select_die(die),
            Command::EndActivation => game.end_activation(rng),
            Command::Use(chosen) => drop(game.use_ability(chosen, rng)),
        }
    }
}

/// The chances of the attack a click would make, for the target's distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetOdds {
    /// The loadout slot of the chosen attack.
    pub ability: usize,
    /// Which of the attack's range bands, from the nearest one that rolls.
    pub band: usize,
    pub distance: u32,
    pub hit: Chance,
    pub crit: Chance,
}

fn hexes(n: u32) -> String {
    if n == 1 {
        "1 hex".to_string()
    } else {
        format!("{n} hexes")
    }
}

/// What the cursor means this frame. Resolved once, used for both hover feedback and clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Nothing,
    Hud(HudHit),
    /// `chosen` is what a click here would do, if anything.
    Board {
        pick: Pick,
        chosen: Option<AbilityUse>,
    },
}

/// The use a click on `pick` means. The first target with any use wins, trying the clicked
/// unit, then the hex under it, then the units on that hex by lowest id. On that target the
/// ability in the `held` slot wins if it fits, else the first one in the loadout.
fn use_under(
    pick: Pick,
    uses: &[AbilityUse],
    held: Option<usize>,
    game: &Game,
) -> Option<AbilityUse> {
    let (unit, hex) = match pick {
        Pick::Unit(id) => (Some(Target::Unit(id)), game.unit(id)?.pos),
        Pick::Hex(h) => (None, h),
    };
    let on_hex = game
        .stacks()
        .remove(&hex)
        .unwrap_or_default()
        .into_iter()
        .map(|u| Target::Unit(u.id));
    unit.into_iter()
        .chain([Target::Hex(hex)])
        .chain(on_hex)
        .find_map(|target| {
            let fits: Vec<AbilityUse> = uses
                .iter()
                .filter(|u| u.target == target)
                .copied()
                .collect();
            let held_fit = fits.iter().find(|u| Some(u.ability) == held);
            held_fit.or(fits.first()).copied()
        })
}

impl Aim {
    /// HUD first (it is drawn on top), then cards, then ground. Only meaningful on the
    /// explorer's activation; in any other phase every click is ignored. `uses` is
    /// `game.uses()`, and `held` is the loadout slot whose key is down.
    pub fn resolve(
        mouse: Vec2,
        hud: &HudLayout,
        view: &View,
        game: &Game,
        uses: &[AbilityUse],
        held: Option<usize>,
    ) -> Aim {
        if game.active_loadout().is_none() {
            return Aim::Nothing;
        }
        if let Some(hit) = hud.hit(mouse) {
            return Aim::Hud(hit);
        }
        let Some(pick) = view.pick(mouse, game) else {
            return Aim::Nothing;
        };
        Aim::Board {
            pick,
            chosen: use_under(pick, uses, held, game),
        }
    }

    pub fn click(self) -> Option<Command> {
        match self {
            Aim::Hud(HudHit::Die(die)) => Some(Command::SelectDie(die)),
            Aim::Hud(HudHit::EndButton) => Some(Command::EndActivation),
            Aim::Board {
                chosen: Some(u), ..
            } => Some(Command::Use(u)),
            Aim::Board { chosen: None, .. }
            | Aim::Hud(HudHit::Chrome | HudHit::Log | HudHit::LogTab | HudHit::Help)
            | Aim::Nothing => None,
        }
    }

    /// What the hover ring outlines: the target a click would use, else what is under the cursor.
    pub fn hover(self) -> Option<Pick> {
        match self {
            Aim::Board {
                chosen: Some(u), ..
            } => Some(match u.target {
                Target::Hex(h) => Pick::Hex(h),
                Target::Unit(id) => Pick::Unit(id),
            }),
            Aim::Board { pick, chosen: None } => Some(pick),
            Aim::Hud(_) | Aim::Nothing => None,
        }
    }

    /// The roll a click here would make: the attack chosen against the unit under the cursor,
    /// its distance from the active explorer, and the chances for that distance.
    pub fn odds(self, game: &Game) -> Option<TargetOdds> {
        let Aim::Board {
            chosen: Some(chosen),
            ..
        } = self
        else {
            return None;
        };
        let Target::Unit(id) = chosen.target else {
            return None;
        };
        let ability = game.active_loadout()?.get(chosen.ability)?;
        let Effect::Attack(attack) = ability.effect else {
            return None;
        };
        let from = game.unit(game.active_unit()?)?.pos;
        let distance = from.distance(game.unit(id)?.pos);
        let dice = attack.table.dice_at(distance)?;
        Some(TargetOdds {
            ability: chosen.ability,
            band: attack.table.labelled_band_at(distance)?,
            distance,
            hit: dice.hit_chance(),
            crit: dice.crit_chance(),
        })
    }

    /// The cursor label: the ability a click will use, with its odds against a unit, then each
    /// other ability that fits the same target with the key to hold for it, such as
    /// "Attack · 1 hex · 67% hit · 33% crit · hold C: Heavy attack".
    pub fn label(self, uses: &[AbilityUse], game: &Game) -> Option<String> {
        let Aim::Board {
            chosen: Some(chosen),
            ..
        } = self
        else {
            return None;
        };
        let abilities = game.active_loadout()?.abilities();
        let others = uses
            .iter()
            .filter(|u| u.target == chosen.target && u.ability != chosen.ability)
            .map(|u| {
                let key = ABILITY_KEYS[u.ability].1;
                format!("hold {key}: {}", abilities[u.ability].name)
            });
        let name = abilities[chosen.ability].name;
        let first = match self.odds(game) {
            Some(o) => format!(
                "{name} · {} · {}% hit · {}% crit",
                hexes(o.distance),
                o.hit.percent(),
                o.crit.percent()
            ),
            None => name.to_string(),
        };
        let parts: Vec<String> = std::iter::once(first).chain(others).collect();
        Some(parts.join(" · "))
    }
}

pub fn wrap(line: &str, max_width: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let indent = &line[..line.len() - line.trim_start().len()];
    let continued = format!("{indent}    ");
    let mut rows = Vec::new();
    let mut row = String::new();
    for word in line.split_whitespace() {
        if row.is_empty() {
            row = format!("{indent}{word}");
            continue;
        }
        let longer = format!("{row} {word}");
        if width(&longer) <= max_width {
            row = longer;
        } else {
            rows.push(std::mem::replace(&mut row, format!("{continued}{word}")));
        }
    }
    rows.push(row);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;
    use crate::enemy_turn::testing::wounded;
    use crate::game::{Die, Kind, Phase, Pip, Unit, UnitId, Wounds};
    use crate::hex::Hex;
    use crate::rng::doubles::{Script, Zero};
    use crate::view::{
        CameraInput, Framing, OrbitCamera, card_height, hex_corner, placements, world_of,
    };
    use macroquad::math::vec3;

    const SIZES: [(f32, f32); 6] = [
        (1280.0, 800.0),
        (1920.0, 1000.0),
        (1000.0, 700.0),
        (800.0, 600.0),
        (700.0, 500.0),
        (2560.0, 1440.0),
    ];

    /// Explorer id 2 acts first under the all-zero rng (shuffle swaps it to the front); every die is a 1.
    fn explorer_turn() -> Game {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
        ];
        let game = Game::with_units(Board::dungeon(), units, &mut Zero);
        assert!(matches!(
            game.phase,
            Phase::ExplorerActivation { unit: 2, .. }
        ));
        game
    }

    const MOVE_SLOT: usize = 0;
    const ATTACK_SLOT: usize = 1;
    const HEAL_SLOT: usize = 2;
    const HEAVY_ATTACK_SLOT: usize = 2;
    const TEST_HEAL_SLOT: usize = 3;

    /// Unit 2 is active holding one selected die of `value`.
    fn explorer_2_holds(units: Vec<Unit>, value: u8) -> Game {
        let mut game = Game::with_units(Board::dungeon(), units, &mut Zero);
        let dice = vec![Die {
            value,
            spent: false,
        }];
        game.phase = Phase::ExplorerActivation {
            unit: 2,
            dice,
            selected_die: Some(DieRef::Own(0)),
            destiny_spent: 0,
        };
        game
    }

    fn default_view(game: &Game) -> (HudLayout, View) {
        let hud = HudLayout::new(vec2(1280.0, 800.0), true);
        let f = Framing::of(&game.board);
        (
            hud,
            OrbitCamera::framed(&f, &game.board, hud.canvas()).view(&f, hud.canvas()),
        )
    }

    /// The pixel a player clicks to pick unit `id`: partway up its card.
    fn card_px(game: &Game, view: &View, id: UnitId) -> Vec2 {
        let p = placements(game).into_iter().find(|p| p.id == id).unwrap();
        view.project(p.base + vec3(0.0, 0.6 * card_height(p.radius), 0.0))
            .unwrap()
    }

    /// A pixel on the ground of `h` that no card covers.
    fn ground_px(game: &Game, view: &View, h: Hex) -> Vec2 {
        (0..6)
            .map(|k| {
                view.project(hex_corner(world_of(h), k, 0.8 * crate::view::HEX_R))
                    .unwrap()
            })
            .find(|&p| view.pick(p, game) == Some(Pick::Hex(h)))
            .expect("a corner of the tile shows ground")
    }

    fn aim_at(game: &Game, p: Vec2, held: Option<usize>) -> Aim {
        let (hud, view) = default_view(game);
        Aim::resolve(p, &hud, &view, game, &game.uses(), held)
    }

    fn use_on(ability: usize, target: Target) -> Option<Command> {
        Some(Command::Use(AbilityUse { ability, target }))
    }

    #[test]
    fn hovering_an_enemy_initiative_card_gives_its_card_and_the_popup_stays_on_screen() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(2, Kind::UR_GHUL, Hex::from_offset(12, 1)),
            Unit::new(3, Kind::NEGAVOLT, Hex::from_offset(12, 3)),
        ];
        let game = Game::with_units(Board::dungeon(), units, &mut Zero);
        for size in SIZES {
            let hud = HudLayout::new(vec2(size.0, size.1), true);
            let cards: Vec<(Turn, Rect)> = hud
                .initiative_cards(&game)
                .map(|(_, t, r)| (t, r))
                .collect();
            assert_eq!(cards.len(), 3);
            for &(turn, rect) in &cards {
                let unit = game.members(turn)[0];
                let hovered = hud.hovered_enemy(&game, rect.center());
                assert_eq!(hovered.map(|(c, _)| c), stats(unit.kind).card());
                assert_eq!(
                    hovered.map(|(_, r)| r),
                    stats(unit.kind).card().map(|_| rect)
                );
            }
            let rightmost = cards.last().unwrap().1;
            let screen = Rect::new(0.0, 0.0, size.0, size.1);
            for face in hud.enemy_card_popup(rightmost) {
                assert!(
                    screen.contains(face.point()) && screen.contains(face.point() + face.size()),
                    "{size:?}: {face:?}"
                );
                assert!(
                    face.y >= hud.top_bar.bottom(),
                    "{size:?}: under the top bar"
                );
            }
            assert_eq!(hud.hovered_enemy(&game, vec2(5.0, 5.0)), None);
        }
    }

    #[test]
    fn wrap_breaks_at_spaces_to_fit_and_indents_the_rows_after_the_first() {
        let chars = |t: &str| t.len() as f32;
        assert_eq!(wrap("  1 hex: d12", 20.0, chars), ["  1 hex: d12"]);
        assert_eq!(
            wrap("  hit 1 damage, crit 3", 12.0, chars),
            ["  hit 1", "      damage,", "      crit 3"]
        );
        assert_eq!(
            wrap("Taddeus misses", 4.0, chars),
            ["Taddeus", "    misses"],
            "a word wider than a row still shows whole"
        );
    }

    #[test]
    fn clicking_a_friend_or_the_ground_of_its_tile_moves_there_when_there_is_room() {
        let start = Hex::from_offset(1, 1);
        let dest = Hex::from_offset(3, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(4, 1)),
            Unit::new(2, Kind::Explorer, start),
            Unit::new(3, Kind::Explorer, dest),
        ];
        let mut game = explorer_2_holds(units, 6);
        let (_, view) = default_view(&game);
        let move_there = use_on(MOVE_SLOT, Target::Hex(dest));
        assert_eq!(
            aim_at(&game, card_px(&game, &view, 3), None).click(),
            move_there
        );
        let cmd = aim_at(&game, ground_px(&game, &view, dest), None).click();
        assert_eq!(cmd, move_there);
        cmd.unwrap().apply(&mut game, &mut Zero);
        assert_eq!(game.unit(2).unwrap().pos, dest);
    }

    #[test]
    fn ability_states_follow_the_selected_die_and_what_is_in_reach() {
        use AbilityState::{NoDieSelected, NoTarget, Ready, TooLow};
        // Test explorer: Move any, Attack 3+, Heavy attack 3+ (1 hex), Heal any, Heal friends 6.
        let units = |drone: Hex| {
            vec![
                Unit::new(1, Kind::DRONE, drone),
                Unit::new(2, Kind::TestExplorer, Hex::from_offset(1, 1)),
            ]
        };
        let states = |game: &Game| ability_states(game, &game.uses());

        let mut game = explorer_2_holds(units(Hex::from_offset(2, 1)), 2);
        assert_eq!(
            states(&game),
            [Ready, TooLow, TooLow, NoTarget, TooLow],
            "a 2 moves; nobody is wounded"
        );
        if let Phase::ExplorerActivation { selected_die, .. } = &mut game.phase {
            *selected_die = None;
        }
        assert_eq!(states(&game), [NoDieSelected; 5]);

        let far = explorer_2_holds(units(Hex::from_offset(4, 1)), 6);
        assert_eq!(
            states(&far),
            [Ready, Ready, NoTarget, NoTarget, NoTarget],
            "the drone is out of the heavy attack's 1 hex"
        );
        assert_eq!(states(&explorer_turn()).len(), 3, "one per slot");
        game.phase = Phase::Victory;
        assert_eq!(states(&game), []);
    }

    #[test]
    fn the_log_window_shows_the_newest_rows_or_those_scrolled_to() {
        assert_eq!(visible_log_rows(3, 10, 0), 0..3, "a short log shows whole");
        assert_eq!(visible_log_rows(30, 10, 0), 20..30);
        assert_eq!(visible_log_rows(30, 10, 5), 15..25);
        assert_eq!(
            visible_log_rows(30, 10, 99),
            0..10,
            "stops at the oldest row"
        );
        assert_eq!(visible_log_rows(0, 10, 4), 0..0);
    }

    #[test]
    fn a_scrolled_log_keeps_its_lines_as_new_ones_arrive_and_a_followed_one_moves_on() {
        let shown = |s: &LogScroll, total| visible_log_rows(total, 10, s.rows_up());
        let mut log = LogScroll::default();
        log.update(30, 10);
        assert_eq!(shown(&log, 30), 20..30);
        log.update(34, 10);
        assert_eq!(shown(&log, 34), 24..34, "at 0 it follows");

        log.scroll(6);
        log.update(34, 10);
        assert_eq!(shown(&log, 34), 18..28);
        log.update(40, 10);
        assert_eq!(shown(&log, 40), 18..28, "the same rows after 6 more arrive");

        log.scroll(100);
        log.update(40, 10);
        assert_eq!(log.rows_up(), 30, "kept inside the log");
        log.scroll(-100);
        log.update(40, 10);
        assert_eq!(shown(&log, 40), 30..40, "back to following");
        log.scroll(5);
        log.update(4, 10);
        assert_eq!(shown(&log, 4), 0..4, "a new game's short log");
    }

    #[test]
    fn the_wheel_over_the_log_scrolls_it_and_never_zooms_the_camera() {
        let board = Board::dungeon();
        let f = Framing::of(&board);
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), true);
            let c = hud.canvas();
            let zoom = |cursor: Vec2| {
                let mut cam = OrbitCamera::framed(&f, &board, c);
                let before = cam;
                let (rows, wheel) = hud.split_wheel(cursor, 1.0);
                cam.apply(
                    &CameraInput {
                        cursor,
                        wheel,
                        ..Default::default()
                    },
                    0.016,
                    &f,
                    c,
                );
                (rows, cam != before)
            };
            assert_eq!(zoom(hud.log.center()), (3, false), "{w}x{h} over the log");
            assert_eq!(zoom(c.stage.center()), (0, true), "{w}x{h} over the board");
        }
    }

    #[test]
    fn clicking_a_full_friend_tile_changes_nothing() {
        let dest = Hex::from_offset(3, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(3, Kind::Explorer, dest),
            Unit::new(4, Kind::Explorer, dest),
        ];
        let mut game = explorer_2_holds(units, 1);
        let (_, view) = default_view(&game);
        let before = game.phase.clone();
        if let Some(cmd) = aim_at(&game, ground_px(&game, &view, dest), None).click() {
            cmd.apply(&mut game, &mut Zero);
        }
        assert_eq!(game.unit(2).unwrap().pos, Hex::from_offset(1, 1));
        assert_eq!(game.phase, before, "the die is not spent");
    }

    #[test]
    fn clicking_the_ground_of_a_drone_tile_attacks_its_lowest_id_drone() {
        let target = Hex::from_offset(2, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, target),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(4, Kind::DRONE, target),
        ];
        let game = explorer_2_holds(units, 6);
        let (_, view) = default_view(&game);
        let ground = aim_at(&game, ground_px(&game, &view, target), None).click();
        assert_eq!(ground, use_on(ATTACK_SLOT, Target::Unit(1)));
        let card = aim_at(&game, card_px(&game, &view, 4), None).click();
        assert_eq!(card, use_on(ATTACK_SLOT, Target::Unit(4)));
    }

    /// Test explorer 2 holds a 3 beside drone 1, so Attack and Heavy attack both fit the drone.
    fn two_attacks_fit_drone_1() -> (Game, Vec2) {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(2, 1)),
            Unit::new(2, Kind::TestExplorer, Hex::from_offset(1, 1)),
        ];
        let game = explorer_2_holds(units, 3);
        let (_, view) = default_view(&game);
        let drone = card_px(&game, &view, 1);
        (game, drone)
    }

    #[test]
    fn a_plain_click_uses_the_first_ability_that_fits_and_a_held_key_the_other() {
        let (game, drone) = two_attacks_fit_drone_1();
        assert_eq!(
            aim_at(&game, drone, None).click(),
            use_on(ATTACK_SLOT, Target::Unit(1))
        );
        assert_eq!(
            aim_at(&game, drone, Some(HEAVY_ATTACK_SLOT)).click(),
            use_on(HEAVY_ATTACK_SLOT, Target::Unit(1))
        );
    }

    #[test]
    fn a_held_key_that_fits_nothing_under_the_cursor_falls_back_to_the_first_ability() {
        let (game, drone) = two_attacks_fit_drone_1();
        assert_eq!(
            aim_at(&game, drone, Some(MOVE_SLOT)).click(),
            use_on(ATTACK_SLOT, Target::Unit(1)),
            "move does not take a unit"
        );
        assert_eq!(
            aim_at(&game, drone, Some(TEST_HEAL_SLOT)).click(),
            use_on(ATTACK_SLOT, Target::Unit(1)),
            "heal does not take a drone"
        );
    }

    #[test]
    fn the_cursor_label_names_the_ability_a_click_uses_and_the_key_for_the_other() {
        let (game, drone) = two_attacks_fit_drone_1();
        let uses = game.uses();
        assert_eq!(
            aim_at(&game, drone, None).label(&uses, &game).as_deref(),
            Some("Attack · 1 hex · 67% hit · 33% crit · hold C: Heavy attack")
        );
        assert_eq!(
            aim_at(&game, drone, Some(HEAVY_ATTACK_SLOT))
                .label(&uses, &game)
                .as_deref(),
            Some("Heavy attack · 1 hex · 67% hit · 33% crit · hold X: Attack")
        );
        let (_, view) = default_view(&game);
        let open_hex = ground_px(&game, &view, Hex::from_offset(1, 2));
        assert_eq!(
            aim_at(&game, open_hex, None).label(&uses, &game).as_deref(),
            Some("Move")
        );
        let far_hex = ground_px(&game, &view, Hex::from_offset(12, 1));
        assert_eq!(aim_at(&game, far_hex, None).label(&uses, &game), None);
    }

    #[test]
    fn clicking_a_wounded_friend_on_your_hex_never_heals_it() {
        let home = Hex::from_offset(1, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, home),
            wounded(3, Kind::Explorer, home),
        ];
        let game = explorer_2_holds(units, 6);
        let (_, view) = default_view(&game);
        let click = aim_at(&game, card_px(&game, &view, 3), None).click();
        assert_eq!(click, None, "no heal and no move onto your own hex");
    }

    #[test]
    fn a_wounded_explorer_clicking_its_own_card_or_tile_heals_itself() {
        let home = Hex::from_offset(1, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            wounded(2, Kind::Explorer, home),
        ];
        let mut game = explorer_2_holds(units, 1);
        let (_, view) = default_view(&game);
        let heal_self = use_on(HEAL_SLOT, Target::Unit(2));
        assert_eq!(
            aim_at(&game, ground_px(&game, &view, home), None).click(),
            heal_self
        );
        let cmd = aim_at(&game, card_px(&game, &view, 2), None).click();
        assert_eq!(cmd, heal_self);
        cmd.unwrap().apply(&mut game, &mut Zero);
        assert_eq!(game.unit(2).unwrap().wounds(), Some(Wounds::default()));
        assert!(matches!(
            &game.phase,
            Phase::ExplorerActivation { dice, .. } if dice[0].spent
        ));
    }

    #[test]
    fn clicking_a_wounded_friend_moves_onto_its_hex() {
        let friend_hex = Hex::from_offset(2, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
            wounded(3, Kind::Explorer, friend_hex),
        ];
        let game = explorer_2_holds(units, 6);
        let (_, view) = default_view(&game);
        assert_eq!(
            aim_at(&game, card_px(&game, &view, 3), None).click(),
            use_on(MOVE_SLOT, Target::Hex(friend_hex))
        );
    }

    fn inside(outer: Rect, r: Rect) -> bool {
        outer.contains(r.point()) && outer.contains(vec2(r.right(), r.bottom()) - 0.01)
    }

    #[test]
    fn layout_is_inside_the_window_and_non_overlapping_at_every_size() {
        for (w, h) in SIZES {
            for open in [true, false] {
                let l = HudLayout::new(vec2(w, h), open);
                let screen = Rect::new(0.0, 0.0, w, h);
                let mut rects = vec![l.header, l.abilities, l.end_button, l.log, l.help_key];
                rects.extend(l.dice);
                rects.extend(l.destiny);
                for r in &rects {
                    assert!(inside(screen, *r), "{w}x{h} {r:?}");
                }
                for (i, a) in rects.iter().enumerate() {
                    for b in &rects[i + 1..] {
                        assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                    }
                }
                for r in l
                    .dice
                    .iter()
                    .chain(&l.destiny)
                    .chain([&l.end_button, &l.abilities])
                {
                    assert!(inside(l.sheet, *r), "{w}x{h} {r:?} on the sheet");
                }
                assert!(
                    l.destiny_label.x < l.destiny[0].x,
                    "{w}x{h} the Destiny label sits left of the pool"
                );
                assert!(inside(l.top_bar, l.help_key) && inside(screen, l.help));
                let last_card = 124.0 + 11.0 * 58.0 + 50.0;
                assert!(
                    last_card * l.scale < l.help_key.x,
                    "{w}x{h} twelve initiative cards clear the help key"
                );
                let c = l.canvas();
                assert!(c.stage.x >= l.sheet.right() && c.stage.right() <= l.log.x);
                assert!(c.stage.y >= l.top_bar.bottom());
                assert!(
                    c.stage.w > 0.35 * w && c.stage.h > 0.35 * h,
                    "{w}x{h} stage {:?}",
                    c.stage
                );
                assert_eq!(
                    l.log_rows() >= 20,
                    open,
                    "{w}x{h} the open log shows 20 rows"
                );
            }
        }
    }

    #[test]
    fn every_roster_explorers_abilities_fit_the_sheet_at_every_size() {
        for (w, h) in SIZES {
            let l = HudLayout::new(vec2(w, h), true);
            for c in crate::roster::ROSTER.characters() {
                let rows = ability_rows(l.abilities, &c.loadout.facts(), l.scale);
                let last = rows.last().unwrap().rect;
                assert!(last.bottom() <= l.abilities.bottom(), "{w}x{h} {}", c.name);
                for pair in rows.windows(2) {
                    assert!(pair[0].rect.bottom() <= pair[1].rect.y, "{}", c.name);
                }
            }
        }
    }

    #[test]
    fn an_attack_row_has_a_line_per_band_and_a_tag_line() {
        let c = &crate::roster::ROSTER.characters()[1];
        let facts = c.loadout.facts();
        let rows = ability_rows(Rect::new(0.0, 0.0, 300.0, 600.0), &facts, 1.0);
        let lines: Vec<(usize, bool)> = rows
            .iter()
            .map(|r| (r.bands.len(), r.tags.is_some()))
            .collect();
        assert_eq!(c.name, "Taddeus the Purifier");
        assert_eq!(
            lines,
            [(0, false), (2, true), (3, true), (0, false), (0, false)]
        );
        let stubber = &rows[1];
        assert!(stubber.header.bottom() <= stubber.bands[0].y);
        assert!(stubber.bands[1].bottom() <= stubber.tags.unwrap().y);
    }

    #[test]
    fn the_log_draws_its_round_lines_as_rules() {
        let game = explorer_turn();
        let rounds: Vec<u32> = game.log.iter().filter_map(|l| log_round(l)).collect();
        assert_eq!(rounds, [1]);
        assert_eq!(log_round("Drone 1 rolls -- Round 2 --"), None);
    }

    #[test]
    fn the_log_tab_folds_the_log_and_the_board_gets_its_room() {
        for (w, h) in SIZES {
            let open = HudLayout::new(vec2(w, h), true);
            let folded = HudLayout::new(vec2(w, h), false);
            assert_eq!(open.hit(open.log_tab.center()), Some(HudHit::LogTab));
            assert_eq!(folded.hit(folded.log.center()), Some(HudHit::LogTab));
            assert_eq!(open.hit(open.log_body.center()), Some(HudHit::Log));
            assert_eq!(open.hit(open.help_key.center()), Some(HudHit::Help));
            assert!(folded.canvas().stage.w > open.canvas().stage.w + 200.0 * open.scale);
            assert_eq!(folded.log_rows(), 0);
        }
    }

    #[test]
    fn clicks_on_hud_never_reach_the_board() {
        let mut game = explorer_turn();
        let f = Framing::of(&game.board);
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), true);
            let view = OrbitCamera::framed(&f, &game.board, hud.canvas()).view(&f, hud.canvas());
            let d2 = hud.dice[2].center();
            assert_eq!(
                Aim::resolve(d2, &hud, &view, &game, &[], None).click(),
                Some(Command::SelectDie(DieRef::Own(2)))
            );
            for i in 0..DESTINY_DICE {
                assert_eq!(
                    Aim::resolve(hud.destiny[i].center(), &hud, &view, &game, &[], None).click(),
                    Some(Command::SelectDie(DieRef::Destiny(i)))
                );
            }
            let e = hud.end_button.center();
            assert_eq!(
                Aim::resolve(e, &hud, &view, &game, &[], None).click(),
                Some(Command::EndActivation)
            );
            for p in [hud.log_body.center(), hud.log_tab.center()] {
                assert_eq!(Aim::resolve(p, &hud, &view, &game, &[], None).click(), None);
            }
            let sheet_gap = vec2(hud.sheet.right() - 2.0, hud.abilities.center().y);
            assert_eq!(
                Aim::resolve(sheet_gap, &hud, &view, &game, &[], None),
                Aim::Hud(HudHit::Chrome)
            );
        }
        game.phase = Phase::Victory;
        let hud = HudLayout::new(vec2(1280.0, 800.0), true);
        let view = OrbitCamera::default().view(&f, hud.canvas());
        assert_eq!(
            Aim::resolve(hud.dice[0].center(), &hud, &view, &game, &[], None),
            Aim::Nothing
        );
    }

    /// The whole input path minus the window: pixel -> Aim -> Command -> Game.
    #[test]
    fn click_path_moves_through_an_orbited_camera() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in [(1280.0, 800.0), (1900.0, 1000.0), (800.0, 600.0)] {
            for yaw in [0.0, 1.0, 2.5, 4.0, 5.5] {
                let mut game = explorer_turn();
                let hud = HudLayout::new(vec2(w, h), true);
                let mut cam = OrbitCamera::default(); // zoom 1 keeps the whole board on stage at any yaw
                let orbit = CameraInput {
                    orbit_drag_px: vec2(-yaw / 0.006, 0.0),
                    ..Default::default()
                };
                cam.apply(&orbit, 0.0, &f, hud.canvas());
                let view = cam.view(&f, hud.canvas());

                let click = |game: &mut Game, p: Vec2| {
                    let cmd = Aim::resolve(p, &hud, &view, game, &game.uses(), None).click();
                    if let Some(c) = cmd {
                        c.apply(game, &mut Zero);
                    }
                    cmd
                };
                // Select die 0, click a hex two steps east of the explorer.
                click(&mut game, hud.dice[0].center());
                let dest = Hex::from_offset(3, 1);
                let p = view.project(world_of(dest)).unwrap();
                assert_eq!(
                    click(&mut game, p),
                    use_on(MOVE_SLOT, Target::Hex(dest)),
                    "{w}x{h} yaw {yaw}"
                );
                assert_eq!(game.unit(2).unwrap().pos, dest);
            }
        }
    }

    #[test]
    fn click_path_attacks_a_drone_through_a_zoomed_and_panned_camera() {
        let target = Hex::from_offset(2, 1);
        let mut game = Game::with_units(
            Board::dungeon(),
            vec![
                Unit::new(1, Kind::DRONE, target),
                Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
            ],
            &mut Zero,
        );
        let dice = vec![Die {
            value: 6,
            spent: false,
        }];
        game.phase = Phase::ExplorerActivation {
            unit: 2,
            dice,
            selected_die: None,
            destiny_spent: 0,
        };
        let f = Framing::of(&game.board);
        let hud = HudLayout::new(vec2(1280.0, 800.0), true);
        let c = hud.canvas();
        let mut cam = OrbitCamera::framed(&f, &game.board, c);
        let toward = cam.view(&f, c).project(world_of(target)).unwrap();
        for _ in 0..12 {
            cam.apply(
                &CameraInput {
                    cursor: toward,
                    wheel: 1.0,
                    ..Default::default()
                },
                0.016,
                &f,
                c,
            );
        }
        let mid = c.stage.center();
        cam.apply(
            &CameraInput {
                cursor: mid,
                pan_drag_px: vec2(80.0, 40.0),
                ..Default::default()
            },
            0.016,
            &f,
            c,
        );
        let view = cam.view(&f, c);

        let mut a_hit = Script(vec![4]);
        for p in [hud.dice[0].center(), card_px(&game, &view, 1)] {
            if let Some(cmd) = Aim::resolve(p, &hud, &view, &game, &game.uses(), None).click() {
                cmd.apply(&mut game, &mut a_hit);
            }
        }
        assert!(
            game.unit(1)
                .is_none_or(|u| u.pips().contains(&Pip::EnemyWound)),
            "drone took the hit"
        );
    }
}
