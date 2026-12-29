//! The rules and state of one encounter: units, rounds and turn order, the Destiny dice rolled each
//! round, explorer activations with action dice, abilities and attacks, explorers' defence
//! rolls, wounds, how many units fit on a hex, victory and defeat. Also the real-time delay
//! before each enemy acts; enemy_turn.rs decides what it does. Each thing that happens is also
//! recorded as a stats event (stats.rs).
//! Pure and serialisable: the host runs it and joiners receive copies.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ability::{Effect, HealReach, Loadout, Target};
use crate::attack::{ActionDie, Attack, AttackRoll, Dice, Outcome, WeaponKind, after_defence};
use crate::board::{Board, Footing, Traffic};
use crate::deployment::{Deployment, SpawnGap};
use crate::drone::Threat;
use crate::enemy::{self, Card};
use crate::enemy_turn;
use crate::gear::{FreeAction, Gear, HandCard, Play};
use crate::hex::Hex;
use crate::map;
use crate::rng::Rng;
use crate::roster::{Character, Party, Rgb};
use crate::round_banner;
use crate::stats::{Ending, Event, Finished, Who};
use crate::strike_playback;

pub type UnitId = u32;
pub type GroupId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Turn {
    Unit(UnitId),
    Group(GroupId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Written as the roster label, as in `{"Character":"JD"}`.
    Character(#[serde(with = "character_label")] &'static Character),
    /// Written as the card label, as in `{"Enemy":"D"}`.
    Enemy(#[serde(with = "enemy_label")] &'static Card),
    /// The generic roster explorer.
    #[cfg(test)]
    Explorer,
    /// An explorer with the test-only abilities in `ability::TEST_ABILITIES`.
    #[cfg(test)]
    TestExplorer,
}

#[cfg(test)]
impl Kind {
    pub const DRONE: Kind = Kind::Enemy(&crate::drone::CARD);
    pub const UR_GHUL: Kind = Kind::Enemy(&crate::ur_ghul::CARD);
    pub const NEGAVOLT: Kind = Kind::Enemy(&crate::negavolt::CARD);
}

mod character_label {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use crate::roster::{Character, ROSTER};

    pub fn serialize<S: Serializer>(c: &&'static Character, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(c.label)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<&'static Character, D::Error> {
        let label = String::deserialize(d)?;
        ROSTER
            .by_label(&label)
            .ok_or_else(|| D::Error::custom(format!("no character is labelled {label:?}")))
    }
}

mod enemy_label {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use crate::enemy::{CARDS, Card};

    pub fn serialize<S: Serializer>(c: &&'static Card, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(c.label)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<&'static Card, D::Error> {
        let label = String::deserialize(d)?;
        CARDS
            .by_label(&label)
            .ok_or_else(|| D::Error::custom(format!("no enemy card is labelled {label:?}")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

pub const HEX_SHARES: u8 = 6;

impl Size {
    #[cfg(test)]
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    pub const fn shares(self) -> u8 {
        match self {
            Size::Small => 2,
            Size::Medium => 3,
            Size::Large => 6,
        }
    }
}

pub fn fits(sizes: impl IntoIterator<Item = Size>) -> bool {
    sizes.into_iter().map(Size::shares).sum::<u8>() <= HEX_SHARES
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Explorers,
    Enemies,
}

/// Explorers are played with action dice and their kind's abilities; enemies act on their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Explorer {
        loadout: Loadout,
        action_dice: usize,
        defence: Dice,
        vitality_dice: usize,
    },
    Enemy(&'static Card),
}

pub struct Stats {
    pub name: &'static str,
    pub size: Size,
    pub role: Role,
    pub color: Rgb,
    pub label: &'static str,
}

impl Stats {
    pub fn side(&self) -> Side {
        match self.role {
            Role::Explorer { .. } => Side::Explorers,
            Role::Enemy(_) => Side::Enemies,
        }
    }

    pub fn loadout(&self) -> Option<Loadout> {
        match self.role {
            Role::Explorer { loadout, .. } => Some(loadout),
            Role::Enemy(_) => None,
        }
    }

    /// The dice an explorer rolls when an enemy attack lands, or `None` for an enemy.
    pub fn defence(&self) -> Option<Dice> {
        match self.role {
            Role::Explorer { defence, .. } => Some(defence),
            Role::Enemy(_) => None,
        }
    }

    /// How many d6 an explorer rolls for vitality, or `None` for an enemy.
    pub fn vitality_dice(&self) -> Option<usize> {
        match self.role {
            Role::Explorer { vitality_dice, .. } => Some(vitality_dice),
            Role::Enemy(_) => None,
        }
    }

    /// The enemy card, or `None` for an explorer.
    pub fn card(&self) -> Option<&'static Card> {
        match self.role {
            Role::Explorer { .. } => None,
            Role::Enemy(card) => Some(card),
        }
    }

    /// The health a fresh unit starts with: no wounds taken.
    fn fresh_health(&self) -> Health {
        match self.role {
            Role::Explorer { .. } => Health::Explorer(Wounds::default()),
            Role::Enemy(_) => Health::Enemy(0),
        }
    }

    /// How many wounds a unit of this kind can take: its action dice for an explorer, its
    /// card's max wounds for an enemy.
    pub fn max_wounds(&self) -> usize {
        match self.role {
            Role::Explorer { action_dice, .. } => action_dice,
            Role::Enemy(card) => card.max_wounds,
        }
    }
}

pub fn stats(kind: Kind) -> Stats {
    match kind {
        Kind::Character(c) => character_stats(c),
        Kind::Enemy(card) => card.stats(),
        #[cfg(test)]
        Kind::Explorer => character_stats(&crate::roster::GENERIC),
        #[cfg(test)]
        Kind::TestExplorer => Stats {
            name: "Test Explorer",
            size: Size::Medium,
            role: Role::Explorer {
                loadout: crate::ability::TEST_ABILITIES,
                action_dice: crate::roster::GENERIC.action_dice,
                defence: crate::roster::GENERIC.defence,
                vitality_dice: crate::roster::GENERIC.vitality_dice,
            },
            color: crate::roster::GENERIC.color,
            label: "T",
        },
    }
}

fn character_stats(c: &Character) -> Stats {
    Stats {
        name: c.name,
        size: c.size,
        role: Role::Explorer {
            loadout: c.loadout,
            action_dice: c.action_dice,
            defence: c.defence,
            vitality_dice: c.vitality_dice,
        },
        color: c.color,
        label: c.label,
    }
}

fn footing(size: Size, side: Side, others: &[&Unit]) -> Footing {
    let others_stats = || others.iter().map(|u| stats(u.kind));
    if others_stats().any(|s| s.side() != side) {
        Footing::Wall
    } else if fits(others_stats().map(|s| s.size).chain([size])) {
        Footing::Free
    } else {
        Footing::PassOnly
    }
}

/// How far enemy groups start from the explorers. It grows with the fastest explorer move and
/// with the fastest move and the longest weapon among `enemies`.
pub fn spawn_gap(party: &[Kind], enemies: &[Kind]) -> SpawnGap {
    let explorer_move = party
        .iter()
        .filter_map(|&k| stats(k).loadout())
        .map(Loadout::max_move_distance)
        .max()
        .unwrap_or(0);
    let cards = || enemies.iter().filter_map(|&k| stats(k).card());
    let enemy_move = cards().map(|c| c.max_move_distance).max().unwrap_or(0);
    let weapon_reach = cards().map(|c| c.weapon.max_reach()).max().unwrap_or(0);
    let one_move_and_strike = enemy_move + 1;
    let one_exchange = explorer_move + one_move_and_strike;
    SpawnGap {
        min_center_distance: one_exchange + 1,
        min_enemy_distance: one_move_and_strike + 1,
        min_unseen_distance: weapon_reach + 1,
    }
}

const GROUP_SIZE: usize = 4;
const MIN_GROUPS: usize = 2;
const MAX_GROUPS: usize = 4;
/// Seconds an enemy waits before it acts, so the camera can reach it first.
const ENEMY_DELAY: f32 = 1.0;
/// Seconds an enemy stays active after it acts, so the camera can show where it ended up.
const ENEMY_HOLD: f32 = 1.0;
/// How many dice the explorers roll for the Destiny pool at the start of each round.
pub const DESTINY_DICE: usize = 5;
pub const MAX_DESTINY_PER_TURN: usize = 2;

/// Dead units are removed from `Encounter::units`; nothing else holds a `Unit`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub id: UnitId,
    pub kind: Kind,
    pub pos: Hex,
    pub health: Health,
    pub group: Option<GroupId>,
}

/// The wounds a unit has taken. An explorer's wounds come in two kinds and cost action dice;
/// an enemy's are a plain count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Health {
    Explorer(Wounds),
    Enemy(usize),
}

/// What an explorer carries from one encounter to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    /// What the archeotech they found and have not spent is worth.
    pub archeotech: u32,
    /// The gear they own, in the order they bought it.
    pub gear: Vec<Gear>,
}

impl Pack {
    pub fn has(&self, gear: Gear) -> bool {
        self.gear.contains(&gear)
    }
}

/// One explorer of the party between encounters. Their place in the party gives their unit id,
/// from 1, so they keep it from one encounter to the next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub kind: Kind,
    pub wounds: Wounds,
    pub pack: Pack,
    /// Removed from the board earlier in this expedition, and out of it until Precipice.
    pub removed: bool,
}

impl Member {
    /// An explorer with no wounds who carries nothing.
    pub fn new(kind: Kind) -> Member {
        Member {
            kind,
            wounds: Wounds::default(),
            pack: Pack::default(),
            removed: false,
        }
    }

    /// `party`'s explorers, all new.
    pub fn fresh(party: Party, rng: &mut impl Rng) -> Vec<Member> {
        let deal = party.deal(rng).into_iter();
        deal.map(|c| Member::new(Kind::Character(c))).collect()
    }
}

/// What the archeotech an explorer finds is worth, by the d6 rolled for it.
fn archeotech_worth(roll: u8) -> u32 {
    match roll {
        ..=4 => 1,
        5 => 2,
        _ => 3,
    }
}

/// The archeotech one explorer found after a won encounter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    pub unit: UnitId,
    pub worth: u32,
}

/// The wounds an explorer has taken. Each one, of either kind, costs an action die. The
/// normal Heal removes only normal wounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wounds {
    pub normal: usize,
    pub grievous: usize,
}

impl Wounds {
    pub fn taken(self) -> usize {
        self.normal + self.grievous
    }
}

/// What an enemy hit gives an explorer once their defence roll is done: a hit gives a wound,
/// a crit a grievous wound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wound {
    Normal,
    Grievous,
}

/// One pip under a unit's label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pip {
    /// A wound not yet taken.
    Full,
    Wound,
    GrievousWound,
    EnemyWound,
}

impl Unit {
    pub fn new(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        Unit {
            id,
            kind,
            pos,
            health: stats(kind).fresh_health(),
            group: None,
        }
    }

    /// How many wounds the enemy has taken, or `None` for an explorer.
    pub fn enemy_wounds(&self) -> Option<usize> {
        match self.health {
            Health::Enemy(taken) => Some(taken),
            Health::Explorer(_) => None,
        }
    }

    /// The explorer's wounds, or `None` for an enemy.
    pub fn wounds(&self) -> Option<Wounds> {
        match self.health {
            Health::Enemy(_) => None,
            Health::Explorer(w) => Some(w),
        }
    }

    /// The pips under the unit's label, full ones first, then normal wounds, then grievous.
    pub fn pips(&self) -> Vec<Pip> {
        let max = stats(self.kind).max_wounds();
        let (full, wound, grievous, enemy) = match self.health {
            Health::Enemy(taken) => (max.saturating_sub(taken), 0, 0, taken),
            Health::Explorer(w) => (max.saturating_sub(w.taken()), w.normal, w.grievous, 0),
        };
        [
            (Pip::Full, full),
            (Pip::Wound, wound),
            (Pip::GrievousWound, grievous),
            (Pip::EnemyWound, enemy),
        ]
        .into_iter()
        .flat_map(|(pip, n)| std::iter::repeat_n(pip, n))
        .take(max)
        .collect()
    }

    /// The unit with every wound taken, as the blow that destroys it leaves it.
    pub fn with_every_wound(&self) -> Unit {
        let health = match self.health {
            Health::Enemy(_) => Health::Enemy(stats(self.kind).max_wounds()),
            // An explorer is only removed once they have already taken every wound.
            Health::Explorer(wounds) => Health::Explorer(wounds),
        };
        Unit {
            health,
            ..self.clone()
        }
    }

    pub fn in_group(self, group: GroupId) -> Unit {
        Unit {
            group: Some(group),
            ..self
        }
    }

    pub fn turn(&self) -> Turn {
        self.group.map_or(Turn::Unit(self.id), Turn::Group)
    }

    pub fn label(&self) -> String {
        format!("{} {}", stats(self.kind).name, self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Die {
    pub value: u8,
    pub spent: bool,
}

/// Which die an explorer picks: one of their own action dice, or one from the round's Destiny
/// pool. Each holds the die's index in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DieRef {
    Own(usize),
    Destiny(usize),
}

/// The faces of `rolled` that came up exactly once, in roll order: the Destiny dice.
pub fn destiny_faces(rolled: &[u8]) -> Vec<u8> {
    rolled
        .iter()
        .copied()
        .filter(|&face| rolled.iter().filter(|&&f| f == face).count() == 1)
        .collect()
}

/// One thing the active explorer can do with the selected die: a card's place in their hand and
/// what it is used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityUse {
    pub ability: usize,
    pub target: Target,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActionError {
    /// They do not own it, it is not one-use gear, or they have a free action to do first.
    GearNotPlayable,
    NotExplorerTurn,
    NoDieSelected,
    DieNotSelectable,
    DieCannotPay,
    NotATarget,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    ExplorerActivation {
        unit: UnitId,
        dice: Vec<Die>,
        selected_die: Option<DieRef>,
        /// Destiny dice this explorer has spent this activation.
        destiny_spent: usize,
        /// What this explorer's one-use gear has given them and they have not used yet.
        bonus: Bonus,
    },
    EnemyActivation {
        unit: UnitId,
        /// Only the host ticks it, so it stays out of snapshots. A snapshot then does not
        /// change while the enemy delay counts down.
        #[serde(skip)]
        timer: f32,
        /// Whether it has acted; the timer then counts down `ENEMY_HOLD` before the next
        /// unit's turn. Host only, like `timer`.
        #[serde(skip)]
        acted: bool,
    },
    /// The encounter has ended. It carries the finished encounter's stats, so a joiner, who never
    /// sees the events, gets them with the table.
    Over(Finished),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bonus {
    /// The gear the next attack uses up.
    pub readied: Vec<Gear>,
    /// What the explorer does next without a die, in order. Until these are done or skipped they
    /// cannot spend one.
    pub free: Vec<FreeAction>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Round {
    pub number: u32,
    pub order: Vec<Turn>,
    pub index: usize,
    /// Shared by every explorer; a spent one is gone for everyone until the next round.
    pub destiny: Vec<Die>,
    /// The gear each explorer has already used this round.
    pub used_gear: Vec<(UnitId, Gear)>,
}

/// What a log line marks, so the log can set the start of each round and each activation
/// apart from the events in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Round,
    Activation,
    Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub kind: LineKind,
    pub text: String,
}

impl PartialEq<str> for LogLine {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for LogLine {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// How a strike came out for the unit it was aimed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrikeResult {
    /// The attack roll missed.
    Missed,
    /// The explorer's defence roll cancelled it.
    Blocked,
    /// The enemy's wound save cancelled it.
    Saved,
    /// It gave a wound, as a hit or as a crit the defence roll reduced to one.
    Wounded,
    /// It gave its wound as a crit.
    Crit,
    /// It took the unit off the board.
    Destroyed,
}

/// One attack roll by one unit at another: its dice in the order they were rolled and how it
/// came out, so every window can play it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strike {
    /// The attacker as it stood when it struck.
    pub attacker: Unit,
    pub victim: String,
    pub die: ActionDie,
    pub throws: Vec<Throw>,
    pub weapon: WeaponKind,
    pub result: StrikeResult,
    pub before: Before,
}

/// What a strike can change, as it was just before the strike, so the board can keep showing
/// it until the strike's dice land.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    /// The struck unit.
    pub victim: Unit,
    /// Any other unit the attack hurts once this strike has landed, by the attacker's gear.
    pub others: Vec<Unit>,
    /// The log's length.
    pub log: usize,
    pub phase: Phase,
    pub threat: Threat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Throw {
    /// `set_aside` is the face best of two did not keep. `reroll` marks the re-roll of a miss.
    Attack {
        face: u8,
        set_aside: Option<u8>,
        outcome: Outcome,
        reroll: bool,
    },
    /// An explorer's defence roll against a landed `attack`: `left` is what the defence leaves
    /// of it. `set_aside` is the face best of two did not keep.
    Defence {
        die: ActionDie,
        face: u8,
        set_aside: Option<u8>,
        attack: Outcome,
        left: Outcome,
    },
    /// The victim's d20 wound save: `face` plus `bonus` negates the wound at `min_total` or more.
    Save {
        face: u8,
        bonus: u8,
        min_total: u8,
        negated: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Encounter {
    pub board: Board,
    pub units: Vec<Unit>,
    pub round: Round,
    pub phase: Phase,
    pub log: Vec<LogLine>,
    pub strikes: Vec<Strike>,
    pub threat: Threat,
    /// What each explorer carries, by unit id. An explorer removed from the board keeps theirs.
    pub packs: BTreeMap<UnitId, Pack>,
    /// The explorers removed from the board, as they were when removed.
    pub fallen: Vec<Unit>,
    /// The archeotech found after a victory. Empty until then.
    pub finds: Vec<Find>,
    /// Seconds until the roll banner has played every strike so far and the round banner is
    /// gone. Enemy timers wait until it is 0. Host only, like the enemy timer.
    #[serde(skip)]
    banners_showing: f32,
    /// Only the host plays the encounter and saves its stats, so joiners' snapshots leave it out.
    #[serde(skip)]
    pub events: Vec<Event>,
}

impl Encounter {
    /// A fresh board with `party`, without its removed members, at one end and two to four
    /// enemy groups on it.
    pub fn new(party: &[Member], rng: &mut impl Rng) -> Encounter {
        let board = map::generate(rng);
        let count = MIN_GROUPS + rng.below((MAX_GROUPS - MIN_GROUPS + 1) as u32) as usize;
        let standing: Vec<(&Member, UnitId)> = (party.iter().zip(1..))
            .filter(|(m, _)| !m.removed)
            .collect();
        let kinds: Vec<Kind> = standing.iter().map(|(m, _)| m.kind).collect();
        let enemies: Vec<Kind> = (0..count)
            .map(|_| Kind::Enemy(enemy::CARDS.pick(rng)))
            .collect();
        let Deployment { explorers, groups } = Deployment::place(
            &board,
            standing.len(),
            &vec![GROUP_SIZE; count],
            spawn_gap(&kinds, &enemies),
            rng,
        );
        let explorers = (explorers.into_iter().zip(&standing)).map(|(h, &(m, id))| Unit {
            health: Health::Explorer(m.wounds),
            ..Unit::new(id, m.kind, h)
        });
        let first_enemy_id = party.len() as UnitId + 1;
        let enemies = groups
            .into_iter()
            .zip(enemies)
            .zip(1..)
            .flat_map(|((hexes, kind), g)| {
                hexes
                    .into_iter()
                    .map(move |h| Unit::new(0, kind, h).in_group(g))
            })
            .zip(first_enemy_id..)
            .map(|(u, id)| Unit { id, ..u });
        let units = explorers.chain(enemies).collect();
        let mut encounter = Encounter::with_units(board, units, rng);
        encounter.packs = (standing.iter())
            .map(|&(m, id)| (id, m.pack.clone()))
            .collect();
        encounter
    }

    pub fn with_units(board: Board, units: Vec<Unit>, rng: &mut impl Rng) -> Encounter {
        for u in &units {
            let others: Vec<&Unit> = units
                .iter()
                .filter(|o| o.pos == u.pos && o.id != u.id)
                .collect();
            let s = stats(u.kind);
            assert_eq!(
                footing(s.size, s.side(), &others),
                Footing::Free,
                "{} cannot stand on {:?}",
                u.label(),
                u.pos
            );
        }
        let packs = (units.iter())
            .filter(|u| stats(u.kind).side() == Side::Explorers)
            .map(|u| (u.id, Pack::default()))
            .collect();
        let mut encounter = Encounter {
            board,
            units,
            round: Round {
                number: 0,
                order: Vec::new(),
                index: 0,
                destiny: Vec::new(),
                used_gear: Vec::new(),
            },
            phase: Phase::Over(Finished::new(Ending::Defeat, &[])),
            log: Vec::new(),
            strikes: Vec::new(),
            threat: Threat::default(),
            packs,
            fallen: Vec::new(),
            finds: Vec::new(),
            banners_showing: 0.0,
            events: Vec::new(),
        };
        for u in &encounter.units {
            encounter.events.push(Event::Placed {
                unit: encounter.who(u.id),
                side: stats(u.kind).side(),
                group: u.group,
            });
        }
        encounter.start_round(rng);
        encounter
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    /// The ids of the explorers on the board, lowest first.
    pub fn explorers(&self) -> Vec<UnitId> {
        let mut ids: Vec<UnitId> = (self.units.iter())
            .filter(|u| stats(u.kind).side() == Side::Explorers)
            .map(|u| u.id)
            .collect();
        ids.sort();
        ids
    }

    pub fn stacks(&self) -> BTreeMap<Hex, Vec<&Unit>> {
        let mut stacks: BTreeMap<Hex, Vec<&Unit>> = BTreeMap::new();
        for u in &self.units {
            stacks.entry(u.pos).or_default().push(u);
        }
        for stack in stacks.values_mut() {
            stack.sort_by_key(|u| u.id);
        }
        stacks
    }

    pub fn members(&self, turn: Turn) -> Vec<&Unit> {
        let mut members: Vec<&Unit> = self.units.iter().filter(|u| u.turn() == turn).collect();
        members.sort_by_key(|u| u.id);
        members
    }

    fn next_member(&self, turn: Turn, after: Option<UnitId>) -> Option<UnitId> {
        self.members(turn)
            .into_iter()
            .map(|u| u.id)
            .find(|&id| after.is_none_or(|a| id > a))
    }

    pub fn outcome(&self) -> Option<Ending> {
        match &self.phase {
            Phase::Over(finished) => Some(finished.outcome),
            _ => None,
        }
    }

    pub fn active_unit(&self) -> Option<UnitId> {
        match self.phase {
            Phase::ExplorerActivation { unit, .. } | Phase::EnemyActivation { unit, .. } => {
                Some(unit)
            }
            Phase::Over(_) => None,
        }
    }

    pub(crate) fn traffic(&self, mover: UnitId) -> Traffic {
        let s = stats(self.unit(mover).expect("a living mover").kind);
        self.stacks()
            .into_iter()
            .map(|(h, mut stack)| {
                stack.retain(|u| u.id != mover);
                (h, footing(s.size, s.side(), &stack))
            })
            .filter(|&(_, f)| f != Footing::Free)
            .collect()
    }

    /// The living unit `id` as the stats name it.
    pub(crate) fn who(&self, id: UnitId) -> Who {
        let unit = self.unit(id).expect("a living unit");
        Who {
            id,
            name: stats(unit.kind).name.to_string(),
        }
    }

    pub(crate) fn say(&mut self, text: String) {
        self.say_as(LineKind::Event, text);
    }

    pub(crate) fn say_as(&mut self, kind: LineKind, text: String) {
        self.log.push(LogLine { kind, text });
    }

    fn start_round(&mut self, rng: &mut impl Rng) {
        let mut order: Vec<Turn> = Vec::new();
        for turn in self.units.iter().map(Unit::turn) {
            if !order.contains(&turn) {
                order.push(turn);
            }
        }
        rng.shuffle(&mut order);
        let rolled: Vec<u8> = (0..DESTINY_DICE).map(|_| rng.d6()).collect();
        let destiny: Vec<Die> = destiny_faces(&rolled)
            .into_iter()
            .map(|value| Die {
                value,
                spent: false,
            })
            .collect();
        self.round = Round {
            number: self.round.number + 1,
            order,
            index: 0,
            destiny,
            used_gear: Vec::new(),
        };
        let n = self.round.number;
        self.events.push(Event::RoundStarted {
            number: n,
            destiny: self.round.destiny.iter().map(|d| d.value).collect(),
        });
        self.banners_showing += round_banner::SECONDS;
        self.say_as(LineKind::Round, format!("Round {n}"));
        let faces: Vec<String> = self
            .round
            .destiny
            .iter()
            .map(|d| d.value.to_string())
            .collect();
        if faces.is_empty() {
            self.say("Destiny dice: none".into());
        } else {
            self.say(format!("Destiny dice: {}", faces.join(" ")));
        }
        self.begin_next_turn(rng);
    }

    fn begin_next_turn(&mut self, rng: &mut impl Rng) {
        while let Some(&turn) = self.round.order.get(self.round.index) {
            if let Some(id) = self.next_member(turn, None) {
                self.begin_activation(id, rng);
                return;
            }
            self.round.index += 1;
        }
        self.start_round(rng);
    }

    fn begin_activation(&mut self, id: UnitId, rng: &mut impl Rng) {
        let kind = self.unit(id).expect("activating a living unit").kind;
        self.phase = match stats(kind).role {
            Role::Explorer { action_dice, .. } => {
                let taken = self.unit(id).unwrap().wounds().unwrap_or_default().taken();
                let rolled: Vec<u8> = (0..action_dice.saturating_sub(taken))
                    .map(|_| rng.d6())
                    .collect();
                let enhanced = self.has_gear(id, Gear::ReflexEnhancer) && rolled.contains(&1);
                let kept = rolled.iter().map(|&face| match face {
                    1 if enhanced => rng.d6(),
                    _ => face,
                });
                let dice: Vec<Die> = kept
                    .map(|value| Die {
                        value,
                        spent: false,
                    })
                    .collect();
                self.events.push(Event::Activated {
                    unit: self.who(id),
                    dice: dice.iter().map(|d| d.value).collect(),
                });
                let faces = |faces: &mut dyn Iterator<Item = u8>| -> String {
                    faces.map(|f| f.to_string()).collect::<Vec<_>>().join(" ")
                };
                let first = faces(&mut rolled.iter().copied());
                let label = self.unit(id).unwrap().label();
                if rolled.is_empty() {
                    self.say_as(LineKind::Activation, format!("{label} has no dice to roll"));
                } else {
                    self.say_as(LineKind::Activation, format!("{label} rolls {first}"));
                }
                if enhanced {
                    let after = faces(&mut dice.iter().map(|d| d.value));
                    self.say(format!("{label} re-rolls each 1: {after}"));
                }
                Phase::ExplorerActivation {
                    unit: id,
                    dice,
                    selected_die: None,
                    destiny_spent: 0,
                    bonus: Bonus::default(),
                }
            }
            Role::Enemy(_) => {
                self.events.push(Event::Activated {
                    unit: self.who(id),
                    dice: Vec::new(),
                });
                Phase::EnemyActivation {
                    unit: id,
                    timer: ENEMY_DELAY,
                    acted: false,
                }
            }
        };
    }

    fn outcome_reached(&mut self, rng: &mut impl Rng) -> bool {
        let left = |side| self.units.iter().any(|u| stats(u.kind).side() == side);
        if !left(Side::Enemies) {
            self.say("All enemies destroyed. Victory!".into());
            self.find_archeotech(rng);
            self.end(Ending::Victory);
        } else if !left(Side::Explorers) {
            self.end(Ending::Defeat);
            self.say("All explorers have fallen. Defeat.".into());
        } else {
            return false;
        }
        true
    }

    /// Every explorer still standing finds archeotech.
    pub(crate) fn find_archeotech(&mut self, rng: &mut impl Rng) {
        for unit in self.explorers() {
            let roll = rng.d6();
            let worth = archeotech_worth(roll);
            self.packs.entry(unit).or_default().archeotech += worth;
            self.finds.push(Find { unit, worth });
            self.events.push(Event::ArcheotechFound {
                unit: self.who(unit),
                roll,
                worth,
            });
            let label = self.unit(unit).expect("a living explorer").label();
            self.say(format!(
                "{label} finds archeotech worth {worth} (rolled {roll})"
            ));
        }
    }

    pub(crate) fn end(&mut self, outcome: Ending) {
        self.events.push(Event::Ended { outcome });
        self.phase = Phase::Over(Finished::new(outcome, &self.events));
    }

    fn advance(&mut self, rng: &mut impl Rng) {
        if self.outcome_reached(rng) {
            return;
        }
        let turn = self.round.order[self.round.index];
        if let Some(next) = self.next_member(turn, self.active_unit()) {
            self.begin_activation(next, rng);
        } else {
            self.round.index += 1;
            self.begin_next_turn(rng);
        }
    }

    /// Selects an unspent die. A Destiny die is refused once this explorer has spent
    /// `MAX_DESTINY_PER_TURN` of them this activation.
    pub fn select_die(&mut self, die: DieRef) {
        if !self.selectable_dice().iter().any(|&(d, _)| d == die) {
            return;
        }
        if let Phase::ExplorerActivation { selected_die, .. } = &mut self.phase {
            *selected_die = Some(die);
        }
    }

    /// The dice `select_die` accepts now with their faces: unspent own dice by index, then
    /// unspent Destiny dice by index while this explorer may still spend one. None while they
    /// have a free action to do.
    fn selectable_dice(&self) -> Vec<(DieRef, Die)> {
        let Phase::ExplorerActivation {
            dice,
            destiny_spent,
            bonus,
            ..
        } = &self.phase
        else {
            return Vec::new();
        };
        if !bonus.free.is_empty() {
            return Vec::new();
        }
        let destiny = if *destiny_spent < MAX_DESTINY_PER_TURN {
            &self.round.destiny[..]
        } else {
            &[]
        };
        let own = dice.iter().enumerate().map(|(i, &d)| (DieRef::Own(i), d));
        let destiny = destiny
            .iter()
            .enumerate()
            .map(|(i, &d)| (DieRef::Destiny(i), d));
        own.chain(destiny).filter(|(_, d)| !d.spent).collect()
    }

    /// The dice the active explorer can select now whose face pays card `ability` of their hand,
    /// own dice first, then Destiny dice.
    pub fn dice_paying(&self, ability: usize) -> Vec<DieRef> {
        match self.active_hand().get(ability) {
            Some(card) => self.dice_at_least(card.ability.min_die),
            None => Vec::new(),
        }
    }

    /// The dice the active explorer can select now that show `min_die` or more, own dice first,
    /// then Destiny dice.
    pub fn dice_at_least(&self, min_die: u8) -> Vec<DieRef> {
        (self.selectable_dice().into_iter())
            .filter(|(_, d)| d.value >= min_die)
            .map(|(r, _)| r)
            .collect()
    }

    /// The selected die, if its face pays the ability in loadout slot `ability`.
    pub fn selected_die_paying(&self, ability: usize) -> Option<DieRef> {
        let Phase::ExplorerActivation { selected_die, .. } = &self.phase else {
            return None;
        };
        selected_die.filter(|die| self.dice_paying(ability).contains(die))
    }

    fn bonus(&self) -> Option<&Bonus> {
        match &self.phase {
            Phase::ExplorerActivation { bonus, .. } => Some(bonus),
            _ => None,
        }
    }

    fn bonus_mut(&mut self) -> Option<&mut Bonus> {
        match &mut self.phase {
            Phase::ExplorerActivation { bonus, .. } => Some(bonus),
            _ => None,
        }
    }

    /// What the active explorer does next without a die, or skips.
    pub fn free_action(&self) -> Option<FreeAction> {
        self.bonus()?.free.first().copied()
    }

    /// Whether the active explorer can use card `ability` of their hand without a die now.
    pub fn is_free(&self, ability: usize) -> bool {
        let hand = self.active_hand();
        let card = hand.get(ability);
        card.is_some_and(|c| self.free_action().is_some_and(|f| f.covers(c.ability)))
    }

    pub fn is_readied(&self, gear: Gear) -> bool {
        self.bonus().is_some_and(|b| b.readied.contains(&gear))
    }

    /// The one-use gear `explorer` has left, with how many of each, in the order they first
    /// bought it.
    pub fn one_use_gear(&self, explorer: UnitId) -> Vec<(Gear, usize)> {
        let mut left: Vec<(Gear, usize)> = Vec::new();
        for &gear in self.packs.get(&explorer).map_or(&[][..], |p| &p.gear) {
            match left.iter_mut().find(|(g, _)| *g == gear) {
                Some((_, count)) => *count += 1,
                None if gear.is_lasting() => {}
                None => left.push((gear, 1)),
            }
        }
        left
    }

    /// The active explorer plays a piece of their one-use gear. Gear for the next attack is
    /// readied, or put back when it already is. Any other is used up, spending `die` if it takes
    /// one. A rejected play changes nothing.
    pub fn play_gear(&mut self, gear: Gear, die: Option<DieRef>) -> Result<(), ActionError> {
        let Phase::ExplorerActivation { unit, .. } = self.phase else {
            return Err(ActionError::NotExplorerTurn);
        };
        if !self.has_gear(unit, gear) || self.free_action().is_some() {
            return Err(ActionError::GearNotPlayable);
        }
        let label = self.unit(unit).expect("the active explorer").label();
        let name = gear.name();
        let (min_die, heals, then) = match gear.play() {
            Play::Lasting => return Err(ActionError::GearNotPlayable),
            Play::NextAttack => {
                let bonus = self.bonus_mut().expect("an explorer's turn");
                match bonus.readied.iter().position(|&g| g == gear) {
                    Some(at) => drop(bonus.readied.remove(at)),
                    None => bonus.readied.push(gear),
                }
                return Ok(());
            }
            Play::Now {
                min_die,
                heals,
                then,
            } => (min_die, heals, then),
        };
        let mut destiny = false;
        if let Some(min_die) = min_die {
            let die = die
                .filter(|die| self.dice_at_least(min_die).contains(die))
                .ok_or(ActionError::DieCannotPay)?;
            destiny = matches!(die, DieRef::Destiny(_));
            self.select_die(die);
            self.spend_selected();
        }
        self.say(format!("{label} uses {name}"));
        self.use_up(unit, gear, destiny);
        if heals > 0 {
            self.heal(unit, unit, heals);
        }
        if let Phase::ExplorerActivation {
            selected_die,
            bonus,
            ..
        } = &mut self.phase
        {
            *selected_die = None;
            bonus.free = then.to_vec();
        }
        self.drop_useless_free_actions();
        Ok(())
    }

    /// Takes one `gear` out of its owner's pack for good.
    fn use_up(&mut self, owner: UnitId, gear: Gear, destiny: bool) {
        let gears = &mut self.packs.get_mut(&owner).expect("an owner").gear;
        let at = gears.iter().position(|&g| g == gear);
        gears.remove(at.expect("the owner has it"));
        self.events.push(Event::GearUsed {
            unit: self.who(owner),
            gear: gear.name().to_string(),
            destiny,
        });
    }

    /// The active explorer passes on `action`, when that is their next free action.
    pub fn skip_free_action(&mut self, action: FreeAction) {
        if self.free_action() == Some(action) {
            self.next_free_action();
            self.drop_useless_free_actions();
        }
    }

    fn next_free_action(&mut self) {
        if let Some(bonus) = self.bonus_mut()
            && !bonus.free.is_empty()
        {
            bonus.free.remove(0);
        }
    }

    /// Passes on free actions with nowhere to move or nothing to attack.
    fn drop_useless_free_actions(&mut self) {
        while self.free_action().is_some() && self.uses().is_empty() {
            self.next_free_action();
        }
    }

    /// The explorer whose hand the HUD shows: the acting one, else the lowest id alive.
    pub fn shown_explorer(&self) -> Option<&Unit> {
        let explorer = |u: &&Unit| stats(u.kind).side() == Side::Explorers;
        self.active_unit()
            .and_then(|id| self.unit(id))
            .filter(explorer)
            .or_else(|| self.units.iter().filter(explorer).min_by_key(|u| u.id))
    }

    fn has_gear(&self, explorer: UnitId, gear: Gear) -> bool {
        self.packs.get(&explorer).is_some_and(|p| p.has(gear))
    }

    /// The cards `explorer` can act with: their loadout in order, then their gear's.
    pub fn hand_of(&self, explorer: &Unit) -> Vec<HandCard> {
        let own = stats(explorer.kind).loadout().into_iter();
        let own = own.flat_map(Loadout::abilities).map(|&ability| HandCard {
            ability,
            gear: None,
        });
        let gear = self.packs.get(&explorer.id).into_iter();
        let gear = gear.flat_map(|p| &p.gear).filter_map(|&gear| {
            Some(HandCard {
                ability: gear.ability()?,
                gear: Some(gear),
            })
        });
        own.chain(gear).collect()
    }

    /// The active explorer's hand. Empty outside an explorer's activation.
    pub fn active_hand(&self) -> Vec<HandCard> {
        match self.phase {
            Phase::ExplorerActivation { unit, .. } => {
                self.unit(unit).map_or(Vec::new(), |u| self.hand_of(u))
            }
            _ => Vec::new(),
        }
    }

    /// Whether the active explorer has already used `card` this round, and it works only once.
    pub fn is_used_up(&self, card: HandCard) -> bool {
        let used = |gear| Some((self.active_unit()?, gear));
        (card.gear.and_then(used)).is_some_and(|used| self.round.used_gear.contains(&used))
    }

    /// The face of the active explorer's selected die, own or Destiny.
    pub fn selected_value(&self) -> Option<u8> {
        self.selected_die().map(|die| die.value)
    }

    /// Which die of the active explorer's is selected.
    pub fn selected_ref(&self) -> Option<DieRef> {
        match &self.phase {
            Phase::ExplorerActivation { selected_die, .. } => *selected_die,
            _ => None,
        }
    }

    fn selected_die(&self) -> Option<Die> {
        let Phase::ExplorerActivation {
            dice,
            selected_die: Some(die),
            ..
        } = &self.phase
        else {
            return None;
        };
        let die = match *die {
            DieRef::Own(i) => dice[i],
            DieRef::Destiny(i) => self.round.destiny[i],
        };
        Some(die)
    }

    /// Every way the active explorer can do their free action or, without one, spend the selected
    /// die, in hand order. Empty with neither.
    pub fn uses(&self) -> Vec<AbilityUse> {
        let (free, die) = (self.free_action(), self.selected_value());
        (self.active_hand().iter().enumerate())
            .filter(|(_, card)| match free {
                Some(free) => free.covers(card.ability),
                None => die.is_some_and(|die| card.ability.can_pay(die)),
            })
            .flat_map(|(a, _)| self.uses_of(a))
            .collect()
    }

    /// Every target of card `ability` of the active explorer's hand, whatever the dice show.
    pub fn uses_of(&self, ability: usize) -> Vec<AbilityUse> {
        let (Phase::ExplorerActivation { unit, .. }, Some(&card)) =
            (&self.phase, self.active_hand().get(ability))
        else {
            return Vec::new();
        };
        if self.is_used_up(card) {
            return Vec::new();
        }
        self.targets_of(*unit, card.ability.effect)
            .into_iter()
            .map(|target| AbilityUse { ability, target })
            .collect()
    }

    fn targets_of(&self, user: UnitId, effect: Effect) -> Vec<Target> {
        let pos = self.unit(user).expect("a living user").pos;
        match effect {
            Effect::Move { max_distance } => self
                .board
                .reachable(pos, max_distance, &self.traffic(user))
                .into_iter()
                .map(Target::Hex)
                .collect(),
            Effect::Attack(attack) => self
                .attack_targets(user, attack)
                .into_iter()
                .map(Target::Unit)
                .collect(),
            Effect::Heal { reach, .. } => {
                if self.wounded_healed_by(user, reach).is_empty() {
                    vec![]
                } else {
                    vec![Target::Unit(user)]
                }
            }
        }
    }

    fn wounded_healed_by(&self, user: UnitId, reach: HealReach) -> Vec<UnitId> {
        let healer = self.unit(user).expect("a living user");
        let friends = self.units.iter().filter(|u| {
            u.id != user
                && stats(u.kind).side() == Side::Explorers
                && match reach {
                    HealReach::SelfOnly => false,
                    HealReach::Friends { max_distance } => {
                        u.pos.distance(healer.pos) <= max_distance
                    }
                }
        });
        std::iter::once(healer)
            .chain(friends)
            .filter(|u| u.wounds().is_some_and(|w| w.normal > 0))
            .map(|u| u.id)
            .collect()
    }

    pub(crate) fn attack_targets(&self, user: UnitId, attack: Attack) -> Vec<UnitId> {
        let attacker = self.unit(user).expect("a living attacker");
        let side = stats(attacker.kind).side();
        self.units
            .iter()
            .filter(|u| stats(u.kind).side() != side)
            .filter(|u| attack.table.dice_at(u.pos.distance(attacker.pos)).is_some())
            .filter(|u| self.board.has_line_of_sight(attacker.pos, u.pos))
            .map(|u| u.id)
            .collect()
    }

    /// Does `chosen`, which must be one of `uses()`, as the free action or by spending the
    /// selected die. A rejected use spends nothing and rolls nothing.
    pub fn use_ability(
        &mut self,
        chosen: AbilityUse,
        rng: &mut impl Rng,
    ) -> Result<(), ActionError> {
        let Phase::ExplorerActivation { unit: user, .. } = self.phase else {
            return Err(ActionError::NotExplorerTurn);
        };
        let free = self.free_action().is_some();
        let die = self.selected_value();
        if !free && die.is_none() {
            return Err(ActionError::NoDieSelected);
        }
        let card =
            (self.active_hand().get(chosen.ability).copied()).ok_or(ActionError::NotATarget)?;
        let ability = card.ability;
        if die.is_some_and(|die| !ability.can_pay(die)) {
            return Err(ActionError::DieCannotPay);
        }
        if !self.uses().contains(&chosen) {
            return Err(ActionError::NotATarget);
        }
        let destiny = matches!(self.selected_ref(), Some(DieRef::Destiny(_)));
        self.events.push(Event::AbilityUsed {
            unit: self.who(user),
            ability: ability.name.to_string(),
            die,
            destiny,
        });
        match free {
            true => self.next_free_action(),
            false => self.spend_selected(),
        }
        if let Some(gear) = card.gear {
            self.round.used_gear.push((user, gear));
        }
        // A free attack counts as the lowest die that pays for it.
        let face = die.unwrap_or(ability.min_die);
        self.perform(user, ability.effect, chosen.target, face, rng);
        self.drop_useless_free_actions();
        Ok(())
    }

    /// Selects `die` and spends it on `chosen`, as one action. A die `select_die` would refuse,
    /// or a rejected use, spends nothing, rolls nothing and keeps the die selected before.
    pub fn use_ability_with(
        &mut self,
        die: DieRef,
        chosen: AbilityUse,
        rng: &mut impl Rng,
    ) -> Result<(), ActionError> {
        let Phase::ExplorerActivation { selected_die, .. } = &mut self.phase else {
            return Err(ActionError::NotExplorerTurn);
        };
        let before = *selected_die;
        if !self.selectable_dice().iter().any(|&(d, _)| d == die) {
            return Err(ActionError::DieNotSelectable);
        }
        self.select_die(die);
        let result = self.use_ability(chosen, rng);
        if result.is_err()
            && let Phase::ExplorerActivation { selected_die, .. } = &mut self.phase
        {
            *selected_die = before;
        }
        result
    }

    fn spend_selected(&mut self) {
        let Phase::ExplorerActivation {
            dice,
            selected_die,
            destiny_spent,
            ..
        } = &mut self.phase
        else {
            return;
        };
        match selected_die.take() {
            Some(DieRef::Own(i)) => dice[i].spent = true,
            Some(DieRef::Destiny(i)) => {
                self.round.destiny[i].spent = true;
                *destiny_spent += 1;
            }
            None => {}
        }
    }

    fn perform(
        &mut self,
        user: UnitId,
        effect: Effect,
        target: Target,
        die: u8,
        rng: &mut impl Rng,
    ) {
        match effect {
            Effect::Move { .. } => {
                let Target::Hex(dest) = target else {
                    unreachable!("targets_of offers a move only hexes")
                };
                self.units.iter_mut().find(|u| u.id == user).unwrap().pos = dest;
            }
            Effect::Attack(attack) => {
                let Target::Unit(first) = target else {
                    unreachable!("targets_of offers an attack only units")
                };
                let attacker = self.unit(user).unwrap();
                let side = stats(attacker.kind).side();
                let target_hex = self.unit(first).unwrap().pos;
                let dice = attack
                    .table
                    .dice_at(attacker.pos.distance(target_hex))
                    .expect("an offered target is in reach");
                let torrent: Vec<UnitId> = self
                    .units
                    .iter()
                    .filter(|u| attack.torrent && u.id != first && u.pos == target_hex)
                    .filter(|u| stats(u.kind).side() != side)
                    .map(|u| u.id)
                    .collect();
                let readied =
                    (self.bonus_mut()).map_or(Vec::new(), |b| std::mem::take(&mut b.readied));
                for &gear in &readied {
                    self.use_up(user, gear, false);
                }
                let mut given = 0;
                let volley = attack.volley(die);
                let mut victim = first;
                for _ in 0..volley.attacks {
                    let Some(next) = self
                        .unit(victim)
                        .or_else(|| self.enemy_on(target_hex, side))
                        .map(|u| u.id)
                    else {
                        break;
                    };
                    victim = next;
                    let wounds = self.strike(user, victim, attack, dice, volley.reroll_misses, rng);
                    if victim == first {
                        given += wounds;
                    }
                }
                for victim in torrent {
                    if self.unit(victim).is_some() {
                        self.strike(user, victim, attack, dice, volley.reroll_misses, rng);
                    }
                }
                if given > 0 && readied.contains(&Gear::CondemnorRound) {
                    self.wound_with_gear(first, 1, Gear::CondemnorRound, user);
                    given += 1;
                }
                if given > 0 && readied.contains(&Gear::FocusingIris) {
                    let others: Vec<UnitId> = (self.units.iter())
                        .filter(|u| u.id != first && u.pos == target_hex)
                        .map(|u| u.id)
                        .collect();
                    for other in others {
                        self.wound_with_gear(other, given, Gear::FocusingIris, user);
                    }
                }
                self.outcome_reached(rng);
            }
            Effect::Heal { wounds, reach } => {
                for id in self.wounded_healed_by(user, reach) {
                    self.heal(id, user, wounds);
                }
            }
        }
    }

    /// `healer` removes up to `wounds` normal wounds from the explorer `id`.
    fn heal(&mut self, id: UnitId, healer: UnitId, wounds: usize) {
        let label = self.unit(healer).unwrap().label();
        let patient = self.units.iter_mut().find(|u| u.id == id).unwrap();
        let Health::Explorer(w) = &mut patient.health else {
            unreachable!("only explorers are healed")
        };
        let removed = wounds.min(w.normal);
        if removed == 0 {
            return;
        }
        w.normal -= removed;
        let patient = patient.label();
        self.events.push(Event::Healed {
            unit: self.who(id),
            by: self.who(healer),
            wounds: removed,
        });
        let noun = if removed == 1 { "wound" } else { "wounds" };
        self.say(format!("{label} heals {removed} {noun} on {patient}"));
    }

    /// `gear` adds `wounds` wounds to the attack `by` has just made. The board shows them once
    /// the attack's dice land.
    fn wound_with_gear(&mut self, enemy: UnitId, wounds: usize, gear: Gear, by: UnitId) {
        let Some(unit) = self.unit(enemy).cloned() else {
            return;
        };
        let noun = if wounds == 1 { "wound" } else { "wounds" };
        let name = gear.name();
        self.say(format!(
            "{} takes {wounds} {noun} from {name}",
            unit.label()
        ));
        self.wound_enemy(enemy, wounds, by);
        let destroyed = self.unit(enemy).is_none();
        let Some(strike) = self.strikes.last_mut() else {
            return;
        };
        if strike.before.victim.id != enemy {
            strike.before.others.push(unit);
        } else if destroyed {
            strike.result = StrikeResult::Destroyed;
        }
    }

    /// One attack roll by the unit `attacker` at `victim`, with its wound if it lands. Returns how
    /// many wounds it gives.
    pub(crate) fn strike(
        &mut self,
        attacker: UnitId,
        victim: UnitId,
        attack: Attack,
        dice: Dice,
        reroll_misses: bool,
        rng: &mut impl Rng,
    ) -> usize {
        let attack_throw = |roll: AttackRoll, reroll| Throw::Attack {
            face: roll.roll,
            set_aside: roll.set_aside,
            outcome: roll.outcome,
            reroll,
        };
        let before = Before {
            victim: self.unit(victim).unwrap().clone(),
            others: Vec::new(),
            log: self.log.len(),
            phase: self.phase.clone(),
            threat: self.threat,
        };
        let first = dice.roll(rng);
        let mut outcome = first.outcome;
        let mut throws = vec![attack_throw(first, false)];
        let by = self.unit(attacker).unwrap().clone();
        let struck = self.unit(victim).unwrap();
        let distance = by.pos.distance(struck.pos);
        let (attacker_label, victim_label) = (by.label(), struck.label());
        self.say(format!(
            "{attacker_label} {} {victim_label} (rolled {})",
            outcome.verb(),
            first.roll
        ));
        let rerolled = reroll_misses && outcome == Outcome::Miss;
        if rerolled {
            let reroll = dice.roll(rng);
            outcome = reroll.outcome;
            throws.push(attack_throw(reroll, true));
            self.say(format!(
                "{attacker_label} {} {victim_label} (re-rolled {})",
                outcome.verb(),
                reroll.roll
            ));
        }
        self.events.push(Event::Attacked {
            attacker: self.who(attacker),
            victim: self.who(victim),
            outcome,
            rerolled,
            distance,
        });
        let missed = outcome == Outcome::Miss;
        if !missed && let Some(defence) = stats(self.unit(victim).unwrap().kind).defence() {
            let defended = defence.roll(rng);
            let left = after_defence(outcome, defended.outcome);
            let result = match (outcome, left) {
                (_, Outcome::Miss) => "blocks it",
                (Outcome::Crit, Outcome::Hit) => "turns the crit into a wound",
                _ => "fails",
            };
            self.say(format!(
                "{victim_label} defends (rolled {}): {result}",
                defended.roll
            ));
            throws.push(Throw::Defence {
                die: defence.die(),
                face: defended.roll,
                set_aside: defended.set_aside,
                attack: outcome,
                left,
            });
            self.events.push(Event::Defended {
                unit: self.who(victim),
                attack: outcome,
                left,
            });
            outcome = left;
        }
        let save = match outcome {
            Outcome::Miss => None,
            _ => self.roll_wound_save(victim, rng),
        };
        let negated = matches!(save, Some(Throw::Save { negated: true, .. }));
        throws.extend(save);
        let (result, wounds) = match outcome {
            Outcome::Miss if missed => (StrikeResult::Missed, 0),
            Outcome::Miss => (StrikeResult::Blocked, 0),
            _ if negated => (StrikeResult::Saved, 0),
            Outcome::Hit | Outcome::Crit => {
                let wounds = match (self.unit(victim).unwrap().health, outcome) {
                    (Health::Enemy(_), _) => {
                        let wounds = attack.damage(outcome);
                        self.wound_enemy(victim, wounds, attacker);
                        wounds
                    }
                    (Health::Explorer(_), Outcome::Crit) => {
                        self.wound(victim, Wound::Grievous, attacker);
                        1
                    }
                    (Health::Explorer(_), _) => {
                        self.wound(victim, Wound::Normal, attacker);
                        1
                    }
                };
                let result = match (self.unit(victim), outcome) {
                    (None, _) => StrikeResult::Destroyed,
                    (Some(_), Outcome::Crit) => StrikeResult::Crit,
                    (Some(_), _) => StrikeResult::Wounded,
                };
                (result, wounds)
            }
        };
        let strike = Strike {
            attacker: by,
            victim: victim_label,
            die: dice.die(),
            throws,
            weapon: attack.weapon,
            result,
            before,
        };
        self.banners_showing += strike_playback::play_seconds(&strike);
        self.strikes.push(strike);
        wounds
    }

    /// Gives an explorer one wound from the unit `by`. An explorer who has already taken all
    /// their wounds is removed from the board instead.
    pub(crate) fn wound(&mut self, id: UnitId, wound: Wound, by: UnitId) {
        let (unit, by) = (self.who(id), self.who(by));
        let explorer = self.units.iter_mut().find(|u| u.id == id).unwrap();
        let max = stats(explorer.kind).max_wounds();
        let label = explorer.label();
        let Health::Explorer(w) = &mut explorer.health else {
            unreachable!("only explorers take wounds")
        };
        if w.taken() >= max {
            let at = self.units.iter().position(|u| u.id == id).unwrap();
            let removed = self.units.remove(at);
            self.fallen.push(removed);
            self.events.push(Event::Destroyed { unit, by });
            self.say(format!(
                "{label} has no wounds left and is removed from the board"
            ));
            return;
        }
        let kind = match wound {
            Wound::Normal => {
                w.normal += 1;
                "a wound"
            }
            Wound::Grievous => {
                w.grievous += 1;
                "a grievous wound"
            }
        };
        self.events.push(Event::Wounded {
            unit,
            by,
            wounds: 1,
            grievous: wound == Wound::Grievous,
        });
        self.say(format!("{label} takes {kind}"));
    }

    /// Rolls the struck unit's wound save when its card has one.
    fn roll_wound_save(&mut self, victim: UnitId, rng: &mut impl Rng) -> Option<Throw> {
        let unit = self.unit(victim).unwrap();
        let save = stats(unit.kind).card().and_then(|c| c.wound_save)?;
        let (kind, pos, label) = (unit.kind, unit.pos, unit.label());
        let nearby = self
            .units
            .iter()
            .filter(|u| u.id != victim && u.kind == kind && u.pos.distance(pos) <= 1)
            .count() as u8;
        let roll = rng.d20();
        let bonus = nearby * save.bonus_per_nearby_same_kind;
        let negated = roll + bonus >= save.min_total;
        if negated {
            self.events.push(Event::WoundSaved {
                unit: self.who(victim),
            });
        }
        let result = if negated { "negated" } else { "suffers it" };
        self.say(format!(
            "{label} rolls {roll} + {bonus} against the wound: {result}"
        ));
        Some(Throw::Save {
            face: roll,
            bonus,
            min_total: save.min_total,
            negated,
        })
    }

    /// The enemy removes up to `wounds` of its own wounds.
    pub(crate) fn heal_enemy(&mut self, id: UnitId, wounds: usize) {
        let Some(Health::Enemy(taken)) = self
            .units
            .iter_mut()
            .find(|u| u.id == id)
            .map(|u| &mut u.health)
        else {
            return;
        };
        let removed = wounds.min(*taken);
        *taken -= removed;
        if removed > 0 {
            self.events.push(Event::Healed {
                unit: self.who(id),
                by: self.who(id),
                wounds: removed,
            });
        }
    }

    /// Gives an enemy `wounds` wounds from the unit `by`; it is destroyed once it has taken its
    /// card's max wounds.
    pub(crate) fn wound_enemy(&mut self, id: UnitId, wounds: usize, by: UnitId) {
        if self.unit(id).is_none() {
            return;
        }
        let (unit, by) = (self.who(id), self.who(by));
        let enemy = self.units.iter_mut().find(|u| u.id == id).unwrap();
        let max = stats(enemy.kind).max_wounds();
        let Health::Enemy(taken) = &mut enemy.health else {
            unreachable!("explorers take wounds one at a time, by kind")
        };
        let given = wounds.min(max.saturating_sub(*taken));
        *taken += wounds;
        let destroyed = *taken >= max;
        let (label, kind) = (enemy.label(), enemy.kind);
        self.events.push(Event::Wounded {
            unit: unit.clone(),
            by: by.clone(),
            wounds: given,
            grievous: false,
        });
        if destroyed {
            self.units.retain(|u| u.id != id);
            self.events.push(Event::Destroyed { unit, by });
            self.say(format!("{label} is destroyed"));
            if stats(kind)
                .card()
                .is_some_and(|c| c.raises_threat_when_destroyed)
            {
                self.raise_threat();
            }
        }
    }

    pub fn end_activation(&mut self, rng: &mut impl Rng) {
        if matches!(self.phase, Phase::ExplorerActivation { .. }) {
            self.advance(rng);
        }
    }

    /// Ticks the enemy's timers: it acts once `ENEMY_DELAY` runs out, and the next turn
    /// starts once `ENEMY_HOLD` runs out after that. Neither timer runs while a strike's
    /// dice or the round banner still show.
    pub fn update(&mut self, mut dt: f32, rng: &mut impl Rng) {
        if self.banners_showing > 0.0 {
            dt -= self.banners_showing;
            self.banners_showing = (-dt).max(0.0);
            if dt <= 0.0 {
                return;
            }
        }
        if let Phase::EnemyActivation { unit, timer, acted } = &mut self.phase {
            *timer -= dt;
            if *timer > 0.0 {
                return;
            }
            if *acted {
                self.advance(rng);
            } else {
                let id = *unit;
                *timer = ENEMY_HOLD;
                *acted = true;
                enemy_turn::act(self, id, rng);
            }
        }
    }

    fn enemy_on(&self, hex: Hex, side: Side) -> Option<&Unit> {
        self.units
            .iter()
            .find(|u| u.pos == hex && stats(u.kind).side() != side)
    }

    pub(crate) fn raise_threat(&mut self) {
        if let Some(raised) = self.threat.raised() {
            self.threat = raised;
            self.events.push(Event::ThreatRaised {
                level: raised.level(),
            });
            self.say(format!("Threat level rises to {}", raised.level()));
        }
    }

    pub(crate) fn move_unit(&mut self, id: UnitId, dest: Hex, verb: &str) {
        let unit = self.units.iter_mut().find(|u| u.id == id).unwrap();
        if unit.pos != dest {
            unit.pos = dest;
            let label = unit.label();
            self.say(format!("{label} {verb}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::ability::EXPLORER_ATTACK;
    use crate::attack::Reach;
    use crate::board::{Cell, Terrain};
    use crate::enemy_turn::testing::{
        acts, d6, d20, defence, enemy_wounds, h, hurt, line_board, logged, out_of_wounds, table,
        wounded, wounds,
    };
    use crate::hex::connected;
    use crate::rng::doubles::{Lcg, Script};

    fn fresh_encounter(rng: &mut impl Rng) -> Encounter {
        let party = Member::fresh(Party::Random, rng);
        Encounter::new(&party, rng)
    }

    #[test]
    fn members_bring_their_wounds_onto_the_new_board() {
        let wounds = Wounds {
            normal: 2,
            grievous: 1,
        };
        let party = [
            Member {
                wounds,
                ..Member::new(Kind::Explorer)
            },
            Member::new(Kind::Explorer),
        ];
        let encounter = Encounter::new(&party, &mut Lcg(7));
        let explorers: Vec<Health> = (encounter.units.iter())
            .filter(|u| stats(u.kind).side() == Side::Explorers)
            .map(|u| u.health)
            .collect();
        assert_eq!(
            explorers,
            [
                Health::Explorer(wounds),
                Health::Explorer(Wounds::default())
            ]
        );
    }

    #[test]
    fn a_win_gives_each_explorer_standing_archeotech_by_their_own_roll() {
        for (roll, worth) in [(1, 1), (4, 1), (5, 2), (6, 3)] {
            let units = vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(1)),
                Unit::new(3, Kind::Explorer, h(2)),
                Unit::new(4, Kind::DRONE, h(5)),
            ];
            let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
            encounter.packs.get_mut(&1).unwrap().archeotech = 10;
            while encounter.unit(2).is_some() {
                encounter.wound(2, Wound::Normal, 4);
            }
            encounter.wound_enemy(4, 99, 1);
            assert!(encounter.outcome_reached(&mut Script(vec![roll - 1, 4])));
            assert_eq!(encounter.outcome(), Some(Ending::Victory));
            let carried: Vec<u32> = encounter.packs.values().map(|p| p.archeotech).collect();
            assert_eq!(carried, [10 + worth, 0, 2], "a {roll}, then a 5");
        }
    }

    #[test]
    fn a_defeat_finds_nothing() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(5)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        while encounter.unit(1).is_some() {
            encounter.wound(1, Wound::Grievous, 2);
        }
        assert!(encounter.outcome_reached(&mut Script(vec![5, 5])));
        assert_eq!(encounter.outcome(), Some(Ending::Defeat));
        assert_eq!(encounter.packs[&1].archeotech, 0);
        assert_eq!(encounter.fallen[0].wounds().unwrap().grievous, 4);
    }

    /// An encounter on a straight corridor where explorer 1 is active with the given dice.
    fn explorer_turn(units: Vec<Unit>, faces: [u8; 4]) -> Encounter {
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.begin_activation(
            1,
            &mut Script(faces.iter().map(|&f| f as u32 - 1).collect()),
        );
        encounter
    }

    const MOVE_SLOT: usize = 0;
    const ATTACK_SLOT: usize = 1;
    const HEAL_SLOT: usize = 2;
    const HEAVY_ATTACK_SLOT: usize = 2;

    fn move_to(encounter: &mut Encounter, dest: Hex) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(dest),
        };
        encounter.use_ability(chosen, &mut Script(vec![]))
    }

    fn attack(
        encounter: &mut Encounter,
        target: UnitId,
        rng: &mut Script,
    ) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: ATTACK_SLOT,
            target: Target::Unit(target),
        };
        encounter.use_ability(chosen, rng)
    }

    /// The targets the selected die offers to the ability in `slot`.
    fn targets(encounter: &Encounter, slot: usize) -> Vec<Target> {
        encounter
            .uses()
            .into_iter()
            .filter(|u| u.ability == slot)
            .map(|u| u.target)
            .collect()
    }

    fn spent_count(encounter: &Encounter) -> usize {
        match &encounter.phase {
            Phase::ExplorerActivation { dice, .. } => dice.iter().filter(|d| d.spent).count(),
            _ => panic!("not an explorer activation"),
        }
    }

    #[test]
    fn new_encounter_places_four_explorers_and_two_to_four_groups_of_four_of_one_enemy_kind() {
        let encounters = (0..50)
            .map(|s| fresh_encounter(&mut Lcg(s)))
            .chain([fresh_encounter(&mut Script(vec![]))]);
        let (mut seen, mut kinds) = (HashSet::new(), HashSet::new());
        for encounter in encounters {
            let enemies: Vec<&Unit> = encounter
                .units
                .iter()
                .filter(|u| stats(u.kind).card().is_some())
                .collect();
            let n = enemies.len() / 4;
            assert_eq!(
                (encounter.units.len() - enemies.len(), enemies.len() % 4),
                (4, 0)
            );
            let groups: HashSet<Option<GroupId>> = enemies.iter().map(|u| u.group).collect();
            assert_eq!(groups, (1..=n as GroupId).map(Some).collect());
            for g in 1..=n as GroupId {
                let members = encounter.members(Turn::Group(g));
                assert!(
                    members.iter().all(|u| u.kind == members[0].kind),
                    "group {g} is all one kind"
                );
                kinds.insert(stats(members[0].kind).name);
                assert!(connected(&members.iter().map(|u| u.pos).collect()));
            }
            let spots: HashSet<Hex> = encounter.units.iter().map(|u| u.pos).collect();
            assert_eq!(spots.len(), encounter.units.len());
            assert!(
                spots
                    .iter()
                    .all(|&p| encounter.board.terrain(p) == Some(Terrain::Open))
            );
            assert!(
                encounter
                    .units
                    .iter()
                    .all(|u| stats(u.kind).card().is_some() || u.group.is_none())
            );
            assert_eq!(encounter.round.order.len(), 4 + n);
            seen.insert(n);
        }
        assert_eq!(seen, HashSet::from([2, 3, 4]));
        assert_eq!(
            kinds,
            HashSet::from(["Spindle Drone", "Ur-Ghul", "Negavolt Cultist"])
        );
    }

    fn activation_roll(kind: Kind) -> Vec<u8> {
        let encounter = explorer_turn(vec![Unit::new(1, kind, h(0))], [1, 3, 5, 6]);
        let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
            panic!()
        };
        dice.iter().map(|d| d.value).collect()
    }

    #[test]
    fn ur_025_rolls_three_activation_dice_and_the_others_roll_four() {
        use crate::roster::{ESPERN_LOCARNO, JANUS_DRAIK, PIOUS_VORNE, TADDEUS_THE_PURIFIER};
        assert_eq!(activation_roll(UR_025), [1, 3, 5]);
        for c in [
            &JANUS_DRAIK,
            &TADDEUS_THE_PURIFIER,
            &ESPERN_LOCARNO,
            &PIOUS_VORNE,
        ] {
            assert_eq!(
                activation_roll(Kind::Character(c)),
                [1, 3, 5, 6],
                "{}",
                c.name
            );
        }
    }

    /// Explorer 1 owns `gear` and has just rolled `faces`, with drone 2 at `drone` hexes away.
    fn geared_turn(gear: &[Gear], drone: i32, faces: &[u32]) -> Encounter {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(drone)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.packs.get_mut(&1).unwrap().gear = gear.to_vec();
        let faces = faces.iter().map(|f| f - 1).collect();
        encounter.begin_activation(1, &mut Script(faces));
        encounter
    }

    #[test]
    fn a_reflex_enhancer_rerolls_each_1_once() {
        let faces = |encounter: &Encounter| -> Vec<u8> {
            let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
                panic!("an explorer's turn")
            };
            dice.iter().map(|d| d.value).collect()
        };
        let rolled = [1, 4, 1, 6, 5, 1];
        let plain = geared_turn(&[], 6, &rolled);
        assert_eq!(faces(&plain), [1, 4, 1, 6]);
        let enhanced = geared_turn(&[Gear::ReflexEnhancer], 6, &rolled);
        assert_eq!(faces(&enhanced), [5, 4, 1, 6], "a second 1 stays");
        let log: Vec<&str> = enhanced.log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            log[log.len() - 2..],
            [
                "Explorer 1 rolls 1 4 1 6",
                "Explorer 1 re-rolls each 1: 5 4 1 6"
            ]
        );
        assert_eq!(
            enhanced.active_hand().len(),
            plain.active_hand().len(),
            "it adds no card"
        );
    }

    #[test]
    fn shuriken_discs_take_any_die_and_work_once_a_round() {
        let discs = 3;
        let mut encounter = geared_turn(&[Gear::ShurikenDiscs], 3, &[1, 1, 1, 1]);
        encounter.select_die(DieRef::Own(0));
        assert_eq!(targets(&encounter, discs), [Target::Unit(2)]);
        let throw = AbilityUse {
            ability: discs,
            target: Target::Unit(2),
        };
        encounter.use_ability(throw, &mut Script(vec![4])).unwrap();
        assert!(encounter.unit(2).is_none(), "a hit on 5 deals 3 wounds");

        for (drone, reached) in [(1, false), (2, true), (3, true), (4, false)] {
            let encounter = geared_turn(&[Gear::ShurikenDiscs], drone, &[1, 1, 1, 1]);
            assert_eq!(!encounter.uses_of(discs).is_empty(), reached, "{drone}");
        }

        let mut encounter = geared_turn(&[Gear::ShurikenDiscs], 3, &[1, 1, 1, 1]);
        encounter
            .use_ability_with(DieRef::Own(0), throw, &mut Script(vec![0]))
            .unwrap();
        assert_eq!(
            encounter.use_ability_with(DieRef::Own(1), throw, &mut Script(vec![4])),
            Err(ActionError::NotATarget),
            "used this round"
        );
        encounter.start_round(&mut Script(vec![]));
        encounter.begin_activation(1, &mut Script(vec![]));
        assert_eq!(encounter.uses_of(discs), [throw], "ready again next round");
    }

    /// Plays explorer 1's `gear` with own die 0, and uses it up.
    fn play(encounter: &mut Encounter, gear: Gear) {
        encounter.play_gear(gear, Some(DieRef::Own(0))).unwrap();
        assert!(encounter.one_use_gear(1).is_empty(), "used up");
    }

    #[test]
    fn a_syn_injector_moves_its_owner_without_a_die() {
        let mut encounter = geared_turn(&[Gear::SynInjector], 6, &[1, 1, 1, 1]);
        encounter.select_die(DieRef::Own(1));
        encounter.play_gear(Gear::SynInjector, None).unwrap();
        assert_eq!(encounter.free_action(), Some(FreeAction::Move));
        assert!(
            encounter.dice_at_least(1).is_empty(),
            "the move comes first"
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(encounter.selected_value(), None);
        move_to(&mut encounter, h(3)).unwrap();
        assert_eq!(encounter.unit(1).unwrap().pos, h(3));
        assert_eq!(spent_count(&encounter), 0);
        assert_eq!(encounter.dice_at_least(1).len(), 4, "dice work again");
        assert_eq!(
            encounter.play_gear(Gear::SynInjector, None),
            Err(ActionError::GearNotPlayable),
            "there was only one"
        );
    }

    #[test]
    fn resolve_spends_any_die_to_heal_a_wound_then_moves_for_free() {
        let mut encounter = geared_turn(&[Gear::Resolve], 6, &[1, 1, 1, 1]);
        encounter.wound(1, Wound::Normal, 2);
        encounter.wound(1, Wound::Normal, 2);
        play(&mut encounter, Gear::Resolve);
        assert_eq!(wounds(&encounter, 1), (1, 0));
        assert_eq!(spent_count(&encounter), 1);
        move_to(&mut encounter, h(2)).unwrap();
        assert_eq!(spent_count(&encounter), 1);
    }

    #[test]
    fn wrath_takes_a_4_and_gives_a_move_then_an_attack() {
        let mut encounter = geared_turn(&[Gear::Wrath], 9, &[3, 4, 1, 1]);
        assert_eq!(
            encounter.play_gear(Gear::Wrath, Some(DieRef::Own(0))),
            Err(ActionError::DieCannotPay)
        );
        encounter
            .play_gear(Gear::Wrath, Some(DieRef::Own(1)))
            .unwrap();
        assert_eq!(
            attack(&mut encounter, 2, &mut roll(6)),
            Err(ActionError::NotATarget),
            "the move comes first"
        );
        move_to(&mut encounter, h(3)).unwrap();
        assert_eq!(encounter.free_action(), Some(FreeAction::Attack));
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(enemy_wounds(&encounter, 2), 1);
        assert_eq!(spent_count(&encounter), 1, "only the 4");
        assert_eq!(encounter.free_action(), None);
    }

    #[test]
    fn a_free_action_can_be_skipped_and_one_with_no_target_is_dropped() {
        let near = |drone| {
            let mut encounter = geared_turn(&[Gear::Wrath], drone, &[4, 1, 1, 1]);
            play(&mut encounter, Gear::Wrath);
            encounter.skip_free_action(FreeAction::Attack);
            assert_eq!(encounter.free_action(), Some(FreeAction::Move));
            encounter.skip_free_action(FreeAction::Move);
            encounter
        };
        assert_eq!(near(4).free_action(), Some(FreeAction::Attack));
        assert_eq!(near(11).free_action(), None, "no enemy in reach");
    }

    /// Explorer 1 with `gear` readied, three drones stacked 2 hexes away and a fourth beyond.
    fn readied_at_a_stack(gear: &[Gear]) -> Encounter {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(2)),
            Unit::new(3, Kind::DRONE, h(2)),
            Unit::new(4, Kind::DRONE, h(2)),
            Unit::new(5, Kind::DRONE, h(3)),
        ];
        let mut encounter = explorer_turn(units, [6, 6, 6, 6]);
        encounter.packs.get_mut(&1).unwrap().gear = gear.to_vec();
        for &g in gear {
            encounter.play_gear(g, None).unwrap();
            assert!(encounter.is_readied(g));
        }
        encounter.select_die(DieRef::Own(0));
        encounter
    }

    fn drone_wounds(encounter: &Encounter) -> [usize; 4] {
        [2, 3, 4, 5].map(|id| enemy_wounds(encounter, id))
    }

    #[test]
    fn a_focusing_iris_spreads_the_targets_wounds_to_its_whole_hex_for_one_attack() {
        let mut encounter = readied_at_a_stack(&[Gear::FocusingIris]);
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(drone_wounds(&encounter), [1, 1, 1, 0]);
        assert!(encounter.one_use_gear(1).is_empty(), "used up");
        encounter.select_die(DieRef::Own(1));
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(drone_wounds(&encounter), [2, 1, 1, 0], "one attack only");
    }

    #[test]
    fn a_condemnor_round_adds_a_wound_to_an_attack_that_gives_one() {
        let mut encounter = readied_at_a_stack(&[Gear::CondemnorRound]);
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(drone_wounds(&encounter), [2, 0, 0, 0]);
        let mut both = readied_at_a_stack(&[Gear::CondemnorRound, Gear::FocusingIris]);
        attack(&mut both, 2, &mut roll(5)).unwrap();
        assert_eq!(drone_wounds(&both), [2, 2, 2, 0]);
    }

    #[test]
    fn gear_that_destroys_the_target_counts_as_the_strike_destroying_it() {
        let gear = [Gear::CondemnorRound, Gear::FocusingIris];
        let mut encounter = readied_at_a_stack(&gear);
        for unit in encounter.units.iter_mut().filter(|u| u.id > 1) {
            unit.health = Health::Enemy(stats(Kind::DRONE).max_wounds() - 2);
        }
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        let standing = [2, 3, 4, 5].map(|id| encounter.unit(id).is_some());
        assert_eq!(standing, [false, false, false, true]);
        assert_eq!(encounter.strikes.len(), 1);
        assert_eq!(encounter.strikes[0].result, StrikeResult::Destroyed);
    }

    #[test]
    fn readied_gear_is_used_up_by_a_miss_and_kept_when_put_back_or_not_used() {
        let gear = [Gear::CondemnorRound, Gear::FocusingIris];
        let mut missed = readied_at_a_stack(&gear);
        attack(&mut missed, 2, &mut roll(1)).unwrap();
        assert_eq!(drone_wounds(&missed), [0; 4]);
        assert!(missed.one_use_gear(1).is_empty());

        let mut kept = readied_at_a_stack(&gear);
        kept.play_gear(Gear::FocusingIris, None).unwrap();
        assert!(!kept.is_readied(Gear::FocusingIris), "put back");
        attack(&mut kept, 2, &mut roll(5)).unwrap();
        assert_eq!(kept.one_use_gear(1), [(Gear::FocusingIris, 1)]);

        let mut idle = readied_at_a_stack(&gear);
        idle.end_activation(&mut Script(vec![]));
        assert_eq!(idle.one_use_gear(1).len(), 2);
    }

    #[test]
    fn move_spends_exactly_one_die_and_relocates() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(move_to(&mut encounter, h(3)), Ok(()));
        assert_eq!(encounter.unit(1).unwrap().pos, h(3));
        assert_eq!(spent_count(&encounter), 1);
    }

    #[test]
    fn move_beyond_range_is_rejected_and_costs_nothing() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(move_to(&mut encounter, h(4)), Err(ActionError::NotATarget));
        assert_eq!(encounter.unit(1).unwrap().pos, h(0));
        assert_eq!(spent_count(&encounter), 0);
    }

    #[test]
    fn spent_die_cannot_be_reused() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        move_to(&mut encounter, h(1)).unwrap();
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            move_to(&mut encounter, h(2)),
            Err(ActionError::NoDieSelected)
        );
    }

    #[test]
    fn attack_rejects_die_below_three() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [2, 3, 4, 5],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            attack(&mut encounter, 2, &mut Script(vec![])),
            Err(ActionError::DieCannotPay)
        );
        assert_eq!(enemy_wounds(&encounter, 2), 0);
    }

    fn drone_at(q: i32) -> Encounter {
        explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(q)),
            ],
            [3, 3, 4, 5],
        )
    }

    fn roll(face: u32) -> Script {
        Script(vec![face - 1])
    }

    /// The units the attack can be used on.
    fn target_ids(encounter: &Encounter) -> Vec<UnitId> {
        targets(encounter, ATTACK_SLOT)
            .into_iter()
            .map(|t| match t {
                Target::Unit(id) => id,
                Target::Hex(h) => panic!("an attack offered hex {h:?}"),
            })
            .collect()
    }

    #[test]
    fn attack_reaches_a_drone_two_hexes_away() {
        let mut encounter = drone_at(2);
        encounter.select_die(DieRef::Own(0));
        assert_eq!(target_ids(&encounter), [2]);
        assert_eq!(attack(&mut encounter, 2, &mut roll(3)), Ok(()));
        assert_eq!(spent_count(&encounter), 1);
    }

    #[test]
    fn the_next_enemy_waits_until_the_explorers_dice_have_shown() {
        let mut encounter = drone_at(2);
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(3)).unwrap();
        let dice = strike_playback::play_seconds(&encounter.strikes[0]);
        let banners = round_banner::SECONDS + dice;
        encounter.end_activation(&mut Script(vec![]));
        assert_eq!(encounter.active_unit(), Some(2));
        let waiting = |encounter: &Encounter| {
            matches!(encounter.phase, Phase::EnemyActivation { acted: false, .. })
        };
        encounter.update(banners, &mut Script(vec![]));
        assert!(
            waiting(&encounter),
            "its delay starts once the dice are gone"
        );
        encounter.update(ENEMY_DELAY - 0.1, &mut Script(vec![]));
        assert!(waiting(&encounter));
        encounter.update(0.2, &mut Script(vec![d20(16), d6(1), d6(1)]));
        assert!(!waiting(&encounter), "then it acts after its own delay");
    }

    #[test]
    fn attack_rejects_a_drone_past_the_longest_attack() {
        let Reach::Hexes(max) = EXPLORER_ATTACK.table.max_distance() else {
            panic!("the explorer attack has a farthest hex");
        };
        let mut encounter = drone_at(max as i32 + 1);
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            attack(&mut encounter, 2, &mut roll(6)),
            Err(ActionError::NotATarget)
        );
        assert_eq!(
            (enemy_wounds(&encounter, 2), spent_count(&encounter)),
            (0, 0)
        );
    }

    #[test]
    fn attack_rejects_a_drone_behind_a_blocked_hex() {
        let cells = (0..6).map(|q| {
            let terrain = if q == 2 {
                Terrain::Blocked
            } else {
                Terrain::Open
            };
            (h(q), Cell { terrain, piece: 0 })
        });
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(4)),
        ];
        let mut encounter =
            Encounter::with_units(Board::new(cells, []), units, &mut Script(vec![]));
        encounter.begin_activation(1, &mut Script(vec![2, 2, 2, 2]));
        encounter.select_die(DieRef::Own(0));
        assert!(target_ids(&encounter).is_empty());
        let mut attack_roll = roll(6);
        assert_eq!(
            attack(&mut encounter, 2, &mut attack_roll),
            Err(ActionError::NotATarget)
        );
        assert_eq!(
            (enemy_wounds(&encounter, 2), spent_count(&encounter)),
            (0, 0)
        );
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
    }

    #[test]
    fn a_six_on_the_action_die_pays_for_an_adjacent_attack_that_hits_on_5() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [6, 3, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(enemy_wounds(&encounter, 2), 1);
    }

    #[test]
    fn crit_deals_three_and_destroys_a_drone() {
        let mut encounter = drone_at(1);
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(9)).unwrap();
        assert!(encounter.unit(2).is_none());
        assert_eq!(encounter.outcome(), Some(Ending::Victory));
        assert!(
            encounter
                .log
                .iter()
                .any(|l| l == "Explorer 1 crits Spindle Drone 2 (rolled 9)"),
            "{:?}",
            encounter.log
        );
        assert!(
            encounter
                .log
                .iter()
                .any(|l| l == "Spindle Drone 2 is destroyed"),
            "{:?}",
            encounter.log
        );
    }

    #[test]
    fn a_strike_records_how_it_came_out_and_who_struck_with_what() {
        let shot = |face| {
            let mut encounter = drone_at(3);
            encounter.select_die(DieRef::Own(0));
            attack(&mut encounter, 2, &mut roll(face)).unwrap();
            encounter
        };
        let clawed = |victim: Unit, draws: [u32; 2]| {
            let units = vec![victim, Unit::new(2, Kind::UR_GHUL, h(1))];
            let mut encounter = table(line_board(12), units);
            let (strikes, misses) = (vec![d20(7), draws[0], draws[1]], vec![d6(1); 5]);
            acts(&mut encounter, 2, [strikes, misses].concat());
            encounter
        };
        let explorer = || Unit::new(1, Kind::Explorer, h(0));
        let saved = |save| {
            let mut encounter = explorer_attacking_cultists_at(&[1]);
            attack_with(&mut encounter, 2, vec![d6(5), d20(save)]);
            encounter
        };
        for (encounter, attacker, weapon, result) in [
            (shot(4), 1, WeaponKind::Gun, StrikeResult::Missed),
            (shot(5), 1, WeaponKind::Gun, StrikeResult::Wounded),
            (saved(20), 1, WeaponKind::Gun, StrikeResult::Saved),
            (saved(19), 1, WeaponKind::Gun, StrikeResult::Wounded),
            (
                clawed(explorer(), [d6(5), defence(5)]),
                2,
                WeaponKind::Claws,
                StrikeResult::Blocked,
            ),
            (
                clawed(explorer(), [d6(8), defence(5)]),
                2,
                WeaponKind::Claws,
                StrikeResult::Wounded,
            ),
            (
                clawed(explorer(), [d6(8), defence(1)]),
                2,
                WeaponKind::Claws,
                StrikeResult::Crit,
            ),
        ] {
            let strike = &encounter.strikes[0];
            assert_eq!(
                (strike.attacker.id, strike.weapon, strike.result),
                (attacker, weapon, result),
                "{:?}",
                strike.throws
            );
        }
    }

    #[test]
    fn a_strike_that_takes_a_unit_off_the_board_records_it_destroyed() {
        let mut encounter = drone_at(1);
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(9)).unwrap();
        assert_eq!(encounter.strikes[0].result, StrikeResult::Destroyed);

        let units = vec![
            out_of_wounds(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(7), d6(5), defence(1)]);
        let strike = &encounter.strikes[0];
        assert_eq!(strike.result, StrikeResult::Destroyed);
        assert_eq!(strike.attacker, *encounter.unit(2).unwrap());
    }

    #[test]
    fn long_attack_can_miss_and_still_spends_the_die() {
        let mut encounter = drone_at(4);
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(4)).unwrap();
        assert_eq!(
            (enemy_wounds(&encounter, 2), spent_count(&encounter)),
            (0, 1)
        );
        assert_eq!(
            encounter.log.last().unwrap(),
            "Explorer 1 misses Spindle Drone 2 (rolled 4)"
        );
    }

    #[test]
    fn attack_log_names_attacker_outcome_target_and_roll() {
        let mut encounter = drone_at(3);
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(enemy_wounds(&encounter, 2), 1);
        assert_eq!(
            encounter.log.last().unwrap(),
            "Explorer 1 hits Spindle Drone 2 (rolled 5)"
        );
    }

    #[test]
    fn a_die_offers_every_ability_it_pays_for_at_once() {
        let mut encounter = drone_at(2);
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            encounter.uses(),
            [
                AbilityUse {
                    ability: MOVE_SLOT,
                    target: Target::Hex(h(1))
                },
                AbilityUse {
                    ability: ATTACK_SLOT,
                    target: Target::Unit(2)
                },
            ],
            "the drone walls off the corridor past h(1)"
        );
    }

    #[test]
    fn two_attacks_on_the_same_drone_are_told_apart_by_their_slot() {
        let damage_dealt = |slot: usize| {
            let units = vec![
                Unit::new(1, Kind::TestExplorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ];
            let mut encounter = explorer_turn(units, [3, 3, 3, 3]);
            encounter.select_die(DieRef::Own(0));
            let chosen = AbilityUse {
                ability: slot,
                target: Target::Unit(2),
            };
            encounter.use_ability(chosen, &mut roll(5)).unwrap();
            enemy_wounds(&encounter, 2)
        };
        assert_eq!(damage_dealt(ATTACK_SLOT), 1);
        assert_eq!(damage_dealt(HEAVY_ATTACK_SLOT), 2);
    }

    #[test]
    fn a_rejected_use_spends_nothing_and_rolls_nothing() {
        let mut encounter = drone_at(2);
        let mut attack_roll = roll(6);
        let on = |ability: usize, target: Target| AbilityUse { ability, target };
        assert_eq!(
            encounter.use_ability(on(ATTACK_SLOT, Target::Unit(2)), &mut attack_roll),
            Err(ActionError::NoDieSelected)
        );
        encounter.select_die(DieRef::Own(0));
        for (rejected, why) in [
            (on(MOVE_SLOT, Target::Unit(2)), "move takes a hex"),
            (on(ATTACK_SLOT, Target::Hex(h(1))), "attack takes a unit"),
            (on(HEAVY_ATTACK_SLOT, Target::Unit(2)), "past the loadout"),
        ] {
            assert_eq!(
                encounter.use_ability(rejected, &mut attack_roll),
                Err(ActionError::NotATarget),
                "{why}"
            );
        }
        assert_eq!(
            (enemy_wounds(&encounter, 2), spent_count(&encounter)),
            (0, 0)
        );
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
        encounter.end_activation(&mut Script(vec![]));
        assert_eq!(
            encounter.use_ability(on(ATTACK_SLOT, Target::Unit(2)), &mut attack_roll),
            Err(ActionError::NotExplorerTurn)
        );
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
    }

    fn heal_with(
        encounter: &mut Encounter,
        slot: usize,
        target: UnitId,
        rng: &mut Script,
    ) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: slot,
            target: Target::Unit(target),
        };
        encounter.use_ability(chosen, rng)
    }

    fn heal(
        encounter: &mut Encounter,
        target: UnitId,
        rng: &mut Script,
    ) -> Result<(), ActionError> {
        heal_with(encounter, HEAL_SLOT, target, rng)
    }

    #[test]
    fn any_die_offers_a_heal_on_yourself_when_wounded() {
        let mut encounter = explorer_turn(vec![wounded(1, Kind::Explorer, h(0))], [1, 2, 6, 6]);
        for die in 0..3 {
            encounter.select_die(DieRef::Own(die));
            assert_eq!(
                targets(&encounter, HEAL_SLOT),
                [Target::Unit(1)],
                "die {die}"
            );
        }
    }

    #[test]
    fn healing_yourself_spends_the_selected_die_and_removes_normal_wounds_only() {
        let mut encounter =
            explorer_turn(vec![hurt(1, Kind::Explorer, h(0), (1, 1))], [3, 4, 6, 6]);
        let spent = |encounter: &Encounter| -> Vec<bool> {
            match &encounter.phase {
                Phase::ExplorerActivation { dice, .. } => dice.iter().map(|d| d.spent).collect(),
                _ => panic!("not an explorer activation"),
            }
        };
        assert_eq!(
            spent(&encounter),
            [false, false],
            "two wounds leave two dice"
        );
        encounter.select_die(DieRef::Own(1));
        heal(&mut encounter, 1, &mut Script(vec![])).unwrap();
        assert_eq!(wounds(&encounter, 1), (0, 1));
        assert_eq!(
            encounter.log.last().unwrap(),
            "Explorer 1 heals 1 wound on Explorer 1"
        );
        assert_eq!(spent(&encounter), [false, true]);
        encounter.select_die(DieRef::Own(0));
        assert!(
            targets(&encounter, HEAL_SLOT).is_empty(),
            "a grievous wound is never offered the normal heal"
        );
        assert_eq!(
            heal(&mut encounter, 1, &mut Script(vec![])),
            Err(ActionError::NotATarget)
        );
        assert_eq!(spent_count(&encounter), 1);
    }

    #[test]
    fn a_wounded_friend_is_never_offered_a_heal_even_on_your_hex() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                wounded(2, Kind::Explorer, h(0)),
                wounded(3, Kind::Explorer, h(1)),
            ],
            [6, 6, 6, 6],
        );
        encounter.select_die(DieRef::Own(0));
        assert!(targets(&encounter, HEAL_SLOT).is_empty());
        for friend in [2, 3] {
            assert_eq!(
                heal(&mut encounter, friend, &mut Script(vec![])),
                Err(ActionError::NotATarget),
                "friend {friend}"
            );
        }
        assert_eq!(spent_count(&encounter), 0);
    }

    #[test]
    fn heal_rolls_nothing() {
        let mut encounter = explorer_turn(vec![wounded(1, Kind::Explorer, h(0))], [1, 1, 1, 1]);
        encounter.select_die(DieRef::Own(0));
        let mut rng = Script(vec![5, 5]);
        heal(&mut encounter, 1, &mut rng).unwrap();
        assert_eq!(rng.0, [5, 5]);
    }

    const HEAL_FRIENDS_SLOT: usize = 4;

    #[test]
    fn heal_friends_heals_the_user_and_explorers_within_reach_only() {
        let mut encounter = explorer_turn(
            vec![
                wounded(1, Kind::TestExplorer, h(1)),
                wounded(2, Kind::Explorer, h(2)),
                wounded(3, Kind::Explorer, h(3)),
                wounded(4, Kind::DRONE, h(0)),
            ],
            [6, 1, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        heal_with(&mut encounter, HEAL_FRIENDS_SLOT, 1, &mut Script(vec![])).unwrap();
        assert_eq!(
            [1, 2, 3].map(|id| wounds(&encounter, id)),
            [(0, 0), (0, 0), (1, 0)]
        );
        assert_eq!(enemy_wounds(&encounter, 4), 2, "an enemy is never healed");
        assert_eq!(
            encounter.log[encounter.log.len() - 2..],
            [
                "Test Explorer 1 heals 1 wound on Test Explorer 1",
                "Test Explorer 1 heals 1 wound on Explorer 2",
            ]
        );
    }

    #[test]
    fn heal_friends_is_offered_on_yourself_only_while_someone_in_reach_is_wounded() {
        let offered = |units: Vec<Unit>| {
            let mut encounter = explorer_turn(units, [6, 1, 1, 1]);
            encounter.select_die(DieRef::Own(0));
            targets(&encounter, HEAL_FRIENDS_SLOT)
        };
        let user = || Unit::new(1, Kind::TestExplorer, h(1));
        assert_eq!(
            offered(vec![user(), wounded(2, Kind::Explorer, h(0))]),
            [Target::Unit(1)],
            "an adjacent friend is wounded"
        );
        assert!(
            offered(vec![user(), wounded(2, Kind::Explorer, h(3))]).is_empty(),
            "the only wounded friend is 2 hexes away"
        );
        assert!(offered(vec![user(), Unit::new(2, Kind::Explorer, h(1))]).is_empty());
    }

    #[test]
    fn heal_friends_is_not_offered_for_a_friend_with_only_grievous_wounds() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::TestExplorer, h(1)),
                hurt(2, Kind::Explorer, h(0), (0, 2)),
            ],
            [6, 1, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        assert!(targets(&encounter, HEAL_FRIENDS_SLOT).is_empty());
    }

    #[test]
    fn each_wound_of_either_kind_costs_a_die_at_the_next_activation() {
        let rolled = |unit: Unit| {
            let encounter = explorer_turn(vec![unit], [1, 3, 5, 6]);
            let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
                panic!()
            };
            dice.iter().map(|d| d.value).collect::<Vec<_>>()
        };
        assert_eq!(rolled(hurt(1, Kind::Explorer, h(0), (1, 0))), [1, 3, 5]);
        assert_eq!(rolled(hurt(1, Kind::Explorer, h(0), (0, 1))), [1, 3, 5]);
        assert_eq!(rolled(hurt(1, Kind::Explorer, h(0), (1, 1))), [1, 3]);
        assert_eq!(rolled(hurt(1, UR_025, h(0), (1, 0))), [1, 3]);
    }

    #[test]
    fn an_explorer_with_every_wound_taken_activates_with_no_dice_and_ends_their_turn() {
        let mut encounter = explorer_turn(
            vec![
                out_of_wounds(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(1)),
                Unit::new(3, Kind::DRONE, h(11)),
            ],
            [6, 6, 6, 6],
        );
        assert!(matches!(
            &encounter.phase,
            Phase::ExplorerActivation { unit: 1, dice, .. } if dice.is_empty()
        ));
        assert!(logged(&encounter, "Explorer 1 has no dice to roll"));
        assert!(encounter.unit(1).is_some(), "still on the board");
        encounter.end_activation(&mut Script(vec![6; 4]));
        assert_ne!(encounter.active_unit(), Some(1));
    }

    #[test]
    fn pips_show_full_dice_then_wounds_then_grievous_wounds() {
        use Pip::*;
        assert_eq!(
            hurt(1, Kind::Explorer, h(0), (1, 1)).pips(),
            [Full, Full, Wound, GrievousWound]
        );
        assert_eq!(Unit::new(1, UR_025, h(0)).pips(), [Full; 3]);
        assert_eq!(
            wounded(1, Kind::DRONE, h(0)).pips(),
            [Full, EnemyWound, EnemyWound],
            "an enemy shows the wounds it has taken"
        );
    }

    #[test]
    fn shown_explorer_is_the_acting_one_else_the_lowest_id_one_alive() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(1)),
                Unit::new(3, Kind::TestExplorer, h(2)),
                Unit::new(4, Kind::DRONE, h(10)),
            ],
            [1, 1, 1, 1],
        );
        encounter.begin_activation(3, &mut Script(vec![]));
        assert_eq!(encounter.shown_explorer().map(|u| u.id), Some(3));
        encounter.begin_activation(4, &mut Script(vec![]));
        assert_eq!(encounter.shown_explorer().map(|u| u.id), Some(1));
        encounter.units.retain(|u| u.id != 1);
        assert_eq!(encounter.shown_explorer().map(|u| u.id), Some(2));
        encounter.units.retain(|u| u.id == 4);
        assert_eq!(encounter.shown_explorer().map(|u| u.id), None);
    }

    #[test]
    fn initiative_gives_each_explorer_a_turn_and_each_group_one() {
        let units: Vec<Unit> = (1..=8)
            .map(|id| match id {
                1..=4 => Unit::new(id, Kind::Explorer, h(id as i32)),
                5 | 6 => Unit::new(id, Kind::DRONE, h(id as i32)).in_group(1),
                _ => Unit::new(id, Kind::DRONE, h(id as i32)).in_group(2),
            })
            .collect();
        let encounter = Encounter::with_units(
            line_board(12),
            units,
            &mut Script(vec![3, 1, 4, 1, 5, 9, 2, 6]),
        );
        let order = &encounter.round.order;
        let want = (1..=4)
            .map(Turn::Unit)
            .chain([Turn::Group(1), Turn::Group(2)]);
        assert_eq!(order.len(), 6, "{order:?}");
        assert!(want.into_iter().all(|s| order.contains(&s)), "{order:?}");
    }

    fn start_encounter_with_group_first(units: Vec<Unit>) -> Encounter {
        let encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        assert_eq!(encounter.round.order[0], Turn::Group(1));
        encounter
    }

    #[test]
    fn group_turn_runs_each_member_with_its_own_delay() {
        let mut encounter = start_encounter_with_group_first(vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(8)).in_group(1),
            Unit::new(3, Kind::DRONE, h(10)).in_group(1),
        ]);
        assert_eq!(
            encounter.phase,
            Phase::EnemyActivation {
                unit: 2,
                timer: ENEMY_DELAY,
                acted: false,
            }
        );
        encounter.update(
            encounter.banners_showing + ENEMY_DELAY + 0.1,
            &mut Script(vec![d20(16), d6(1)]),
        );
        assert_eq!(encounter.unit(2).unwrap().pos, h(6));
        assert_eq!(
            encounter.active_unit(),
            Some(2),
            "it stays active while the camera shows it"
        );
        encounter.update(ENEMY_HOLD + 0.1, &mut Script(vec![]));
        assert_eq!(
            encounter.active_unit(),
            Some(2),
            "it waits while its dice show"
        );
        encounter.update(
            encounter.banners_showing + ENEMY_HOLD + 0.1,
            &mut Script(vec![]),
        );
        assert_eq!(
            encounter.unit(3).unwrap().pos,
            h(10),
            "the next member waits out its own delay"
        );
        assert_eq!(
            encounter.phase,
            Phase::EnemyActivation {
                unit: 3,
                timer: ENEMY_DELAY,
                acted: false,
            }
        );
        encounter.update(ENEMY_DELAY + 0.1, &mut Script(vec![d20(16)]));
        assert_eq!(encounter.unit(3).unwrap().pos, h(8));
        encounter.update(ENEMY_HOLD + 0.1, &mut Script(vec![]));
        assert_eq!(encounter.active_unit(), Some(1));
    }

    #[test]
    fn an_enemy_first_in_a_new_round_acts_only_after_the_round_banner_and_its_own_delay() {
        let mut encounter = start_encounter_with_group_first(vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(11)).in_group(1),
        ]);
        encounter.update(
            round_banner::SECONDS + ENEMY_DELAY + 0.1,
            &mut Script(vec![d20(16)]),
        );
        encounter.update(ENEMY_HOLD + 0.1, &mut Script(vec![]));
        assert_eq!(encounter.active_unit(), Some(1));
        encounter.end_activation(&mut Script(vec![]));
        assert_eq!(encounter.round.number, 2);
        assert_eq!(encounter.active_unit(), Some(2));

        let start = encounter.unit(2).unwrap().pos;
        encounter.update(round_banner::SECONDS, &mut Script(vec![]));
        assert_eq!(encounter.unit(2).unwrap().pos, start, "under the banner");
        encounter.update(ENEMY_DELAY - 0.1, &mut Script(vec![]));
        assert_eq!(encounter.unit(2).unwrap().pos, start, "in its own delay");
        encounter.update(0.2, &mut Script(vec![d20(16), d6(1)]));
        assert_ne!(encounter.unit(2).unwrap().pos, start);
    }

    #[test]
    fn dead_group_member_is_skipped() {
        let mut encounter = start_encounter_with_group_first(vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(6)).in_group(1),
            Unit::new(3, Kind::DRONE, h(8)).in_group(1),
            Unit::new(4, Kind::DRONE, h(10)).in_group(1),
        ]);
        encounter.wound_enemy(3, 3, 1);
        encounter.update(
            encounter.banners_showing + ENEMY_DELAY + 0.1,
            &mut Script(vec![]),
        );
        encounter.update(
            encounter.banners_showing + ENEMY_HOLD + 0.1,
            &mut Script(vec![]),
        );
        assert_eq!(encounter.active_unit(), Some(4));
    }

    #[test]
    fn defeat_mid_group_leaves_later_members_unmoved() {
        let mut encounter = start_encounter_with_group_first(vec![
            out_of_wounds(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)).in_group(1),
            Unit::new(3, Kind::DRONE, h(5)).in_group(1),
        ]);
        encounter.update(
            encounter.banners_showing + ENEMY_DELAY + 0.1,
            &mut Script(vec![d20(10), d6(5), defence(1)]),
        );
        encounter.update(
            encounter.banners_showing + ENEMY_HOLD + 0.1,
            &mut Script(vec![]),
        );
        assert_eq!(encounter.outcome(), Some(Ending::Defeat));
        encounter.update(ENEMY_DELAY + 0.1, &mut Script(vec![]));
        assert_eq!(encounter.unit(3).unwrap().pos, h(5));
    }

    #[test]
    fn fully_dead_group_turn_is_skipped() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)).in_group(1),
            Unit::new(3, Kind::DRONE, h(11)),
        ];
        let keep_shuffle_order = [2, 1];
        let no_destiny_dice = [0; DESTINY_DICE];
        let roll_a_3 = [2];
        let mut encounter = Encounter::with_units(
            line_board(12),
            units,
            &mut Script([&keep_shuffle_order[..], &no_destiny_dice, &roll_a_3].concat()),
        );
        assert_eq!(
            encounter.round.order,
            [Turn::Unit(1), Turn::Group(1), Turn::Unit(3)]
        );
        encounter.select_die(DieRef::Own(0));
        attack(&mut encounter, 2, &mut roll(9)).unwrap();
        assert!(encounter.unit(2).is_none());
        encounter.end_activation(&mut Script(vec![]));
        assert_eq!(encounter.active_unit(), Some(3));
    }

    #[test]
    fn each_destroyed_drone_raises_the_threat_up_to_3() {
        let units: Vec<Unit> = [Unit::new(1, Kind::Explorer, h(0))]
            .into_iter()
            .chain((2..=6).map(|id| Unit::new(id, Kind::DRONE, h(id as i32 + 4))))
            .collect();
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        for id in 2..=6 {
            encounter.wound_enemy(id, stats(Kind::DRONE).max_wounds(), 1);
        }
        let rises: Vec<&str> = encounter
            .log
            .iter()
            .filter(|l| l.text.starts_with("Threat level"))
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(
            rises,
            [
                "Threat level rises to 1",
                "Threat level rises to 2",
                "Threat level rises to 3"
            ]
        );
        assert_eq!(encounter.threat.level(), 3);
    }

    #[test]
    fn an_explorer_dying_leaves_the_threat_alone() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(1)),
            Unit::new(3, Kind::DRONE, h(5)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.units[0] = out_of_wounds(1, Kind::Explorer, h(0));
        encounter.wound(1, Wound::Normal, 3);
        assert!(encounter.unit(1).is_none());
        assert_eq!(encounter.threat.level(), 0);
    }

    #[test]
    fn a_defence_success_cancels_an_enemy_hit_and_turns_a_crit_into_a_normal_wound() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![d20(10), d6(5), defence(5), d6(6), defence(6)],
        );
        assert!(logged(
            &encounter,
            "Spindle Drone 2 hits Explorer 1 (rolled 5)"
        ));
        assert!(logged(
            &encounter,
            "Explorer 1 defends (rolled 5): blocks it"
        ));
        assert!(logged(
            &encounter,
            "Spindle Drone 2 crits Explorer 1 (rolled 6)"
        ));
        assert!(logged(
            &encounter,
            "Explorer 1 defends (rolled 6): turns the crit into a wound"
        ));
        assert_eq!(wounds(&encounter, 1), (1, 0));
        let defences: Vec<_> = encounter
            .strikes
            .iter()
            .flat_map(|s| &s.throws)
            .filter(|t| matches!(t, Throw::Defence { .. }))
            .copied()
            .collect();
        let defence = |face, attack, left| Throw::Defence {
            die: ActionDie::D8,
            face,
            set_aside: None,
            attack,
            left,
        };
        assert_eq!(
            defences,
            [
                defence(5, Outcome::Hit, Outcome::Miss),
                defence(6, Outcome::Crit, Outcome::Hit),
            ],
            "each defence roll is in the roll banner"
        );
    }

    fn explorer_attacking_cultists_at(cultists: &[i32]) -> Encounter {
        let units = std::iter::once(Unit::new(1, Kind::Explorer, h(0)))
            .chain(
                cultists
                    .iter()
                    .zip(2..)
                    .map(|(&q, id)| Unit::new(id, Kind::NEGAVOLT, h(q))),
            )
            .collect();
        let mut encounter = explorer_turn(units, [3, 3, 4, 5]);
        encounter.select_die(DieRef::Own(0));
        encounter
    }

    fn attack_with(encounter: &mut Encounter, target: UnitId, draws: Vec<u32>) {
        let mut rng = Script(draws);
        attack(encounter, target, &mut rng).unwrap();
        assert!(rng.0.is_empty(), "left over draws {:?}", rng.0);
    }

    #[test]
    fn a_lone_negavolt_cultist_negates_a_hit_on_a_save_of_20_only() {
        let mut encounter = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut encounter, 2, vec![d6(5), d20(20)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 20 + 0 against the wound: negated"
        ));
        assert_eq!(enemy_wounds(&encounter, 2), 0);

        let mut encounter = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut encounter, 2, vec![d6(5), d20(19)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 19 + 0 against the wound: suffers it"
        ));
        assert_eq!(enemy_wounds(&encounter, 2), 1);
    }

    #[test]
    fn each_other_negavolt_cultist_next_to_the_target_adds_2_to_its_save() {
        let mut encounter = explorer_attacking_cultists_at(&[2, 1, 3, 4]);
        attack_with(&mut encounter, 2, vec![d6(5), d20(16)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 16 + 4 against the wound: negated"
        ));
        assert_eq!(enemy_wounds(&encounter, 2), 0);
    }

    #[test]
    fn a_strike_records_its_dice_in_the_order_they_were_rolled() {
        let mut encounter = explorer_attacking_cultists_at(&[2, 1, 3, 4]);
        attack_with(&mut encounter, 2, vec![d6(5), d20(16)]);
        let [strike] = &encounter.strikes[..] else {
            panic!("one strike, not {:?}", encounter.strikes)
        };
        assert_eq!(
            (
                strike.attacker.label().as_str(),
                strike.victim.as_str(),
                strike.die
            ),
            ("Explorer 1", "Negavolt Cultist 2", ActionDie::D8)
        );
        assert_eq!(
            strike.throws,
            [
                Throw::Attack {
                    face: 5,
                    set_aside: None,
                    outcome: Outcome::Hit,
                    reroll: false,
                },
                Throw::Save {
                    face: 16,
                    bonus: 4,
                    min_total: 20,
                    negated: true,
                },
            ]
        );
        assert_eq!(
            read_back(&encounter).strikes,
            encounter.strikes,
            "a joiner gets the same dice"
        );
    }

    #[test]
    fn a_crit_that_fails_the_save_deals_its_full_damage() {
        let mut encounter = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut encounter, 2, vec![d6(9), d20(19)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 19 + 0 against the wound: suffers it"
        ));
        assert!(
            encounter.unit(2).is_none(),
            "a crit of 3 destroys a cultist with 2 max wounds"
        );
    }

    #[test]
    fn a_miss_on_a_negavolt_cultist_rolls_no_save() {
        let mut encounter = explorer_attacking_cultists_at(&[2]);
        let mut rng = Script(vec![d6(1), d20(20)]);
        attack(&mut encounter, 2, &mut rng).unwrap();
        assert_eq!(rng.0, [d20(20)], "the save die is not drawn");
        assert!(
            !encounter
                .log
                .iter()
                .any(|l| l.text.contains("against the wound"))
        );
        assert_eq!(enemy_wounds(&encounter, 2), 0);
    }

    #[test]
    fn only_a_negavolt_cultist_rolls_against_a_wound() {
        for kind in [Kind::DRONE, Kind::UR_GHUL] {
            let units = vec![Unit::new(1, Kind::Explorer, h(0)), Unit::new(2, kind, h(1))];
            let mut encounter = explorer_turn(units, [3, 3, 4, 5]);
            encounter.select_die(DieRef::Own(0));
            attack_with(&mut encounter, 2, vec![d6(5)]);
            assert!(
                !encounter
                    .log
                    .iter()
                    .any(|l| l.text.contains("against the wound"))
            );
            assert_eq!(enemy_wounds(&encounter, 2), 1, "{kind:?} takes the hit");
        }
    }

    #[test]
    fn a_destroyed_ur_ghul_leaves_the_threat_alone() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(5)),
            Unit::new(3, Kind::UR_GHUL, h(6)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.wound_enemy(2, stats(Kind::UR_GHUL).max_wounds(), 1);
        assert!(logged(&encounter, "Ur-Ghul 2 is destroyed"));
        assert_eq!(encounter.threat.level(), 0);
        assert!(
            !encounter
                .log
                .iter()
                .any(|l| l.text.starts_with("Threat level"))
        );
    }

    #[test]
    fn fits_table_covers_every_size() {
        use Size::{Large as L, Medium as M, Small as S};
        assert!(
            Size::ALL.iter().all(|&s| fits([s])),
            "any one unit fits an empty hex"
        );
        for ok in [&[S, S, S][..], &[M, M], &[L], &[M, S], &[S, S]] {
            assert!(fits(ok.iter().copied()), "{ok:?} should fit");
        }
        for over in [&[S, S, M][..], &[L, S], &[M, M, S], &[S, S, S, S]] {
            assert!(!fits(over.iter().copied()), "{over:?} should not fit");
        }
    }

    #[test]
    fn footing_walls_foes_and_counts_room_among_friends() {
        let e = |id| Unit::new(id, Kind::Explorer, h(0));
        let d = |id| Unit::new(id, Kind::DRONE, h(0));
        let (e1, e2, d1, d2) = (e(1), e(2), d(3), d(4));
        assert_eq!(
            footing(Size::Medium, Side::Explorers, &[&d1]),
            Footing::Wall,
            "a foe walls even with room"
        );
        assert_eq!(
            footing(Size::Medium, Side::Explorers, &[&e1, &e2]),
            Footing::PassOnly
        );
        assert_eq!(
            footing(Size::Medium, Side::Explorers, &[&e1]),
            Footing::Free
        );
        assert_eq!(
            footing(Size::Small, Side::Enemies, &[&d1, &d2]),
            Footing::Free
        );
        assert_eq!(
            footing(Size::Large, Side::Enemies, &[&d1]),
            Footing::PassOnly
        );
        assert_eq!(footing(Size::Large, Side::Enemies, &[]), Footing::Free);
    }

    #[test]
    fn explorer_may_join_one_friend() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(2)),
                Unit::new(3, Kind::DRONE, h(11)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(move_to(&mut encounter, h(2)), Ok(()));
        assert_eq!(
            encounter.stacks()[&h(2)]
                .iter()
                .map(|u| u.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn explorer_passes_a_full_friend_hex_but_cannot_stop_on_it() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(2)),
                Unit::new(3, Kind::Explorer, h(2)),
                Unit::new(4, Kind::DRONE, h(11)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            HashSet::from_iter(targets(&encounter, MOVE_SLOT)),
            HashSet::from([Target::Hex(h(1)), Target::Hex(h(3))])
        );
        assert_eq!(move_to(&mut encounter, h(2)), Err(ActionError::NotATarget));
        assert_eq!(
            (encounter.unit(1).unwrap().pos, spent_count(&encounter)),
            (h(0), 0)
        );
    }

    #[test]
    fn explorers_cannot_enter_or_cross_a_drone_hex() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [1, 2, 3, 4],
        );
        encounter.select_die(DieRef::Own(0));
        assert!(encounter.uses().is_empty());
    }

    #[test]
    fn three_drones_stack_and_a_fourth_flows_past_the_full_hex() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(5)),
            Unit::new(3, Kind::DRONE, h(5)),
            Unit::new(4, Kind::DRONE, h(5)),
            Unit::new(5, Kind::DRONE, h(6)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.begin_activation(5, &mut Script(vec![]));
        encounter.update(
            encounter.banners_showing + ENEMY_DELAY + 0.1,
            &mut Script(vec![d20(16)]),
        );
        assert_eq!(encounter.unit(5).unwrap().pos, h(4));
        assert_eq!(encounter.stacks()[&h(5)].len(), 3);
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_foes_on_one_hex() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(0)),
        ];
        Encounter::with_units(line_board(3), units, &mut Script(vec![]));
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_an_overfull_hex() {
        let units = (1..=3)
            .map(|id| Unit::new(id, Kind::Explorer, h(0)))
            .collect();
        Encounter::with_units(line_board(3), units, &mut Script(vec![]));
    }

    const JANUS: Kind = Kind::Character(&crate::roster::JANUS_DRAIK);

    fn flurry(
        encounter: &mut Encounter,
        target: UnitId,
        rng: &mut Script,
    ) -> Result<(), ActionError> {
        let abilities = encounter.active_hand();
        let ability = abilities
            .iter()
            .position(|a| a.ability.name == "Flurry of Attacks")
            .unwrap();
        let chosen = AbilityUse {
            ability,
            target: Target::Unit(target),
        };
        encounter.use_ability(chosen, rng)
    }

    fn attack_lines(encounter: &Encounter) -> Vec<&str> {
        encounter
            .log
            .iter()
            .map(|l| l.text.as_str())
            .filter(|l| l.contains(" (rolled ") && l.starts_with("Janus Draik 1 "))
            .collect()
    }

    #[test]
    fn flurry_on_a_4_rolls_twice_and_on_a_6_three_times() {
        for (face, rolls) in [(4, 2), (5, 2), (6, 3)] {
            let mut encounter = explorer_turn(
                vec![Unit::new(1, JANUS, h(0)), Unit::new(2, Kind::DRONE, h(1))],
                [face, 1, 1, 1],
            );
            encounter.select_die(DieRef::Own(0));
            flurry(&mut encounter, 2, &mut Script(vec![])).unwrap();
            assert_eq!(
                attack_lines(&encounter),
                vec!["Janus Draik 1 misses Spindle Drone 2 (rolled 1)"; rolls],
                "die {face}"
            );
        }
    }

    #[test]
    fn flurry_turns_to_another_enemy_in_the_hex_when_its_target_dies() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, JANUS, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(1)),
                Unit::new(4, Kind::DRONE, h(2)),
            ],
            [6, 1, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        flurry(&mut encounter, 2, &mut Script(vec![6, 6, 4])).unwrap();
        assert_eq!(
            attack_lines(&encounter),
            [
                "Janus Draik 1 crits Spindle Drone 2 (rolled 7)",
                "Janus Draik 1 crits Spindle Drone 3 (rolled 7)",
            ]
        );
        assert_eq!(enemy_wounds(&encounter, 4), 0, "a lost attack hits nobody");
    }

    const SCOPED: Kind = Kind::Character(&Character {
        loadout: Loadout::new(&[crate::ability::Ability {
            name: "Scoped Shot",
            min_die: 1,
            effect: Effect::Attack(Attack {
                volleys: &[
                    crate::attack::Volley {
                        min_die: 1,
                        attacks: 1,
                        reroll_misses: false,
                    },
                    crate::attack::Volley {
                        min_die: 4,
                        attacks: 1,
                        reroll_misses: true,
                    },
                ],
                ..EXPLORER_ATTACK
            }),
        }]),
        ..crate::roster::GENERIC
    });

    fn scoped_shot(face: u8, rng: &mut Script) -> Encounter {
        let mut encounter = explorer_turn(
            vec![Unit::new(1, SCOPED, h(0)), Unit::new(2, Kind::DRONE, h(2))],
            [face, 1, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        let shot = AbilityUse {
            ability: 0,
            target: Target::Unit(2),
        };
        encounter.use_ability(shot, rng).unwrap();
        encounter
    }

    fn roll_lines(encounter: &Encounter) -> Vec<&str> {
        encounter
            .log
            .iter()
            .map(|l| l.text.as_str())
            .filter(|l| l.contains("rolled "))
            .collect()
    }

    #[test]
    fn a_re_roll_tier_rolls_a_miss_again_and_the_second_roll_stands() {
        let (miss, hit) = (0, 4);
        let encounter = scoped_shot(4, &mut Script(vec![miss, hit]));
        assert_eq!(
            roll_lines(&encounter),
            [
                "Explorer 1 misses Spindle Drone 2 (rolled 1)",
                "Explorer 1 hits Spindle Drone 2 (re-rolled 5)",
            ]
        );
        assert_eq!(enemy_wounds(&encounter, 2), 1);
    }

    #[test]
    fn a_tier_without_re_roll_keeps_its_miss_and_draws_one_roll() {
        let (miss, hit) = (0, 3);
        let mut rng = Script(vec![miss, hit]);
        let encounter = scoped_shot(3, &mut rng);
        assert_eq!(
            roll_lines(&encounter),
            ["Explorer 1 misses Spindle Drone 2 (rolled 1)"]
        );
        assert_eq!(enemy_wounds(&encounter, 2), 0);
        assert_eq!(rng.0, [hit], "one attack roll drawn");
    }

    const VORNE: Kind = Kind::Character(&crate::roster::PIOUS_VORNE);
    const UR_025: Kind = Kind::Character(&crate::roster::UR_025);

    fn first_use_on(encounter: &Encounter, target: UnitId) -> Option<&'static str> {
        let abilities = encounter.active_hand();
        encounter
            .uses()
            .into_iter()
            .find(|u| u.target == Target::Unit(target))
            .map(|u| abilities[u.ability].ability.name)
    }

    #[test]
    fn a_flamer_rolls_against_every_enemy_in_the_target_hex_and_no_other() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, VORNE, h(0)),
                Unit::new(2, Kind::DRONE, h(2)),
                Unit::new(3, Kind::DRONE, h(2)),
                Unit::new(4, Kind::DRONE, h(2)),
                Unit::new(5, Kind::DRONE, h(3)),
            ],
            [1, 1, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(first_use_on(&encounter, 3), Some("Vindictor Flamer"));
        let flamer = encounter
            .uses()
            .into_iter()
            .find(|u| u.target == Target::Unit(3))
            .unwrap();
        encounter
            .use_ability(flamer, &mut Script(vec![11, 4, 0]))
            .unwrap();
        let rolls: Vec<&str> = encounter
            .log
            .iter()
            .map(|l| l.text.as_str())
            .filter(|l| l.contains(" (rolled "))
            .collect();
        assert_eq!(
            rolls,
            [
                "Pious Vorne 1 crits Spindle Drone 3 (rolled 12)",
                "Pious Vorne 1 hits Spindle Drone 2 (rolled 5)",
                "Pious Vorne 1 misses Spindle Drone 4 (rolled 1)",
            ]
        );
        assert_eq!(
            enemy_wounds(&encounter, 5),
            0,
            "an enemy in another hex is untouched"
        );
        let weapons: Vec<_> = encounter.strikes.iter().map(|s| s.weapon).collect();
        assert_eq!(weapons, [WeaponKind::Flamer; 3]);
    }

    #[test]
    fn vorne_plainly_uses_cleansing_flames_on_a_6_and_the_chainblade_next_to_an_enemy_on_a_4() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, VORNE, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [6, 4, 3, 1],
        );
        let plain_clicks = |encounter: &mut Encounter, die: usize| {
            encounter.select_die(DieRef::Own(die));
            [first_use_on(encounter, 2), first_use_on(encounter, 3)]
        };
        assert_eq!(
            plain_clicks(&mut encounter, 0),
            [Some("Vindictor Chainblade"), Some("Cleansing Flames")]
        );
        assert_eq!(
            plain_clicks(&mut encounter, 1),
            [Some("Vindictor Chainblade"), Some("Vindictor Flamer")]
        );
        assert_eq!(
            plain_clicks(&mut encounter, 2),
            [Some("Vindictor Flamer"), Some("Vindictor Flamer")]
        );
    }

    #[test]
    fn espern_plainly_uses_the_cane_next_to_an_enemy_on_a_4_and_the_third_eye_beyond() {
        const ESPERN: Kind = Kind::Character(&crate::roster::ESPERN_LOCARNO);
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, ESPERN, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [4, 3, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(first_use_on(&encounter, 2), Some("Force-Orb Cane"));
        assert_eq!(first_use_on(&encounter, 3), Some("The Third Eye"));
        encounter.select_die(DieRef::Own(1));
        assert_eq!(first_use_on(&encounter, 2), Some("The Third Eye"));
    }

    #[test]
    fn ur_025_plainly_moves_1_hex_on_a_4_and_only_rush_reaches_2_hexes() {
        let mut encounter = explorer_turn(
            vec![Unit::new(1, UR_025, h(0)), Unit::new(2, Kind::DRONE, h(10))],
            [4, 3, 1, 1],
        );
        let first_use_on_hex = |encounter: &mut Encounter, die: usize, hex: Hex| {
            encounter.select_die(DieRef::Own(die));
            let abilities = encounter.active_hand();
            encounter
                .uses()
                .into_iter()
                .find(|u| u.target == Target::Hex(hex))
                .map(|u| abilities[u.ability].ability.name)
        };
        assert_eq!(first_use_on_hex(&mut encounter, 0, h(1)), Some("Move"));
        assert_eq!(first_use_on_hex(&mut encounter, 0, h(2)), Some("Rush"));
        assert_eq!(first_use_on_hex(&mut encounter, 0, h(3)), None);
        assert_eq!(first_use_on_hex(&mut encounter, 1, h(2)), None);
    }

    #[test]
    fn grekh_plainly_uses_the_blade_next_to_an_enemy_on_a_4_and_the_rifle_beyond() {
        const GREKH: Kind = Kind::Character(&crate::roster::DAHYAK_GREKH);
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, GREKH, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [4, 3, 1, 1],
        );
        encounter.select_die(DieRef::Own(0));
        assert_eq!(first_use_on(&encounter, 2), Some("Pistol and Rifle Blade"));
        assert_eq!(first_use_on(&encounter, 3), Some("Kroot Rifle"));
        encounter.select_die(DieRef::Own(1));
        assert_eq!(first_use_on(&encounter, 2), Some("Kroot Rifle"));
    }

    #[test]
    fn amallyn_plainly_uses_the_blade_next_to_an_enemy_and_the_rifle_beyond() {
        const AMALLYN: Kind = Kind::Character(&crate::roster::AMALLYN_SHADOWGUIDE);
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, AMALLYN, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
                Unit::new(4, Kind::DRONE, h(4)),
            ],
            [4, 1, 1, 1],
        );
        for die in [0, 1] {
            encounter.select_die(DieRef::Own(die));
            assert_eq!(first_use_on(&encounter, 2), Some("Power Blade"));
            assert_eq!(first_use_on(&encounter, 3), Some("Long Rifle"));
            assert_eq!(first_use_on(&encounter, 4), Some("Long Rifle"));
        }
    }

    /// Encodes, decodes and encodes again. The copy offers the same uses, in any order: move
    /// targets come out of a hash set.
    fn set_destiny(encounter: &mut Encounter, faces: &[u8]) {
        encounter.round.destiny = faces
            .iter()
            .map(|&value| Die {
                value,
                spent: false,
            })
            .collect();
    }

    fn destiny_spent(encounter: &Encounter) -> Vec<bool> {
        encounter.round.destiny.iter().map(|d| d.spent).collect()
    }

    fn destiny_faces_of(encounter: &Encounter) -> Vec<u8> {
        encounter.round.destiny.iter().map(|d| d.value).collect()
    }

    #[test]
    fn destiny_dice_are_the_faces_that_came_up_only_once() {
        assert_eq!(destiny_faces(&[2, 2, 4, 5, 6]), [4, 5, 6]);
        assert_eq!(destiny_faces(&[1, 2, 3, 4, 5]), [1, 2, 3, 4, 5]);
        assert!(destiny_faces(&[3, 3, 3, 6, 6]).is_empty());
        assert!(destiny_faces(&[1, 1, 1, 1, 1]).is_empty());
        assert_eq!(destiny_faces(&[6, 2, 6, 1, 3]), [2, 1, 3]);
    }

    #[test]
    fn each_round_starts_by_rolling_five_dice_for_the_destiny_pool() {
        let units = vec![Unit::new(1, Kind::Explorer, h(0))];
        let first_roll = [d6(2), d6(2), d6(4), d6(5), d6(6)];
        let mut encounter =
            Encounter::with_units(line_board(12), units, &mut Script(first_roll.to_vec()));
        assert_eq!(destiny_faces_of(&encounter), [4, 5, 6]);
        assert_eq!(destiny_spent(&encounter), [false; 3]);
        assert!(logged(&encounter, "Destiny dice: 4 5 6"));

        encounter.select_die(DieRef::Destiny(0));
        move_to(&mut encounter, h(1)).unwrap();
        assert_eq!(destiny_spent(&encounter), [true, false, false]);

        encounter.start_round(&mut Script(vec![d6(3), d6(3), d6(1), d6(6), d6(6)]));
        assert_eq!(encounter.round.number, 2);
        assert_eq!(
            destiny_faces_of(&encounter),
            [1],
            "the old pool does not carry over"
        );
        assert_eq!(destiny_spent(&encounter), [false]);
        assert!(logged(&encounter, "Destiny dice: 1"));

        encounter.start_round(&mut Script(vec![d6(4); DESTINY_DICE]));
        assert!(encounter.round.destiny.is_empty());
        assert!(logged(&encounter, "Destiny dice: none"));
    }

    #[test]
    fn a_destiny_die_pays_an_ability_by_its_value_and_leaves_own_dice_unspent() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [1, 1, 1, 1],
        );
        set_destiny(&mut encounter, &[2, 6]);
        encounter.select_die(DieRef::Own(0));
        assert!(
            target_ids(&encounter).is_empty(),
            "a 1 cannot pay an attack"
        );

        encounter.select_die(DieRef::Destiny(1));
        assert_eq!(target_ids(&encounter), [2]);
        let mut encounter = read_back(&encounter);
        attack(&mut encounter, 2, &mut roll(5)).unwrap();
        assert_eq!(enemy_wounds(&encounter, 2), 1, "a hit");
        assert_eq!(destiny_spent(&encounter), [false, true]);
        assert_eq!(spent_count(&encounter), 0, "own dice untouched");
        assert!(
            encounter.uses().is_empty(),
            "the spent die is no longer selected"
        );
        encounter.select_die(DieRef::Destiny(1));
        assert!(
            encounter.uses().is_empty(),
            "a spent Destiny die cannot be selected"
        );
    }

    #[test]
    fn an_explorer_spends_at_most_two_destiny_dice_and_the_next_explorer_can_spend_the_rest() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(5)),
            Unit::new(3, Kind::DRONE, h(11)),
        ];
        let keep_shuffle_order = [2, 1];
        let destiny = [d6(1), d6(2), d6(3), d6(4), d6(5)];
        let mut encounter = Encounter::with_units(
            line_board(12),
            units,
            &mut Script([&keep_shuffle_order[..], &destiny].concat()),
        );
        assert_eq!(encounter.active_unit(), Some(1));
        assert_eq!(destiny_faces_of(&encounter), [1, 2, 3, 4, 5]);

        encounter.select_die(DieRef::Destiny(0));
        move_to(&mut encounter, h(1)).unwrap();
        encounter.select_die(DieRef::Destiny(1));
        move_to(&mut encounter, h(2)).unwrap();
        encounter.select_die(DieRef::Destiny(2));
        assert!(
            encounter.uses().is_empty(),
            "a third Destiny die is refused"
        );
        encounter.select_die(DieRef::Own(0));
        assert!(!encounter.uses().is_empty(), "own dice still work");
        assert_eq!(destiny_spent(&encounter), [true, true, false, false, false]);

        encounter.end_activation(&mut Script(vec![]));
        assert_eq!(encounter.active_unit(), Some(2));
        encounter.select_die(DieRef::Destiny(0));
        assert!(
            encounter.uses().is_empty(),
            "a die spent by another explorer stays spent"
        );
        for (die, dest) in [(2, h(6)), (3, h(7))] {
            encounter.select_die(DieRef::Destiny(die));
            move_to(&mut encounter, dest).unwrap();
        }
        assert_eq!(destiny_spent(&encounter), [true, true, true, true, false]);
        encounter.select_die(DieRef::Destiny(4));
        assert!(encounter.uses().is_empty());
    }

    #[test]
    fn uses_of_offers_an_abilitys_targets_whatever_the_dice_show() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [1, 1, 1, 1],
        );
        let attack_on_2 = AbilityUse {
            ability: ATTACK_SLOT,
            target: Target::Unit(2),
        };
        assert_eq!(encounter.uses_of(ATTACK_SLOT), [attack_on_2]);
        encounter.select_die(DieRef::Own(0));
        assert!(
            target_ids(&encounter).is_empty(),
            "a 1 cannot pay an attack"
        );
        assert_eq!(encounter.uses_of(ATTACK_SLOT), [attack_on_2]);
        assert!(encounter.uses_of(99).is_empty(), "no such slot");
    }

    #[test]
    fn dice_paying_lists_unspent_own_dice_then_destiny_dice_up_to_the_destiny_limit() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(11)),
            ],
            [1, 3, 6, 2],
        );
        set_destiny(&mut encounter, &[4, 1, 5, 6]);
        assert_eq!(
            encounter.dice_paying(ATTACK_SLOT),
            [
                DieRef::Own(1),
                DieRef::Own(2),
                DieRef::Destiny(0),
                DieRef::Destiny(2),
                DieRef::Destiny(3),
            ]
        );
        encounter.select_die(DieRef::Own(1));
        move_to(&mut encounter, h(1)).unwrap();
        for (die, dest) in [(0, h(2)), (2, h(4))] {
            encounter.select_die(DieRef::Destiny(die));
            move_to(&mut encounter, dest).unwrap();
        }
        assert_eq!(
            encounter.dice_paying(ATTACK_SLOT),
            [DieRef::Own(2)],
            "spent dice and Destiny dice past the limit are left out"
        );
        assert_eq!(
            encounter.dice_paying(MOVE_SLOT),
            [DieRef::Own(0), DieRef::Own(2), DieRef::Own(3)]
        );
    }

    #[test]
    fn use_ability_with_spends_the_named_die_and_not_the_selected_one() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(11)),
            ],
            [1, 2, 2, 2],
        );
        encounter.select_die(DieRef::Own(0));
        let step = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(h(1)),
        };
        encounter
            .use_ability_with(DieRef::Own(2), step, &mut Script(vec![]))
            .unwrap();
        assert_eq!(encounter.unit(1).unwrap().pos, h(1));
        let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
            panic!("not an explorer activation")
        };
        assert_eq!(
            dice.iter().map(|d| d.spent).collect::<Vec<_>>(),
            [false, false, true, false]
        );
    }

    #[test]
    fn use_ability_with_a_refused_die_spends_nothing_and_keeps_the_selection() {
        let mut encounter = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [6, 1, 1, 1],
        );
        set_destiny(&mut encounter, &[2, 3, 6]);
        for (die, dest) in [(0, h(2)), (1, h(3))] {
            encounter.select_die(DieRef::Destiny(die));
            move_to(&mut encounter, dest).unwrap();
        }
        let step = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(h(4)),
        };
        encounter.select_die(DieRef::Own(0));
        assert_eq!(
            encounter.use_ability_with(DieRef::Destiny(2), step, &mut Script(vec![])),
            Err(ActionError::DieNotSelectable),
            "a third Destiny die is refused"
        );
        assert_eq!(
            encounter.use_ability_with(DieRef::Destiny(0), step, &mut Script(vec![])),
            Err(ActionError::DieNotSelectable),
            "a spent die is refused"
        );
        let far = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(h(11)),
        };
        assert_eq!(
            encounter.use_ability_with(DieRef::Own(1), far, &mut Script(vec![])),
            Err(ActionError::NotATarget)
        );
        assert_eq!(encounter.unit(1).unwrap().pos, h(3));
        assert_eq!(spent_count(&encounter), 0, "the selected 6 is not spent");
        assert_eq!(destiny_spent(&encounter), [true, true, false]);
        assert_eq!(
            encounter.selected_value(),
            Some(6),
            "the 6 is still selected"
        );
    }

    #[test]
    fn an_explorer_with_every_wound_taken_can_still_spend_destiny_dice() {
        let mut encounter = explorer_turn(
            vec![
                out_of_wounds(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(11)),
            ],
            [6, 6, 6, 6],
        );
        set_destiny(&mut encounter, &[3]);
        encounter.select_die(DieRef::Destiny(0));
        move_to(&mut encounter, h(2)).unwrap();
        assert_eq!(encounter.unit(1).unwrap().pos, h(2));
        assert_eq!(destiny_spent(&encounter), [true]);
    }

    fn read_back(encounter: &Encounter) -> Encounter {
        let json = serde_json::to_string(encounter).unwrap();
        let back: Encounter = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
        let (offered, read) = (encounter.uses(), back.uses());
        assert_eq!(read.len(), offered.len());
        assert!(offered.iter().all(|u| read.contains(u)));
        back
    }

    #[test]
    fn an_encounter_reads_back_the_same_at_every_step_of_play() {
        let (mut saw_explorer, mut saw_enemy) = (false, false);
        for seed in 0..200 {
            let mut rng = Lcg(seed);
            let mut encounter = fresh_encounter(&mut rng);
            for _ in 0..80 {
                encounter = read_back(&encounter);
                let uses = encounter.uses();
                match &encounter.phase {
                    Phase::ExplorerActivation { .. } if !uses.is_empty() => {
                        saw_explorer = true;
                        let chosen = *rng.choose(&uses).unwrap();
                        assert!(encounter.use_ability(chosen, &mut rng).is_ok());
                    }
                    Phase::ExplorerActivation {
                        dice,
                        selected_die,
                        destiny_spent,
                        ..
                    } => {
                        let destiny = &encounter.round.destiny;
                        let pickable: Vec<DieRef> = (0..dice.len())
                            .filter(|&i| !dice[i].spent)
                            .map(DieRef::Own)
                            .chain(
                                (0..destiny.len())
                                    .filter(|&i| !destiny[i].spent)
                                    .filter(|_| *destiny_spent < MAX_DESTINY_PER_TURN)
                                    .map(DieRef::Destiny),
                            )
                            .collect();
                        let after = selected_die
                            .and_then(|s| pickable.iter().position(|&d| d == s))
                            .map_or(0, |p| p + 1);
                        match pickable.get(after) {
                            Some(&die) => encounter.select_die(die),
                            None => encounter.end_activation(&mut rng),
                        }
                    }
                    Phase::EnemyActivation { .. } => {
                        saw_enemy = true;
                        encounter.update(1.0, &mut rng);
                    }
                    Phase::Over(_) => break,
                }
            }
        }
        assert!(saw_explorer && saw_enemy);
    }

    #[test]
    fn every_character_travels_as_its_label() {
        for character in crate::roster::ROSTER.deal(64, &mut Lcg(0)) {
            let kind = Kind::Character(character);
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!(r#"{{"Character":"{}"}}"#, character.label));
            assert_eq!(serde_json::from_str::<Kind>(&json).unwrap(), kind);
        }
        assert!(serde_json::from_str::<Kind>(r#"{"Character":"ZZ"}"#).is_err());
    }

    #[test]
    fn every_enemy_travels_as_its_label() {
        for (kind, json) in [
            (Kind::DRONE, r#"{"Enemy":"D"}"#),
            (Kind::UR_GHUL, r#"{"Enemy":"UG"}"#),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), json);
            assert_eq!(serde_json::from_str::<Kind>(json).unwrap(), kind);
        }
        assert!(serde_json::from_str::<Kind>(r#"{"Enemy":"ZZ"}"#).is_err());
    }

    #[test]
    fn malformed_snapshots_are_errors() {
        let json = serde_json::to_string(&fresh_encounter(&mut Lcg(5))).unwrap();
        assert!(serde_json::from_str::<Encounter>(&json[..json.len() / 2]).is_err());
        assert!(serde_json::from_str::<Encounter>("{}").is_err());
        let unknown = json.replacen(r#""Character":""#, r#""Character":"Z"#, 1);
        assert!(serde_json::from_str::<Encounter>(&unknown).is_err());
    }

    #[test]
    fn an_encounter_records_its_rounds_turns_attacks_wounds_and_end_as_events() {
        let units = vec![
            hurt(1, Kind::Explorer, h(0), (2, 1)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        let (explorer, drone) = (encounter.who(1), encounter.who(2));
        let drone_turn = |encounter: &mut Encounter| {
            encounter.update(
                encounter.banners_showing + ENEMY_DELAY + 0.1,
                &mut Script(vec![d20(1), d6(5)]),
            );
            encounter.update(
                encounter.banners_showing + ENEMY_HOLD + 0.1,
                &mut Script(vec![]),
            );
        };
        drone_turn(&mut encounter);
        encounter.end_activation(&mut Script(vec![]));
        drone_turn(&mut encounter);
        assert_eq!(encounter.outcome(), Some(Ending::Defeat));

        let hit = Event::Attacked {
            attacker: drone.clone(),
            victim: explorer.clone(),
            outcome: Outcome::Hit,
            rerolled: false,
            distance: 1,
        };
        let failed_defence = Event::Defended {
            unit: explorer.clone(),
            attack: Outcome::Hit,
            left: Outcome::Hit,
        };
        let round = |number| Event::RoundStarted {
            number,
            destiny: vec![],
        };
        let activated = |unit: &Who| Event::Activated {
            unit: unit.clone(),
            dice: vec![],
        };
        let action = Event::EnemyAction {
            unit: drone.clone(),
            roll: 1,
            action: "Fall back".into(),
        };
        assert_eq!(
            encounter.events,
            [
                Event::Placed {
                    unit: explorer.clone(),
                    side: Side::Explorers,
                    group: None,
                },
                Event::Placed {
                    unit: drone.clone(),
                    side: Side::Enemies,
                    group: None,
                },
                round(1),
                activated(&drone),
                action.clone(),
                hit.clone(),
                failed_defence.clone(),
                Event::Wounded {
                    unit: explorer.clone(),
                    by: drone.clone(),
                    wounds: 1,
                    grievous: false,
                },
                activated(&explorer),
                round(2),
                activated(&drone),
                action,
                hit,
                failed_defence,
                Event::Destroyed {
                    unit: explorer,
                    by: drone,
                },
                Event::Ended {
                    outcome: Ending::Defeat,
                },
            ]
        );
    }

    #[test]
    fn the_log_marks_each_round_start_and_each_activation() {
        let units = vec![Unit::new(1, Kind::Explorer, h(0))];
        let encounter =
            Encounter::with_units(line_board(12), units, &mut crate::rng::doubles::Zero);
        let kinds: Vec<(LineKind, &str)> = (encounter.log.iter())
            .map(|l| (l.kind, l.text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (LineKind::Round, "Round 1"),
                (LineKind::Event, "Destiny dice: none"),
                (LineKind::Activation, "Explorer 1 rolls 1 1 1 1"),
            ]
        );
    }
}
