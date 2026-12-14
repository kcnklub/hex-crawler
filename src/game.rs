//! The rules and state of one game: units, rounds and turn order, explorer activations with
//! action dice, abilities and attacks, how many units fit on a hex, victory and defeat. Also
//! runs each enemy's turn from its card (`enemy_act`) and the real-time delay before it acts.
//! Pure and serialisable: the host runs it and joiners receive copies.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ability::{Effect, HealReach, Loadout, Target};
use crate::attack::{Attack, AttackRoll, Dice, Outcome};
use crate::board::{Board, Footing, Traffic};
use crate::deployment::{Deployment, SpawnGap};
use crate::drone::Threat;
use crate::enemy::{self, Action, Card, Column};
use crate::hex::Hex;
use crate::map;
use crate::rng::Rng;
use crate::roster::{Character, ROSTER, Rgb};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    },
    Enemy(&'static Card),
}

pub struct Stats {
    pub name: &'static str,
    pub max_hp: i32,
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

    /// The enemy card, or `None` for an explorer.
    pub fn card(&self) -> Option<&'static Card> {
        match self.role {
            Role::Explorer { .. } => None,
            Role::Enemy(card) => Some(card),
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
            max_hp: 4,
            size: Size::Medium,
            role: Role::Explorer {
                loadout: crate::ability::TEST_ABILITIES,
                action_dice: crate::roster::GENERIC.action_dice,
            },
            color: crate::roster::GENERIC.color,
            label: "T",
        },
    }
}

fn character_stats(c: &Character) -> Stats {
    Stats {
        name: c.name,
        max_hp: c.max_hp,
        size: c.size,
        role: Role::Explorer {
            loadout: c.loadout,
            action_dice: c.action_dice,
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

const EXPLORERS: usize = 4;
const GROUP_SIZE: usize = 4;
const MIN_GROUPS: usize = 2;
const MAX_GROUPS: usize = 4;
const ENEMY_DELAY: f32 = 0.7;

/// Which explorer an enemy attacks among those in reach and sight.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Closest,
    Furthest,
}

/// Dead units are removed from `Game::units`; nothing else holds a `Unit`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unit {
    pub id: UnitId,
    pub kind: Kind,
    pub pos: Hex,
    pub hp: i32,
    pub group: Option<GroupId>,
}

impl Unit {
    pub fn new(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        Unit {
            id,
            kind,
            pos,
            hp: stats(kind).max_hp,
            group: None,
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

/// One thing the active explorer can do with the selected die: the loadout slot of an ability and
/// what it is used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityUse {
    pub ability: usize,
    pub target: Target,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActionError {
    NotExplorerTurn,
    NoDieSelected,
    DieCannotPay,
    NotATarget,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    ExplorerActivation {
        unit: UnitId,
        dice: Vec<Die>,
        selected_die: Option<usize>,
    },
    EnemyActivation {
        unit: UnitId,
        /// Only the host ticks it, so it stays out of snapshots. A snapshot then does not
        /// change while the enemy delay counts down.
        #[serde(skip)]
        timer: f32,
    },
    Victory,
    Defeat,
}

#[derive(Serialize, Deserialize)]
pub struct Round {
    pub number: u32,
    pub order: Vec<Turn>,
    pub index: usize,
}

#[derive(Serialize, Deserialize)]
pub struct Game {
    pub board: Board,
    pub units: Vec<Unit>,
    pub round: Round,
    pub phase: Phase,
    pub log: Vec<String>,
    pub threat: Threat,
}

impl Game {
    pub fn new(rng: &mut impl Rng) -> Game {
        let board = map::generate(rng);
        let count = MIN_GROUPS + rng.below((MAX_GROUPS - MIN_GROUPS + 1) as u32) as usize;
        let party: Vec<Kind> = ROSTER
            .deal(EXPLORERS, rng)
            .into_iter()
            .map(Kind::Character)
            .collect();
        let enemies: Vec<Kind> = (0..count)
            .map(|_| Kind::Enemy(enemy::CARDS.pick(rng)))
            .collect();
        let Deployment { explorers, groups } = Deployment::place(
            &board,
            party.len(),
            &vec![GROUP_SIZE; count],
            spawn_gap(&party, &enemies),
            rng,
        );
        let explorers = explorers
            .into_iter()
            .zip(&party)
            .map(|(h, &kind)| Unit::new(0, kind, h));
        let enemies = groups
            .into_iter()
            .zip(enemies)
            .zip(1..)
            .flat_map(|((hexes, kind), g)| {
                hexes
                    .into_iter()
                    .map(move |h| Unit::new(0, kind, h).in_group(g))
            });
        let units = explorers
            .chain(enemies)
            .zip(1..)
            .map(|(u, id)| Unit { id, ..u })
            .collect();
        Game::with_units(board, units, rng)
    }

    pub fn with_units(board: Board, units: Vec<Unit>, rng: &mut impl Rng) -> Game {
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
        let mut game = Game {
            board,
            units,
            round: Round {
                number: 0,
                order: Vec::new(),
                index: 0,
            },
            phase: Phase::Defeat,
            log: Vec::new(),
            threat: Threat::default(),
        };
        game.start_round(rng);
        game
    }

    /// The cards of the enemy kinds still on the board, in `enemy::CARDS` order.
    pub fn enemy_cards(&self) -> Vec<&'static Card> {
        let on_board: Vec<&Card> = self
            .units
            .iter()
            .filter_map(|u| stats(u.kind).card())
            .collect();
        enemy::CARDS
            .iter()
            .filter(|card| on_board.contains(card))
            .collect()
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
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

    pub fn active_unit(&self) -> Option<UnitId> {
        match self.phase {
            Phase::ExplorerActivation { unit, .. } | Phase::EnemyActivation { unit, .. } => {
                Some(unit)
            }
            Phase::Victory | Phase::Defeat => None,
        }
    }

    fn traffic(&self, mover: UnitId) -> Traffic {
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

    fn say(&mut self, line: String) {
        self.log.push(line);
    }

    fn start_round(&mut self, rng: &mut impl Rng) {
        let mut order: Vec<Turn> = Vec::new();
        for turn in self.units.iter().map(Unit::turn) {
            if !order.contains(&turn) {
                order.push(turn);
            }
        }
        rng.shuffle(&mut order);
        self.round = Round {
            number: self.round.number + 1,
            order,
            index: 0,
        };
        let n = self.round.number;
        self.say(format!("-- Round {n} --"));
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
                let dice: Vec<Die> = (0..action_dice)
                    .map(|_| Die {
                        value: rng.d6(),
                        spent: false,
                    })
                    .collect();
                let faces: Vec<String> = dice.iter().map(|d| d.value.to_string()).collect();
                let label = self.unit(id).unwrap().label();
                self.say(format!("{label} rolls {}", faces.join(" ")));
                Phase::ExplorerActivation {
                    unit: id,
                    dice,
                    selected_die: None,
                }
            }
            Role::Enemy(_) => Phase::EnemyActivation {
                unit: id,
                timer: ENEMY_DELAY,
            },
        };
    }

    fn outcome_reached(&mut self) -> bool {
        if !self
            .units
            .iter()
            .any(|u| stats(u.kind).side() == Side::Enemies)
        {
            self.phase = Phase::Victory;
            self.say("All enemies destroyed. Victory!".into());
        } else if !self
            .units
            .iter()
            .any(|u| stats(u.kind).side() == Side::Explorers)
        {
            self.phase = Phase::Defeat;
            self.say("All explorers have fallen. Defeat.".into());
        } else {
            return false;
        }
        true
    }

    fn advance(&mut self, rng: &mut impl Rng) {
        if self.outcome_reached() {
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

    pub fn select_die(&mut self, index: usize) {
        if let Phase::ExplorerActivation {
            dice, selected_die, ..
        } = &mut self.phase
            && dice.get(index).is_some_and(|d| !d.spent)
        {
            *selected_die = Some(index);
        }
    }

    /// The explorer whose rules the side panel shows: the acting one, else the lowest id alive.
    pub fn shown_explorer(&self) -> Option<&Unit> {
        let explorer = |u: &&Unit| stats(u.kind).side() == Side::Explorers;
        self.active_unit()
            .and_then(|id| self.unit(id))
            .filter(explorer)
            .or_else(|| self.units.iter().filter(explorer).min_by_key(|u| u.id))
    }

    /// The active explorer's abilities, or `None` outside an explorer's activation.
    pub fn active_loadout(&self) -> Option<Loadout> {
        let Phase::ExplorerActivation { unit, .. } = self.phase else {
            return None;
        };
        stats(self.unit(unit)?.kind).loadout()
    }

    fn selected_die(&self) -> Option<(UnitId, Die)> {
        match &self.phase {
            Phase::ExplorerActivation {
                unit,
                dice,
                selected_die: Some(i),
            } => Some((*unit, dice[*i])),
            _ => None,
        }
    }

    /// Every way the active explorer can spend the selected die, in loadout order. Empty without
    /// a selected die.
    pub fn uses(&self) -> Vec<AbilityUse> {
        let (Some((user, die)), Some(loadout)) = (self.selected_die(), self.active_loadout())
        else {
            return Vec::new();
        };
        loadout
            .abilities()
            .iter()
            .enumerate()
            .filter(|(_, ability)| ability.can_pay(die.value))
            .flat_map(|(ability, a)| {
                self.targets_of(user, a.effect)
                    .into_iter()
                    .map(move |target| AbilityUse { ability, target })
            })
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
            .filter(|u| u.hp < stats(u.kind).max_hp)
            .map(|u| u.id)
            .collect()
    }

    fn attack_targets(&self, user: UnitId, attack: Attack) -> Vec<UnitId> {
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

    /// Spends the selected die on `chosen`, which must be one of `uses()`. A rejected use spends
    /// nothing and rolls nothing.
    pub fn use_ability(
        &mut self,
        chosen: AbilityUse,
        rng: &mut impl Rng,
    ) -> Result<(), ActionError> {
        if !matches!(self.phase, Phase::ExplorerActivation { .. }) {
            return Err(ActionError::NotExplorerTurn);
        }
        let (user, die) = self.selected_die().ok_or(ActionError::NoDieSelected)?;
        let ability = self
            .active_loadout()
            .and_then(|l| l.get(chosen.ability))
            .ok_or(ActionError::NotATarget)?;
        if !ability.can_pay(die.value) {
            return Err(ActionError::DieCannotPay);
        }
        if !self.uses().contains(&chosen) {
            return Err(ActionError::NotATarget);
        }
        self.spend_selected();
        self.perform(user, ability.effect, chosen.target, die.value, rng);
        Ok(())
    }

    fn spend_selected(&mut self) {
        if let Phase::ExplorerActivation {
            dice, selected_die, ..
        } = &mut self.phase
            && let Some(i) = selected_die.take()
        {
            dice[i].spent = true;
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
                let (side, label) = (stats(attacker.kind).side(), attacker.label());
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
                    self.strike(&label, victim, attack, dice, volley.reroll_misses, rng);
                }
                for victim in torrent {
                    if self.unit(victim).is_some() {
                        self.strike(&label, victim, attack, dice, volley.reroll_misses, rng);
                    }
                }
                self.outcome_reached();
            }
            Effect::Heal { hp, reach } => {
                let label = self.unit(user).unwrap().label();
                for id in self.wounded_healed_by(user, reach) {
                    let patient = self.unit(id).unwrap();
                    let restored = hp.min(stats(patient.kind).max_hp - patient.hp);
                    self.say(format!("{label} heals {} for {restored}", patient.label()));
                    self.change_hp(id, hp);
                }
            }
        }
    }

    fn strike(
        &mut self,
        attacker: &str,
        victim: UnitId,
        attack: Attack,
        dice: Dice,
        reroll_misses: bool,
        rng: &mut impl Rng,
    ) {
        let AttackRoll { roll, mut outcome } = dice.roll(rng);
        let victim_label = self.unit(victim).unwrap().label();
        self.say(format!(
            "{attacker} {} {victim_label} (rolled {roll})",
            outcome.verb()
        ));
        if reroll_misses && outcome == Outcome::Miss {
            let reroll = dice.roll(rng);
            outcome = reroll.outcome;
            self.say(format!(
                "{attacker} {} {victim_label} (re-rolled {})",
                outcome.verb(),
                reroll.roll
            ));
        }
        if outcome != Outcome::Miss && self.saves_the_wound(victim, rng) {
            return;
        }
        self.change_hp(victim, -attack.damage(outcome));
    }

    /// Rolls the struck unit's wound save when its card has one. True when it negates the wound.
    fn saves_the_wound(&mut self, victim: UnitId, rng: &mut impl Rng) -> bool {
        let unit = self.unit(victim).unwrap();
        let Some(save) = stats(unit.kind).card().and_then(|c| c.wound_save) else {
            return false;
        };
        let (kind, pos, label) = (unit.kind, unit.pos, unit.label());
        let nearby = self
            .units
            .iter()
            .filter(|u| u.id != victim && u.kind == kind && u.pos.distance(pos) <= 1)
            .count() as u8;
        let roll = rng.d20();
        let bonus = nearby * save.bonus_per_nearby_same_kind;
        let negated = roll + bonus >= save.min_total;
        let result = if negated { "negated" } else { "suffers it" };
        self.say(format!(
            "{label} rolls {roll} + {bonus} against the wound: {result}"
        ));
        negated
    }

    /// Changes a unit's hp, capped at its max hp; the unit is destroyed at 0.
    fn change_hp(&mut self, id: UnitId, delta: i32) {
        let Some(unit) = self.units.iter_mut().find(|u| u.id == id) else {
            return;
        };
        unit.hp = (unit.hp + delta).min(stats(unit.kind).max_hp);
        if unit.hp <= 0 {
            let (label, kind) = (unit.label(), unit.kind);
            self.units.retain(|u| u.id != id);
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

    /// Ticks the enemy delay; the enemy acts once its timer runs out.
    pub fn update(&mut self, dt: f32, rng: &mut impl Rng) {
        if let Phase::EnemyActivation { unit, timer } = &mut self.phase {
            *timer -= dt;
            if *timer <= 0.0 {
                let id = *unit;
                self.enemy_act(id, rng);
                self.advance(rng);
            }
        }
    }

    fn enemy_on(&self, hex: Hex, side: Side) -> Option<&Unit> {
        self.units
            .iter()
            .find(|u| u.pos == hex && stats(u.kind).side() != side)
    }

    fn explorers(&self) -> impl Iterator<Item = &Unit> {
        self.units
            .iter()
            .filter(|u| stats(u.kind).side() == Side::Explorers)
    }

    fn seen_by_an_explorer(&self, hex: Hex) -> bool {
        self.explorers()
            .any(|e| self.board.has_line_of_sight(e.pos, hex))
    }

    fn explorer_hexes(&self) -> Vec<Hex> {
        self.explorers().map(|e| e.pos).collect()
    }

    /// In cover from `foe` when an edge of the enemy's own hex is cover and the hex across it is
    /// nearer the foe.
    fn in_cover_from(&self, pos: Hex, foe: Hex) -> bool {
        pos.neighbors()
            .into_iter()
            .any(|n| self.board.cover_between(pos, n) && n.distance(foe) < pos.distance(foe))
    }

    /// Whether `column`'s situation holds for an enemy on `pos`.
    fn in_situation(&self, column: Column, pos: Hex) -> bool {
        let visible: Vec<Hex> = self
            .explorer_hexes()
            .into_iter()
            .filter(|&e| self.board.has_line_of_sight(pos, e))
            .collect();
        let closest = visible.iter().map(|e| e.distance(pos)).min();
        match column {
            Column::Hidden => visible.is_empty(),
            Column::Engaged => closest == Some(1),
            Column::InCover => visible.iter().all(|&e| self.in_cover_from(pos, e)),
            Column::Close => matches!(closest, Some(2 | 3)),
            Column::Other => true,
        }
    }

    /// The first of the card's columns whose situation holds.
    fn column(&self, card: &Card, pos: Hex) -> Column {
        card.columns
            .iter()
            .map(|&(c, _)| c)
            .find(|&c| self.in_situation(c, pos))
            .expect("a card's last column is Other")
    }

    fn raise_threat(&mut self) {
        if let Some(raised) = self.threat.raised() {
            self.threat = raised;
            self.say(format!("Threat level rises to {}", raised.level()));
        }
    }

    fn card(&self, id: UnitId) -> &'static Card {
        stats(self.unit(id).expect("a living enemy").kind)
            .card()
            .expect("an enemy")
    }

    fn move_unit(&mut self, id: UnitId, dest: Hex, verb: &str) {
        let unit = self.units.iter_mut().find(|u| u.id == id).unwrap();
        if unit.pos != dest {
            unit.pos = dest;
            let label = unit.label();
            self.say(format!("{label} {verb}"));
        }
    }

    /// Rolls the d20, reads the enemy's card for its situation and takes that action.
    fn enemy_act(&mut self, id: UnitId, rng: &mut impl Rng) {
        let card = self.card(id);
        let enemy = self.unit(id).unwrap();
        let (label, pos) = (enemy.label(), enemy.pos);
        let roll = rng.d20();
        let column = self.column(card, pos);
        let action = card.behaviour(column, roll);
        self.say(format!(
            "{label} rolls {roll} ({}): {}",
            column.name(),
            action.name()
        ));
        self.take_action(id, action, rng);
    }

    fn take_action(&mut self, id: UnitId, action: Action, rng: &mut impl Rng) {
        match action {
            Action::Hold => {}
            Action::Sneak => self.sneak(id),
            Action::Advance => {
                self.step(id, "advances");
                self.attack(id, Pick::Closest, false, rng);
            }
            Action::Charge => self.charge(id, false, rng),
            Action::Rush => {
                self.step(id, "rushes");
                self.charge(id, false, rng);
            }
            Action::Pounce if self.engaged(id) => self.onslaught(id, true, rng),
            Action::Pounce => self.charge(id, true, rng),
            Action::FallBack => self.fall_back(id, rng),
            Action::Aim => self.attack(id, Pick::Furthest, false, rng),
            Action::Onslaught => self.onslaught(id, false, rng),
            Action::Alert if self.threat.is_max() => self.onslaught(id, true, rng),
            Action::Alert => {
                self.raise_threat();
                self.onslaught(id, false, rng);
            }
            Action::Recharge if self.unit(id).unwrap().hp < self.card(id).max_hp => {
                self.change_hp(id, 1);
                let label = self.unit(id).unwrap().label();
                self.say(format!("{label} recharges"));
            }
            Action::Recharge => self.take_action(id, Action::Advance, rng),
            Action::Fury => self.onslaught(id, true, rng),
        }
    }

    fn engaged(&self, id: UnitId) -> bool {
        self.in_situation(Column::Engaged, self.unit(id).unwrap().pos)
    }

    /// Moves toward the closest explorer. Then attacks the closest explorer when next to one it
    /// sees, or else moves toward the closest explorer again.
    fn charge(&mut self, id: UnitId, reroll_misses: bool, rng: &mut impl Rng) {
        self.step(id, "charges");
        if self.engaged(id) {
            self.attack(id, Pick::Closest, reroll_misses, rng);
        } else {
            self.step(id, "charges");
        }
    }

    /// Moves up to the card's move toward the closest explorer by walking distance.
    fn step(&mut self, id: UnitId, verb: &str) {
        let pos = self.unit(id).unwrap().pos;
        let dest = self.board.step_toward(
            pos,
            &self.explorer_hexes(),
            self.card(id).max_move_distance,
            &self.traffic(id),
        );
        self.move_unit(id, dest, verb);
    }

    /// Moves up to the card's move closer to an explorer through hexes no explorer sees.
    fn sneak(&mut self, id: UnitId) {
        let pos = self.unit(id).unwrap().pos;
        let max_distance = self.card(id).max_move_distance;
        let traffic = self.traffic(id);
        let mut unseen_route = traffic.clone();
        unseen_route.extend(
            self.board
                .reachable(pos, max_distance, &traffic)
                .into_iter()
                .filter(|&h| self.seen_by_an_explorer(h))
                .map(|h| (h, Footing::Wall)),
        );
        let dest = self.board.step_toward_by(
            pos,
            &self.explorer_hexes(),
            max_distance,
            &traffic,
            &unseen_route,
        );
        self.move_unit(id, dest, "sneaks");
    }

    /// Moves up to twice the card's move to the unseen hex farthest from the explorers, else
    /// attacks the closest explorer.
    fn fall_back(&mut self, id: UnitId, rng: &mut impl Rng) {
        let pos = self.unit(id).unwrap().pos;
        let explorers = self.explorer_hexes();
        let farthest_unseen = self
            .board
            .reachable(pos, 2 * self.card(id).max_move_distance, &self.traffic(id))
            .into_iter()
            .filter(|&h| !self.seen_by_an_explorer(h))
            .max_by_key(|&h| {
                let nearest = explorers.iter().map(|&e| e.distance(h)).min();
                (nearest, Reverse(h))
            });
        match farthest_unseen {
            Some(dest) => self.move_unit(id, dest, "falls back"),
            None => self.attack(id, Pick::Closest, false, rng),
        }
    }

    /// Two attacks at the closest explorer, picked again for the second in case the first died.
    fn onslaught(&mut self, id: UnitId, reroll_misses: bool, rng: &mut impl Rng) {
        for _ in 0..2 {
            self.attack(id, Pick::Closest, reroll_misses, rng);
        }
    }

    /// One attack of the card's `rolls_per_attack` rolls, each at a freshly picked explorer in
    /// reach and sight. It stops early once none is left.
    fn attack(&mut self, id: UnitId, pick: Pick, reroll_misses: bool, rng: &mut impl Rng) {
        for _ in 0..self.card(id).rolls_per_attack {
            if !self.roll_at(id, pick, reroll_misses, rng) {
                return;
            }
        }
    }

    /// One roll of the card's weapon at the closest or furthest explorer in reach and sight. Ties
    /// go to the lowest id. False when no explorer is in reach and sight.
    fn roll_at(&mut self, id: UnitId, pick: Pick, reroll_misses: bool, rng: &mut impl Rng) -> bool {
        let weapon = self.card(id).weapon.attack(self.threat);
        let pos = self.unit(id).unwrap().pos;
        let in_reach = self
            .attack_targets(id, weapon)
            .into_iter()
            .map(|t| (self.unit(t).unwrap().pos.distance(pos), t));
        let target = if pick == Pick::Furthest {
            in_reach.max_by_key(|&(d, t)| (d, Reverse(t)))
        } else {
            in_reach.min()
        };
        let Some((distance, victim)) = target else {
            return false;
        };
        let dice = weapon.table.dice_at(distance).expect("a target in reach");
        let label = self.unit(id).unwrap().label();
        self.strike(&label, victim, weapon, dice, reroll_misses, rng);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::ability::EXPLORER_ATTACK;
    use crate::attack::Reach;
    use crate::board::{Cell, Terrain};
    use crate::drone;
    use crate::hex::Edge;
    use crate::hex::connected;
    use crate::rng::doubles::{Lcg, Script};

    fn line_board(len: i32) -> Board {
        Board::new(
            (0..len).map(|q| {
                (
                    h(q),
                    Cell {
                        terrain: Terrain::Open,
                        piece: 0,
                    },
                )
            }),
            [],
        )
    }

    fn h(q: i32) -> Hex {
        Hex::new(q, 0)
    }

    /// A game on a straight corridor where explorer 1 is active with the given dice.
    fn explorer_turn(units: Vec<Unit>, faces: [u8; 4]) -> Game {
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(
            1,
            &mut Script(faces.iter().map(|&f| f as u32 - 1).collect()),
        );
        game
    }

    const MOVE_SLOT: usize = 0;
    const ATTACK_SLOT: usize = 1;
    const HEAL_SLOT: usize = 2;
    const HEAVY_ATTACK_SLOT: usize = 2;

    fn move_to(game: &mut Game, dest: Hex) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: MOVE_SLOT,
            target: Target::Hex(dest),
        };
        game.use_ability(chosen, &mut Script(vec![]))
    }

    fn attack(game: &mut Game, target: UnitId, rng: &mut Script) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: ATTACK_SLOT,
            target: Target::Unit(target),
        };
        game.use_ability(chosen, rng)
    }

    /// The targets the selected die offers to the ability in `slot`.
    fn targets(game: &Game, slot: usize) -> Vec<Target> {
        game.uses()
            .into_iter()
            .filter(|u| u.ability == slot)
            .map(|u| u.target)
            .collect()
    }

    fn spent_count(game: &Game) -> usize {
        match &game.phase {
            Phase::ExplorerActivation { dice, .. } => dice.iter().filter(|d| d.spent).count(),
            _ => panic!("not an explorer activation"),
        }
    }

    #[test]
    fn new_game_places_four_explorers_and_two_to_four_groups_of_four_of_one_enemy_kind() {
        let games = (0..50)
            .map(|s| Game::new(&mut Lcg(s)))
            .chain([Game::new(&mut Script(vec![]))]);
        let (mut seen, mut kinds) = (HashSet::new(), HashSet::new());
        for game in games {
            let enemies: Vec<&Unit> = game
                .units
                .iter()
                .filter(|u| stats(u.kind).card().is_some())
                .collect();
            let n = enemies.len() / 4;
            assert_eq!(
                (game.units.len() - enemies.len(), enemies.len() % 4),
                (4, 0)
            );
            let groups: HashSet<Option<GroupId>> = enemies.iter().map(|u| u.group).collect();
            assert_eq!(groups, (1..=n as GroupId).map(Some).collect());
            for g in 1..=n as GroupId {
                let members = game.members(Turn::Group(g));
                assert!(
                    members.iter().all(|u| u.kind == members[0].kind),
                    "group {g} is all one kind"
                );
                kinds.insert(stats(members[0].kind).name);
                assert!(connected(&members.iter().map(|u| u.pos).collect()));
            }
            let spots: HashSet<Hex> = game.units.iter().map(|u| u.pos).collect();
            assert_eq!(spots.len(), game.units.len());
            assert!(
                spots
                    .iter()
                    .all(|&p| game.board.terrain(p) == Some(Terrain::Open))
            );
            assert!(
                game.units
                    .iter()
                    .all(|u| stats(u.kind).card().is_some() || u.group.is_none())
            );
            assert_eq!(game.round.order.len(), 4 + n);
            seen.insert(n);
        }
        assert_eq!(seen, HashSet::from([2, 3, 4]));
        assert_eq!(
            kinds,
            HashSet::from(["Spindle Drone", "Ur-Ghul", "Negavolt Cultist"])
        );
    }

    fn activation_roll(kind: Kind) -> Vec<u8> {
        let game = explorer_turn(vec![Unit::new(1, kind, h(0))], [1, 3, 5, 6]);
        let Phase::ExplorerActivation { dice, .. } = &game.phase else {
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

    #[test]
    fn move_spends_exactly_one_die_and_relocates() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(move_to(&mut game, h(3)), Ok(()));
        assert_eq!(game.unit(1).unwrap().pos, h(3));
        assert_eq!(spent_count(&game), 1);
    }

    #[test]
    fn move_beyond_range_is_rejected_and_costs_nothing() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(move_to(&mut game, h(4)), Err(ActionError::NotATarget));
        assert_eq!(game.unit(1).unwrap().pos, h(0));
        assert_eq!(spent_count(&game), 0);
    }

    #[test]
    fn spent_die_cannot_be_reused() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        move_to(&mut game, h(1)).unwrap();
        game.select_die(0);
        assert_eq!(move_to(&mut game, h(2)), Err(ActionError::NoDieSelected));
    }

    #[test]
    fn attack_rejects_die_below_three() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [2, 3, 4, 5],
        );
        game.select_die(0);
        assert_eq!(
            attack(&mut game, 2, &mut Script(vec![])),
            Err(ActionError::DieCannotPay)
        );
        assert_eq!(game.unit(2).unwrap().hp, 3);
    }

    fn drone_at(q: i32) -> Game {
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
    fn target_ids(game: &Game) -> Vec<UnitId> {
        targets(game, ATTACK_SLOT)
            .into_iter()
            .map(|t| match t {
                Target::Unit(id) => id,
                Target::Hex(h) => panic!("an attack offered hex {h:?}"),
            })
            .collect()
    }

    #[test]
    fn attack_reaches_a_drone_two_hexes_away() {
        let mut game = drone_at(2);
        game.select_die(0);
        assert_eq!(target_ids(&game), [2]);
        assert_eq!(attack(&mut game, 2, &mut roll(3)), Ok(()));
        assert_eq!(spent_count(&game), 1);
    }

    #[test]
    fn attack_rejects_a_drone_past_the_longest_attack() {
        let Reach::Hexes(max) = EXPLORER_ATTACK.table.max_distance() else {
            panic!("the explorer attack has a farthest hex");
        };
        let mut game = drone_at(max as i32 + 1);
        game.select_die(0);
        assert_eq!(
            attack(&mut game, 2, &mut roll(6)),
            Err(ActionError::NotATarget)
        );
        assert_eq!((game.unit(2).unwrap().hp, spent_count(&game)), (3, 0));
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
        let mut game = Game::with_units(Board::new(cells, []), units, &mut Script(vec![]));
        game.begin_activation(1, &mut Script(vec![2, 2, 2, 2]));
        game.select_die(0);
        assert!(target_ids(&game).is_empty());
        let mut attack_roll = roll(6);
        assert_eq!(
            attack(&mut game, 2, &mut attack_roll),
            Err(ActionError::NotATarget)
        );
        assert_eq!((game.unit(2).unwrap().hp, spent_count(&game)), (3, 0));
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
    }

    #[test]
    fn adjacent_attack_never_misses_and_a_six_on_the_action_die_deals_one() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [6, 3, 1, 1],
        );
        game.select_die(0);
        attack(&mut game, 2, &mut roll(1)).unwrap();
        assert_eq!(game.unit(2).unwrap().hp, 2);
    }

    #[test]
    fn crit_deals_three_and_destroys_a_drone() {
        let mut game = drone_at(1);
        game.select_die(0);
        attack(&mut game, 2, &mut roll(6)).unwrap();
        assert!(game.unit(2).is_none());
        assert_eq!(game.phase, Phase::Victory);
        assert!(
            game.log
                .iter()
                .any(|l| l == "Explorer 1 crits Spindle Drone 2 (rolled 6)"),
            "{:?}",
            game.log
        );
        assert!(
            game.log.iter().any(|l| l == "Spindle Drone 2 is destroyed"),
            "{:?}",
            game.log
        );
    }

    #[test]
    fn long_attack_can_miss_and_still_spends_the_die() {
        let mut game = drone_at(4);
        game.select_die(0);
        attack(&mut game, 2, &mut roll(4)).unwrap();
        assert_eq!((game.unit(2).unwrap().hp, spent_count(&game)), (3, 1));
        assert_eq!(
            game.log.last().unwrap(),
            "Explorer 1 misses Spindle Drone 2 (rolled 4)"
        );
    }

    #[test]
    fn attack_log_names_attacker_outcome_target_and_roll() {
        let mut game = drone_at(3);
        game.select_die(0);
        attack(&mut game, 2, &mut roll(3)).unwrap();
        assert_eq!(game.unit(2).unwrap().hp, 2);
        assert_eq!(
            game.log.last().unwrap(),
            "Explorer 1 hits Spindle Drone 2 (rolled 3)"
        );
    }

    #[test]
    fn a_die_offers_every_ability_it_pays_for_at_once() {
        let mut game = drone_at(2);
        game.select_die(0);
        assert_eq!(
            game.uses(),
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
            let mut game = explorer_turn(units, [3, 3, 3, 3]);
            game.select_die(0);
            let chosen = AbilityUse {
                ability: slot,
                target: Target::Unit(2),
            };
            game.use_ability(chosen, &mut roll(3)).unwrap();
            3 - game.unit(2).unwrap().hp
        };
        assert_eq!(damage_dealt(ATTACK_SLOT), 1);
        assert_eq!(damage_dealt(HEAVY_ATTACK_SLOT), 2);
    }

    #[test]
    fn a_rejected_use_spends_nothing_and_rolls_nothing() {
        let mut game = drone_at(2);
        let mut attack_roll = roll(6);
        let on = |ability: usize, target: Target| AbilityUse { ability, target };
        assert_eq!(
            game.use_ability(on(ATTACK_SLOT, Target::Unit(2)), &mut attack_roll),
            Err(ActionError::NoDieSelected)
        );
        game.select_die(0);
        for (rejected, why) in [
            (on(MOVE_SLOT, Target::Unit(2)), "move takes a hex"),
            (on(ATTACK_SLOT, Target::Hex(h(1))), "attack takes a unit"),
            (on(HEAVY_ATTACK_SLOT, Target::Unit(2)), "past the loadout"),
        ] {
            assert_eq!(
                game.use_ability(rejected, &mut attack_roll),
                Err(ActionError::NotATarget),
                "{why}"
            );
        }
        assert_eq!((game.unit(2).unwrap().hp, spent_count(&game)), (3, 0));
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
        game.end_activation(&mut Script(vec![]));
        assert_eq!(
            game.use_ability(on(ATTACK_SLOT, Target::Unit(2)), &mut attack_roll),
            Err(ActionError::NotExplorerTurn)
        );
        assert_eq!(attack_roll.0, [5], "no attack roll drawn");
    }

    fn heal_with(
        game: &mut Game,
        slot: usize,
        target: UnitId,
        rng: &mut Script,
    ) -> Result<(), ActionError> {
        let chosen = AbilityUse {
            ability: slot,
            target: Target::Unit(target),
        };
        game.use_ability(chosen, rng)
    }

    fn heal(game: &mut Game, target: UnitId, rng: &mut Script) -> Result<(), ActionError> {
        heal_with(game, HEAL_SLOT, target, rng)
    }

    #[test]
    fn any_die_offers_a_heal_on_yourself_when_wounded() {
        let mut game = explorer_turn(
            vec![Unit {
                hp: 1,
                ..Unit::new(1, Kind::Explorer, h(0))
            }],
            [1, 2, 3, 6],
        );
        for die in 0..4 {
            game.select_die(die);
            assert_eq!(targets(&game, HEAL_SLOT), [Target::Unit(1)], "die {die}");
        }
    }

    #[test]
    fn healing_yourself_spends_the_selected_die_and_stops_at_max_hp() {
        let mut game = explorer_turn(
            vec![Unit {
                hp: 2,
                ..Unit::new(1, Kind::Explorer, h(0))
            }],
            [1, 2, 3, 4],
        );
        game.select_die(2);
        heal(&mut game, 1, &mut Script(vec![])).unwrap();
        assert_eq!(game.unit(1).unwrap().hp, 3);
        assert_eq!(
            game.log.last().unwrap(),
            "Explorer 1 heals Explorer 1 for 1"
        );
        let spent = |game: &Game| -> Vec<bool> {
            match &game.phase {
                Phase::ExplorerActivation { dice, .. } => dice.iter().map(|d| d.spent).collect(),
                _ => panic!("not an explorer activation"),
            }
        };
        assert_eq!(spent(&game), [false, false, true, false]);
        game.select_die(0);
        heal(&mut game, 1, &mut Script(vec![])).unwrap();
        assert_eq!(game.unit(1).unwrap().hp, 4);
        assert_eq!(spent(&game), [true, false, true, false]);
        game.select_die(1);
        assert!(targets(&game, HEAL_SLOT).is_empty(), "already at max hp");
        assert_eq!(
            heal(&mut game, 1, &mut Script(vec![])),
            Err(ActionError::NotATarget)
        );
        assert_eq!(spent_count(&game), 2);
    }

    #[test]
    fn a_wounded_friend_is_never_offered_a_heal_even_on_your_hex() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit {
                    hp: 1,
                    ..Unit::new(2, Kind::Explorer, h(0))
                },
                Unit {
                    hp: 1,
                    ..Unit::new(3, Kind::Explorer, h(1))
                },
            ],
            [6, 6, 6, 6],
        );
        game.select_die(0);
        assert!(targets(&game, HEAL_SLOT).is_empty());
        for friend in [2, 3] {
            assert_eq!(
                heal(&mut game, friend, &mut Script(vec![])),
                Err(ActionError::NotATarget),
                "friend {friend}"
            );
        }
        assert_eq!(spent_count(&game), 0);
    }

    #[test]
    fn heal_rolls_nothing() {
        let mut game = explorer_turn(
            vec![Unit {
                hp: 2,
                ..Unit::new(1, Kind::Explorer, h(0))
            }],
            [1, 1, 1, 1],
        );
        game.select_die(0);
        let mut rng = Script(vec![5, 5]);
        heal(&mut game, 1, &mut rng).unwrap();
        assert_eq!(rng.0, [5, 5]);
    }

    const HEAL_FRIENDS_SLOT: usize = 4;

    fn wounded(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        Unit {
            hp: 1,
            ..Unit::new(id, kind, pos)
        }
    }

    #[test]
    fn heal_friends_heals_the_user_and_explorers_within_reach_only() {
        let mut game = explorer_turn(
            vec![
                wounded(1, Kind::TestExplorer, h(1)),
                wounded(2, Kind::Explorer, h(2)),
                wounded(3, Kind::Explorer, h(3)),
                wounded(4, Kind::DRONE, h(0)),
            ],
            [6, 1, 1, 1],
        );
        game.select_die(0);
        heal_with(&mut game, HEAL_FRIENDS_SLOT, 1, &mut Script(vec![])).unwrap();
        let hp = |id| game.unit(id).unwrap().hp;
        assert_eq!([hp(1), hp(2), hp(3), hp(4)], [2, 2, 1, 1]);
        assert_eq!(
            game.log[game.log.len() - 2..],
            [
                "Test Explorer 1 heals Test Explorer 1 for 1",
                "Test Explorer 1 heals Explorer 2 for 1",
            ]
        );
    }

    #[test]
    fn heal_friends_is_offered_on_yourself_only_while_someone_in_reach_is_wounded() {
        let offered = |units: Vec<Unit>| {
            let mut game = explorer_turn(units, [6, 1, 1, 1]);
            game.select_die(0);
            targets(&game, HEAL_FRIENDS_SLOT)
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
    fn shown_explorer_is_the_acting_one_else_the_lowest_id_one_alive() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(1)),
                Unit::new(3, Kind::TestExplorer, h(2)),
                Unit::new(4, Kind::DRONE, h(10)),
            ],
            [1, 1, 1, 1],
        );
        game.begin_activation(3, &mut Script(vec![]));
        assert_eq!(game.shown_explorer().map(|u| u.id), Some(3));
        game.begin_activation(4, &mut Script(vec![]));
        assert_eq!(game.shown_explorer().map(|u| u.id), Some(1));
        game.units.retain(|u| u.id != 1);
        assert_eq!(game.shown_explorer().map(|u| u.id), Some(2));
        game.units.retain(|u| u.id == 4);
        assert_eq!(game.shown_explorer().map(|u| u.id), None);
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
        let game = Game::with_units(
            line_board(12),
            units,
            &mut Script(vec![3, 1, 4, 1, 5, 9, 2, 6]),
        );
        let order = &game.round.order;
        let want = (1..=4)
            .map(Turn::Unit)
            .chain([Turn::Group(1), Turn::Group(2)]);
        assert_eq!(order.len(), 6, "{order:?}");
        assert!(want.into_iter().all(|s| order.contains(&s)), "{order:?}");
    }

    fn start_game_with_group_first(units: Vec<Unit>) -> Game {
        let game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        assert_eq!(game.round.order[0], Turn::Group(1));
        game
    }

    #[test]
    fn group_turn_runs_each_member_with_its_own_delay() {
        let mut game = start_game_with_group_first(vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(8)).in_group(1),
            Unit::new(3, Kind::DRONE, h(10)).in_group(1),
        ]);
        assert_eq!(
            game.phase,
            Phase::EnemyActivation {
                unit: 2,
                timer: ENEMY_DELAY
            }
        );
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![d20(16), d6(1)]));
        assert_eq!(game.unit(2).unwrap().pos, h(6));
        assert_eq!(
            game.unit(3).unwrap().pos,
            h(10),
            "the next member waits out its own delay"
        );
        assert_eq!(
            game.phase,
            Phase::EnemyActivation {
                unit: 3,
                timer: ENEMY_DELAY
            }
        );
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![d20(16)]));
        assert_eq!(game.unit(3).unwrap().pos, h(8));
        assert_eq!(game.active_unit(), Some(1));
    }

    #[test]
    fn dead_group_member_is_skipped() {
        let mut game = start_game_with_group_first(vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(6)).in_group(1),
            Unit::new(3, Kind::DRONE, h(8)).in_group(1),
            Unit::new(4, Kind::DRONE, h(10)).in_group(1),
        ]);
        game.change_hp(3, -3);
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![]));
        assert_eq!(game.active_unit(), Some(4));
    }

    #[test]
    fn defeat_mid_group_leaves_later_members_unmoved() {
        let mut game = start_game_with_group_first(vec![
            Unit {
                hp: 1,
                ..Unit::new(1, Kind::Explorer, h(0))
            },
            Unit::new(2, Kind::DRONE, h(1)).in_group(1),
            Unit::new(3, Kind::DRONE, h(5)).in_group(1),
        ]);
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![d20(10), d6(5)]));
        assert_eq!(game.phase, Phase::Defeat);
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![]));
        assert_eq!(game.unit(3).unwrap().pos, h(5));
    }

    #[test]
    fn fully_dead_group_turn_is_skipped() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)).in_group(1),
            Unit::new(3, Kind::DRONE, h(11)),
        ];
        let keep_shuffle_order = [2, 1];
        let roll_a_3 = [2];
        let mut game = Game::with_units(
            line_board(12),
            units,
            &mut Script([&keep_shuffle_order[..], &roll_a_3].concat()),
        );
        assert_eq!(
            game.round.order,
            [Turn::Unit(1), Turn::Group(1), Turn::Unit(3)]
        );
        game.select_die(0);
        attack(&mut game, 2, &mut roll(6)).unwrap();
        assert!(game.unit(2).is_none());
        game.end_activation(&mut Script(vec![]));
        assert_eq!(game.active_unit(), Some(3));
    }

    /// The scripted draw that rolls `face` on a d20.
    fn d20(face: u32) -> u32 {
        face - 1
    }

    /// The scripted draw that rolls `face` on an attack die of any size.
    fn d6(face: u32) -> u32 {
        face - 1
    }

    const EXPLORER_HP: i32 = 4;

    /// A game where `enemy` is about to act.
    fn enemy_turn(board: Board, units: Vec<Unit>, enemy: UnitId) -> Game {
        let mut game = Game::with_units(board, units, &mut Script(vec![]));
        game.begin_activation(enemy, &mut Script(vec![]));
        game
    }

    fn enemy_acts(game: &mut Game, draws: Vec<u32>) {
        let mut rng = Script(draws);
        game.update(ENEMY_DELAY + 0.1, &mut rng);
        assert!(rng.0.is_empty(), "left over draws {:?}", rng.0);
    }

    fn hp(game: &Game, id: UnitId) -> i32 {
        game.unit(id).unwrap().hp
    }

    fn logged(game: &Game, line: &str) -> bool {
        game.log.iter().any(|l| l == line)
    }

    /// Two corridors joined at q = 6. The void between them blocks sight.
    fn hook_board() -> Board {
        let hook = (0..7)
            .flat_map(|q| [Hex::new(q, 0), Hex::new(q, -2)])
            .chain([Hex::new(6, -1)]);
        Board::new(
            hook.map(|h| {
                (
                    h,
                    Cell {
                        terrain: Terrain::Open,
                        piece: 0,
                    },
                )
            }),
            [],
        )
    }

    #[test]
    fn advance_steps_toward_the_nearest_explorer_and_shoots_it() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(11)),
            Unit::new(3, Kind::DRONE, h(6)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        enemy_acts(&mut game, vec![d20(16), d6(5)]);
        assert_eq!(game.unit(3).unwrap().pos, h(8));
        assert!(logged(&game, "Spindle Drone 3 rolls 16 (Other): Advance"));
        assert_eq!((hp(&game, 1), hp(&game, 2)), (EXPLORER_HP, EXPLORER_HP - 1));
    }

    #[test]
    fn advance_walks_around_to_an_explorer_it_can_reach() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::Explorer, Hex::new(1, 0)),
            Unit::new(3, Kind::DRONE, Hex::new(0, -2)),
        ];
        let mut game = enemy_turn(hook_board(), units, 3);
        enemy_acts(&mut game, vec![d20(13)]);
        assert!(logged(&game, "Spindle Drone 3 rolls 13 (Hidden): Advance"));
        assert_eq!(game.unit(3).unwrap().pos, Hex::new(2, -2));
    }

    #[test]
    fn a_hidden_drone_holds_on_a_low_roll() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::DRONE, Hex::new(0, -2)),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(3)]);
        assert!(logged(&game, "Spindle Drone 2 rolls 3 (Hidden): Hold"));
        assert_eq!(game.unit(2).unwrap().pos, Hex::new(0, -2));
    }

    #[test]
    fn a_sneaking_drone_gets_closer_without_being_seen() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(4, -2);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::DRONE, start),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        let open_step = game.board.step_toward(
            start,
            &[explorer],
            drone::CARD.max_move_distance,
            &Traffic::default(),
        );
        assert!(
            game.board.has_line_of_sight(explorer, open_step),
            "the test needs the open path to end in sight"
        );
        enemy_acts(&mut game, vec![d20(4)]);
        assert!(logged(&game, "Spindle Drone 2 rolls 4 (Hidden): Sneak"));
        let end = game.unit(2).unwrap().pos;
        let walk = game
            .board
            .walk_distances(&[explorer], u32::MAX, &Traffic::default());
        assert!(walk[&end] < walk[&start], "{end:?} is no closer");
        assert!(
            !game.board.has_line_of_sight(explorer, end),
            "{end:?} is seen"
        );
    }

    #[test]
    fn an_engaged_drone_falls_back_out_of_sight_when_it_can() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(6, 0)),
            Unit::new(2, Kind::DRONE, Hex::new(6, -1)),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(6)]);
        assert!(logged(
            &game,
            "Spindle Drone 2 rolls 6 (Engaged): Fall back"
        ));
        let end = game.unit(2).unwrap().pos;
        assert!(
            !game.board.has_line_of_sight(Hex::new(6, 0), end),
            "{end:?}"
        );
        assert!(Hex::new(6, -1).distance(end) <= 2 * drone::CARD.max_move_distance);
        assert_eq!(hp(&game, 1), EXPLORER_HP);
    }

    #[test]
    fn an_engaged_drone_with_nowhere_to_hide_shoots_instead() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(1), d6(6)]);
        assert!(logged(
            &game,
            "Spindle Drone 2 rolls 1 (Engaged): Fall back"
        ));
        assert!(logged(&game, "Spindle Drone 2 crits Explorer 1 (rolled 6)"));
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 2);
    }

    #[test]
    fn a_close_drone_aims_at_the_furthest_explorer_it_sees() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(8)),
            Unit::new(3, Kind::DRONE, h(3)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        enemy_acts(&mut game, vec![d20(4), d6(5)]);
        assert!(logged(&game, "Spindle Drone 3 rolls 4 (Close): Aim"));
        assert_eq!((hp(&game, 1), hp(&game, 2)), (EXPLORER_HP, EXPLORER_HP - 1));
    }

    #[test]
    fn a_drone_behind_cover_from_every_explorer_reads_the_in_cover_column() {
        let board = Board::new(line_board(12).cells(), [Edge::between(h(5), h(4))]);
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(5)),
        ];
        let mut game = enemy_turn(board, units, 2);
        enemy_acts(&mut game, vec![d20(1), d6(1)]);
        assert!(logged(&game, "Spindle Drone 2 rolls 1 (In cover): Aim"));
    }

    #[test]
    fn onslaught_shoots_the_closest_explorer_twice_without_moving() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(3)),
            Unit::new(3, Kind::DRONE, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        enemy_acts(&mut game, vec![d20(10), d6(5), d6(6)]);
        assert!(logged(
            &game,
            "Spindle Drone 3 rolls 10 (Engaged): Onslaught"
        ));
        assert_eq!(game.unit(3).unwrap().pos, h(1));
        assert_eq!((hp(&game, 1), hp(&game, 2)), (EXPLORER_HP - 3, EXPLORER_HP));
    }

    #[test]
    fn alert_raises_the_threat_then_shoots_twice_with_the_bigger_die() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(20), d6(1), d6(7)]);
        assert!(logged(&game, "Spindle Drone 2 rolls 20 (Engaged): Alert"));
        assert!(logged(&game, "Threat level rises to 1"));
        assert_eq!(game.threat.level(), 1);
        assert!(
            logged(&game, "Spindle Drone 2 crits Explorer 1 (rolled 7)"),
            "a d8 crits on 7"
        );
        assert_eq!(hp(&game, 1), EXPLORER_HP - 2);
    }

    #[test]
    fn alert_at_threat_3_re_rolls_each_miss_and_raises_nothing() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        game.threat = Threat::try_from(3).unwrap();
        enemy_acts(&mut game, vec![d20(20), d6(1), d6(9), d6(5)]);
        assert!(logged(
            &game,
            "Spindle Drone 2 misses Explorer 1 (rolled 1)"
        ));
        assert!(logged(
            &game,
            "Spindle Drone 2 crits Explorer 1 (re-rolled 9)"
        ));
        assert!(logged(&game, "Spindle Drone 2 hits Explorer 1 (rolled 5)"));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
        assert_eq!(game.threat.level(), 3);
        assert!(!game.log.iter().any(|l| l.starts_with("Threat level")));
    }

    #[test]
    fn at_threat_1_the_pulse_rolls_a_d8_and_a_7_crits_for_2() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        game.threat = Threat::try_from(1).unwrap();
        enemy_acts(&mut game, vec![d20(10), d6(7), d6(4)]);
        assert!(logged(&game, "Spindle Drone 2 crits Explorer 1 (rolled 7)"));
        assert!(logged(
            &game,
            "Spindle Drone 2 misses Explorer 1 (rolled 4)"
        ));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 2);
    }

    #[test]
    fn each_destroyed_drone_raises_the_threat_up_to_3() {
        let units: Vec<Unit> = [Unit::new(1, Kind::Explorer, h(0))]
            .into_iter()
            .chain((2..=6).map(|id| Unit::new(id, Kind::DRONE, h(id as i32 + 4))))
            .collect();
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        for id in 2..=6 {
            game.change_hp(id, -stats(Kind::DRONE).max_hp);
        }
        let rises: Vec<&str> = game
            .log
            .iter()
            .filter(|l| l.starts_with("Threat level"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            rises,
            [
                "Threat level rises to 1",
                "Threat level rises to 2",
                "Threat level rises to 3"
            ]
        );
        assert_eq!(game.threat.level(), 3);
    }

    #[test]
    fn an_explorer_dying_leaves_the_threat_alone() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(1)),
            Unit::new(3, Kind::DRONE, h(5)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.change_hp(1, -EXPLORER_HP);
        assert_eq!(game.threat.level(), 0);
    }

    #[test]
    fn advancing_drone_joins_a_friend_on_its_way_and_shoots() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(2)),
            Unit::new(3, Kind::DRONE, h(4)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        enemy_acts(&mut game, vec![d20(16), d6(6)]);
        assert_eq!(game.unit(3).unwrap().pos, h(2));
        assert_eq!(game.stacks()[&h(2)].len(), 2);
        assert_eq!(hp(&game, 1), EXPLORER_HP - 2);
    }

    fn count_logged(game: &Game, line: &str) -> usize {
        game.log.iter().filter(|l| *l == line).count()
    }

    #[test]
    fn a_hidden_ur_ghul_holds_on_a_low_roll() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::UR_GHUL, Hex::new(0, -2)),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(3)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 3 (Hidden): Hold"));
        assert_eq!(game.unit(2).unwrap().pos, Hex::new(0, -2));
    }

    #[test]
    fn a_sneaking_ur_ghul_gets_up_to_3_hexes_closer_unseen() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(4, -2);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::UR_GHUL, start),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(4)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 4 (Hidden): Sneak"));
        let end = game.unit(2).unwrap().pos;
        let walk = game
            .board
            .walk_distances(&[explorer], u32::MAX, &Traffic::default());
        assert!(walk[&end] < walk[&start], "{end:?} is no closer");
        assert!(start.distance(end) <= 3, "{end:?} is past a move of 3");
        assert!(
            !game.board.has_line_of_sight(explorer, end),
            "{end:?} is seen"
        );
    }

    #[test]
    fn a_hidden_ur_ghul_out_of_reach_charges_twice_and_does_not_attack() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::UR_GHUL, Hex::new(0, -2)),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(10)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 10 (Hidden): Charge"));
        assert_eq!(count_logged(&game, "Ur-Ghul 2 charges"), 2);
        assert_eq!(game.unit(2).unwrap().pos, Hex::new(6, -2), "two moves of 3");
        assert_eq!(hp(&game, 1), EXPLORER_HP);
    }

    #[test]
    fn a_close_ur_ghul_charges_next_to_an_explorer_and_attacks_three_times() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(3)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(10), d6(5), d6(6), d6(1)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 10 (Close): Charge"));
        assert_eq!(count_logged(&game, "Ur-Ghul 2 charges"), 1);
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert!(logged(&game, "Ur-Ghul 2 hits Explorer 1 (rolled 5)"));
        assert!(logged(&game, "Ur-Ghul 2 crits Explorer 1 (rolled 6)"));
        assert!(logged(&game, "Ur-Ghul 2 misses Explorer 1 (rolled 1)"));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
    }

    #[test]
    fn an_ur_ghul_in_the_open_rushes_then_charges_into_an_attack() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(7)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(10), d6(5), d6(1), d6(1)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 10 (Other): Rush"));
        let moves: Vec<&str> = game
            .log
            .iter()
            .filter(|l| *l == "Ur-Ghul 2 rushes" || *l == "Ur-Ghul 2 charges")
            .map(String::as_str)
            .collect();
        assert_eq!(moves, ["Ur-Ghul 2 rushes", "Ur-Ghul 2 charges"]);
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 1);
    }

    #[test]
    fn an_engaged_ur_ghul_falls_back_up_to_6_hexes_out_of_sight() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(6, -1);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::UR_GHUL, start),
        ];
        let mut game = enemy_turn(hook_board(), units, 2);
        enemy_acts(&mut game, vec![d20(4)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 4 (Engaged): Fall back"));
        let end = game.unit(2).unwrap().pos;
        assert!(!game.board.has_line_of_sight(explorer, end), "{end:?}");
        let walk = game
            .board
            .walk_distances(&[start], u32::MAX, &Traffic::default());
        assert!(walk[&end] <= 6, "{end:?} is past twice a move of 3");
        assert_eq!(hp(&game, 1), EXPLORER_HP);
    }

    #[test]
    fn an_ur_ghul_with_nowhere_to_hide_attacks_three_times_instead() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(1), d6(6), d6(5), d6(1)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 1 (Engaged): Fall back"));
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
    }

    #[test]
    fn onslaught_is_two_frenzied_attacks_and_a_kill_passes_the_rest_to_the_next_explorer() {
        let units = vec![
            Unit {
                hp: 1,
                ..Unit::new(1, Kind::Explorer, h(0))
            },
            Unit::new(2, Kind::Explorer, h(2)),
            Unit::new(3, Kind::UR_GHUL, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        let draws = vec![d20(7), d6(6), d6(5), d6(1), d6(1), d6(1), d6(6)];
        enemy_acts(&mut game, draws);
        assert!(logged(&game, "Ur-Ghul 3 rolls 7 (Engaged): Onslaught"));
        assert!(logged(&game, "Ur-Ghul 3 crits Explorer 1 (rolled 6)"));
        assert!(game.unit(1).is_none(), "explorer 1 is destroyed");
        assert!(logged(&game, "Ur-Ghul 3 hits Explorer 2 (rolled 5)"));
        assert!(logged(&game, "Ur-Ghul 3 crits Explorer 2 (rolled 6)"));
        assert_eq!(hp(&game, 2), EXPLORER_HP - 3);
    }

    #[test]
    fn frenzied_rolls_stop_when_no_explorer_is_left_in_reach() {
        let units = vec![
            Unit {
                hp: 1,
                ..Unit::new(1, Kind::Explorer, h(0))
            },
            Unit::new(2, Kind::Explorer, h(10)),
            Unit::new(3, Kind::UR_GHUL, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 3);
        enemy_acts(&mut game, vec![d20(7), d6(6)]);
        assert!(game.unit(1).is_none(), "explorer 1 is destroyed");
        let strikes = game
            .log
            .iter()
            .filter(|l| l.starts_with("Ur-Ghul 3 ") && l.contains(" Explorer "))
            .count();
        assert_eq!(strikes, 1, "no roll is made with nobody in reach");
        assert_eq!(hp(&game, 2), EXPLORER_HP);
    }

    #[test]
    fn recharge_heals_a_wounded_negavolt_cultist_by_1() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            wounded(2, Kind::NEGAVOLT, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(2)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 2 (Engaged): Recharge"
        ));
        assert!(logged(&game, "Negavolt Cultist 2 recharges"));
        assert_eq!((hp(&game, 1), hp(&game, 2)), (EXPLORER_HP, 2));
    }

    #[test]
    fn recharge_at_full_hp_advances_and_attacks() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::NEGAVOLT, h(3)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(1), d6(5)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 1 (Other): Recharge"
        ));
        assert!(!logged(&game, "Negavolt Cultist 2 recharges"));
        assert!(logged(&game, "Negavolt Cultist 2 advances"));
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert!(logged(
            &game,
            "Negavolt Cultist 2 hits Explorer 1 (rolled 5)"
        ));
        assert_eq!((hp(&game, 1), hp(&game, 2)), (EXPLORER_HP - 1, 2));
    }

    #[test]
    fn fury_is_an_onslaught_that_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::NEGAVOLT, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(20), d6(1), d6(5), d6(4), d6(7)]);
        assert!(logged(&game, "Negavolt Cultist 2 rolls 20 (Engaged): Fury"));
        assert!(logged(
            &game,
            "Negavolt Cultist 2 hits Explorer 1 (re-rolled 5)"
        ));
        assert!(logged(
            &game,
            "Negavolt Cultist 2 crits Explorer 1 (re-rolled 7)"
        ));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
    }

    fn explorer_attacking_cultists_at(cultists: &[i32]) -> Game {
        let units = std::iter::once(Unit::new(1, Kind::Explorer, h(0)))
            .chain(
                cultists
                    .iter()
                    .zip(2..)
                    .map(|(&q, id)| Unit::new(id, Kind::NEGAVOLT, h(q))),
            )
            .collect();
        let mut game = explorer_turn(units, [3, 3, 4, 5]);
        game.select_die(0);
        game
    }

    fn attack_with(game: &mut Game, target: UnitId, draws: Vec<u32>) {
        let mut rng = Script(draws);
        attack(game, target, &mut rng).unwrap();
        assert!(rng.0.is_empty(), "left over draws {:?}", rng.0);
    }

    #[test]
    fn a_lone_negavolt_cultist_negates_a_hit_on_a_save_of_20_only() {
        let mut game = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut game, 2, vec![d6(3), d20(20)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 20 + 0 against the wound: negated"
        ));
        assert_eq!(hp(&game, 2), 2);

        let mut game = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut game, 2, vec![d6(3), d20(19)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 19 + 0 against the wound: suffers it"
        ));
        assert_eq!(hp(&game, 2), 1);
    }

    #[test]
    fn each_other_negavolt_cultist_next_to_the_target_adds_2_to_its_save() {
        let mut game = explorer_attacking_cultists_at(&[2, 1, 3, 4]);
        attack_with(&mut game, 2, vec![d6(4), d20(16)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 16 + 4 against the wound: negated"
        ));
        assert_eq!(hp(&game, 2), 2);
    }

    #[test]
    fn a_crit_that_fails_the_save_deals_its_full_damage() {
        let mut game = explorer_attacking_cultists_at(&[1]);
        attack_with(&mut game, 2, vec![d6(6), d20(19)]);
        assert!(logged(
            &game,
            "Negavolt Cultist 2 rolls 19 + 0 against the wound: suffers it"
        ));
        assert!(
            game.unit(2).is_none(),
            "a crit of 3 destroys a 2 hp cultist"
        );
    }

    #[test]
    fn a_miss_on_a_negavolt_cultist_rolls_no_save() {
        let mut game = explorer_attacking_cultists_at(&[2]);
        let mut rng = Script(vec![d6(1), d20(20)]);
        attack(&mut game, 2, &mut rng).unwrap();
        assert_eq!(rng.0, [d20(20)], "the save die is not drawn");
        assert!(!game.log.iter().any(|l| l.contains("against the wound")));
        assert_eq!(hp(&game, 2), 2);
    }

    #[test]
    fn pounce_next_to_an_explorer_is_an_onslaught_that_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(1)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        let rolls_and_re_rolls = [(1, 5), (2, 3), (4, 1), (1, 6), (1, 1), (1, 1)];
        let re_rolled = rolls_and_re_rolls
            .into_iter()
            .flat_map(|(a, b)| [d6(a), d6(b)]);
        let draws = [d20(20)].into_iter().chain(re_rolled).collect();
        enemy_acts(&mut game, draws);
        assert!(logged(&game, "Ur-Ghul 2 rolls 20 (Engaged): Pounce"));
        assert!(logged(&game, "Ur-Ghul 2 hits Explorer 1 (re-rolled 5)"));
        assert!(logged(&game, "Ur-Ghul 2 crits Explorer 1 (re-rolled 6)"));
        assert_eq!(count_logged(&game, "Ur-Ghul 2 charges"), 0);
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
    }

    #[test]
    fn pounce_out_of_reach_charges_and_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(3)),
        ];
        let mut game = enemy_turn(line_board(12), units, 2);
        enemy_acts(&mut game, vec![d20(20), d6(1), d6(5), d6(5), d6(5)]);
        assert!(logged(&game, "Ur-Ghul 2 rolls 20 (Close): Pounce"));
        assert!(logged(&game, "Ur-Ghul 2 charges"));
        assert_eq!(game.unit(2).unwrap().pos, h(1));
        assert!(logged(&game, "Ur-Ghul 2 hits Explorer 1 (re-rolled 5)"));
        assert_eq!(hp(&game, 1), EXPLORER_HP - 3);
    }

    #[test]
    fn a_destroyed_ur_ghul_leaves_the_threat_alone() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(5)),
            Unit::new(3, Kind::UR_GHUL, h(6)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.change_hp(2, -stats(Kind::UR_GHUL).max_hp);
        assert!(logged(&game, "Ur-Ghul 2 is destroyed"));
        assert_eq!(game.threat.level(), 0);
        assert!(!game.log.iter().any(|l| l.starts_with("Threat level")));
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
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(2)),
                Unit::new(3, Kind::DRONE, h(11)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(move_to(&mut game, h(2)), Ok(()));
        assert_eq!(
            game.stacks()[&h(2)]
                .iter()
                .map(|u| u.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn explorer_passes_a_full_friend_hex_but_cannot_stop_on_it() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(2)),
                Unit::new(3, Kind::Explorer, h(2)),
                Unit::new(4, Kind::DRONE, h(11)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(
            HashSet::from_iter(targets(&game, MOVE_SLOT)),
            HashSet::from([Target::Hex(h(1)), Target::Hex(h(3))])
        );
        assert_eq!(move_to(&mut game, h(2)), Err(ActionError::NotATarget));
        assert_eq!((game.unit(1).unwrap().pos, spent_count(&game)), (h(0), 0));
    }

    #[test]
    fn explorers_cannot_enter_or_cross_a_drone_hex() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert!(game.uses().is_empty());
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
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(5, &mut Script(vec![]));
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![d20(16)]));
        assert_eq!(game.unit(5).unwrap().pos, h(4));
        assert_eq!(game.stacks()[&h(5)].len(), 3);
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_foes_on_one_hex() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(0)),
        ];
        Game::with_units(line_board(3), units, &mut Script(vec![]));
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_an_overfull_hex() {
        let units = (1..=3)
            .map(|id| Unit::new(id, Kind::Explorer, h(0)))
            .collect();
        Game::with_units(line_board(3), units, &mut Script(vec![]));
    }

    const JANUS: Kind = Kind::Character(&crate::roster::JANUS_DRAIK);

    fn flurry(game: &mut Game, target: UnitId, rng: &mut Script) -> Result<(), ActionError> {
        let abilities = game.active_loadout().unwrap().abilities();
        let ability = abilities
            .iter()
            .position(|a| a.name == "Flurry of Attacks")
            .unwrap();
        let chosen = AbilityUse {
            ability,
            target: Target::Unit(target),
        };
        game.use_ability(chosen, rng)
    }

    fn attack_lines(game: &Game) -> Vec<&str> {
        game.log
            .iter()
            .map(String::as_str)
            .filter(|l| l.contains(" (rolled ") && l.starts_with("Janus Draik 1 "))
            .collect()
    }

    #[test]
    fn flurry_on_a_4_rolls_twice_and_on_a_6_three_times() {
        for (face, rolls) in [(4, 2), (5, 2), (6, 3)] {
            let mut game = explorer_turn(
                vec![Unit::new(1, JANUS, h(0)), Unit::new(2, Kind::DRONE, h(1))],
                [face, 1, 1, 1],
            );
            game.select_die(0);
            flurry(&mut game, 2, &mut Script(vec![])).unwrap();
            assert_eq!(
                attack_lines(&game),
                vec!["Janus Draik 1 misses Spindle Drone 2 (rolled 1)"; rolls],
                "die {face}"
            );
        }
    }

    #[test]
    fn flurry_turns_to_another_enemy_in_the_hex_when_its_target_dies() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, JANUS, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(1)),
                Unit::new(4, Kind::DRONE, h(2)),
            ],
            [6, 1, 1, 1],
        );
        game.select_die(0);
        flurry(&mut game, 2, &mut Script(vec![6, 6, 4])).unwrap();
        assert_eq!(
            attack_lines(&game),
            [
                "Janus Draik 1 crits Spindle Drone 2 (rolled 7)",
                "Janus Draik 1 crits Spindle Drone 3 (rolled 7)",
            ]
        );
        assert_eq!(game.unit(4).unwrap().hp, 3, "a lost attack hits nobody");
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

    fn scoped_shot(face: u8, rng: &mut Script) -> Game {
        let mut game = explorer_turn(
            vec![Unit::new(1, SCOPED, h(0)), Unit::new(2, Kind::DRONE, h(2))],
            [face, 1, 1, 1],
        );
        game.select_die(0);
        let shot = AbilityUse {
            ability: 0,
            target: Target::Unit(2),
        };
        game.use_ability(shot, rng).unwrap();
        game
    }

    fn roll_lines(game: &Game) -> Vec<&str> {
        game.log
            .iter()
            .map(String::as_str)
            .filter(|l| l.contains("rolled "))
            .collect()
    }

    #[test]
    fn a_re_roll_tier_rolls_a_miss_again_and_the_second_roll_stands() {
        let (miss, hit) = (0, 3);
        let game = scoped_shot(4, &mut Script(vec![miss, hit]));
        assert_eq!(
            roll_lines(&game),
            [
                "Explorer 1 misses Spindle Drone 2 (rolled 1)",
                "Explorer 1 hits Spindle Drone 2 (re-rolled 4)",
            ]
        );
        assert_eq!(game.unit(2).unwrap().hp, 2);
    }

    #[test]
    fn a_tier_without_re_roll_keeps_its_miss_and_draws_one_roll() {
        let (miss, hit) = (0, 3);
        let mut rng = Script(vec![miss, hit]);
        let game = scoped_shot(3, &mut rng);
        assert_eq!(
            roll_lines(&game),
            ["Explorer 1 misses Spindle Drone 2 (rolled 1)"]
        );
        assert_eq!(game.unit(2).unwrap().hp, 3);
        assert_eq!(rng.0, [hit], "one attack roll drawn");
    }

    const VORNE: Kind = Kind::Character(&crate::roster::PIOUS_VORNE);
    const UR_025: Kind = Kind::Character(&crate::roster::UR_025);

    fn first_use_on(game: &Game, target: UnitId) -> Option<&'static str> {
        let abilities = game.active_loadout().unwrap().abilities();
        game.uses()
            .into_iter()
            .find(|u| u.target == Target::Unit(target))
            .map(|u| abilities[u.ability].name)
    }

    #[test]
    fn a_flamer_rolls_against_every_enemy_in_the_target_hex_and_no_other() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, VORNE, h(0)),
                Unit::new(2, Kind::DRONE, h(2)),
                Unit::new(3, Kind::DRONE, h(2)),
                Unit::new(4, Kind::DRONE, h(2)),
                Unit::new(5, Kind::DRONE, h(3)),
            ],
            [1, 1, 1, 1],
        );
        game.select_die(0);
        assert_eq!(first_use_on(&game, 3), Some("Vindictor Flamer"));
        let flamer = game
            .uses()
            .into_iter()
            .find(|u| u.target == Target::Unit(3))
            .unwrap();
        game.use_ability(flamer, &mut Script(vec![11, 4, 0]))
            .unwrap();
        let rolls: Vec<&str> = game
            .log
            .iter()
            .map(String::as_str)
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
            game.unit(5).unwrap().hp,
            3,
            "an enemy in another hex is untouched"
        );
    }

    #[test]
    fn vorne_plainly_uses_cleansing_flames_on_a_6_and_the_chainblade_next_to_an_enemy_on_a_4() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, VORNE, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [6, 4, 3, 1],
        );
        let plain_clicks = |game: &mut Game, die: usize| {
            game.select_die(die);
            [first_use_on(game, 2), first_use_on(game, 3)]
        };
        assert_eq!(
            plain_clicks(&mut game, 0),
            [Some("Vindictor Chainblade"), Some("Cleansing Flames")]
        );
        assert_eq!(
            plain_clicks(&mut game, 1),
            [Some("Vindictor Chainblade"), Some("Vindictor Flamer")]
        );
        assert_eq!(
            plain_clicks(&mut game, 2),
            [Some("Vindictor Flamer"), Some("Vindictor Flamer")]
        );
    }

    #[test]
    fn espern_plainly_uses_the_cane_next_to_an_enemy_on_a_4_and_the_third_eye_beyond() {
        const ESPERN: Kind = Kind::Character(&crate::roster::ESPERN_LOCARNO);
        let mut game = explorer_turn(
            vec![
                Unit::new(1, ESPERN, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [4, 3, 1, 1],
        );
        game.select_die(0);
        assert_eq!(first_use_on(&game, 2), Some("Force-Orb Cane"));
        assert_eq!(first_use_on(&game, 3), Some("The Third Eye"));
        game.select_die(1);
        assert_eq!(first_use_on(&game, 2), Some("The Third Eye"));
    }

    #[test]
    fn ur_025_plainly_moves_1_hex_on_a_4_and_only_rush_reaches_2_hexes() {
        let mut game = explorer_turn(
            vec![Unit::new(1, UR_025, h(0)), Unit::new(2, Kind::DRONE, h(10))],
            [4, 3, 1, 1],
        );
        let first_use_on_hex = |game: &mut Game, die: usize, hex: Hex| {
            game.select_die(die);
            let abilities = game.active_loadout().unwrap().abilities();
            game.uses()
                .into_iter()
                .find(|u| u.target == Target::Hex(hex))
                .map(|u| abilities[u.ability].name)
        };
        assert_eq!(first_use_on_hex(&mut game, 0, h(1)), Some("Move"));
        assert_eq!(first_use_on_hex(&mut game, 0, h(2)), Some("Rush"));
        assert_eq!(first_use_on_hex(&mut game, 0, h(3)), None);
        assert_eq!(first_use_on_hex(&mut game, 1, h(2)), None);
    }

    #[test]
    fn grekh_plainly_uses_the_blade_next_to_an_enemy_on_a_4_and_the_rifle_beyond() {
        const GREKH: Kind = Kind::Character(&crate::roster::DAHYAK_GREKH);
        let mut game = explorer_turn(
            vec![
                Unit::new(1, GREKH, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
            ],
            [4, 3, 1, 1],
        );
        game.select_die(0);
        assert_eq!(first_use_on(&game, 2), Some("Pistol and Rifle Blade"));
        assert_eq!(first_use_on(&game, 3), Some("Kroot Rifle"));
        game.select_die(1);
        assert_eq!(first_use_on(&game, 2), Some("Kroot Rifle"));
    }

    #[test]
    fn amallyn_plainly_uses_the_blade_next_to_an_enemy_and_the_rifle_beyond() {
        const AMALLYN: Kind = Kind::Character(&crate::roster::AMALLYN_SHADOWGUIDE);
        let mut game = explorer_turn(
            vec![
                Unit::new(1, AMALLYN, h(0)),
                Unit::new(2, Kind::DRONE, h(1)),
                Unit::new(3, Kind::DRONE, h(2)),
                Unit::new(4, Kind::DRONE, h(4)),
            ],
            [4, 1, 1, 1],
        );
        for die in [0, 1] {
            game.select_die(die);
            assert_eq!(first_use_on(&game, 2), Some("Power Blade"));
            assert_eq!(first_use_on(&game, 3), Some("Long Rifle"));
            assert_eq!(first_use_on(&game, 4), Some("Long Rifle"));
        }
    }

    /// Encodes, decodes and encodes again. The copy offers the same uses, in any order: move
    /// targets come out of a hash set.
    fn read_back(game: &Game) -> Game {
        let json = serde_json::to_string(game).unwrap();
        let back: Game = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
        let (offered, read) = (game.uses(), back.uses());
        assert_eq!(read.len(), offered.len());
        assert!(offered.iter().all(|u| read.contains(u)));
        back
    }

    #[test]
    fn a_game_reads_back_the_same_at_every_step_of_play() {
        let (mut saw_explorer, mut saw_enemy) = (false, false);
        for seed in 0..200 {
            let mut rng = Lcg(seed);
            let mut game = Game::new(&mut rng);
            for _ in 0..80 {
                game = read_back(&game);
                let uses = game.uses();
                match &game.phase {
                    Phase::ExplorerActivation { .. } if !uses.is_empty() => {
                        saw_explorer = true;
                        let chosen = *rng.choose(&uses).unwrap();
                        assert!(game.use_ability(chosen, &mut rng).is_ok());
                    }
                    Phase::ExplorerActivation {
                        dice, selected_die, ..
                    } => {
                        let next = (0..dice.len())
                            .filter(|&i| !dice[i].spent)
                            .find(|&i| selected_die.is_none_or(|s| i > s));
                        match next {
                            Some(i) => game.select_die(i),
                            None => game.end_activation(&mut rng),
                        }
                    }
                    Phase::EnemyActivation { .. } => {
                        saw_enemy = true;
                        game.update(1.0, &mut rng);
                    }
                    Phase::Victory | Phase::Defeat => break,
                }
            }
        }
        assert!(saw_explorer && saw_enemy);
    }

    #[test]
    fn every_character_travels_as_its_label() {
        for character in ROSTER.deal(64, &mut Lcg(0)) {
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
        let json = serde_json::to_string(&Game::new(&mut Lcg(5))).unwrap();
        assert!(serde_json::from_str::<Game>(&json[..json.len() / 2]).is_err());
        assert!(serde_json::from_str::<Game>("{}").is_err());
        let unknown = json.replacen(r#""Character":""#, r#""Character":"Z"#, 1);
        assert!(serde_json::from_str::<Game>(&unknown).is_err());
    }
}
