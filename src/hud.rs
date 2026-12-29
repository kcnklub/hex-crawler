//! HUD geometry, click and wheel resolution, the log drawer's scroll and the fading log feed,
//! whether each of the active explorer's abilities is usable now, and `CardPick`, acting by
//! clicking an ability card first. Pure: no drawing, no device reads.

use std::ops::Range;

use macroquad::input::KeyCode;
use macroquad::math::{Rect, Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::ability::{Effect, MAX_ABILITIES, Target};
use crate::attack::Chance;
use crate::encounter::{AbilityUse, DESTINY_DICE, DieRef, Encounter, Turn, UnitId, stats};
use crate::enemy::Card;
use crate::gear::{FreeAction, Gear, MAX_HAND, Play, WARES};
use crate::phone_hud;
use crate::rng::Rng;
use crate::roster::MAX_ACTION_DICE;
use crate::stats::{Finished, Summary, Tally};
use crate::table::Step;
use crate::touch::TouchFrame;
use crate::view::{Canvas, Pick, View};

/// Everything the HUD occupies, derived from the live window size, whether the log drawer is
/// open and how far each ability card is raised. Drawing and hit-testing both read these
/// rects, so they cannot disagree. Design size is 1280x800 (`scale == 1`).
#[derive(Clone, Copy, Debug)]
pub struct HudLayout {
    pub screen: Vec2,
    pub scale: f32,
    /// Text is never drawn smaller than this. 0 on the desktop.
    pub min_text: f32,
    /// How far outside a die, card or tab a tap still counts. 0 on the desktop.
    pub tap_margin: f32,
    /// The scale of the units' nameplates, and of the log and its feed.
    pub plate_scale: f32,
    pub log_scale: f32,
    /// The part of the window the board is centred in.
    pub stage: Rect,
    /// The initiative strip across the top.
    pub top_bar: Rect,
    pub top_text: TopText,
    pub turns: TurnStrip,
    /// The player's hand along the bottom: medallion, dice, ability cards, Destiny and End.
    pub hand: Rect,
    /// The active explorer's round portrait.
    pub medallion: Rect,
    /// Where the explorer's name and wounds go. `None` puts them under the portrait.
    pub name: Option<Rect>,
    pub dice: [Rect; MAX_ACTION_DICE],
    pub cards: HandCards,
    /// The round's Destiny pool, above the End button.
    pub destiny: [Rect; DESTINY_DICE],
    /// Where the Destiny label starts, on its baseline, and where the count of Destiny dice
    /// used ends on the same line.
    pub destiny_label: Vec2,
    pub destiny_count_right: f32,
    pub end_button: Rect,
    /// The row of key caps over the board's bottom right, left of the log tab. `None` where
    /// there is no keyboard; every other key cap goes with it.
    pub help: Option<Rect>,
    /// The small tab that opens and closes the log drawer.
    pub log_tab: Rect,
    /// The newest log lines float here, over the board's bottom left, bottom row last.
    pub feed: Rect,
    pub feed_lines: usize,
    /// The line over the board's bottom edge saying what the next tap does.
    pub prompt: Option<Rect>,
    /// What is open to read. The layout makes room for it.
    pub reading: Reading,
    /// The open log drawer, where the wheel scrolls the log. `None` while it is closed.
    pub log: Option<Rect>,
    /// How far each ability card is raised this frame.
    pub lift: HandLift,
    /// The dice the pay banner offers, in its order. Empty while it is closed.
    pub paying: [Option<DieRef>; MAX_ACTION_DICE + DESTINY_DICE],
    /// Where the tiles down the board's left edge go.
    pub tiles: TileColumns,
    /// The one-use gear of the shown explorer, a tile for each kind.
    pub gear: [Option<Gear>; WARES.len()],
    /// Whether the active explorer has a free action to do or skip.
    pub free: bool,
}

/// Tiles in columns, filled top to bottom and then left to right.
#[derive(Clone, Copy, Debug)]
pub struct TileColumns {
    pub first: Rect,
    /// From one tile to the next, across and down.
    pub step: Vec2,
    pub rows: usize,
}

impl TileColumns {
    fn place(&self, n: usize) -> Rect {
        let across = (n / self.rows) as f32 * self.step.x;
        let down = (n % self.rows) as f32 * self.step.y;
        self.first.offset(vec2(across, down))
    }
}

/// Which arrangement of the HUD fits this window and the way it is being played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudForm {
    Desktop,
    /// A phone held upright.
    Portrait,
    /// A phone held sideways.
    Landscape,
}

/// A touch screen whose short side is under this is a phone. The smallest tablets are 744.
const MAX_PHONE_SHORT_SIDE: f32 = 540.0;

impl HudForm {
    /// `touching` when a finger was the last input used. A mouse keeps the desktop HUD at any
    /// window size.
    pub fn of(screen: Vec2, touching: bool) -> HudForm {
        if !touching || screen.x.min(screen.y) >= MAX_PHONE_SHORT_SIDE {
            HudForm::Desktop
        } else if screen.y > screen.x {
            HudForm::Portrait
        } else {
            HudForm::Landscape
        }
    }
}

/// How the hand shows the ability cards.
#[derive(Clone, Copy, Debug)]
pub enum HandCards {
    /// Whole cards across this rect when tucked, mostly below the screen's bottom edge. They
    /// rise over the board to be read.
    Fan(Rect),
    /// A small card per slot with its name and cost, which never moves. The rules of the one
    /// opened show in `facts`.
    Plaques { grid: PlaqueGrid, facts: Rect },
}

/// The rows a phone's ability cards and End Turn fill, reading left to right, End Turn last.
#[derive(Clone, Copy, Debug)]
pub struct PlaqueGrid {
    pub area: Rect,
    pub gap: f32,
    /// How many to a row for a hand of up to `MAX_ABILITIES` cards, and for a bigger one.
    pub columns: usize,
    pub full_columns: usize,
}

impl PlaqueGrid {
    /// Where the cards of a hand of `cards` go, with the places left empty, and End Turn's place.
    /// In a bigger hand End Turn is as wide as two cards.
    pub fn places(&self, cards: usize) -> (Vec<Rect>, Rect) {
        let (columns, slots, end_w) = match cards <= MAX_ABILITIES {
            true => (self.columns, MAX_ABILITIES, 1),
            false => (self.full_columns, MAX_HAND, 2),
        };
        let rows = (slots + end_w).div_ceil(columns);
        let step = vec2(
            (self.area.w + self.gap) / columns as f32,
            (self.area.h + self.gap) / rows as f32,
        );
        let place = |i: usize, wide: usize| {
            Rect::new(
                self.area.x + (i % columns) as f32 * step.x,
                self.area.y + (i / columns) as f32 * step.y,
                wide as f32 * step.x - self.gap,
                step.y - self.gap,
            )
        };
        let end = place(slots, end_w);
        ((0..slots).map(|i| place(i, 1)).collect(), end)
    }
}

/// What this window has open to read, one thing at a time. The desktop opens only the log,
/// since hovering shows the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    #[default]
    Nothing,
    Log,
    /// The card of the enemies who take this turn.
    Enemy(Turn),
    /// The rules of the ability card in loadout slot `slot`.
    Ability {
        explorer: UnitId,
        slot: usize,
    },
    /// What a piece of `explorer`'s one-use gear does.
    Gear {
        explorer: UnitId,
        gear: Gear,
    },
}

impl Reading {
    /// Opens `what`, or closes it if it is open.
    pub fn toggled(self, what: Reading) -> Reading {
        match self == what {
            true => Reading::Nothing,
            false => what,
        }
    }

    /// Closes an ability card once the hand shows another explorer's, a piece of gear once it is
    /// used up too, and an enemy card once those enemies are gone.
    pub fn checked(self, encounter: &Encounter) -> Reading {
        let open = match self {
            Reading::Ability { explorer, .. } => {
                encounter.shown_explorer().map(|e| e.id) == Some(explorer)
            }
            Reading::Gear { explorer, gear } => {
                encounter.shown_explorer().map(|e| e.id) == Some(explorer)
                    && encounter
                        .one_use_gear(explorer)
                        .iter()
                        .any(|&(g, _)| g == gear)
            }
            Reading::Enemy(turn) => !encounter.members(turn).is_empty(),
            Reading::Nothing | Reading::Log => true,
        };
        match open {
            true => self,
            false => Reading::Nothing,
        }
    }
}

/// Where a line of text starts, or ends when it is set from the right, and its font size.
#[derive(Clone, Copy, Debug)]
pub struct TextSpot {
    pub at: Vec2,
    pub size: f32,
}

/// Where the top bar's words go.
#[derive(Clone, Copy, Debug)]
pub struct TopText {
    pub round: TextSpot,
    /// The encounter's number, on its own line. `None` puts it before the threat.
    pub encounter: Option<TextSpot>,
    pub threat: TextSpot,
    /// The gold line under the round.
    pub rule_y: Option<f32>,
    /// The right end of the line saying whose turn it is.
    pub turn: Option<TextSpot>,
}

/// Where the initiative cards sit in the top bar.
#[derive(Clone, Copy, Debug)]
pub struct TurnStrip {
    pub first: Rect,
    /// From one card's left edge to the next one's.
    pub step: f32,
    /// The cards shrink when they would pass this.
    pub right: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudHit {
    Die(DieRef),
    /// This card of the hand.
    Card(usize),
    /// The n-th die on the pay banner, in `CardPick::paying` order.
    PayDie(usize),
    /// The n-th tile of one-use gear, in `Encounter::one_use_gear` order.
    Gear(usize),
    /// The n-th tile of one-use gear on a phone, whose rules are not open: a tap opens them.
    OpenGear(usize),
    /// The free action's tile: a click skips it.
    SkipFree,
    EndButton,
    /// The log tab: a click opens or closes the drawer.
    LogTab,
    /// The open log drawer: the wheel or a drag scrolls it, and a click does nothing.
    Log,
    /// The enemy card open over a phone's board: a drag scrolls it, and a tap closes it.
    EnemyCard,
    /// Bars and hand: swallow the click so it never reaches the board.
    Chrome,
}

/// Log lines the feed keeps, and the drawer's row height and header, at scale 1.
const FEED_LINES: usize = 4;
const LOG_ROW: f32 = 21.0;
const LOG_HEADER: f32 = 46.0;
/// Widest and narrowest an ability card gets at scale 1. Below the narrowest they overlap.
const MAX_CARD_W: f32 = 160.0;
const MIN_CARD_W: f32 = 112.0;
const CARD_GAP: f32 = 8.0;
/// An ability card's height, how much of a tucked card shows above the screen's bottom edge,
/// and the gap under a raised one, at scale 1.
const CARD_H: f32 = 162.0;
const CARD_PEEK: f32 = 48.0;
const CARD_RAISED_GAP: f32 = 6.0;
const HAND_H: f32 = 130.0;
/// The width of one face of an enemy card at scale 1.
pub const FACE_W: f32 = 440.0;

impl HudLayout {
    /// The layout for this window. `touching` as for `HudForm::of`.
    pub fn for_input(screen: Vec2, touching: bool, reading: Reading) -> HudLayout {
        let form = HudForm::of(screen, touching);
        let log_open = reading == Reading::Log;
        // A card tapped open closes when a mouse takes over.
        let reading = match form == HudForm::Desktop && !log_open {
            true => Reading::Nothing,
            false => reading,
        };
        let layout = match form {
            HudForm::Desktop => HudLayout::new(screen, log_open),
            HudForm::Portrait => phone_hud::portrait(screen, log_open),
            HudForm::Landscape => phone_hud::landscape(screen, log_open),
        };
        HudLayout { reading, ..layout }
    }

    /// Whether this is a phone's layout, where a finger does everything and never hovers.
    pub fn is_phone(&self) -> bool {
        matches!(self.cards, HandCards::Plaques { .. })
    }

    /// The desktop layout.
    pub fn new(screen: Vec2, log_open: bool) -> HudLayout {
        let s = (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6);
        let m = 16.0 * s;
        let top_bar = Rect::new(0.0, 0.0, screen.x, 80.0 * s);
        let hand = Rect::new(0.0, screen.y - HAND_H * s, screen.x, HAND_H * s);
        let y = hand.y;
        let medallion = Rect::new(m + 14.0 * s, y + 10.0 * s, 64.0 * s, 64.0 * s);
        let die = 54.0 * s;
        let dice_x = m + 110.0 * s;
        let dice = std::array::from_fn(|i| {
            Rect::new(dice_x + i as f32 * (die + 8.0 * s), y + 44.0 * s, die, die)
        });
        let tray_w = 180.0 * s;
        let tray_x = screen.x - m - tray_w;
        let small_die = 30.0 * s;
        let destiny = std::array::from_fn(|i| {
            Rect::new(
                tray_x + i as f32 * (small_die + 7.5 * s),
                y + 30.0 * s,
                small_die,
                small_die,
            )
        });
        let end_button = Rect::new(tray_x, y + 68.0 * s, tray_w, 50.0 * s);
        let cards_x = dice[MAX_ACTION_DICE - 1].right() + 18.0 * s;
        let cards = Rect::new(
            cards_x,
            screen.y - CARD_PEEK * s,
            (tray_x - 18.0 * s - cards_x).max(MIN_CARD_W * s),
            CARD_H * s,
        );
        let log_tab = Rect::new(screen.x - m - 74.0 * s, y - 34.0 * s, 74.0 * s, 26.0 * s);
        let help_w = 440.0 * s;
        let help = Rect::new(log_tab.x - 10.0 * s - help_w, log_tab.y, help_w, log_tab.h);
        let feed_h = FEED_LINES as f32 * LOG_ROW * s;
        let feed = Rect::new(
            m,
            y - 12.0 * s - feed_h,
            (help.x - 2.0 * m).max(0.0),
            feed_h,
        );
        let left = 22.0 * s;
        let top_text = TopText {
            round: TextSpot {
                at: vec2(left, 42.0 * s),
                size: 24.0 * s,
            },
            encounter: None,
            threat: TextSpot {
                at: vec2(left, 68.0 * s),
                size: 14.0 * s,
            },
            rule_y: Some(52.0 * s),
            turn: Some(TextSpot {
                at: vec2(screen.x - left, 40.0 * s),
                size: 19.0 * s,
            }),
        };
        let turns = TurnStrip {
            first: Rect::new(150.0 * s, 6.0 * s, 50.0 * s, 72.0 * s),
            step: 58.0 * s,
            right: f32::INFINITY,
        };
        let log_top = top_bar.bottom() + 10.0 * s;
        let log_w = (380.0 * s).min(0.5 * screen.x);
        let drawer = Rect::new(
            screen.x - m - log_w,
            log_top,
            log_w,
            (log_tab.y - 8.0 * s - log_top).max(LOG_HEADER * s),
        );
        HudLayout {
            screen,
            scale: s,
            min_text: 0.0,
            tap_margin: 0.0,
            plate_scale: s,
            log_scale: s,
            stage: Rect::new(
                0.0,
                top_bar.bottom(),
                screen.x,
                (hand.y - top_bar.bottom()).max(1.0),
            ),
            top_bar,
            top_text,
            turns,
            hand,
            medallion,
            name: None,
            dice,
            cards: HandCards::Fan(cards),
            destiny,
            destiny_label: vec2(tray_x, y + 22.0 * s),
            destiny_count_right: destiny[DESTINY_DICE - 1].right(),
            end_button,
            help: Some(help),
            log_tab,
            feed,
            feed_lines: FEED_LINES,
            prompt: None,
            reading: Reading::Nothing,
            log: log_open.then_some(drawer),
            lift: HandLift::default(),
            paying: Default::default(),
            tiles: TileColumns {
                first: Rect::new(feed.x, top_bar.bottom() + 10.0 * s, 196.0 * s, 38.0 * s),
                step: vec2(204.0, 44.0) * s,
                rows: WARES.len(),
            },
            gear: Default::default(),
            free: false,
        }
    }

    /// A font size, kept large enough to read.
    pub fn text(&self, size: f32) -> f32 {
        size.max(self.min_text)
    }

    /// The hand with the cards in `lift`, each raised that far.
    pub fn with_lift(self, lift: HandLift) -> HudLayout {
        let end_button = match self.cards {
            HandCards::Fan(_) => self.end_button,
            HandCards::Plaques { grid, .. } => grid.places(lift.cards()).1,
        };
        HudLayout {
            lift,
            end_button,
            ..self
        }
    }

    /// Opens the pay banner with `dice`, or closes it with none.
    pub fn with_paying(self, dice: &[DieRef]) -> HudLayout {
        let mut paying = [None; MAX_ACTION_DICE + DESTINY_DICE];
        for (slot, &die) in paying.iter_mut().zip(dice) {
            *slot = Some(die);
        }
        HudLayout { paying, ..self }
    }

    /// This layout with the tiles of one-use gear of the explorer `encounter` shows, and of
    /// their free action.
    pub fn with_gear(self, encounter: &Encounter) -> HudLayout {
        let left =
            (encounter.shown_explorer()).map_or(Vec::new(), |e| encounter.one_use_gear(e.id));
        let mut gear = [None; WARES.len()];
        for (tile, &(kind, _)) in gear.iter_mut().zip(&left) {
            *tile = Some(kind);
        }
        HudLayout {
            gear,
            free: encounter.free_action().is_some(),
            ..self
        }
    }

    /// The pay banner. Over a fan it is a row of die buttons under a line of text, centred over
    /// the ability cards and above a raised one, so it covers neither them nor the dice. With
    /// plaques it is a frame around the hand's own dice, and those are the buttons.
    pub fn pay_banner(&self) -> Option<PayBanner> {
        let paying = self.paying.iter().flatten();
        let n = paying.clone().count();
        if n == 0 {
            return None;
        }
        let s = self.scale;
        let cards = match self.cards {
            HandCards::Fan(cards) => cards,
            HandCards::Plaques { .. } => {
                let (first, last) = (self.dice[0], self.destiny[DESTINY_DICE - 1]);
                let out = 4.0 * s;
                return Some(PayBanner {
                    card: Rect::new(
                        first.x - out,
                        first.y - out,
                        last.right() - first.x + 2.0 * out,
                        last.bottom() - first.y + 2.0 * out,
                    ),
                    line_y: None,
                    dice: paying.map(|&die| self.die(die)).collect(),
                });
            }
        };
        let (die, gap, pad, line_h) = (44.0 * s, 10.0 * s, 14.0 * s, 26.0 * s);
        let row_w = n as f32 * die + (n - 1) as f32 * gap;
        let w = (row_w + 2.0 * pad).max(300.0 * s).min(self.screen.x);
        let h = pad + line_h + die + pad;
        let raised_top = self.screen.y - (CARD_RAISED_GAP + CARD_H) * s;
        let x = (cards.center().x - w / 2.0).clamp(0.0, self.screen.x - w);
        let card = Rect::new(x, raised_top - 10.0 * s - h, w, h);
        let row_x = card.center().x - row_w / 2.0;
        let dice = (0..n)
            .map(|i| {
                let x = row_x + i as f32 * (die + gap);
                Rect::new(x, card.bottom() - pad - die, die, die)
            })
            .collect();
        Some(PayBanner {
            card,
            line_y: Some(card.y + pad + 0.7 * line_h),
            dice,
        })
    }

    /// Whether the pay banner's buttons are the hand's own dice, so none of them is raised.
    pub fn pays_in_hand(&self) -> bool {
        self.pay_banner().is_some_and(|b| b.line_y.is_none())
    }

    fn die(&self, die: DieRef) -> Rect {
        match die {
            DieRef::Own(i) => self.dice[i],
            DieRef::Destiny(i) => self.destiny[i],
        }
    }

    /// The banner that offers the host an away player's explorers, over the bottom of the board.
    /// It is clear of the End button, so a second click never ends the turn just taken over.
    pub fn take_over_banner(&self) -> TakeOverBanner {
        let s = match self.is_phone() {
            true => 1.0,
            false => self.scale,
        };
        let (w, h) = (300.0 * s, 102.0 * s);
        let bottom = self.stage.bottom() - 48.0 * s;
        let card = Rect::new(self.stage.center().x - w / 2.0, bottom - h, w, h);
        TakeOverBanner {
            card,
            scale: s,
            line_y: card.y + 30.0 * s,
            button: Rect::new(
                card.center().x - 80.0 * s,
                card.y + 44.0 * s,
                160.0 * s,
                44.0 * s,
            ),
        }
    }

    /// The tile that says what the active explorer can do for free, before the gear.
    pub fn free_tile(&self) -> Option<Rect> {
        (self.free && !self.covers_board()).then(|| self.tiles.place(0))
    }

    /// One tile per kind of one-use gear, down the board's left edge. A phone hides them during a
    /// free action, when they do nothing and could cover its targets.
    pub fn gear_tiles(&self) -> Vec<Rect> {
        if self.covers_board() || (self.is_phone() && self.free) {
            return Vec::new();
        }
        let first = usize::from(self.free);
        (0..self.gear.iter().flatten().count())
            .map(|i| self.tiles.place(first + i))
            .collect()
    }

    /// The part of the window left for the 3D picture, between the bars.
    pub fn canvas(&self) -> Canvas {
        Canvas {
            size: self.screen,
            stage: self.stage,
        }
    }

    /// The roll banner's scale. A phone's is smaller, leaving the board in view.
    pub fn roll_banner_scale(&self) -> f32 {
        match self.is_phone() {
            true => (0.72 / 390.0 * self.stage.w).clamp(0.68, 0.72),
            false => self.scale,
        }
    }

    /// How many rows a caption over the roll banner's dice may take.
    pub fn roll_caption_rows(&self) -> usize {
        if self.is_phone() { 2 } else { 1 }
    }

    /// From one row of a roll caption to the next.
    pub fn roll_caption_step(&self) -> f32 {
        1.1 * self.text(12.0 * self.roll_banner_scale())
    }

    /// The roll banner's card over the top of the board, wide enough for `content_w` of dice
    /// or title where the window allows, and tall enough for `caption_rows` over the dice.
    pub fn roll_banner(&self, content_w: f32, caption_rows: usize) -> Rect {
        let s = self.roll_banner_scale();
        let h = 214.0 * s + caption_rows.saturating_sub(1) as f32 * self.roll_caption_step();
        self.over_board_top(content_w + 64.0 * s, h)
    }

    /// The card that announces a round, where the roll banner goes and much shorter than it.
    pub fn round_banner(&self) -> Rect {
        let s = self.roll_banner_scale();
        self.over_board_top(400.0 * s, 124.0 * s)
    }

    /// A `w` by `h` card centred over the top of the board, narrower where the board is.
    fn over_board_top(&self, w: f32, h: f32) -> Rect {
        let s = self.roll_banner_scale();
        let stage = self.stage;
        let w = w.min(stage.w - 24.0 * s);
        Rect::new(stage.center().x - w / 2.0, stage.y + 14.0 * s, w, h)
    }

    /// The part of the board the roll banner leaves free, where a close-up shows its strike.
    pub fn close_up_area(&self) -> Rect {
        let stage = self.stage;
        let top = self.roll_banner(0.0, self.roll_caption_rows()).bottom();
        Rect::new(stage.x, top, stage.w, (stage.bottom() - top).max(1.0))
    }

    /// One rect per card in `lift`. A fan's are left to right and centred, each raised by its
    /// lift. They share the room up to `MAX_CARD_W` each, and overlap once they would be
    /// narrower than `MIN_CARD_W`.
    pub fn ability_cards(&self) -> Vec<Rect> {
        let lifts = self.lift.0.iter().map_while(|&a| a);
        let tucked = match self.cards {
            HandCards::Fan(cards) => cards,
            HandCards::Plaques { grid, .. } => {
                let cards = lifts.count();
                let mut places = grid.places(cards).0;
                places.truncate(cards);
                return places;
            }
        };
        let raised_y = self.screen.y - CARD_RAISED_GAP * self.scale - tucked.h;
        let rise = tucked.y - raised_y;
        deal_cards(tucked, lifts.clone().count(), self.scale)
            .into_iter()
            .zip(lifts)
            .map(|(r, a)| Rect {
                y: r.y - a * rise,
                ..r
            })
            .collect()
    }

    /// The ability card under `mouse`: the last drawn one whose rect, raised or tucked,
    /// contains it. Counting the tucked rect keeps a card raised while the cursor is below it.
    /// On a phone it is the card tapped open.
    pub fn hovered_card(&self, mouse: Vec2) -> Option<usize> {
        let HandCards::Fan(cards) = self.cards else {
            return self.opened_card();
        };
        let now = self.ability_cards();
        let tucked = deal_cards(cards, now.len(), self.scale);
        (0..now.len())
            .rev()
            .find(|&i| now[i].contains(mouse) || tucked[i].contains(mouse))
    }

    /// The slot of the ability card whose rules are open.
    pub fn opened_card(&self) -> Option<usize> {
        match self.reading {
            Reading::Ability { slot, .. } => Some(slot),
            _ => None,
        }
    }

    /// The one-use gear whose rules are open.
    pub fn opened_gear(&self) -> Option<Gear> {
        match self.reading {
            Reading::Gear { gear, .. } => Some(gear),
            _ => None,
        }
    }

    /// Whether rules are open over a phone's hand.
    fn reads_in_hand(&self) -> bool {
        self.opened_card().is_some() || self.opened_gear().is_some()
    }

    /// Whether the open log or enemy card fills the board's part of a phone's screen, so
    /// nothing else is drawn or tapped there.
    pub fn covers_board(&self) -> bool {
        self.is_phone() && matches!(self.reading, Reading::Log | Reading::Enemy(_))
    }

    /// What is open to read after a click at `at`. `pick` is the card-first pick before the
    /// click. On a phone, tapping an ability card or a gear tile opens its rules and tapping an
    /// enemy's initiative card opens that enemy's. The same tap again, or one anywhere else, closes it.
    pub fn reading_after_click(&self, at: Vec2, pick: CardPick, encounter: &Encounter) -> Reading {
        let hit = self.hit(at);
        if hit == Some(HudHit::LogTab) {
            return self.reading.toggled(Reading::Log);
        }
        if !self.is_phone() {
            return self.reading;
        }
        let turn = (self.initiative_cards(encounter)).find(|(_, _, r)| self.near(r, at));
        if let Some((_, turn, _)) = turn {
            return match enemy_card(turn, encounter) {
                Some(_) => self.reading.toggled(Reading::Enemy(turn)),
                None => Reading::Nothing,
            };
        }
        match hit {
            Some(HudHit::Log) => self.reading,
            Some(HudHit::Card(slot)) if pick.ability() != Some(slot) => {
                match encounter.shown_explorer() {
                    Some(e) => self.reading.toggled(Reading::Ability {
                        explorer: e.id,
                        slot,
                    }),
                    None => Reading::Nothing,
                }
            }
            Some(HudHit::OpenGear(tile)) => match (encounter.shown_explorer(), self.gear[tile]) {
                (Some(e), Some(gear)) => Reading::Gear {
                    explorer: e.id,
                    gear,
                },
                _ => Reading::Nothing,
            },
            _ => Reading::Nothing,
        }
    }

    /// Which ability cards rise to be read: the hovered one and those that can be played now.
    /// Plaques never move.
    pub fn raised_cards(
        &self,
        cards: usize,
        states: &[AbilityState],
        hovered: Option<usize>,
    ) -> Vec<bool> {
        let fan = matches!(self.cards, HandCards::Fan(_));
        (0..cards)
            .map(|i| {
                let playable = matches!(
                    states.get(i),
                    Some(AbilityState::Ready | AbilityState::Chosen)
                );
                fan && (hovered == Some(i) || playable)
            })
            .collect()
    }

    /// How many wrapped rows the open drawer shows under its header.
    pub fn log_rows(&self) -> usize {
        self.log.map_or(0, |r| {
            ((r.h - self.log_header()) / self.log_step()).max(0.0) as usize
        })
    }

    pub fn log_step(&self) -> f32 {
        LOG_ROW * self.log_scale
    }

    pub fn log_header(&self) -> f32 {
        LOG_HEADER * self.log_scale
    }

    /// Whether a click at `at` counts as on `r`.
    fn near(&self, r: &Rect, at: Vec2) -> bool {
        let by = self.tap_margin;
        Rect::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by).contains(at)
    }

    pub fn hit(&self, mouse: Vec2) -> Option<HudHit> {
        let near = |r: &Rect| self.near(r, mouse);
        if matches!(self.reading, Reading::Enemy(_)) && self.stage.contains(mouse) {
            return Some(HudHit::EnemyCard);
        }
        if let Some(banner) = self.pay_banner()
            && banner.card.contains(mouse)
        {
            let die = banner.dice.iter().position(near);
            return Some(die.map_or(HudHit::Chrome, HudHit::PayDie));
        }
        if let (HandCards::Plaques { facts, .. }, true) = (self.cards, self.reads_in_hand())
            && facts.contains(mouse)
        {
            return Some(HudHit::Chrome);
        }
        if self.free_tile().as_ref().is_some_and(near) {
            return Some(HudHit::SkipFree);
        }
        if let Some(i) = self.gear_tiles().iter().position(near) {
            return Some(
                match self.is_phone() && self.opened_gear() != self.gear[i] {
                    true => HudHit::OpenGear(i),
                    false => HudHit::Gear(i),
                },
            );
        }
        if let Some(i) = self.dice.iter().position(near) {
            return Some(HudHit::Die(DieRef::Own(i)));
        }
        if let Some(i) = self.destiny.iter().position(near) {
            return Some(HudHit::Die(DieRef::Destiny(i)));
        }
        // No margin here: a tap between two parts never ends the turn.
        if self.end_button.contains(mouse) {
            return Some(HudHit::EndButton);
        }
        // Drawn over the log tab and the drawer, so a raised card takes the click.
        if let Some(i) = self.ability_cards().iter().rposition(near) {
            return Some(HudHit::Card(i));
        }
        if near(&self.log_tab) {
            return Some(HudHit::LogTab);
        }
        if self.log.is_some_and(|r| r.contains(mouse)) {
            return Some(HudHit::Log);
        }
        [self.top_bar, self.hand]
            .iter()
            .any(|r| r.contains(mouse))
            .then_some(HudHit::Chrome)
    }

    /// Splits this frame's wheel between the log and the camera: over the open drawer it
    /// scrolls the log by whole rows (positive is toward older lines) and the camera gets none
    /// of it.
    pub fn split_wheel(&self, cursor: Vec2, wheel: f32) -> (i32, f32) {
        if self.hit(cursor) == Some(HudHit::Log) {
            ((wheel * LOG_ROWS_PER_NOTCH).round() as i32, 0.0)
        } else {
            (0, wheel)
        }
    }

    /// Splits a one-finger drag between what it began on and the camera: how far it scrolls the
    /// open log or enemy card, and how far it slides the board. A drag that began anywhere else
    /// on the HUD does nothing.
    pub fn split_drag(&self, touch: &TouchFrame) -> (f32, Vec2) {
        match touch.dragged_from.and_then(|from| self.hit(from)) {
            Some(HudHit::Log | HudHit::EnemyCard) => (touch.pan_px.y, Vec2::ZERO),
            Some(_) => (0.0, Vec2::ZERO),
            None => (0.0, touch.pan_px),
        }
    }

    /// The turns the initiative bar shows, in round order, each with its index in the round
    /// and its card's rect. A turn whose units are all gone is not shown and takes no room.
    pub fn initiative_cards(
        &self,
        encounter: &Encounter,
    ) -> impl Iterator<Item = (usize, Turn, Rect)> {
        let shown: Vec<(usize, Turn)> = (encounter.round.order.iter().copied().enumerate())
            .filter(|&(_, turn)| !encounter.members(turn).is_empty())
            .collect();
        let TurnStrip { first, step, right } = self.turns;
        let shrink = ((right - first.x) / (shown.len() as f32 * step)).min(1.0);
        (shown.into_iter().enumerate()).map(move |(slot, (i, turn))| {
            let x = first.x + slot as f32 * step * shrink;
            let size = first.size() * shrink;
            (i, turn, Rect::new(x, first.y, size.x, size.y))
        })
    }

    /// The enemy card to show, with its initiative card's rect: the one under `mouse`, or on a
    /// phone the one tapped open.
    pub fn enemy_to_read(
        &self,
        encounter: &Encounter,
        mouse: Vec2,
    ) -> Option<(&'static Card, Rect)> {
        let (_, turn, rect) = self
            .initiative_cards(encounter)
            .find(|&(_, turn, r)| match self.is_phone() {
                true => self.reading == Reading::Enemy(turn),
                false => r.contains(mouse),
            })?;
        Some((enemy_card(turn, encounter)?, rect))
    }

    /// The end banner, with a button for each of `steps`, the ones this window's player can take,
    /// over the stats button.
    pub fn banner(&self, steps: &[Step]) -> Banner {
        let stage = self.stage;
        let rows = if steps.is_empty() { 1.0 } else { 2.0 };
        // The buttons start this far down the card, each row this far under the last, at scale 1.
        let (buttons_top, gap) = (212.0, 10.0);
        let (s, button_h) = match self.is_phone() {
            true => {
                let button_h = 44.0;
                let text_h = stage.h - 12.0 - rows * button_h;
                let by_height = text_h / (buttons_top + (rows + 1.0) * gap);
                let by_width = (stage.w - 24.0).min(360.0) / 460.0;
                (by_width.min(by_height), button_h)
            }
            false => (self.scale, 44.0 * self.scale),
        };
        let gap = gap * s;
        let row = button_h + gap;
        let centre = stage.center();
        let (w, h) = (460.0 * s, buttons_top * s + rows * row + gap);
        let card = Rect::new(centre.x - w / 2.0, centre.y - h / 2.0, w, h);
        let button = |k: usize, of: usize, row_index: f32| {
            let width = 210.0 * s;
            let all = of as f32 * (width + gap) - gap;
            let left = centre.x - all / 2.0 + k as f32 * (width + gap);
            let top = card.y + buttons_top * s + row_index * row;
            Rect::new(left, top, width, button_h)
        };
        Banner {
            card,
            scale: s,
            steps: (steps.iter().enumerate())
                .map(|(k, &step)| (step, button(k, steps.len(), 0.0)))
                .collect(),
            stats_button: button(0, 1, rows - 1.0),
        }
    }

    /// The stats card for `finished`, centred below the top bar. Round tabs narrow so every
    /// one fits.
    pub fn stats_view(&self, finished: &Finished) -> StatsLayout {
        let rounds = finished.summary.rounds.len();
        let (explorers, enemies) = (finished.party.len(), finished.enemy_kinds().len());
        if self.is_phone() {
            return phone_hud::stats(self, explorers, enemies);
        }
        let u = self.scale.max(0.75);
        let m = 12.0 * self.scale;
        let top = self.top_bar.bottom() + m;
        let room = self.screen.y - m - top;
        let tables = 2.0 * STATS_HEAD + (explorers + enemies) as f32 * STATS_ROW;
        let tall = STATS_TOP + STATS_FACTS + tables + STATS_GAP + STATS_PAD;
        let (w, h) = (
            (self.screen.x - 2.0 * m).min(STATS_W * u),
            room.min(tall * u),
        );
        let card = Rect::new((self.screen.x - w) / 2.0, top + (room - h) / 2.0, w, h);
        let pad = STATS_PAD * u;
        let (x, inner) = (card.x + pad, card.w - 2.0 * pad);
        let close = Rect::new(
            card.right() - pad - 130.0 * u,
            card.y + pad,
            130.0 * u,
            34.0 * u,
        );
        let (tab_y, tab_h, gap) = (card.y + 66.0 * u, 32.0 * u, 6.0 * u);
        let total_w = TOTAL_TAB_W * u;
        let left = inner - total_w - rounds as f32 * gap;
        let round_w = (left / rounds.max(1) as f32).min(ROUND_TAB_W * u);
        let mut tabs = vec![(StatsPage::Total, Rect::new(x, tab_y, total_w, tab_h))];
        for i in 0..rounds {
            let tab_x = x + total_w + gap + i as f32 * (round_w + gap);
            tabs.push((StatsPage::Round(i), Rect::new(tab_x, tab_y, round_w, tab_h)));
        }
        let facts = Rect::new(x, card.y + STATS_TOP * u, inner, STATS_FACTS * u);
        let table = |y: f32, n: usize| StatsTable {
            head: Rect::new(x, y, inner, STATS_HEAD * u),
            rows: (0..n)
                .map(|i| {
                    let row_y = y + (STATS_HEAD + i as f32 * STATS_ROW) * u;
                    Rect::new(x, row_y, inner, STATS_ROW * u)
                })
                .collect(),
        };
        let explorers = table(facts.bottom(), explorers);
        let below = explorers
            .rows
            .last()
            .map_or(explorers.head.bottom(), |r| r.bottom());
        let enemies = table(below + STATS_GAP * u, enemies);
        StatsLayout {
            card,
            scale: u,
            close,
            tabs,
            arrows: None,
            facts,
            name_w: 220.0 * u,
            explorers,
            enemies,
            upright: false,
            max_scroll: 0.0,
        }
    }

    /// What a click at `mouse` does on the end screen of `finished`. `steps` as for `banner`.
    pub fn end_hit(
        &self,
        view: EndView,
        finished: &Finished,
        steps: &[Step],
        mouse: Vec2,
    ) -> Option<EndInput> {
        let EndView::Stats(_) = view else {
            let banner = self.banner(steps);
            if let Some(&(step, _)) = banner.steps.iter().find(|(_, r)| r.contains(mouse)) {
                return Some(EndInput::Step(step));
            }
            let on = banner.stats_button.contains(mouse);
            return on.then_some(EndInput::Toggle);
        };
        let stats = self.stats_view(finished);
        if self.near(&stats.close, mouse) {
            return Some(EndInput::Close);
        }
        if let Some([before, after]) = stats.arrows {
            return match (before.contains(mouse), after.contains(mouse)) {
                (true, _) => Some(EndInput::Previous),
                (_, true) => Some(EndInput::Next),
                _ => None,
            };
        }
        (stats.tabs.iter())
            .find(|(_, r)| r.contains(mouse))
            .map(|&(page, _)| EndInput::Show(page))
    }

    /// The front and back of the hovered enemy's card, side by side just under the top bar,
    /// starting at the hovered initiative card's left edge but kept on screen.
    pub fn enemy_card_popup(&self, anchor: Rect) -> [Rect; 2] {
        let s = self.scale;
        let (face, gap, m) = (vec2(FACE_W, 660.0) * s, 10.0 * s, 10.0 * s);
        let width = 2.0 * face.x + gap;
        let x = anchor.x.min(self.screen.x - m - width).max(m);
        let y = self.top_bar.bottom() + 4.0 * s;
        [
            Rect::new(x, y, face.x, face.y),
            Rect::new(x + face.x + gap, y, face.x, face.y),
        ]
    }
}

/// The card of the enemies who take `turn`.
fn enemy_card(turn: Turn, encounter: &Encounter) -> Option<&'static Card> {
    stats(encounter.members(turn).first()?.kind).card()
}

/// Seconds for a card to cover about two thirds of the way to where it is going.
/// What this window shows over a finished encounter: the banner, or the stats at one page. Each
/// window keeps its own; opening and closing the stats never reaches the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EndView {
    #[default]
    Banner,
    Stats(StatsPage),
}

/// The whole encounter's totals, or one round's counts by its index from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsPage {
    #[default]
    Total,
    Round(usize),
}

/// A key or click on the end screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndInput {
    /// The stats button or its key: opens the stats at the totals, or closes them.
    Toggle,
    Close,
    Show(StatsPage),
    Next,
    Previous,
    /// A step button, or its key: moves the table on.
    Step(Step),
}

impl EndView {
    /// The view after `input`, for an encounter of `rounds` rounds. Next and Previous stop at the
    /// last round and at the totals.
    pub fn after(self, input: EndInput, rounds: usize) -> EndView {
        let EndView::Stats(page) = self else {
            return match input {
                EndInput::Toggle => EndView::Stats(StatsPage::Total),
                _ => EndView::Banner,
            };
        };
        let at = match page {
            StatsPage::Total => 0,
            StatsPage::Round(i) => i + 1,
        };
        let to = |at: usize| match at {
            0 => StatsPage::Total,
            n => StatsPage::Round(n - 1),
        };
        match input {
            EndInput::Toggle | EndInput::Close => EndView::Banner,
            EndInput::Show(page) => EndView::Stats(page),
            EndInput::Next => EndView::Stats(to((at + 1).min(rounds))),
            EndInput::Previous => EndView::Stats(to(at.saturating_sub(1))),
            EndInput::Step(_) => self,
        }
    }
}

impl StatsPage {
    pub fn tally(self, summary: &Summary) -> &Tally {
        match self {
            StatsPage::Total => &summary.total,
            StatsPage::Round(i) => &summary.rounds[i],
        }
    }
}

/// The card over the board's centre when an encounter ends, the step buttons on it, and the button
/// that opens the stats.
#[derive(Clone, Debug)]
pub struct Banner {
    pub card: Rect,
    /// The size of its text.
    pub scale: f32,
    pub stats_button: Rect,
    /// The step buttons, left to right.
    pub steps: Vec<(Step, Rect)>,
}

/// The banner that asks which die pays for the card-first pick: its card, the baseline of its
/// line of text if it has one, and one button per die.
#[derive(Clone, Debug)]
pub struct PayBanner {
    pub card: Rect,
    pub line_y: Option<f32>,
    pub dice: Vec<Rect>,
}

/// The banner that offers the host an away player's explorers: its card, the baseline of its
/// line of text, and the button.
#[derive(Clone, Copy, Debug)]
pub struct TakeOverBanner {
    pub card: Rect,
    pub scale: f32,
    pub line_y: f32,
    pub button: Rect,
}

/// The stats card: a tab per page along its top, a close button, the page's facts, and a
/// table of explorers and one of enemies. `scale` sizes its text; it stays at three quarters
/// or more, so the counts read in a small window.
#[derive(Clone, Debug)]
pub struct StatsLayout {
    pub card: Rect,
    pub scale: f32,
    pub close: Rect,
    pub tabs: Vec<(StatsPage, Rect)>,
    /// A phone steps to the page before or after with these, and has no tabs.
    pub arrows: Option<[Rect; 2]>,
    /// The line of Destiny dice and threat counts above the tables.
    pub facts: Rect,
    /// The width of the column that names each row.
    pub name_w: f32,
    pub explorers: StatsTable,
    pub enemies: StatsTable,
    /// The tables stand on their side: a column per unit kind and a row per count. The count
    /// names are down `explorers.head`, for both tables.
    pub upright: bool,
    /// How far a finger can scroll everything from `facts` down.
    pub max_scroll: f32,
}

/// A heading row and a row per unit kind, or columns when the tables are upright.
#[derive(Clone, Debug)]
pub struct StatsTable {
    pub head: Rect,
    pub rows: Vec<Rect>,
}

/// The stats card's widest, the totals tab's width and a round tab's widest, and the
/// heights of the card's parts, at scale 1.
const STATS_W: f32 = 1200.0;
const TOTAL_TAB_W: f32 = 130.0;
const ROUND_TAB_W: f32 = 96.0;
const STATS_TOP: f32 = 112.0;
const STATS_FACTS: f32 = 40.0;
const STATS_HEAD: f32 = 44.0;
const STATS_ROW: f32 = 30.0;
const STATS_GAP: f32 = 14.0;
const STATS_PAD: f32 = 18.0;

const LIFT_EASE: f32 = 0.035;

/// How far each ability card is raised: `None` where the hand has no card, from `0.0`
/// tucked to `1.0` fully raised.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandLift([Option<f32>; MAX_HAND]);

impl HandLift {
    /// How many cards are in the hand.
    pub fn cards(&self) -> usize {
        self.0.iter().flatten().count()
    }

    /// One card per entry of `raise`, each already where it says.
    pub fn settled(raise: &[bool]) -> HandLift {
        let mut lift = HandLift::default();
        for (slot, &up) in lift.0.iter_mut().zip(raise) {
            *slot = Some(if up { 1.0 } else { 0.0 });
        }
        lift
    }

    /// Moves each card `dt` seconds toward raised or tucked, as `raise` says. A card new to
    /// the hand starts tucked.
    pub fn step(&mut self, raise: &[bool], dt: f32) {
        let k = 1.0 - (-dt / LIFT_EASE).exp();
        let target = HandLift::settled(raise);
        for (slot, goal) in self.0.iter_mut().zip(target.0) {
            *slot = goal.map(|goal| {
                let a = slot.unwrap_or(0.0);
                let next = a + (goal - a) * k;
                if (goal - next).abs() < 0.002 {
                    goal
                } else {
                    next
                }
            });
        }
    }
}

/// `n` card rects across `area`, as `HudLayout::ability_cards` describes. Shared with the
/// select screen, so its cards match the hand's.
pub fn deal_cards(area: Rect, n: usize, s: f32) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let gap = CARD_GAP * s;
    let fair = (area.w - (n - 1) as f32 * gap) / n as f32;
    let w = fair.clamp(MIN_CARD_W * s, MAX_CARD_W * s).min(area.w);
    let step = if fair >= MIN_CARD_W * s || n == 1 {
        w + gap
    } else {
        (area.w - w) / (n - 1) as f32
    };
    let left = area.x + (area.w - w - (n - 1) as f32 * step).max(0.0) / 2.0;
    (0..n)
        .map(|i| Rect::new(left + i as f32 * step, area.y, w, area.h))
        .collect()
}

const LOG_ROWS_PER_NOTCH: f32 = 3.0;

/// How far the log is scrolled, counted in wrapped rows up from the newest. At 0 it follows new
/// lines; scrolled up, it keeps showing the same lines as new ones arrive below.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogScroll {
    rows_up: usize,
    /// The log's wrapped row count when `update` last saw it.
    total_rows: usize,
    /// How far a drag has moved toward the next row, in pixels.
    part_row_px: f32,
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

    /// Moves the lines with a finger dragged `px` down, over rows `row_h` tall. Down is toward
    /// older lines.
    pub fn drag(&mut self, px: f32, row_h: f32) {
        self.part_row_px += px;
        let rows = (self.part_row_px / row_h).trunc();
        self.part_row_px -= rows * row_h;
        self.scroll(rows as i32);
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

/// Seconds a new line stays in the feed at full strength, then how long it takes to fade.
const FEED_HOLD: f64 = 5.0;
const FEED_FADE: f64 = 1.5;

/// When each of the newest log lines arrived, so the feed over the board can fade them out.
#[derive(Clone, Debug, Default)]
pub struct LogFeed {
    /// The log's length when `update` last saw it.
    seen: usize,
    /// Arrival times of the newest `FEED_LINES` lines, oldest first.
    arrived: Vec<f64>,
}

impl LogFeed {
    /// Once per frame with the log's length and the clock in seconds.
    pub fn update(&mut self, lines: usize, now: f64) {
        if lines < self.seen {
            *self = LogFeed::default();
        }
        let new = lines - self.seen;
        self.arrived.extend(std::iter::repeat_n(now, new));
        let extra = self.arrived.len().saturating_sub(FEED_LINES);
        self.arrived.drain(..extra);
        self.seen = lines;
    }

    /// The lines still showing, oldest first: each one's index in the log and its opacity.
    pub fn shown(&self, now: f64) -> Vec<(usize, f32)> {
        let first = self.seen - self.arrived.len();
        (self.arrived.iter().enumerate())
            .filter_map(|(k, &at)| {
                let age = now - at;
                let alpha = 1.0 - ((age - FEED_HOLD) / FEED_FADE).clamp(0.0, 1.0);
                (alpha > 0.0).then_some((first + k, alpha as f32))
            })
            .collect()
    }
}

/// Whether one of the active explorer's abilities can be used right now: with the selected die,
/// or, for the hovered card while no die is selected, with any die left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbilityState {
    NoDieSelected,
    /// The selected die is below the ability's cost, or, hovered with no die selected, every
    /// die left is.
    TooLow,
    /// The die pays, but nothing is in reach.
    NoTarget,
    Ready,
    /// Clicked first, card-first; see `CardPick`.
    Chosen,
    /// Already used this round, and it works only once.
    UsedUp,
}

/// One state per card of the active explorer's hand, in order. Empty outside an
/// explorer's activation. `uses` is `encounter.uses()`, and `hovered` is the card under the cursor.
pub fn ability_states(
    encounter: &Encounter,
    uses: &[AbilityUse],
    pick: CardPick,
    hovered: Option<usize>,
) -> Vec<AbilityState> {
    let die = encounter.selected_value();
    (encounter.active_hand().iter().enumerate())
        .map(|(slot, card)| match die {
            _ if encounter.is_used_up(*card) => AbilityState::UsedUp,
            _ if pick.ability() == Some(slot) => AbilityState::Chosen,
            _ if encounter.free_action().is_some() => match usable(encounter, slot) {
                true => AbilityState::Ready,
                false => AbilityState::NoDieSelected,
            },
            None if hovered != Some(slot) => AbilityState::NoDieSelected,
            None if encounter.dice_paying(slot).is_empty() => AbilityState::TooLow,
            None if encounter.uses_of(slot).is_empty() => AbilityState::NoTarget,
            None => AbilityState::Ready,
            Some(value) if !card.ability.can_pay(value) => AbilityState::TooLow,
            Some(_) if uses.iter().any(|u| u.ability == slot) => AbilityState::Ready,
            Some(_) => AbilityState::NoTarget,
        })
        .collect()
}

/// What a click on a piece of the active explorer's one-use gear can do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GearState {
    /// Not on this explorer's turn, or not before their free action.
    Waiting,
    /// It needs a higher die than they have left.
    TooLow,
    /// It works at once, spending `die` if it takes one.
    Ready { die: Option<DieRef> },
    /// It works once they pick one of the dice that can pay for it.
    NeedsDie,
    /// The next attack uses it up. A click puts it back.
    Readied,
}

pub fn gear_state(encounter: &Encounter, gear: Gear) -> GearState {
    if encounter.active_hand().is_empty() || encounter.free_action().is_some() {
        return GearState::Waiting;
    }
    if encounter.is_readied(gear) {
        return GearState::Readied;
    }
    let Some(min_die) = gear.min_die() else {
        return GearState::Ready { die: None };
    };
    let paying = encounter.dice_at_least(min_die);
    match encounter.selected_ref().filter(|die| paying.contains(die)) {
        Some(die) => GearState::Ready { die: Some(die) },
        None if paying.is_empty() => GearState::TooLow,
        None => GearState::NeedsDie,
    }
}

/// How a gear tile says it is paid for, as in "any die".
pub fn gear_cost(gear: Gear) -> String {
    match (gear.play(), gear.min_die()) {
        (Play::NextAttack, _) => "next attack".to_string(),
        (_, None) => "no die".to_string(),
        (_, Some(1)) => "any die".to_string(),
        (_, Some(min_die)) => format!("die {min_die}+"),
    }
}

/// The key to hold while clicking to use that card of the hand instead of the default one,
/// and its label.
pub const ABILITY_KEYS: [(KeyCode, &str); MAX_HAND] = [
    (KeyCode::Z, "Z"),
    (KeyCode::X, "X"),
    (KeyCode::C, "C"),
    (KeyCode::V, "V"),
    (KeyCode::B, "B"),
    (KeyCode::N, "N"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    SelectDie(DieRef),
    EndActivation,
    Use(AbilityUse),
    /// Selects `die` and spends it on `chosen`, as the pay banner does.
    UseWith {
        die: DieRef,
        chosen: AbilityUse,
    },
    /// Plays a piece of one-use gear, spending `die` when it takes one.
    PlayGear {
        gear: Gear,
        die: Option<DieRef>,
    },
    /// Names the action, so a second click sent before the host answers skips nothing more.
    SkipFreeAction(FreeAction),
}

impl Command {
    pub fn apply(self, encounter: &mut Encounter, rng: &mut impl Rng) {
        // Invalid commands are ignored; the highlights already show what is legal.
        match self {
            Command::SelectDie(die) => encounter.select_die(die),
            Command::EndActivation => encounter.end_activation(rng),
            Command::Use(chosen) => drop(encounter.use_ability(chosen, rng)),
            Command::UseWith { die, chosen } => drop(encounter.use_ability_with(die, chosen, rng)),
            Command::PlayGear { gear, die } => drop(encounter.play_gear(gear, die)),
            Command::SkipFreeAction(action) => encounter.skip_free_action(action),
        }
    }
}

/// Acting card first, held by main.rs across frames: click an ability card, and the board
/// lights its targets; click a target, and the pay banner lists the dice that can pay; click
/// one to spend it there. A selected die that can pay is spent on the target at once, whether
/// it was selected before the card or after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardPick {
    #[default]
    None,
    /// Card `ability` of the hand is chosen.
    Card { explorer: UnitId, ability: usize },
    /// The card and its target are chosen; the banner asks for a die.
    Target {
        explorer: UnitId,
        chosen: AbilityUse,
    },
    /// A piece of one-use gear is chosen; the banner asks for a die.
    Gear { explorer: UnitId, gear: Gear },
}

/// Whether card `slot` of the active explorer's hand has a target, and either is their free
/// action or has a die that can pay it.
fn usable(encounter: &Encounter, slot: usize) -> bool {
    let payable = encounter.is_free(slot) || !encounter.dice_paying(slot).is_empty();
    payable && !encounter.uses_of(slot).is_empty()
}

impl CardPick {
    /// The chosen card's place in the hand.
    pub fn ability(self) -> Option<usize> {
        match self {
            CardPick::None | CardPick::Gear { .. } => None,
            CardPick::Card { ability, .. } => Some(ability),
            CardPick::Target { chosen, .. } => Some(chosen.ability),
        }
    }

    /// What the board offers this frame: the chosen card's targets, else the selected die's.
    pub fn uses(self, encounter: &Encounter) -> Vec<AbilityUse> {
        match (self, self.ability()) {
            (CardPick::Gear { .. }, _) => Vec::new(),
            (_, Some(slot)) => encounter.uses_of(slot),
            (_, None) => encounter.uses(),
        }
    }

    fn explorer(self) -> Option<UnitId> {
        match self {
            CardPick::None => None,
            CardPick::Card { explorer, .. }
            | CardPick::Target { explorer, .. }
            | CardPick::Gear { explorer, .. } => Some(explorer),
        }
    }

    /// The pick, or `None` once it no longer applies: off your turn, another unit acting, the
    /// card left with no target or no die to pay it, or the chosen target out of its reach.
    pub fn checked(self, encounter: &Encounter, yours: bool) -> CardPick {
        let applies = match self {
            CardPick::None => return self,
            CardPick::Card { ability, .. } => usable(encounter, ability),
            CardPick::Target { chosen, .. } => {
                usable(encounter, chosen.ability)
                    && encounter.uses_of(chosen.ability).contains(&chosen)
            }
            CardPick::Gear { explorer, gear } => {
                let left = encounter.one_use_gear(explorer);
                left.iter().any(|&(g, _)| g == gear) && !self.paying(encounter).is_empty()
            }
        };
        if yours && applies && encounter.active_unit() == self.explorer() {
            self
        } else {
            CardPick::None
        }
    }

    /// What a left click on `aim` does: the next pick and the command to send. `aim` was
    /// resolved with `self.uses(encounter)`.
    pub fn click(self, aim: Aim, encounter: &Encounter) -> (CardPick, Option<Command>) {
        match (aim, self.explorer()) {
            (Aim::Hud(HudHit::Card(slot)), _) => (self.after_card(slot, encounter), None),
            (Aim::Hud(HudHit::Gear(tile)), _) => self.after_gear(tile, encounter),
            (Aim::Hud(HudHit::OpenGear(tile)), _) => self.after_opening(tile, encounter),
            (Aim::Hud(HudHit::SkipFree), _) => {
                let skip = encounter.free_action().map(Command::SkipFreeAction);
                (self, skip)
            }
            (Aim::Hud(HudHit::PayDie(i)), _) => match self.paying(encounter).get(i) {
                Some(&die) => self.after_die(die, encounter),
                None => (self, None),
            },
            (Aim::Hud(HudHit::Die(die)), _) => self.after_die(die, encounter),
            (
                Aim::Board {
                    chosen: Some(chosen),
                    ..
                },
                Some(explorer),
            ) => match encounter.selected_die_paying(chosen.ability) {
                _ if encounter.is_free(chosen.ability) => {
                    (CardPick::None, Some(Command::Use(chosen)))
                }
                Some(die) => (CardPick::None, Some(Command::UseWith { die, chosen })),
                None => (CardPick::Target { explorer, chosen }, None),
            },
            (Aim::Board { .. }, Some(_)) => (self, None),
            _ => (self, aim.click()),
        }
    }

    /// Choosing `die`, by click or key: it is spent if the card and its target or a piece of gear are chosen, and
    /// otherwise selected. A chosen card or piece of gear it cannot pay for goes back.
    pub fn after_die(self, die: DieRef, encounter: &Encounter) -> (CardPick, Option<Command>) {
        if let CardPick::Gear { gear, .. } = self
            && self.paying(encounter).contains(&die)
        {
            let die = Some(die);
            return (CardPick::None, Some(Command::PlayGear { gear, die }));
        }
        let pays = (self.ability()).is_some_and(|slot| encounter.dice_paying(slot).contains(&die));
        match self {
            CardPick::Target { chosen, .. } if pays => {
                (CardPick::None, Some(Command::UseWith { die, chosen }))
            }
            CardPick::Card { .. } if pays => (self, Some(Command::SelectDie(die))),
            _ => (CardPick::None, Some(Command::SelectDie(die))),
        }
    }

    /// Clicking the card in `slot`: the chosen card again puts it back, and a usable card is
    /// chosen in place of any other.
    fn after_card(self, slot: usize, encounter: &Encounter) -> CardPick {
        if self.ability() == Some(slot) {
            return CardPick::None;
        }
        match encounter.active_unit() {
            Some(explorer) if usable(encounter, slot) => CardPick::Card {
                explorer,
                ability: slot,
            },
            _ => self,
        }
    }

    /// Clicking the n-th tile of one-use gear: plays it, or first asks which die pays for it.
    /// The chosen one again puts it back.
    fn after_gear(self, tile: usize, encounter: &Encounter) -> (CardPick, Option<Command>) {
        let explorer = encounter.active_unit();
        let gear = explorer.and_then(|e| encounter.one_use_gear(e).get(tile).copied());
        let (Some(explorer), Some((gear, _))) = (explorer, gear) else {
            return (self, None);
        };
        let asks = CardPick::Gear { explorer, gear };
        let play = |die| (CardPick::None, Some(Command::PlayGear { gear, die }));
        match gear_state(encounter, gear) {
            GearState::Waiting | GearState::TooLow => (self, None),
            GearState::Readied => play(None),
            GearState::Ready { die } => play(die),
            GearState::NeedsDie if self == asks => (CardPick::None, None),
            GearState::NeedsDie => (asks, None),
        }
    }

    /// Tapping the n-th tile of one-use gear to open its rules: as a click on it, but gear that
    /// would be used up at once waits for a second tap or a die.
    fn after_opening(self, tile: usize, encounter: &Encounter) -> (CardPick, Option<Command>) {
        let (pick, command) = self.after_gear(tile, encounter);
        let (Some(explorer), Some(Command::PlayGear { gear, .. })) =
            (encounter.active_unit(), command)
        else {
            return (pick, command);
        };
        match (gear.play(), gear.min_die()) {
            (Play::Now { .. }, Some(_)) => (CardPick::Gear { explorer, gear }, None),
            (Play::Now { .. }, None) => (CardPick::None, None),
            _ => (pick, command),
        }
    }

    /// The dice the pay banner offers, once a target or a piece of gear is chosen.
    pub fn paying(self, encounter: &Encounter) -> Vec<DieRef> {
        match self {
            CardPick::Target { chosen, .. } => encounter.dice_paying(chosen.ability),
            CardPick::Gear { gear, .. } => {
                (gear.min_die()).map_or(Vec::new(), |min_die| encounter.dice_at_least(min_die))
            }
            _ => Vec::new(),
        }
    }

    /// The pay banner's line, as in "Flamer on Ur-Ghul: pick a die".
    pub fn banner_line(self, encounter: &Encounter) -> Option<String> {
        let chosen = match self {
            CardPick::Target { chosen, .. } => chosen,
            CardPick::Gear { gear, .. } => return Some(format!("{}: pick a die", gear.name())),
            _ => return None,
        };
        Some(format!("{}: pick a die", use_line(chosen, encounter)?))
    }

    /// What the hover ring outlines: what `aim` would, else the chosen target.
    pub fn ring(self, aim: Aim) -> Option<Pick> {
        match (aim.hover(), self) {
            (Some(pick), _) => Some(pick),
            (None, CardPick::Target { chosen, .. }) => Some(match chosen.target {
                Target::Hex(h) => Pick::Hex(h),
                Target::Unit(id) => Pick::Unit(id),
            }),
            (None, _) => None,
        }
    }
}

/// A use in words, as in "Flamer on Ur-Ghul" or "Move to that hex".
fn use_line(chosen: AbilityUse, encounter: &Encounter) -> Option<String> {
    let name = encounter.active_hand().get(chosen.ability)?.ability.name;
    Some(match chosen.target {
        Target::Unit(id) => format!("{name} on {}", stats(encounter.unit(id)?.kind).name),
        Target::Hex(_) => format!("{name} to that hex"),
    })
}

/// Says that no die left pays for `name`, as in "Overwatch needs a 4 or more".
fn needs_line(name: &str, min_die: u8) -> String {
    match min_die {
        1 => format!("{name} needs a die"),
        6 => format!("{name} needs a 6"),
        _ => format!("{name} needs a {min_die} or more"),
    }
}

/// The line over a phone's board. In this order: what lifting the finger would do, why the card
/// or gear tapped open cannot be used, and the next tap toward using a card, gear or die. `None` when it is
/// not an explorer's turn or no die is left.
pub fn prompt(pick: CardPick, reading: Reading, aim: Aim, encounter: &Encounter) -> Option<String> {
    let hand = encounter.active_hand();
    if hand.is_empty() {
        return None;
    }
    if let Some(what) = aim.label(&[], encounter).into_iter().next() {
        return Some(what);
    }
    let lit = |slot: usize| match hand[slot].ability.effect {
        Effect::Move { .. } => "hex",
        Effect::Attack(_) => "enemy",
        Effect::Heal { .. } => "explorer",
    };
    if let Some(action) = encounter.free_action() {
        let slot = (0..hand.len()).find(|&slot| usable(encounter, slot))?;
        return Some(format!("{}: tap a lit {}", action.name(), lit(slot)));
    }
    if let Reading::Gear { gear, .. } = reading {
        let name = gear.name();
        return match gear_state(encounter, gear) {
            GearState::Waiting => None,
            GearState::TooLow => Some(needs_line(name, gear.min_die()?)),
            GearState::Readied => Some(format!("{name}: ready for your next attack")),
            GearState::Ready { .. } => Some(format!("{name}: tap it again to use it")),
            GearState::NeedsDie => Some(format!("{name}: tap a die")),
        };
    }
    if let Reading::Ability { slot, .. } = reading
        && pick.ability() != Some(slot)
        && !usable(encounter, slot)
    {
        let card = *hand.get(slot)?;
        let ability = card.ability;
        let name = ability.name;
        if encounter.is_used_up(card) {
            return Some(format!("{name} is used up this round"));
        }
        return Some(match encounter.dice_paying(slot).is_empty() {
            false => format!("{name} has no target in reach"),
            true => needs_line(name, ability.min_die),
        });
    }
    match pick {
        CardPick::Target { chosen, .. } => {
            let odds = odds(chosen, encounter)
                .map_or(String::new(), |o| format!(", {}% hit", o.hit.percent()));
            return Some(format!("{}{odds}: tap a die", use_line(chosen, encounter)?));
        }
        CardPick::Card { ability, .. } => {
            let name = hand[ability].ability.name;
            return Some(format!("{name}: tap a lit {}", lit(ability)));
        }
        CardPick::Gear { gear, .. } => return Some(format!("{}: tap a die", gear.name())),
        CardPick::None => {}
    }
    if encounter.selected_value().is_none() {
        let any_die = (0..hand.len()).any(|slot| !encounter.dice_paying(slot).is_empty());
        return any_die.then(|| "Tap a die or a card".to_string());
    }
    let uses = encounter.uses();
    let ready: Vec<usize> = (0..hand.len())
        .filter(|&slot| uses.iter().any(|u| u.ability == slot))
        .collect();
    Some(match ready[..] {
        [] => "No card can use this die now".to_string(),
        [only] => format!("{}: tap a lit {}", hand[only].ability.name, lit(only)),
        _ => {
            let mut what: Vec<&str> = ready.iter().map(|&slot| lit(slot)).collect();
            what.dedup();
            format!("Tap a lit {}", what.join(" or "))
        }
    })
}

/// The chances of the attack a click would make, for the target's distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetOdds {
    /// The chosen attack's place in the hand.
    pub ability: usize,
    pub distance: u32,
    pub hit: Chance,
    pub crit: Chance,
}

/// The chances of `chosen` when it is an attack.
fn odds(chosen: AbilityUse, encounter: &Encounter) -> Option<TargetOdds> {
    let Target::Unit(id) = chosen.target else {
        return None;
    };
    let ability = encounter.active_hand().get(chosen.ability)?.ability;
    let Effect::Attack(attack) = ability.effect else {
        return None;
    };
    let from = encounter.unit(encounter.active_unit()?)?.pos;
    let distance = from.distance(encounter.unit(id)?.pos);
    let dice = attack.table.dice_at(distance)?;
    Some(TargetOdds {
        ability: chosen.ability,
        distance,
        hit: dice.hit_chance(),
        crit: dice.crit_chance(),
    })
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
/// ability in the `held` slot wins if it fits, else the first one in the hand.
fn use_under(
    pick: Pick,
    uses: &[AbilityUse],
    held: Option<usize>,
    encounter: &Encounter,
) -> Option<AbilityUse> {
    let (unit, hex) = match pick {
        Pick::Unit(id) => (Some(Target::Unit(id)), encounter.unit(id)?.pos),
        Pick::Hex(h) => (None, h),
    };
    let on_hex = encounter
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
    /// `encounter.uses()`, and `held` is the card whose key is down.
    pub fn resolve(
        mouse: Vec2,
        hud: &HudLayout,
        view: &View,
        encounter: &Encounter,
        uses: &[AbilityUse],
        held: Option<usize>,
    ) -> Aim {
        if encounter.active_hand().is_empty() {
            return Aim::Nothing;
        }
        if let Some(hit) = hud.hit(mouse) {
            return Aim::Hud(hit);
        }
        let Some(pick) = view.pick(mouse, encounter) else {
            return Aim::Nothing;
        };
        Aim::Board {
            pick,
            chosen: use_under(pick, uses, held, encounter),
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
            | Aim::Hud(
                HudHit::Card(_)
                | HudHit::PayDie(_)
                | HudHit::Gear(_)
                | HudHit::OpenGear(_)
                | HudHit::SkipFree
                | HudHit::Chrome
                | HudHit::Log
                | HudHit::EnemyCard
                | HudHit::LogTab,
            )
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
    pub fn odds(self, encounter: &Encounter) -> Option<TargetOdds> {
        match self {
            Aim::Board {
                chosen: Some(chosen),
                ..
            } => odds(chosen, encounter),
            _ => None,
        }
    }

    /// The cursor label's rows: the ability a click will use, with the odds when it attacks a
    /// unit, as in "Flamer, 2 hexes: 67% hit, 33% crit"; then each other ability that fits the
    /// same target with the key to hold for it, as in "hold C: Heavy attack". Empty when a
    /// click does nothing.
    pub fn label(self, uses: &[AbilityUse], encounter: &Encounter) -> Vec<String> {
        let Aim::Board {
            chosen: Some(chosen),
            ..
        } = self
        else {
            return Vec::new();
        };
        let hand = encounter.active_hand();
        let name = |slot: usize| hand.get(slot).map_or("", |c| c.ability.name);
        let first = name(chosen.ability);
        let first = match self.odds(encounter) {
            Some(o) => format!(
                "{first}, {}: {}% hit, {}% crit",
                hexes(o.distance),
                o.hit.percent(),
                o.crit.percent()
            ),
            None => first.to_string(),
        };
        let others = uses
            .iter()
            .filter(|u| u.target == chosen.target && u.ability != chosen.ability)
            .map(|u| {
                let key = ABILITY_KEYS[u.ability].1;
                format!("hold {key}: {}", name(u.ability))
            });
        std::iter::once(first).chain(others).collect()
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
    use crate::encounter::{Bonus, Die, Kind, Phase, Pip, Unit, UnitId, Wounds};
    use crate::enemy_turn::testing::wounded;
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

    /// Explorer id 2 acts first under the all-zero rng (shuffle swaps it to the front); every die
    /// is a 1.
    fn explorer_turn() -> Encounter {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
        ];
        let encounter = Encounter::with_units(Board::dungeon(), units, &mut Zero);
        assert!(matches!(
            encounter.phase,
            Phase::ExplorerActivation { unit: 2, .. }
        ));
        encounter
    }

    const MOVE_SLOT: usize = 0;
    const ATTACK_SLOT: usize = 1;
    const HEAL_SLOT: usize = 2;
    const HEAVY_ATTACK_SLOT: usize = 2;
    const TEST_HEAL_SLOT: usize = 3;

    /// Unit 2 is active holding one selected die of `value`.
    fn explorer_2_holds(units: Vec<Unit>, value: u8) -> Encounter {
        let mut encounter = Encounter::with_units(Board::dungeon(), units, &mut Zero);
        let dice = vec![Die {
            value,
            spent: false,
        }];
        encounter.phase = Phase::ExplorerActivation {
            unit: 2,
            dice,
            selected_die: Some(DieRef::Own(0)),
            destiny_spent: 0,
            bonus: Bonus::default(),
        };
        encounter
    }

    fn default_view(encounter: &Encounter) -> (HudLayout, View) {
        let hud = HudLayout::new(vec2(1280.0, 800.0), false);
        let f = Framing::of(&encounter.board);
        (
            hud,
            OrbitCamera::framed(&f, &encounter.board, hud.canvas()).view(&f, hud.canvas()),
        )
    }

    /// The pixel a player clicks to pick unit `id`: partway up its card.
    fn card_px(encounter: &Encounter, view: &View, id: UnitId) -> Vec2 {
        let p = placements(encounter)
            .into_iter()
            .find(|p| p.id == id)
            .unwrap();
        view.project(p.base + vec3(0.0, 0.6 * card_height(p.radius), 0.0))
            .unwrap()
    }

    /// A pixel on the ground of `h` that no card covers.
    fn ground_px(encounter: &Encounter, view: &View, h: Hex) -> Vec2 {
        (0..6)
            .map(|k| {
                view.project(hex_corner(world_of(h), k, 0.8 * crate::view::HEX_R))
                    .unwrap()
            })
            .find(|&p| view.pick(p, encounter) == Some(Pick::Hex(h)))
            .expect("a corner of the tile shows ground")
    }

    fn aim_at(encounter: &Encounter, p: Vec2, held: Option<usize>) -> Aim {
        let (hud, view) = default_view(encounter);
        Aim::resolve(p, &hud, &view, encounter, &encounter.uses(), held)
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
        let encounter = Encounter::with_units(Board::dungeon(), units, &mut Zero);
        for size in SIZES {
            let hud = HudLayout::new(vec2(size.0, size.1), false);
            let cards: Vec<(Turn, Rect)> = hud
                .initiative_cards(&encounter)
                .map(|(_, t, r)| (t, r))
                .collect();
            assert_eq!(cards.len(), 3);
            for &(turn, rect) in &cards {
                let unit = encounter.members(turn)[0];
                let hovered = hud.enemy_to_read(&encounter, rect.center());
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
            assert_eq!(hud.enemy_to_read(&encounter, vec2(5.0, 5.0)), None);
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
        let mut encounter = explorer_2_holds(units, 6);
        let (_, view) = default_view(&encounter);
        let move_there = use_on(MOVE_SLOT, Target::Hex(dest));
        assert_eq!(
            aim_at(&encounter, card_px(&encounter, &view, 3), None).click(),
            move_there
        );
        let cmd = aim_at(&encounter, ground_px(&encounter, &view, dest), None).click();
        assert_eq!(cmd, move_there);
        cmd.unwrap().apply(&mut encounter, &mut Zero);
        assert_eq!(encounter.unit(2).unwrap().pos, dest);
    }

    /// What a left click at `p` does to `pick`, aiming with the uses `pick` offers.
    fn click_at(
        pick: CardPick,
        encounter: &Encounter,
        hud: &HudLayout,
        p: Vec2,
    ) -> (CardPick, Option<Command>) {
        let (_, view) = default_view(encounter);
        let aim = Aim::resolve(p, hud, &view, encounter, &pick.uses(encounter), None);
        pick.click(aim, encounter)
    }

    fn card_hit(slot: usize) -> Aim {
        Aim::Hud(HudHit::Card(slot))
    }

    #[test]
    fn clicking_a_usable_card_chooses_it_and_clicking_it_again_puts_it_back() {
        let encounter = explorer_turn();
        let chosen = CardPick::Card {
            explorer: 2,
            ability: MOVE_SLOT,
        };
        assert_eq!(
            CardPick::None.click(card_hit(MOVE_SLOT), &encounter),
            (chosen, None)
        );
        assert_eq!(
            chosen.click(card_hit(MOVE_SLOT), &encounter),
            (CardPick::None, None)
        );
        assert_eq!(
            CardPick::None.click(card_hit(ATTACK_SLOT), &encounter),
            (CardPick::None, None),
            "every die is a 1, too low to attack, and the drone is out of reach"
        );
        assert_eq!(
            chosen.click(card_hit(ATTACK_SLOT), &encounter),
            (chosen, None),
            "an unusable card leaves the chosen one"
        );
        assert_eq!(
            ability_states(&encounter, &encounter.uses(), chosen, None)[MOVE_SLOT],
            AbilityState::Chosen
        );
    }

    #[test]
    fn a_chosen_card_lights_its_targets_and_a_target_then_a_banner_die_uses_it() {
        let mut encounter = explorer_turn();
        let (hud, view) = default_view(&encounter);
        let dest = Hex::from_offset(3, 1);
        let pick = CardPick::None.click(card_hit(MOVE_SLOT), &encounter).0;
        assert!(encounter.uses().is_empty(), "no die is selected");
        assert!(
            pick.uses(&encounter)
                .iter()
                .any(|u| u.target == Target::Hex(dest))
        );

        let (pick, command) = click_at(pick, &encounter, &hud, ground_px(&encounter, &view, dest));
        let step = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(dest),
        };
        assert_eq!(
            pick,
            CardPick::Target {
                explorer: 2,
                chosen: step
            }
        );
        assert_eq!(command, None, "a target alone sends nothing");
        assert_eq!(
            pick.banner_line(&encounter).unwrap(),
            "Move to that hex: pick a die"
        );
        assert_eq!(pick.paying(&encounter)[..4], [0, 1, 2, 3].map(DieRef::Own));

        let hud = hud.with_paying(&pick.paying(&encounter));
        let banner = hud.pay_banner().unwrap();
        let (pick, command) = click_at(pick, &encounter, &hud, banner.dice[2].center());
        assert_eq!(pick, CardPick::None);
        assert_eq!(
            command,
            Some(Command::UseWith {
                die: DieRef::Own(2),
                chosen: step
            })
        );
        command.unwrap().apply(&mut encounter, &mut Zero);
        assert_eq!(encounter.unit(2).unwrap().pos, dest);
        let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
            panic!("still unit 2's activation")
        };
        assert!(dice[2].spent && !dice[0].spent);
    }

    #[test]
    fn a_die_and_a_card_chosen_in_either_order_use_the_card_on_the_next_target() {
        let dest = Hex::from_offset(3, 1);
        let step = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(dest),
        };
        let (die, card) = (Aim::Hud(HudHit::Die(DieRef::Own(1))), card_hit(MOVE_SLOT));
        for order in [[die, card], [card, die]] {
            let mut encounter = explorer_turn();
            let mut pick = CardPick::None;
            for aim in order {
                let command;
                (pick, command) = pick.click(aim, &encounter);
                if let Some(command) = command {
                    command.apply(&mut encounter, &mut Zero);
                }
            }
            assert_eq!(pick.ability(), Some(MOVE_SLOT), "{order:?}");
            assert_eq!(encounter.selected_value(), Some(1), "{order:?}");
            let (hud, view) = default_view(&encounter);
            let clicked = click_at(pick, &encounter, &hud, ground_px(&encounter, &view, dest));
            let spend = Command::UseWith {
                die: DieRef::Own(1),
                chosen: step,
            };
            assert_eq!(clicked, (CardPick::None, Some(spend)), "{order:?}");
        }
    }

    #[test]
    fn a_hand_die_is_spent_once_the_card_and_target_are_chosen() {
        let encounter = explorer_turn();
        let chosen = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(Hex::from_offset(3, 1)),
        };
        let pick = CardPick::Target {
            explorer: 2,
            chosen,
        };
        let die = DieRef::Own(1);
        assert_eq!(
            pick.click(Aim::Hud(HudHit::Die(die)), &encounter),
            (CardPick::None, Some(Command::UseWith { die, chosen }))
        );
    }

    #[test]
    fn a_die_too_low_for_the_chosen_card_puts_the_card_back_or_is_asked_for_again() {
        let mut encounter = explorer_turn();
        let Phase::ExplorerActivation { dice, .. } = &mut encounter.phase else {
            panic!("unit 2's activation")
        };
        dice[0].value = 6;
        let (low, high) = (DieRef::Own(1), DieRef::Own(0));
        let attack = CardPick::Card {
            explorer: 2,
            ability: ATTACK_SLOT,
        };
        assert_eq!(
            attack.after_die(low, &encounter),
            (CardPick::None, Some(Command::SelectDie(low)))
        );
        assert_eq!(
            attack.after_die(high, &encounter),
            (attack, Some(Command::SelectDie(high)))
        );
        encounter.select_die(low);
        assert_eq!(encounter.selected_die_paying(ATTACK_SLOT), None);
        assert_eq!(encounter.selected_die_paying(MOVE_SLOT), Some(low));
    }

    #[test]
    fn a_pick_is_dropped_once_it_no_longer_applies() {
        let mut encounter = explorer_turn();
        let pick = CardPick::None.click(card_hit(MOVE_SLOT), &encounter).0;
        assert_eq!(pick.checked(&encounter, true), pick);
        assert_eq!(
            pick.checked(&encounter, false),
            CardPick::None,
            "not your turn"
        );
        let elsewhere = CardPick::Target {
            explorer: 2,
            chosen: AbilityUse {
                ability: MOVE_SLOT,
                target: Target::Hex(Hex::from_offset(12, 6)),
            },
        };
        assert_eq!(
            elsewhere.checked(&encounter, true),
            CardPick::None,
            "out of reach"
        );
        let other = CardPick::Card {
            explorer: 1,
            ability: MOVE_SLOT,
        };
        assert_eq!(
            other.checked(&encounter, true),
            CardPick::None,
            "another unit"
        );
        for die in 0..4 {
            encounter.select_die(DieRef::Own(die));
            let near = Hex::from_offset(2 - (die as i32 % 2), 1);
            encounter
                .use_ability(
                    AbilityUse {
                        ability: MOVE_SLOT,
                        target: Target::Hex(near),
                    },
                    &mut Zero,
                )
                .unwrap();
        }
        assert_eq!(
            pick.checked(&encounter, true),
            CardPick::None,
            "no die left to pay"
        );
    }

    #[test]
    fn a_gear_card_joins_the_hand_and_says_when_it_is_used_up() {
        use crate::gear::Gear;
        let mut encounter = explorer_turn();
        let states = |e: &Encounter| ability_states(e, &e.uses(), CardPick::None, None);
        let own = states(&encounter).len();
        let explorer = encounter.active_unit().unwrap();
        let pack = encounter.packs.get_mut(&explorer).unwrap();
        pack.gear.push(Gear::ShurikenDiscs);
        assert_eq!(states(&encounter).len(), own + 1);
        assert_ne!(states(&encounter)[own], AbilityState::UsedUp);
        let used = (explorer, Gear::ShurikenDiscs);
        encounter.round.used_gear.push(used);
        assert_eq!(states(&encounter)[own], AbilityState::UsedUp);
    }

    /// Explorer 2's turn with every die showing 1 except the first, a `first`, and one of
    /// `gear` left to use.
    fn geared_turn(gear: Gear, first: u8) -> Encounter {
        let mut encounter = explorer_turn();
        let explorer = encounter.active_unit().unwrap();
        encounter.packs.get_mut(&explorer).unwrap().gear = vec![gear];
        if let Phase::ExplorerActivation { dice, .. } = &mut encounter.phase {
            dice[0].value = first;
        }
        encounter
    }

    #[test]
    fn a_gear_tile_plays_at_once_with_a_die_selected_and_asks_for_one_without() {
        let tile = Aim::Hud(HudHit::Gear(0));
        let gear = Gear::Wrath;
        let mut encounter = geared_turn(gear, 4);
        let (asks, command) = CardPick::None.click(tile, &encounter);
        assert_eq!(command, None);
        assert_eq!(asks.paying(&encounter), [DieRef::Own(0)], "only the 4 pays");
        assert!(asks.uses(&encounter).is_empty(), "no target to click");
        assert_eq!(asks.checked(&encounter, true), asks);
        assert_eq!(asks.click(tile, &encounter).0, CardPick::None, "put back");
        let play = Command::PlayGear {
            gear,
            die: Some(DieRef::Own(0)),
        };
        let paid = asks.click(Aim::Hud(HudHit::PayDie(0)), &encounter);
        assert_eq!(paid, (CardPick::None, Some(play)));

        encounter.select_die(DieRef::Own(0));
        let at_once = CardPick::None.click(tile, &encounter);
        assert_eq!(at_once, (CardPick::None, Some(play)));

        let low = geared_turn(gear, 3);
        assert_eq!(gear_state(&low, gear), GearState::TooLow);
        assert_eq!(
            CardPick::None.click(tile, &low),
            (CardPick::None, None),
            "no die pays"
        );
        let mut played = encounter.clone();
        play.apply(&mut played, &mut Zero);
        assert_eq!(asks.checked(&played, true), CardPick::None, "used up");
    }

    #[test]
    fn a_free_action_takes_no_die_whichever_way_the_player_acts() {
        let mut encounter = geared_turn(Gear::SynInjector, 1);
        let (_, command) = CardPick::None.click(Aim::Hud(HudHit::Gear(0)), &encounter);
        command.expect("played").apply(&mut encounter, &mut Zero);
        let chosen = encounter.uses()[0];
        let aim = Aim::Board {
            pick: Pick::Hex(Hex::new(0, 0)),
            chosen: Some(chosen),
        };
        let used = (CardPick::None, Some(Command::Use(chosen)));
        assert_eq!(CardPick::None.click(aim, &encounter), used);
        let card = Aim::Hud(HudHit::Card(chosen.ability));
        let (card_first, _) = CardPick::None.click(card, &encounter);
        assert_eq!(card_first.ability(), Some(chosen.ability));
        assert_eq!(card_first.click(aim, &encounter), used);

        let (_, skip) = CardPick::None.click(Aim::Hud(HudHit::SkipFree), &encounter);
        skip.expect("skips").apply(&mut encounter, &mut Zero);
        assert_eq!(encounter.free_action(), None);
    }

    #[test]
    fn gear_tiles_sit_over_the_board_clear_of_the_feed_and_take_clicks() {
        let every = crate::gear::WARES.into_iter().filter(|g| !g.is_lasting());
        for (w, h) in SIZES {
            for free in [false, true] {
                let mut gear = [None; WARES.len()];
                for (tile, kind) in gear.iter_mut().zip(every.clone()) {
                    *tile = Some(kind);
                }
                let hud = HudLayout {
                    gear,
                    free,
                    ..HudLayout::new(vec2(w, h), false)
                };
                let tiles = hud.gear_tiles();
                for (i, r) in tiles.iter().enumerate() {
                    assert_eq!(hud.hit(r.center()), Some(HudHit::Gear(i)), "{w}x{h}");
                }
                for r in tiles.iter().chain(&hud.free_tile()) {
                    let end = vec2(r.right(), r.bottom());
                    assert!(hud.canvas().stage.contains(r.point()), "{w}x{h}");
                    assert!(hud.canvas().stage.contains(end), "{w}x{h}");
                    assert!(!r.overlaps(&hud.feed), "{w}x{h}: {r:?} covers the feed");
                }
                let skip = hud.free_tile().and_then(|r| hud.hit(r.center()));
                assert_eq!(skip, free.then_some(HudHit::SkipFree), "{w}x{h}");
            }
        }
    }

    #[test]
    fn the_pay_banner_sits_over_the_board_above_the_raised_cards_and_takes_clicks_first() {
        for (w, h) in SIZES {
            let raised =
                HudLayout::new(vec2(w, h), false).with_lift(HandLift::settled(&[true; MAX_HAND]));
            assert!(raised.pay_banner().is_none());
            let dice: Vec<DieRef> = (0..MAX_ACTION_DICE)
                .map(DieRef::Own)
                .chain((0..DESTINY_DICE).map(DieRef::Destiny))
                .collect();
            for n in 1..=dice.len() {
                let l = raised.with_paying(&dice[..n]);
                let b = l.pay_banner().unwrap();
                assert_eq!(b.dice.len(), n);
                let stage = l.canvas().stage;
                assert!(
                    stage.contains(b.card.point())
                        && stage.contains(vec2(b.card.right(), b.card.bottom())),
                    "{w}x{h} {n}: over the board"
                );
                for r in l.ability_cards().iter().chain(&l.dice).chain(&l.help) {
                    assert!(b.card.intersect(*r).is_none(), "{w}x{h} {n}: covers {r:?}");
                }
                for (i, d) in b.dice.iter().enumerate() {
                    assert!(
                        b.card.contains(d.point()),
                        "{w}x{h} {n}: die {i} on the banner"
                    );
                    assert_eq!(l.hit(d.center()), Some(HudHit::PayDie(i)));
                }
                assert_eq!(
                    l.hit(vec2(b.card.x + 2.0, b.card.y + 2.0)),
                    Some(HudHit::Chrome)
                );
            }
        }
    }

    /// A player on a phone: each tap goes through the layout as a frame of main.rs would.
    struct PhonePlayer {
        screen: Vec2,
        reading: Reading,
        pick: CardPick,
    }

    impl PhonePlayer {
        fn new(screen: (f32, f32)) -> PhonePlayer {
            PhonePlayer {
                screen: screen.into(),
                reading: Reading::Nothing,
                pick: CardPick::None,
            }
        }

        fn hud(&self, encounter: &Encounter) -> HudLayout {
            HudLayout::for_input(self.screen, true, self.reading)
                .with_lift(HandLift::settled(&[false; 3]))
                .with_gear(encounter)
                .with_paying(&self.pick.paying(encounter))
        }

        fn view(&self, encounter: &Encounter) -> View {
            let (f, c) = (Framing::of(&encounter.board), self.hud(encounter).canvas());
            OrbitCamera::framed(&f, &encounter.board, c).view(&f, c)
        }

        fn aim(&self, at: Vec2, encounter: &Encounter) -> Aim {
            let uses = self.pick.uses(encounter);
            Aim::resolve(
                at,
                &self.hud(encounter),
                &self.view(encounter),
                encounter,
                &uses,
                None,
            )
        }

        fn tap(&mut self, at: Vec2, encounter: &mut Encounter) {
            let aim = self.aim(at, encounter);
            self.reading = (self.hud(encounter))
                .reading_after_click(at, self.pick, encounter)
                .checked(encounter);
            let command;
            (self.pick, command) = self.pick.click(aim, encounter);
            if let Some(command) = command {
                command.apply(encounter, &mut Zero);
            }
        }

        fn prompt(&self, encounter: &Encounter) -> String {
            prompt(self.pick, self.reading, Aim::Nothing, encounter).unwrap()
        }
    }

    const PHONES: [(f32, f32); 4] = [
        (390.0, 664.0),
        (320.0, 568.0),
        (844.0, 340.0),
        (667.0, 320.0),
    ];

    #[test]
    fn the_take_over_banner_stays_on_the_board_clear_of_the_end_button() {
        let desktops = [(1280.0, 800.0), (800.0, 600.0), (2560.0, 1440.0)];
        let layouts =
            (desktops.map(|size| (size, false)).into_iter()).chain(PHONES.map(|size| (size, true)));
        for ((w, h), touching) in layouts {
            let hud = HudLayout::for_input(vec2(w, h), touching, Reading::Nothing);
            let TakeOverBanner { card, button, .. } = hud.take_over_banner();
            for (inner, outer) in [(button, card), (card, hud.stage)] {
                assert!(
                    outer.contains(inner.point()) && outer.contains(inner.point() + inner.size()),
                    "{w}x{h}: {inner:?} in {outer:?}"
                );
            }
            assert!(!card.overlaps(&hud.end_button), "{w}x{h}");
        }
    }

    #[test]
    fn on_a_phone_a_die_then_a_target_moves_in_two_taps() {
        for size in PHONES {
            let mut encounter = explorer_turn();
            let mut player = PhonePlayer::new(size);
            assert_eq!(player.prompt(&encounter), "Tap a die or a card");
            player.tap(player.hud(&encounter).dice[0].center(), &mut encounter);
            assert_eq!(player.prompt(&encounter), "Move: tap a lit hex");
            let dest = Hex::from_offset(2, 1);
            let at = ground_px(&encounter, &player.view(&encounter), dest);
            player.tap(at, &mut encounter);
            assert_eq!(encounter.unit(2).unwrap().pos, dest, "{size:?}");
        }
    }

    #[test]
    fn on_a_phone_a_card_a_target_and_a_die_in_the_hand_move_in_three_taps() {
        for size in PHONES {
            let mut encounter = explorer_turn();
            let mut player = PhonePlayer::new(size);
            let card = player.hud(&encounter).ability_cards()[MOVE_SLOT].center();
            player.tap(card, &mut encounter);
            assert_eq!(player.hud(&encounter).opened_card(), Some(MOVE_SLOT));
            assert_eq!(player.prompt(&encounter), "Move: tap a lit hex");
            let dest = Hex::from_offset(2, 1);
            let at = ground_px(&encounter, &player.view(&encounter), dest);
            player.tap(at, &mut encounter);
            assert_eq!(player.reading, Reading::Nothing, "the rules make way");
            assert_eq!(player.prompt(&encounter), "Move to that hex: tap a die");
            let die = player.hud(&encounter).dice[1].center();
            assert_eq!(player.hud(&encounter).hit(die), Some(HudHit::PayDie(1)));
            player.tap(die, &mut encounter);
            assert_eq!(encounter.unit(2).unwrap().pos, dest, "{size:?}");
            let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
                panic!("still unit 2's activation")
            };
            assert!(dice[1].spent && !dice[0].spent, "{size:?}: the tapped die");
        }
    }

    #[test]
    fn on_a_phone_a_die_and_a_card_in_either_order_then_a_target_move_in_three_taps() {
        for (size, die_first) in PHONES.into_iter().flat_map(|s| [(s, true), (s, false)]) {
            let mut encounter = explorer_turn();
            let mut player = PhonePlayer::new(size);
            let hud = player.hud(&encounter);
            let die = hud.dice[1].center();
            let card = hud.ability_cards()[MOVE_SLOT].center();
            for at in if die_first { [die, card] } else { [card, die] } {
                player.tap(at, &mut encounter);
            }
            assert_eq!(player.prompt(&encounter), "Move: tap a lit hex");
            let dest = Hex::from_offset(2, 1);
            let at = ground_px(&encounter, &player.view(&encounter), dest);
            player.tap(at, &mut encounter);
            assert_eq!(encounter.unit(2).unwrap().pos, dest, "{size:?} {die_first}");
        }
    }

    #[test]
    fn on_a_phone_an_unusable_card_opens_to_say_why_and_a_second_tap_closes_it() {
        for size in PHONES {
            let mut encounter = explorer_turn();
            let mut player = PhonePlayer::new(size);
            let cards = player.hud(&encounter).ability_cards();
            player.tap(cards[ATTACK_SLOT].center(), &mut encounter);
            assert_eq!(player.pick, CardPick::None);
            assert_eq!(player.hud(&encounter).opened_card(), Some(ATTACK_SLOT));
            assert_eq!(player.prompt(&encounter), "Attack needs a 3 or more");
            player.tap(cards[HEAL_SLOT].center(), &mut encounter);
            assert_eq!(player.prompt(&encounter), "Heal has no target in reach");
            player.tap(cards[HEAL_SLOT].center(), &mut encounter);
            assert_eq!(player.reading, Reading::Nothing);

            player.tap(cards[MOVE_SLOT].center(), &mut encounter);
            player.tap(cards[ATTACK_SLOT].center(), &mut encounter);
            assert_eq!(
                player.pick.ability(),
                Some(MOVE_SLOT),
                "reading keeps the pick"
            );
            player.tap(cards[MOVE_SLOT].center(), &mut encounter);
            assert_eq!(
                (player.pick, player.reading),
                (CardPick::None, Reading::Nothing),
                "the chosen card goes back"
            );
        }
    }

    #[test]
    fn on_a_phone_a_gear_tile_opens_its_rules_before_it_is_used_up() {
        for size in PHONES {
            let mut encounter = geared_turn(Gear::SynInjector, 1);
            let mut player = PhonePlayer::new(size);
            let tile = player.hud(&encounter).gear_tiles()[0].center();
            player.tap(tile, &mut encounter);
            assert_eq!(
                player.hud(&encounter).opened_gear(),
                Some(Gear::SynInjector)
            );
            assert_eq!(encounter.free_action(), None, "{size:?}: only read");
            assert_eq!(
                player.prompt(&encounter),
                "Hyskian Syn Injector: tap it again to use it"
            );
            player.tap(tile, &mut encounter);
            assert_eq!(encounter.free_action(), Some(FreeAction::Move), "{size:?}");
            assert_eq!(player.reading, Reading::Nothing);
            assert_eq!(player.prompt(&encounter), "Free move: tap a lit hex");
            let skip = player.hud(&encounter).free_tile().unwrap().center();
            player.tap(skip, &mut encounter);
            assert_eq!(encounter.free_action(), None, "{size:?}: skipped");
        }
    }

    #[test]
    fn on_a_phone_gear_and_its_die_go_in_either_order() {
        for (size, die_first) in PHONES.into_iter().flat_map(|s| [(s, true), (s, false)]) {
            let mut encounter = geared_turn(Gear::Wrath, 4);
            let mut player = PhonePlayer::new(size);
            let hud = player.hud(&encounter);
            let (tile, die) = (hud.gear_tiles()[0].center(), hud.dice[0].center());
            if die_first {
                player.tap(die, &mut encounter);
                player.tap(tile, &mut encounter);
                assert_eq!(encounter.free_action(), None, "{size:?}: only read");
                player.tap(tile, &mut encounter);
            } else {
                player.tap(tile, &mut encounter);
                assert_eq!(
                    player.prompt(&encounter),
                    "Incantation: Wrath: tap a die",
                    "{size:?}"
                );
                player.tap(die, &mut encounter);
            }
            assert_eq!(encounter.free_action(), Some(FreeAction::Move), "{size:?}");
        }
        let mut low = geared_turn(Gear::Wrath, 3);
        let mut player = PhonePlayer::new(PHONES[0]);
        let tile = player.hud(&low).gear_tiles()[0].center();
        player.tap(tile, &mut low);
        assert_eq!(player.prompt(&low), "Incantation: Wrath needs a 4 or more");
    }

    #[test]
    fn on_a_phone_gear_for_the_next_attack_is_readied_and_put_back_by_a_tap() {
        let mut encounter = geared_turn(Gear::FocusingIris, 1);
        let mut player = PhonePlayer::new(PHONES[0]);
        let tile = player.hud(&encounter).gear_tiles()[0].center();
        player.tap(tile, &mut encounter);
        assert!(encounter.is_readied(Gear::FocusingIris));
        assert_eq!(
            player.prompt(&encounter),
            "Focusing Iris: ready for your next attack"
        );
        player.tap(tile, &mut encounter);
        assert!(!encounter.is_readied(Gear::FocusingIris));
    }

    #[test]
    fn a_finger_resting_on_a_target_reads_its_odds_and_paying_repeats_them() {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(2, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
        ];
        let mut encounter = explorer_2_holds(units, 3);
        let mut player = PhonePlayer::new(PHONES[0]);
        let drone = card_px(&encounter, &player.view(&encounter), 1);
        assert_eq!(
            prompt(
                player.pick,
                player.reading,
                player.aim(drone, &encounter),
                &encounter
            )
            .unwrap(),
            "Attack, 1 hex: 67% hit, 33% crit"
        );
        assert_eq!(player.prompt(&encounter), "Tap a lit hex or enemy");
        if let Phase::ExplorerActivation { selected_die, .. } = &mut encounter.phase {
            *selected_die = None;
        }
        let attack = player.hud(&encounter).ability_cards()[ATTACK_SLOT].center();
        player.tap(attack, &mut encounter);
        assert_eq!(player.prompt(&encounter), "Attack: tap a lit enemy");
        player.tap(drone, &mut encounter);
        assert_eq!(
            player.prompt(&encounter),
            "Attack on Spindle Drone, 67% hit: tap a die"
        );
    }

    #[test]
    fn a_drag_scrolls_what_is_open_turns_the_board_and_leaves_the_hand_alone() {
        let moved = vec2(3.0, 20.0);
        for size in PHONES.into_iter().chain([(1024.0, 768.0)]) {
            let from = |reading, at: Vec2| {
                HudLayout::for_input(size.into(), true, reading).split_drag(&TouchFrame {
                    dragged_from: Some(at),
                    pan_px: moved,
                    ..TouchFrame::default()
                })
            };
            let hud = HudLayout::for_input(size.into(), true, Reading::Log);
            let drawer = hud.log.expect("the log is open").center();
            assert_eq!(from(Reading::Log, drawer), (20.0, Vec2::ZERO), "{size:?}");
            assert_eq!(from(Reading::Nothing, drawer), (0.0, moved), "{size:?}");
            let die = hud.dice[0].center();
            assert_eq!(from(Reading::Log, die), (0.0, Vec2::ZERO), "{size:?}");
        }
    }

    #[test]
    fn dragging_the_log_moves_it_one_line_for_each_line_the_finger_covers() {
        let mut log = LogScroll::default();
        log.update(100, 10);
        for _ in 0..5 {
            log.drag(8.0, 16.0);
        }
        assert_eq!(log.rows_up(), 2);
        log.drag(-24.0, 16.0);
        assert_eq!(log.rows_up(), 1);
    }

    #[test]
    fn tapping_an_enemys_turn_card_opens_its_card_until_the_next_tap() {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(2, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
        ];
        for size in PHONES {
            let mut encounter = explorer_2_holds(units.clone(), 3);
            let mut player = PhonePlayer::new(size);
            let (_, turn, card) = (player.hud(&encounter).initiative_cards(&encounter))
                .find(|&(_, turn, _)| enemy_card(turn, &encounter).is_some())
                .unwrap();
            for closing in [card.center(), player.hud(&encounter).stage.center()] {
                player.tap(card.center(), &mut encounter);
                assert_eq!(player.reading, Reading::Enemy(turn), "{size:?}");
                assert!(
                    matches!(player.aim(closing, &encounter), Aim::Hud(_)),
                    "{size:?}: the card hides what is under it"
                );
                player.tap(closing, &mut encounter);
                assert_eq!(player.reading, Reading::Nothing, "{size:?}");
            }
            let mouse = HudLayout::for_input(size.into(), false, Reading::Enemy(turn));
            let board = mouse.stage.center();
            assert_eq!(
                mouse.hit(board),
                None,
                "{size:?}: a mouse reaches the board"
            );
        }
    }

    #[test]
    fn a_mouse_click_opens_nothing_but_the_log() {
        let encounter = explorer_turn();
        let hud = HudLayout::for_input(vec2(844.0, 390.0), false, Reading::Nothing)
            .with_lift(HandLift::settled(&[false; 3]));
        let after = |at: Vec2| hud.reading_after_click(at, CardPick::None, &encounter);
        assert_eq!(after(hud.log_tab.center()), Reading::Log);
        let card = hud.ability_cards()[0];
        assert_eq!(after(vec2(card.center().x, card.y + 4.0)), Reading::Nothing);
        let open = HudLayout::for_input(hud.screen, false, Reading::Log);
        let kept = open.reading_after_click(open.dice[0].center(), CardPick::None, &encounter);
        assert_eq!(kept, Reading::Log, "clicking on leaves the log open");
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
        let states = |encounter: &Encounter| {
            ability_states(encounter, &encounter.uses(), CardPick::None, None)
        };

        let mut encounter = explorer_2_holds(units(Hex::from_offset(2, 1)), 2);
        assert_eq!(
            states(&encounter),
            [Ready, TooLow, TooLow, NoTarget, TooLow],
            "a 2 moves; nobody is wounded"
        );
        if let Phase::ExplorerActivation { selected_die, .. } = &mut encounter.phase {
            *selected_die = None;
        }
        assert_eq!(states(&encounter), [NoDieSelected; 5]);
        let hovered = |slot| ability_states(&encounter, &[], CardPick::None, Some(slot))[slot];
        assert_eq!(
            (0..5).map(hovered).collect::<Vec<_>>(),
            [Ready, TooLow, TooLow, NoTarget, TooLow],
            "with no die selected, only the hovered card shows whether any die left plays it"
        );

        let far = explorer_2_holds(units(Hex::from_offset(4, 1)), 6);
        assert_eq!(
            states(&far),
            [Ready, Ready, NoTarget, NoTarget, NoTarget],
            "the drone is out of the heavy attack's 1 hex"
        );
        assert_eq!(states(&explorer_turn()).len(), 3, "one per slot");
        encounter.end(crate::stats::Ending::Victory);
        assert_eq!(states(&encounter), []);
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
        assert_eq!(shown(&log, 4), 0..4, "a new encounter's short log");
    }

    #[test]
    fn the_wheel_over_the_open_log_scrolls_it_and_never_zooms_the_camera() {
        let board = Board::dungeon();
        let f = Framing::of(&board);
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), true);
            let c = hud.canvas();
            let zoom = |hud: &HudLayout, cursor: Vec2| {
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
            let drawer = hud.log.unwrap();
            assert_eq!(
                zoom(&hud, drawer.center()),
                (3, false),
                "{w}x{h} over the log"
            );
            let left = vec2(c.stage.x + 20.0, c.stage.center().y);
            assert_eq!(zoom(&hud, left), (0, true), "{w}x{h} over the board");
            let closed = HudLayout::new(vec2(w, h), false);
            assert_eq!(closed.log, None);
            assert_eq!(
                zoom(&closed, drawer.center()),
                (0, true),
                "{w}x{h} a closed drawer leaves the wheel to the camera"
            );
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
        let mut encounter = explorer_2_holds(units, 1);
        let (_, view) = default_view(&encounter);
        let before = encounter.phase.clone();
        if let Some(cmd) = aim_at(&encounter, ground_px(&encounter, &view, dest), None).click() {
            cmd.apply(&mut encounter, &mut Zero);
        }
        assert_eq!(encounter.unit(2).unwrap().pos, Hex::from_offset(1, 1));
        assert_eq!(encounter.phase, before, "the die is not spent");
    }

    #[test]
    fn clicking_the_ground_of_a_drone_tile_attacks_its_lowest_id_drone() {
        let target = Hex::from_offset(2, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, target),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(4, Kind::DRONE, target),
        ];
        let encounter = explorer_2_holds(units, 6);
        let (_, view) = default_view(&encounter);
        let ground = aim_at(&encounter, ground_px(&encounter, &view, target), None).click();
        assert_eq!(ground, use_on(ATTACK_SLOT, Target::Unit(1)));
        let card = aim_at(&encounter, card_px(&encounter, &view, 4), None).click();
        assert_eq!(card, use_on(ATTACK_SLOT, Target::Unit(4)));
    }

    /// Test explorer 2 holds a 3 beside drone 1, so Attack and Heavy attack both fit the drone.
    fn two_attacks_fit_drone_1() -> (Encounter, Vec2) {
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(2, 1)),
            Unit::new(2, Kind::TestExplorer, Hex::from_offset(1, 1)),
        ];
        let encounter = explorer_2_holds(units, 3);
        let (_, view) = default_view(&encounter);
        let drone = card_px(&encounter, &view, 1);
        (encounter, drone)
    }

    #[test]
    fn a_plain_click_uses_the_first_ability_that_fits_and_a_held_key_the_other() {
        let (encounter, drone) = two_attacks_fit_drone_1();
        assert_eq!(
            aim_at(&encounter, drone, None).click(),
            use_on(ATTACK_SLOT, Target::Unit(1))
        );
        assert_eq!(
            aim_at(&encounter, drone, Some(HEAVY_ATTACK_SLOT)).click(),
            use_on(HEAVY_ATTACK_SLOT, Target::Unit(1))
        );
    }

    #[test]
    fn a_held_key_that_fits_nothing_under_the_cursor_falls_back_to_the_first_ability() {
        let (encounter, drone) = two_attacks_fit_drone_1();
        assert_eq!(
            aim_at(&encounter, drone, Some(MOVE_SLOT)).click(),
            use_on(ATTACK_SLOT, Target::Unit(1)),
            "move does not take a unit"
        );
        assert_eq!(
            aim_at(&encounter, drone, Some(TEST_HEAL_SLOT)).click(),
            use_on(ATTACK_SLOT, Target::Unit(1)),
            "heal does not take a drone"
        );
    }

    #[test]
    fn the_cursor_label_names_the_ability_a_click_uses_and_the_key_for_the_other() {
        let (encounter, drone) = two_attacks_fit_drone_1();
        let uses = encounter.uses();
        assert_eq!(
            aim_at(&encounter, drone, None).label(&uses, &encounter),
            ["Attack, 1 hex: 67% hit, 33% crit", "hold C: Heavy attack"]
        );
        assert_eq!(
            aim_at(&encounter, drone, Some(HEAVY_ATTACK_SLOT)).label(&uses, &encounter),
            ["Heavy attack, 1 hex: 67% hit, 33% crit", "hold X: Attack"]
        );
        let (_, view) = default_view(&encounter);
        let open_hex = ground_px(&encounter, &view, Hex::from_offset(1, 2));
        assert_eq!(
            aim_at(&encounter, open_hex, None).label(&uses, &encounter),
            ["Move"]
        );
        let far_hex = ground_px(&encounter, &view, Hex::from_offset(12, 1));
        assert!(
            aim_at(&encounter, far_hex, None)
                .label(&uses, &encounter)
                .is_empty()
        );
    }

    #[test]
    fn clicking_a_wounded_friend_on_your_hex_never_heals_it() {
        let home = Hex::from_offset(1, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, home),
            wounded(3, Kind::Explorer, home),
        ];
        let encounter = explorer_2_holds(units, 6);
        let (_, view) = default_view(&encounter);
        let click = aim_at(&encounter, card_px(&encounter, &view, 3), None).click();
        assert_eq!(click, None, "no heal and no move onto your own hex");
    }

    #[test]
    fn a_wounded_explorer_clicking_its_own_card_or_tile_heals_itself() {
        let home = Hex::from_offset(1, 1);
        let units = vec![
            Unit::new(1, Kind::DRONE, Hex::from_offset(12, 1)),
            wounded(2, Kind::Explorer, home),
        ];
        let mut encounter = explorer_2_holds(units, 1);
        let (_, view) = default_view(&encounter);
        let heal_self = use_on(HEAL_SLOT, Target::Unit(2));
        assert_eq!(
            aim_at(&encounter, ground_px(&encounter, &view, home), None).click(),
            heal_self
        );
        let cmd = aim_at(&encounter, card_px(&encounter, &view, 2), None).click();
        assert_eq!(cmd, heal_self);
        cmd.unwrap().apply(&mut encounter, &mut Zero);
        assert_eq!(encounter.unit(2).unwrap().wounds(), Some(Wounds::default()));
        assert!(matches!(
            &encounter.phase,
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
        let encounter = explorer_2_holds(units, 6);
        let (_, view) = default_view(&encounter);
        assert_eq!(
            aim_at(&encounter, card_px(&encounter, &view, 3), None).click(),
            use_on(MOVE_SLOT, Target::Hex(friend_hex))
        );
    }

    #[test]
    fn layout_is_inside_the_window_and_non_overlapping_at_every_size() {
        for (w, h) in SIZES {
            let l = HudLayout::new(vec2(w, h), true);
            let screen = Rect::new(0.0, 0.0, w, h);
            let inside = |outer: Rect, r: Rect| {
                outer.contains(r.point()) && outer.contains(vec2(r.right(), r.bottom()))
            };
            let mut rects = vec![l.medallion, l.end_button];
            rects.extend(l.dice);
            rects.extend(l.destiny);
            for r in &rects {
                assert!(inside(l.hand, *r), "{w}x{h} {r:?} in the hand");
            }
            let HandCards::Fan(cards) = l.cards else {
                panic!("the desktop deals a fan")
            };
            rects.push(cards);
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                }
            }
            let over_board = [l.help.unwrap(), l.log_tab, l.feed, l.log.unwrap()];
            let c = l.canvas();
            for r in over_board {
                assert!(inside(c.stage, r), "{w}x{h} {r:?} over the board");
            }
            for (i, a) in over_board.iter().enumerate() {
                for b in &over_board[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                }
            }
            assert!(inside(screen, l.top_bar) && inside(screen, l.hand));
            assert_eq!(c.stage.w, w, "{w}x{h} the board takes the full width");
            assert!(c.stage.y >= l.top_bar.bottom() && c.stage.bottom() <= l.hand.y);
            assert!(c.stage.h > 0.35 * h, "{w}x{h} stage {:?}", c.stage);
            assert!(
                l.destiny_label.y < l.destiny[0].y && l.destiny_label.x >= l.destiny[0].x,
                "{w}x{h} the Destiny label sits over the pool"
            );
            assert!(
                l.log_rows() >= 8,
                "{w}x{h} the drawer shows {}",
                l.log_rows()
            );
            for n in 1..=MAX_HAND {
                let cards = l
                    .with_lift(HandLift::settled(&vec![false; n]))
                    .ability_cards();
                assert_eq!(cards.len(), n);
                for card in &cards {
                    let strip = Rect::new(card.x, card.y, card.w, 44.0 * l.scale);
                    assert!(
                        inside(l.hand, strip),
                        "{w}x{h} {n} cards: {card:?} shows its top"
                    );
                    assert!(card.bottom() > h, "{w}x{h} {n} cards: {card:?} is tucked");
                }
                let raised = l
                    .with_lift(HandLift::settled(&vec![true; n]))
                    .ability_cards();
                for (up, down) in raised.iter().zip(&cards) {
                    assert!(inside(screen, *up), "{w}x{h} {n} cards: {up:?} raised");
                    assert_eq!((up.x, up.size()), (down.x, down.size()));
                    assert!(up.bottom() > l.hand.y, "{w}x{h} rises from the hand");
                }
                for pair in cards.windows(2) {
                    let shown = pair[1].x - pair[0].x;
                    assert!(
                        shown >= 0.5 * pair[0].w,
                        "{w}x{h} {n} cards: each shows at least half"
                    );
                }
            }
        }
    }

    /// A finished encounter of `rounds` rounds, four explorers and `enemies` enemy cards.
    fn finished(rounds: usize, enemies: usize) -> Finished {
        let cards = [
            "Spindle Drone",
            "Ur-Ghul",
            "Negavolt Cultist",
            "Spindle Drone",
        ];
        Finished {
            outcome: crate::stats::Ending::Victory,
            party: ["Janus Draik", "UR-025", "Espern Locarno", "Pious Vorne"]
                .map(String::from)
                .to_vec(),
            enemies: cards[..enemies].iter().map(|c| c.to_string()).collect(),
            summary: Summary {
                rounds: vec![Tally::default(); rounds],
                total: Tally::default(),
            },
        }
    }

    const STEPS: [&[Step]; 3] = [&[], &[Step::NewCampaign], &[Step::PressOn, Step::Return]];

    #[test]
    fn the_end_banner_has_one_button_for_each_step_the_player_can_take() {
        let encounter = finished(3, 2);
        for (w, h) in SIZES {
            for steps in STEPS {
                let hud = HudLayout::new(vec2(w, h), false);
                let banner = hud.banner(steps);
                assert!(hud.canvas().stage.contains(banner.card.point()), "{w}x{h}");
                let buttons = || banner.steps.iter().map(|&(_, r)| r);
                let buttons: Vec<Rect> = buttons().chain([banner.stats_button]).collect();
                for (i, r) in buttons.iter().enumerate() {
                    assert!(banner.card.contains(r.point()), "{w}x{h}");
                    assert!(banner.card.contains(vec2(r.right(), r.bottom())));
                    assert!(buttons[..i].iter().all(|o| !o.overlaps(r)), "{w}x{h}");
                }
                let hits: Vec<Option<EndInput>> = (banner.steps.iter())
                    .map(|(_, r)| hud.end_hit(EndView::Banner, &encounter, steps, r.center()))
                    .collect();
                let expected: Vec<_> = steps.iter().map(|&s| Some(EndInput::Step(s))).collect();
                assert_eq!(hits, expected, "{w}x{h}");
            }
        }
    }

    #[test]
    fn the_stats_button_opens_the_totals_and_closing_returns_to_the_banner() {
        let encounter = finished(3, 2);
        for (w, h, steps) in (SIZES.iter()).flat_map(|&(w, h)| STEPS.map(|steps| (w, h, steps))) {
            let hud = HudLayout::new(vec2(w, h), false);
            let banner = hud.banner(steps);
            let button = banner.stats_button;
            assert!(banner.card.contains(button.point()));
            assert!(banner.card.contains(vec2(button.right(), button.bottom())));
            let opened = hud.end_hit(EndView::Banner, &encounter, steps, button.center());
            assert_eq!(opened, Some(EndInput::Toggle), "{w}x{h}");
            let view = EndView::Banner.after(EndInput::Toggle, 3);
            assert_eq!(view, EndView::Stats(StatsPage::Total));
            assert_eq!(
                hud.end_hit(EndView::Banner, &encounter, steps, banner.card.point()),
                None
            );

            let open = EndView::Stats(StatsPage::Round(1));
            let close = hud.stats_view(&encounter).close.center();
            let closed = hud.end_hit(open, &encounter, steps, close);
            assert_eq!(closed, Some(EndInput::Close));
            assert_eq!(open.after(EndInput::Close, 3), EndView::Banner);
            assert_eq!(open.after(EndInput::Toggle, 3), EndView::Banner);
        }
        assert_eq!(
            EndView::Banner.after(EndInput::Next, 3),
            EndView::Banner,
            "page keys do nothing on the banner"
        );
    }

    #[test]
    fn each_tab_shows_its_page_and_every_tab_fits_on_the_card() {
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), false);
            for (rounds, enemies) in [(1, 1), (3, 2), (12, 3), (30, 4)] {
                let encounter = finished(rounds, enemies);
                let stats = hud.stats_view(&encounter);
                let screen = Rect::new(0.0, 0.0, w, h);
                let card = stats.card;
                assert!(card.y >= hud.top_bar.bottom() && screen.contains(card.point()));
                assert!(
                    screen.contains(vec2(card.right(), card.bottom())),
                    "{w}x{h}"
                );
                let pages: Vec<StatsPage> = stats.tabs.iter().map(|&(p, _)| p).collect();
                let expected: Vec<StatsPage> = std::iter::once(StatsPage::Total)
                    .chain((0..rounds).map(StatsPage::Round))
                    .collect();
                assert_eq!(pages, expected);
                for &(page, tab) in &stats.tabs {
                    assert!(card.contains(tab.point()) && tab.right() <= card.right());
                    assert!(tab.intersect(stats.close).is_none(), "{w}x{h} {rounds}");
                    let view = EndView::Stats(StatsPage::Total);
                    let hit = hud.end_hit(view, &encounter, &[], tab.center());
                    assert_eq!(hit, Some(EndInput::Show(page)), "{w}x{h} {rounds}");
                    assert_eq!(view.after(hit.unwrap(), rounds), EndView::Stats(page));
                }
                for pair in stats.tabs.windows(2) {
                    assert!(pair[0].1.right() < pair[1].1.x, "{w}x{h} {rounds}");
                }
                assert!(stats.facts.y >= stats.tabs[0].1.bottom());
                let kinds = encounter.enemy_kinds().len();
                assert_eq!(
                    (stats.explorers.rows.len(), stats.enemies.rows.len()),
                    (4, kinds)
                );
                let last = stats.enemies.rows.last().unwrap();
                assert!(stats.explorers.head.y >= stats.facts.bottom());
                assert!(stats.enemies.head.y > stats.explorers.rows[3].bottom());
                assert!(
                    last.bottom() <= card.bottom(),
                    "{w}x{h}: the rows fit on the card"
                );
            }
        }
    }

    #[test]
    fn the_round_banner_fits_over_the_board_and_a_click_on_it_reaches_the_board() {
        let desktops = SIZES.map(|size| HudLayout::new(size.into(), false));
        let phones = PHONES.map(|size| HudLayout::for_input(size.into(), true, Reading::Nothing));
        for hud in desktops.into_iter().chain(phones) {
            let (size, stage, card) = (hud.screen, hud.stage, hud.round_banner());
            assert!(card.x >= stage.x && card.y >= stage.y, "{size}: {card:?}");
            assert!(
                card.right() <= stage.right() && card.bottom() <= stage.bottom(),
                "{size}: {card:?}"
            );
            assert!(card.h < 0.6 * hud.roll_banner(0.0, 1).h, "{size}: {card:?}");
            assert_eq!(hud.hit(card.center()), None, "{size}");
        }
    }

    #[test]
    fn on_a_phone_the_end_screens_fit_and_their_buttons_take_a_finger() {
        let inside = |outer: Rect, r: Rect| {
            outer.contains(r.point()) && r.right() <= outer.right() && r.bottom() <= outer.bottom()
        };
        for size in PHONES {
            let hud = HudLayout::for_input(size.into(), true, Reading::Nothing);
            for steps in STEPS {
                let banner = hud.banner(steps);
                assert!(inside(hud.stage, banner.card), "{size:?}");
                let buttons = banner.steps.iter().map(|&(_, r)| r);
                for button in buttons.chain([banner.stats_button]) {
                    assert!(inside(banner.card, button) && button.h >= 44.0, "{size:?}");
                }
            }
            for enemies in [2, 4] {
                let encounter = finished(12, enemies);
                let stats = hud.stats_view(&encounter);
                let [before, after] = stats.arrows.expect("a phone steps through the pages");
                for r in [before, after] {
                    assert!(inside(stats.card, r) && !r.overlaps(&stats.close));
                    assert!(r.w >= 44.0 && r.h >= 44.0, "{size:?}");
                }
                let hit = |r: Rect| {
                    let view = EndView::Stats(StatsPage::Round(3));
                    hud.end_hit(view, &encounter, &[], r.center())
                };
                assert_eq!(hit(before), Some(EndInput::Previous), "{size:?}");
                assert_eq!(hit(after), Some(EndInput::Next), "{size:?}");
                assert_eq!(hit(stats.close), Some(EndInput::Close), "{size:?}");
                let last = stats.enemies.rows.last().unwrap();
                assert!(
                    last.bottom() - stats.max_scroll <= hud.screen.y,
                    "{size:?}: a finger can scroll to the last row"
                );
                assert!(last.right() <= stats.card.right(), "{size:?}");
                if stats.upright {
                    assert_eq!(stats.max_scroll, 0.0, "{size:?}: every count shows at once");
                }
            }
        }
    }

    #[test]
    fn next_and_previous_step_through_the_pages_and_stop_at_each_end() {
        let at = |page| EndView::Stats(page);
        let (total, round) = (StatsPage::Total, StatsPage::Round);
        assert_eq!(at(total).after(EndInput::Next, 3), at(round(0)));
        assert_eq!(at(round(0)).after(EndInput::Next, 3), at(round(1)));
        assert_eq!(at(round(2)).after(EndInput::Next, 3), at(round(2)));
        assert_eq!(at(round(1)).after(EndInput::Previous, 3), at(round(0)));
        assert_eq!(at(round(0)).after(EndInput::Previous, 3), at(total));
        assert_eq!(at(total).after(EndInput::Previous, 3), at(total));
    }

    #[test]
    fn ability_cards_share_the_room_and_overlap_only_when_it_is_short() {
        let area = Rect::new(0.0, 0.0, 600.0, 160.0);
        let xs = |n| -> Vec<f32> { deal_cards(area, n, 1.0).iter().map(|r| r.x).collect() };
        assert_eq!(
            xs(3),
            [52.0, 220.0, 388.0],
            "capped at the widest card, centred"
        );
        let five = deal_cards(Rect::new(0.0, 0.0, 500.0, 160.0), 5, 1.0);
        assert_eq!(five[0].w, MIN_CARD_W, "below the narrowest they overlap");
        assert_eq!(five[4].right(), 500.0, "and still end at the edge");
        assert!(five[1].x < five[0].right());
        assert!(deal_cards(area, 0, 1.0).is_empty());
    }

    #[test]
    fn a_raised_card_takes_clicks_over_the_board_and_a_tucked_one_leaves_them() {
        for (w, h) in SIZES {
            let tucked =
                HudLayout::new(vec2(w, h), false).with_lift(HandLift::settled(&[false; 3]));
            let raised = tucked.with_lift(HandLift::settled(&[true, false, false]));
            let card = raised.ability_cards()[0];
            let over_board = vec2(card.center().x, card.y + 4.0);
            assert!(
                over_board.y < raised.hand.y,
                "{w}x{h} the raised card rises over the board"
            );
            assert_eq!(raised.hit(over_board), Some(HudHit::Card(0)), "{w}x{h}");
            assert_eq!(tucked.hit(over_board), None, "{w}x{h}");
        }
    }

    #[test]
    fn hand_lift_eases_each_card_to_where_it_is_going_at_any_frame_rate() {
        let goal = [true, false, true];
        for fps in [20.0, 60.0, 240.0] {
            let mut lift = HandLift::settled(&[false, true]);
            let mut a = Vec::new();
            for _ in 0..(0.05 * fps) as usize {
                lift.step(&goal, 1.0 / fps);
            }
            a.push(lift.0[0].unwrap());
            for _ in 0..(0.25 * fps) as usize {
                lift.step(&goal, 1.0 / fps);
            }
            assert!(
                a[0] > 0.6 && a[0] < 0.9,
                "{fps} fps: most of the way in 0.05 s, {a:?}"
            );
            assert_eq!(lift, HandLift::settled(&goal), "{fps} fps: there in 0.3 s");
        }
        let mut lift = HandLift::settled(&[true; 3]);
        lift.step(&[false], 0.016);
        assert_eq!(lift.0[1], None, "a smaller hand drops the rest");
        let mut lift = HandLift::default();
        lift.step(&[true], 0.0);
        assert_eq!(lift.0[0], Some(0.0), "a new card starts tucked");
    }

    #[test]
    fn the_hovered_card_is_the_one_on_top_and_stays_while_raised() {
        let l = HudLayout::new(vec2(560.0, 420.0), false);
        let tucked = l.with_lift(HandLift::settled(&[false; MAX_HAND]));
        let cards = tucked.ability_cards();
        assert!(cards[1].x < cards[0].right(), "cards overlap at this size");
        let both = vec2((cards[1].x + cards[0].right()) / 2.0, 415.0);
        assert_eq!(
            tucked.hovered_card(both),
            Some(1),
            "the later card is drawn on top"
        );
        let first_up = l.with_lift(HandLift::settled(&[
            true, false, false, false, false, false,
        ]));
        let up = first_up.ability_cards()[0];
        assert_eq!(first_up.hovered_card(vec2(both.x, up.y + 2.0)), Some(0));
        assert_eq!(first_up.hovered_card(vec2(both.x, up.y - 2.0)), None);
        assert_eq!(tucked.hovered_card(vec2(cards[0].x - 2.0, 415.0)), None);
    }

    #[test]
    fn the_feed_shows_the_newest_lines_and_fades_each_one_out() {
        let mut feed = LogFeed::default();
        feed.update(6, 0.0);
        assert_eq!(
            feed.shown(1.0),
            [(2, 1.0), (3, 1.0), (4, 1.0), (5, 1.0)],
            "the newest lines"
        );
        feed.update(7, 4.0);
        let shown = feed.shown(FEED_HOLD + 0.75);
        assert_eq!(shown.len(), 4);
        assert_eq!(shown[0].0, 3);
        assert!(shown[0].1 > 0.0 && shown[0].1 < 1.0, "fading: {shown:?}");
        assert_eq!(shown[3], (6, 1.0), "the line that came later holds on");
        assert_eq!(
            feed.shown(4.0 + FEED_HOLD + FEED_FADE),
            [],
            "all gone once they fade"
        );
        feed.update(2, 20.0);
        assert_eq!(
            feed.shown(20.0),
            [(0, 1.0), (1, 1.0)],
            "a new encounter starts over"
        );
    }

    #[test]
    fn clicks_on_hud_never_reach_the_board() {
        let mut encounter = explorer_turn();
        let f = Framing::of(&encounter.board);
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), false);
            let view =
                OrbitCamera::framed(&f, &encounter.board, hud.canvas()).view(&f, hud.canvas());
            let d2 = hud.dice[2].center();
            assert_eq!(
                Aim::resolve(d2, &hud, &view, &encounter, &[], None).click(),
                Some(Command::SelectDie(DieRef::Own(2)))
            );
            for i in 0..DESTINY_DICE {
                assert_eq!(
                    Aim::resolve(hud.destiny[i].center(), &hud, &view, &encounter, &[], None)
                        .click(),
                    Some(Command::SelectDie(DieRef::Destiny(i)))
                );
            }
            let e = hud.end_button.center();
            assert_eq!(
                Aim::resolve(e, &hud, &view, &encounter, &[], None).click(),
                Some(Command::EndActivation)
            );
            let hud = hud.with_lift(HandLift::settled(&[false, true, false]));
            let card = hud.ability_cards()[1].center();
            let on_card = Aim::resolve(card, &hud, &view, &encounter, &[], None);
            assert_eq!(on_card, Aim::Hud(HudHit::Card(1)));
            assert_eq!(
                on_card.click(),
                None,
                "die first, a card only shows information"
            );
            assert_eq!(
                Aim::resolve(hud.log_tab.center(), &hud, &view, &encounter, &[], None),
                Aim::Hud(HudHit::LogTab)
            );
            assert_eq!(
                Aim::resolve(hud.log_tab.center(), &hud, &view, &encounter, &[], None).click(),
                None,
                "main.rs opens the drawer, not the encounter"
            );
        }
        encounter.end(crate::stats::Ending::Victory);
        let hud = HudLayout::new(vec2(1280.0, 800.0), false);
        let view = OrbitCamera::default().view(&f, hud.canvas());
        assert_eq!(
            Aim::resolve(hud.dice[0].center(), &hud, &view, &encounter, &[], None),
            Aim::Nothing
        );
    }

    /// The whole input path minus the window: pixel -> Aim -> Command -> Encounter.
    #[test]
    fn click_path_moves_through_an_orbited_camera() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in [(1280.0, 800.0), (1900.0, 1000.0), (800.0, 600.0)] {
            for yaw in [0.0, 1.0, 2.5, 4.0, 5.5] {
                let mut encounter = explorer_turn();
                let hud = HudLayout::new(vec2(w, h), false);
                let mut cam = OrbitCamera::default(); // zoom 1 keeps the whole board on stage at any yaw
                let orbit = CameraInput {
                    orbit_drag_px: vec2(-yaw / 0.006, 0.0),
                    ..Default::default()
                };
                cam.apply(&orbit, 0.0, &f, hud.canvas());
                let view = cam.view(&f, hud.canvas());

                let click = |encounter: &mut Encounter, p: Vec2| {
                    let cmd =
                        Aim::resolve(p, &hud, &view, encounter, &encounter.uses(), None).click();
                    if let Some(c) = cmd {
                        c.apply(encounter, &mut Zero);
                    }
                    cmd
                };
                // Select die 0, click a hex two steps east of the explorer.
                click(&mut encounter, hud.dice[0].center());
                let dest = Hex::from_offset(3, 1);
                let p = view.project(world_of(dest)).unwrap();
                assert_eq!(
                    click(&mut encounter, p),
                    use_on(MOVE_SLOT, Target::Hex(dest)),
                    "{w}x{h} yaw {yaw}"
                );
                assert_eq!(encounter.unit(2).unwrap().pos, dest);
            }
        }
    }

    #[test]
    fn click_path_attacks_a_drone_through_a_zoomed_and_panned_camera() {
        let target = Hex::from_offset(2, 1);
        let mut encounter = Encounter::with_units(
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
        encounter.phase = Phase::ExplorerActivation {
            unit: 2,
            dice,
            selected_die: None,
            destiny_spent: 0,
            bonus: Bonus::default(),
        };
        let f = Framing::of(&encounter.board);
        let hud = HudLayout::new(vec2(1280.0, 800.0), false);
        let c = hud.canvas();
        let mut cam = OrbitCamera::framed(&f, &encounter.board, c);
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
        for p in [hud.dice[0].center(), card_px(&encounter, &view, 1)] {
            if let Some(cmd) =
                Aim::resolve(p, &hud, &view, &encounter, &encounter.uses(), None).click()
            {
                cmd.apply(&mut encounter, &mut a_hit);
            }
        }
        assert!(
            encounter
                .unit(1)
                .is_none_or(|u| u.pips().contains(&Pip::EnemyWound)),
            "drone took the hit"
        );
    }
}
