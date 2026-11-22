use std::collections::{BTreeMap, HashSet};

use crate::hex::{Board, Deployment, Footing, Hex, Traffic};
use crate::map;
use crate::rng::Rng;

pub type UnitId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Explorer,
    Drone,
}

/// How much of a hex a unit takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    #[cfg_attr(not(test), expect(dead_code, reason = "no Large kind yet; tests cover it"))]
    Large,
}

/// A hex is six shares, so "a medium and a small fit, two smalls and a medium do not" is exact
/// integer arithmetic.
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

/// Whether units of these sizes fit in one hex together. The only capacity rule.
pub fn fits(sizes: impl IntoIterator<Item = Size>) -> bool {
    sizes.into_iter().map(Size::shares).sum::<u8>() <= HEX_SHARES
}

/// Units of different sides are hostile and never share a hex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Explorers,
    Enemies,
}

pub struct Stats {
    pub name: &'static str,
    pub max_hp: i32,
    pub move_hexes: u32,
    pub size: Size,
    pub side: Side,
}

pub fn stats(kind: Kind) -> Stats {
    match kind {
        Kind::Explorer => Stats {
            name: "Explorer",
            max_hp: 4,
            move_hexes: 3,
            size: Size::Medium,
            side: Side::Explorers,
        },
        Kind::Drone => Stats {
            name: "Spindle Drone",
            max_hp: 3,
            move_hexes: 2,
            size: Size::Small,
            side: Side::Enemies,
        },
    }
}

/// How a mover of `size` and `side` may treat a hex already holding `others`. The single
/// statement of the sharing rule.
fn footing(size: Size, side: Side, others: &[&Unit]) -> Footing {
    let others_stats = || others.iter().map(|u| stats(u.kind));
    if others_stats().any(|s| s.side != side) {
        Footing::Wall
    } else if fits(others_stats().map(|s| s.size).chain([size])) {
        Footing::Free
    } else {
        Footing::PassOnly
    }
}

const EXPLORERS: usize = 4;
const DRONES: usize = 4;
const DICE_PER_ACTIVATION: usize = 4;
const DRONE_TO_HIT: u8 = 4;
const ENEMY_DELAY: f32 = 0.7;

/// Dead units are removed from `Game::units`; nothing else holds a `Unit`.
#[derive(Clone, Debug)]
pub struct Unit {
    pub id: UnitId,
    pub kind: Kind,
    pub pos: Hex,
    pub hp: i32,
}

impl Unit {
    pub fn new(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        Unit {
            id,
            kind,
            pos,
            hp: stats(kind).max_hp,
        }
    }

    pub fn label(&self) -> String {
        format!("{} {}", stats(self.kind).name, self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Die {
    pub value: u8,
    pub spent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Move,
    Attack,
}

impl Action {
    pub fn can_pay(self, die_value: u8) -> bool {
        match self {
            Action::Move => true,
            Action::Attack => die_value >= 3,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActionError {
    NotExplorerTurn,
    NoDieSelected,
    DieCannotPay,
    OutOfReach,
    NotAnAdjacentEnemy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    ExplorerActivation {
        unit: UnitId,
        dice: Vec<Die>,
        selected_die: Option<usize>,
    },
    EnemyActivation {
        unit: UnitId,
        timer: f32,
    },
    Victory,
    Defeat,
}

pub struct Round {
    pub number: u32,
    pub order: Vec<UnitId>,
    pub index: usize,
}

pub struct Game {
    pub board: Board,
    pub units: Vec<Unit>,
    pub round: Round,
    pub phase: Phase,
    pub log: Vec<String>,
}

impl Game {
    pub fn new(rng: &mut impl Rng) -> Game {
        let board = map::generate(rng);
        let Deployment { explorers, drones } = board.deployment(EXPLORERS, DRONES);
        let units = explorers
            .into_iter()
            .map(|h| (Kind::Explorer, h))
            .chain(drones.into_iter().map(|h| (Kind::Drone, h)))
            .enumerate()
            .map(|(i, (kind, h))| Unit::new(i as UnitId + 1, kind, h))
            .collect();
        Game::with_units(board, units, rng)
    }

    /// Panics unless every unit stands where the sharing rule lets it stand.
    pub fn with_units(board: Board, units: Vec<Unit>, rng: &mut impl Rng) -> Game {
        for u in &units {
            let others: Vec<&Unit> = units.iter().filter(|o| o.pos == u.pos && o.id != u.id).collect();
            let s = stats(u.kind);
            assert_eq!(footing(s.size, s.side, &others), Footing::Free, "{} cannot stand on {:?}", u.label(), u.pos);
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
        };
        game.start_round(rng);
        game
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    /// Units grouped by hex, each group in id order.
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

    pub fn active_unit(&self) -> Option<UnitId> {
        match self.phase {
            Phase::ExplorerActivation { unit, .. } | Phase::EnemyActivation { unit, .. } => {
                Some(unit)
            }
            Phase::Victory | Phase::Defeat => None,
        }
    }

    /// What every occupied hex means for `mover`'s walk.
    fn traffic(&self, mover: UnitId) -> Traffic {
        let s = stats(self.unit(mover).expect("a living mover").kind);
        self.stacks()
            .into_iter()
            .map(|(h, mut stack)| {
                stack.retain(|u| u.id != mover);
                (h, footing(s.size, s.side, &stack))
            })
            .filter(|&(_, f)| f != Footing::Free)
            .collect()
    }

    fn say(&mut self, line: String) {
        self.log.push(line);
    }

    fn start_round(&mut self, rng: &mut impl Rng) {
        let mut order: Vec<UnitId> = self.units.iter().map(|u| u.id).collect();
        rng.shuffle(&mut order);
        self.round = Round {
            number: self.round.number + 1,
            order,
            index: 0,
        };
        let n = self.round.number;
        self.say(format!("-- Round {n} --"));
        self.begin_current(rng);
    }

    /// Activates the unit at `round.index`, skipping any that died earlier this round.
    fn begin_current(&mut self, rng: &mut impl Rng) {
        while let Some(&id) = self.round.order.get(self.round.index) {
            if self.unit(id).is_some() {
                self.begin_activation(id, rng);
                return;
            }
            self.round.index += 1;
        }
        self.start_round(rng);
    }

    fn begin_activation(&mut self, id: UnitId, rng: &mut impl Rng) {
        let kind = self.unit(id).expect("activating a living unit").kind;
        self.phase = match kind {
            Kind::Explorer => {
                let dice: Vec<Die> = (0..DICE_PER_ACTIVATION)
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
            Kind::Drone => Phase::EnemyActivation {
                unit: id,
                timer: ENEMY_DELAY,
            },
        };
    }

    fn advance(&mut self, rng: &mut impl Rng) {
        if !self.units.iter().any(|u| u.kind == Kind::Drone) {
            self.phase = Phase::Victory;
            self.say("All drones destroyed. Victory!".into());
            return;
        }
        if !self.units.iter().any(|u| u.kind == Kind::Explorer) {
            self.phase = Phase::Defeat;
            self.say("All explorers have fallen. Defeat.".into());
            return;
        }
        self.round.index += 1;
        self.begin_current(rng);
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

    fn selected(&self) -> Option<(UnitId, Die)> {
        match &self.phase {
            Phase::ExplorerActivation {
                unit,
                dice,
                selected_die: Some(i),
            } => Some((*unit, dice[*i])),
            _ => None,
        }
    }

    /// Hexes the active explorer can move to with the selected die.
    pub fn move_targets(&self) -> HashSet<Hex> {
        let Some((id, die)) = self.selected() else {
            return HashSet::new();
        };
        let unit = self.unit(id).unwrap();
        if !Action::Move.can_pay(die.value) {
            return HashSet::new();
        }
        self.board.reachable(
            unit.pos,
            stats(unit.kind).move_hexes,
            &self.traffic(id),
        )
    }

    /// Drones the active explorer can attack with the selected die.
    pub fn attack_targets(&self) -> Vec<UnitId> {
        let Some((id, die)) = self.selected() else {
            return Vec::new();
        };
        if !Action::Attack.can_pay(die.value) {
            return Vec::new();
        }
        let pos = self.unit(id).unwrap().pos;
        self.units
            .iter()
            .filter(|u| u.kind == Kind::Drone && u.pos.distance(pos) == 1)
            .map(|u| u.id)
            .collect()
    }

    fn check_selected(&self, action: Action) -> Result<(UnitId, Die), ActionError> {
        if !matches!(self.phase, Phase::ExplorerActivation { .. }) {
            return Err(ActionError::NotExplorerTurn);
        }
        let (id, die) = self.selected().ok_or(ActionError::NoDieSelected)?;
        if !action.can_pay(die.value) {
            return Err(ActionError::DieCannotPay);
        }
        Ok((id, die))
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

    pub fn try_move(&mut self, dest: Hex) -> Result<(), ActionError> {
        let (id, _) = self.check_selected(Action::Move)?;
        if !self.move_targets().contains(&dest) {
            return Err(ActionError::OutOfReach);
        }
        self.spend_selected();
        let unit = self.units.iter_mut().find(|u| u.id == id).unwrap();
        unit.pos = dest;
        Ok(())
    }

    pub fn try_attack(&mut self, target: UnitId) -> Result<(), ActionError> {
        let (id, die) = self.check_selected(Action::Attack)?;
        if !self.attack_targets().contains(&target) {
            return Err(ActionError::NotAnAdjacentEnemy);
        }
        self.spend_selected();
        let damage = if die.value == 6 { 2 } else { 1 };
        let attacker = self.unit(id).unwrap().label();
        self.say(format!(
            "{attacker} strikes with a {} for {damage}",
            die.value
        ));
        self.damage(target, damage);
        if !self.units.iter().any(|u| u.kind == Kind::Drone) {
            self.phase = Phase::Victory;
            self.say("All drones destroyed. Victory!".into());
        }
        Ok(())
    }

    fn damage(&mut self, target: UnitId, amount: i32) {
        let Some(unit) = self.units.iter_mut().find(|u| u.id == target) else {
            return;
        };
        unit.hp -= amount;
        if unit.hp <= 0 {
            let label = unit.label();
            self.units.retain(|u| u.id != target);
            self.say(format!("{label} is destroyed"));
        }
    }

    pub fn end_activation(&mut self, rng: &mut impl Rng) {
        if matches!(self.phase, Phase::ExplorerActivation { .. }) {
            self.advance(rng);
        }
    }

    /// Ticks the enemy delay; the drone acts once its timer runs out.
    pub fn update(&mut self, dt: f32, rng: &mut impl Rng) {
        if let Phase::EnemyActivation { unit, timer } = &mut self.phase {
            *timer -= dt;
            if *timer <= 0.0 {
                let id = *unit;
                self.drone_act(id, rng);
                self.advance(rng);
            }
        }
    }

    fn adjacent_explorer(&self, pos: Hex) -> Option<UnitId> {
        self.units
            .iter()
            .find(|u| u.kind == Kind::Explorer && u.pos.distance(pos) == 1)
            .map(|u| u.id)
    }

    fn drone_act(&mut self, id: UnitId, rng: &mut impl Rng) {
        let drone = self.unit(id).unwrap().clone();
        if self.adjacent_explorer(drone.pos).is_none() {
            let nearest = self
                .units
                .iter()
                .filter(|u| u.kind == Kind::Explorer)
                .min_by_key(|u| (u.pos.distance(drone.pos), u.id))
                .map(|u| u.pos);
            if let Some(target) = nearest {
                let dest = self.board.step_toward(
                    drone.pos,
                    target,
                    stats(drone.kind).move_hexes,
                    &self.traffic(id),
                );
                if dest != drone.pos {
                    self.units.iter_mut().find(|u| u.id == id).unwrap().pos = dest;
                    self.say(format!("{} advances", drone.label()));
                }
            }
        }
        let pos = self.unit(id).unwrap().pos;
        if let Some(victim) = self.adjacent_explorer(pos) {
            let roll = rng.d6();
            let victim_label = self.unit(victim).unwrap().label();
            if roll >= DRONE_TO_HIT {
                self.say(format!(
                    "{} zaps {victim_label} (rolled {roll})",
                    drone.label()
                ));
                self.damage(victim, 1);
            } else {
                self.say(format!(
                    "{} misses {victim_label} (rolled {roll})",
                    drone.label()
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex::{Cell, Terrain};
    use crate::rng::doubles::{Lcg, Script};

    fn line_board(len: i32) -> Board {
        Board::new((0..len).map(|q| (h(q), Cell { terrain: Terrain::Open, piece: 0 })), [])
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

    fn spent_count(game: &Game) -> usize {
        match &game.phase {
            Phase::ExplorerActivation { dice, .. } => dice.iter().filter(|d| d.spent).count(),
            _ => panic!("not an explorer activation"),
        }
    }

    #[test]
    fn new_game_places_four_explorers_and_four_drones_on_distinct_floor() {
        let games = (0..5).map(|s| Game::new(&mut Lcg(s))).chain([Game::new(&mut Script(vec![]))]);
        for game in games {
            let count = |k| game.units.iter().filter(|u| u.kind == k).count();
            assert_eq!((count(Kind::Explorer), count(Kind::Drone)), (4, 4));
            let spots: HashSet<Hex> = game.units.iter().map(|u| u.pos).collect();
            assert_eq!(spots.len(), 8);
            assert!(spots.iter().all(|&p| game.board.terrain(p) == Some(Terrain::Open)));
        }
    }

    #[test]
    fn activation_rolls_four_dice() {
        let game = explorer_turn(vec![Unit::new(1, Kind::Explorer, h(0))], [1, 3, 5, 6]);
        let Phase::ExplorerActivation { dice, .. } = &game.phase else {
            panic!()
        };
        let values: Vec<u8> = dice.iter().map(|d| d.value).collect();
        assert_eq!(values, vec![1, 3, 5, 6]);
    }

    #[test]
    fn move_spends_exactly_one_die_and_relocates() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(game.try_move(h(3)), Ok(()));
        assert_eq!(game.unit(1).unwrap().pos, h(3));
        assert_eq!(spent_count(&game), 1);
    }

    #[test]
    fn move_beyond_range_is_rejected_and_costs_nothing() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(game.try_move(h(4)), Err(ActionError::OutOfReach));
        assert_eq!(game.unit(1).unwrap().pos, h(0));
        assert_eq!(spent_count(&game), 0);
    }

    #[test]
    fn spent_die_cannot_be_reused() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(10)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        game.try_move(h(1)).unwrap();
        game.select_die(0);
        assert_eq!(game.try_move(h(2)), Err(ActionError::NoDieSelected));
    }

    #[test]
    fn attack_rejects_die_below_three() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(1)),
            ],
            [2, 3, 4, 5],
        );
        game.select_die(0);
        assert_eq!(game.try_attack(2), Err(ActionError::DieCannotPay));
        assert_eq!(game.unit(2).unwrap().hp, 3);
    }

    #[test]
    fn attack_rejects_non_adjacent_target() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(2)),
            ],
            [3, 3, 4, 5],
        );
        game.select_die(0);
        assert_eq!(game.try_attack(2), Err(ActionError::NotAnAdjacentEnemy));
        assert_eq!(game.unit(2).unwrap().hp, 3);
    }

    #[test]
    fn attack_deals_one_or_two_on_a_six() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(1)),
            ],
            [3, 6, 1, 1],
        );
        game.select_die(0);
        game.try_attack(2).unwrap();
        assert_eq!(game.unit(2).unwrap().hp, 2);
        game.select_die(1);
        game.try_attack(2).unwrap();
        assert!(game.unit(2).is_none(), "drone destroyed");
        assert_eq!(game.phase, Phase::Victory);
    }

    #[test]
    fn initiative_contains_every_living_unit_once() {
        let units: Vec<Unit> = (1..=8)
            .map(|id| {
                Unit::new(
                    id,
                    if id <= 4 { Kind::Explorer } else { Kind::Drone },
                    h(id as i32),
                )
            })
            .collect();
        let game = Game::with_units(
            line_board(12),
            units,
            &mut Script(vec![3, 1, 4, 1, 5, 9, 2, 6]),
        );
        let mut order = game.round.order.clone();
        order.sort();
        assert_eq!(order, (1..=8).collect::<Vec<_>>());
    }

    #[test]
    fn enemy_steps_toward_nearest_explorer() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(11)),
            Unit::new(3, Kind::Drone, h(6)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(3, &mut Script(vec![]));
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![]));
        assert_eq!(game.unit(3).unwrap().pos, h(8));
    }

    #[test]
    fn adjacent_enemy_attacks_instead_of_moving() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(3, Kind::Drone, h(1)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(3, &mut Script(vec![]));
        // below(6) -> 3 means a d6 roll of 4, which hits.
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![3]));
        assert_eq!(game.unit(3).unwrap().pos, h(1));
        assert_eq!(game.unit(1).unwrap().hp, 3);
    }

    #[test]
    fn fits_table_covers_every_size() {
        use Size::{Large as L, Medium as M, Small as S};
        assert!(Size::ALL.iter().all(|&s| fits([s])), "any one unit fits an empty hex");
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
        let d = |id| Unit::new(id, Kind::Drone, h(0));
        let (e1, e2, d1, d2) = (e(1), e(2), d(3), d(4));
        assert_eq!(footing(Size::Medium, Side::Explorers, &[&d1]), Footing::Wall, "a foe walls even with room");
        assert_eq!(footing(Size::Medium, Side::Explorers, &[&e1, &e2]), Footing::PassOnly);
        assert_eq!(footing(Size::Medium, Side::Explorers, &[&e1]), Footing::Free);
        assert_eq!(footing(Size::Small, Side::Enemies, &[&d1, &d2]), Footing::Free);
        assert_eq!(footing(Size::Large, Side::Enemies, &[&d1]), Footing::PassOnly);
        assert_eq!(footing(Size::Large, Side::Enemies, &[]), Footing::Free);
    }

    #[test]
    fn explorer_may_join_one_friend() {
        let mut game = explorer_turn(
            vec![Unit::new(1, Kind::Explorer, h(0)), Unit::new(2, Kind::Explorer, h(2)), Unit::new(3, Kind::Drone, h(11))],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(game.try_move(h(2)), Ok(()));
        assert_eq!(game.stacks()[&h(2)].iter().map(|u| u.id).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn explorer_passes_a_full_friend_hex_but_cannot_stop_on_it() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Explorer, h(2)),
                Unit::new(3, Kind::Explorer, h(2)),
                Unit::new(4, Kind::Drone, h(11)),
            ],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert_eq!(game.move_targets(), HashSet::from([h(1), h(3)]));
        assert_eq!(game.try_move(h(2)), Err(ActionError::OutOfReach));
        assert_eq!((game.unit(1).unwrap().pos, spent_count(&game)), (h(0), 0));
    }

    #[test]
    fn explorers_cannot_enter_or_cross_a_drone_hex() {
        let mut game = explorer_turn(
            vec![Unit::new(1, Kind::Explorer, h(0)), Unit::new(2, Kind::Drone, h(1))],
            [1, 2, 3, 4],
        );
        game.select_die(0);
        assert!(game.move_targets().is_empty());
    }

    #[test]
    fn three_drones_stack_and_a_fourth_flows_past_the_full_hex() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Drone, h(5)),
            Unit::new(3, Kind::Drone, h(5)),
            Unit::new(4, Kind::Drone, h(5)),
            Unit::new(5, Kind::Drone, h(6)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(5, &mut Script(vec![]));
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![]));
        assert_eq!(game.unit(5).unwrap().pos, h(4));
        assert_eq!(game.stacks()[&h(5)].len(), 3);
    }

    #[test]
    fn drone_joins_a_friend_beside_its_prey_and_zaps() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Drone, h(1)),
            Unit::new(3, Kind::Drone, h(3)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(3, &mut Script(vec![]));
        game.update(ENEMY_DELAY + 0.1, &mut Script(vec![3]));
        assert_eq!(game.unit(3).unwrap().pos, h(1));
        assert_eq!(game.unit(1).unwrap().hp, 3);
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_foes_on_one_hex() {
        let units = vec![Unit::new(1, Kind::Explorer, h(0)), Unit::new(2, Kind::Drone, h(0))];
        Game::with_units(line_board(3), units, &mut Script(vec![]));
    }

    #[test]
    #[should_panic(expected = "cannot stand on")]
    fn with_units_rejects_an_overfull_hex() {
        let units = (1..=3).map(|id| Unit::new(id, Kind::Explorer, h(0))).collect();
        Game::with_units(line_board(3), units, &mut Script(vec![]));
    }
}
