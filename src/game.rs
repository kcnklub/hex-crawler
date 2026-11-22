use std::collections::{BTreeSet, HashSet};

use crate::hex::{Board, Deployment, Hex};
use crate::map;
use crate::rng::Rng;

pub type UnitId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Explorer,
    Drone,
}

pub struct Stats {
    pub name: &'static str,
    pub max_hp: i32,
    pub move_hexes: u32,
}

pub fn stats(kind: Kind) -> Stats {
    match kind {
        Kind::Explorer => Stats {
            name: "Explorer",
            max_hp: 4,
            move_hexes: 3,
        },
        Kind::Drone => Stats {
            name: "Spindle Drone",
            max_hp: 3,
            move_hexes: 2,
        },
    }
}

pub const EXPLORERS: usize = 4;
pub const DRONES: usize = 4;
pub const DICE_PER_ACTIVATION: usize = 4;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionError {
    NotExplorerTurn,
    NoDieSelected,
    /// The die index is past this activation's dice.
    NoSuchDie,
    DieSpent,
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

    pub fn with_units(board: Board, units: Vec<Unit>, rng: &mut impl Rng) -> Game {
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

    pub fn unit_at(&self, hex: Hex) -> Option<&Unit> {
        self.units.iter().find(|u| u.pos == hex)
    }

    pub fn active_unit(&self) -> Option<UnitId> {
        match self.phase {
            Phase::ExplorerActivation { unit, .. } | Phase::EnemyActivation { unit, .. } => {
                Some(unit)
            }
            Phase::Victory | Phase::Defeat => None,
        }
    }

    fn occupied_except(&self, id: UnitId) -> HashSet<Hex> {
        self.units
            .iter()
            .filter(|u| u.id != id)
            .map(|u| u.pos)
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

    fn selection(&self) -> Result<usize, ActionError> {
        match self.phase {
            Phase::ExplorerActivation { selected_die, .. } => selected_die.ok_or(ActionError::NoDieSelected),
            _ => Err(ActionError::NotExplorerTurn),
        }
    }

    /// The active explorer and die `die`, when that die can pay for `action`.
    fn payable(&self, die: usize, action: Action) -> Result<(UnitId, Die), ActionError> {
        let Phase::ExplorerActivation { unit, dice, .. } = &self.phase else {
            return Err(ActionError::NotExplorerTurn);
        };
        let d = *dice.get(die).ok_or(ActionError::NoSuchDie)?;
        if d.spent {
            return Err(ActionError::DieSpent);
        }
        if !action.can_pay(d.value) {
            return Err(ActionError::DieCannotPay);
        }
        Ok((*unit, d))
    }

    /// Hexes the active explorer could move to by spending die `die`. Empty outside an explorer
    /// activation, or when that die is missing or spent.
    pub fn move_targets_with(&self, die: usize) -> BTreeSet<Hex> {
        let Ok((id, _)) = self.payable(die, Action::Move) else {
            return BTreeSet::new();
        };
        let unit = self.unit(id).unwrap();
        self.board.reachable(
            unit.pos,
            stats(unit.kind).move_hexes,
            &self.occupied_except(id),
        )
    }

    /// Drones the active explorer could attack by spending die `die`, in unit order.
    pub fn attack_targets_with(&self, die: usize) -> Vec<UnitId> {
        let Ok((id, _)) = self.payable(die, Action::Attack) else {
            return Vec::new();
        };
        let pos = self.unit(id).unwrap().pos;
        self.units
            .iter()
            .filter(|u| u.kind == Kind::Drone && u.pos.distance(pos) == 1)
            .map(|u| u.id)
            .collect()
    }

    /// Hexes the active explorer can move to with the selected die.
    pub fn move_targets(&self) -> BTreeSet<Hex> {
        self.selection().map(|i| self.move_targets_with(i)).unwrap_or_default()
    }

    /// Drones the active explorer can attack with the selected die.
    pub fn attack_targets(&self) -> Vec<UnitId> {
        self.selection().map(|i| self.attack_targets_with(i)).unwrap_or_default()
    }

    /// Spends die `die`, ending the selection if it was the selected one.
    fn spend(&mut self, die: usize) {
        if let Phase::ExplorerActivation { dice, selected_die, .. } = &mut self.phase {
            dice[die].spent = true;
            if *selected_die == Some(die) {
                *selected_die = None;
            }
        }
    }

    pub fn try_move(&mut self, dest: Hex) -> Result<(), ActionError> {
        self.try_move_with(self.selection()?, dest)
    }

    pub fn try_attack(&mut self, target: UnitId) -> Result<(), ActionError> {
        self.try_attack_with(self.selection()?, target)
    }

    pub fn try_move_with(&mut self, die: usize, dest: Hex) -> Result<(), ActionError> {
        let (id, _) = self.payable(die, Action::Move)?;
        if !self.move_targets_with(die).contains(&dest) {
            return Err(ActionError::OutOfReach);
        }
        self.spend(die);
        let unit = self.units.iter_mut().find(|u| u.id == id).unwrap();
        unit.pos = dest;
        Ok(())
    }

    pub fn try_attack_with(&mut self, die: usize, target: UnitId) -> Result<(), ActionError> {
        let (id, d) = self.payable(die, Action::Attack)?;
        if !self.attack_targets_with(die).contains(&target) {
            return Err(ActionError::NotAnAdjacentEnemy);
        }
        self.spend(die);
        let damage = if d.value == 6 { 2 } else { 1 };
        let attacker = self.unit(id).unwrap().label();
        self.say(format!(
            "{attacker} strikes with a {} for {damage}",
            d.value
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
                let blocked = self.occupied_except(id);
                let dest = self.board.step_toward(
                    drone.pos,
                    target,
                    stats(drone.kind).move_hexes,
                    &blocked,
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
    fn per_die_queries_answer_for_any_unspent_die_without_selecting_it() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(1)),
            ],
            [2, 3, 4, 5],
        );
        assert_eq!(game.move_targets_with(0), BTreeSet::new(), "the drone blocks the corridor");
        assert_eq!(game.attack_targets_with(0), Vec::<UnitId>::new(), "a 2 cannot pay an attack");
        assert_eq!(game.attack_targets_with(1), vec![2]);
        assert_eq!(game.attack_targets_with(4), Vec::<UnitId>::new(), "no fifth die");
        assert_eq!(game.attack_targets(), Vec::<UnitId>::new(), "nothing selected");
        game.select_die(1);
        assert_eq!(game.attack_targets(), game.attack_targets_with(1));
        game.try_attack(2).unwrap();
        assert_eq!(game.attack_targets_with(1), Vec::<UnitId>::new(), "a spent die pays nothing");
        assert_eq!(game.attack_targets_with(2), vec![2]);
    }

    #[test]
    fn per_die_actions_spend_the_named_die_without_a_selection() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(2)),
            ],
            [1, 2, 3, 4],
        );
        assert_eq!(game.try_move_with(1, h(1)), Ok(()));
        assert_eq!(game.unit(1).unwrap().pos, h(1));
        assert_eq!(game.try_attack_with(3, 2), Ok(()));
        assert_eq!(game.unit(2).unwrap().hp, 2);
        let Phase::ExplorerActivation { dice, selected_die, .. } = &game.phase else {
            panic!("not an explorer activation")
        };
        let spent: Vec<bool> = dice.iter().map(|d| d.spent).collect();
        assert_eq!(spent, [false, true, false, true]);
        assert_eq!(*selected_die, None);
    }

    #[test]
    fn per_die_actions_reject_a_missing_or_spent_die_and_cost_nothing() {
        let mut game = explorer_turn(
            vec![
                Unit::new(1, Kind::Explorer, h(0)),
                Unit::new(2, Kind::Drone, h(1)),
            ],
            [3, 4, 5, 5],
        );
        game.try_attack_with(0, 2).unwrap();
        assert_eq!(game.try_attack_with(0, 2), Err(ActionError::DieSpent));
        assert_eq!(game.try_move_with(0, h(0)), Err(ActionError::DieSpent));
        assert_eq!(game.try_attack_with(4, 2), Err(ActionError::NoSuchDie));
        assert_eq!(game.try_move_with(4, h(0)), Err(ActionError::NoSuchDie));
        assert_eq!(game.unit(2).unwrap().hp, 2);
        assert_eq!(spent_count(&game), 1);
    }

    #[test]
    fn per_die_actions_wait_for_an_explorer_turn() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(3, Kind::Drone, h(1)),
        ];
        let mut game = Game::with_units(line_board(12), units, &mut Script(vec![]));
        game.begin_activation(3, &mut Script(vec![]));
        assert_eq!(game.try_attack_with(0, 3), Err(ActionError::NotExplorerTurn));
        assert_eq!(game.try_move(h(2)), Err(ActionError::NotExplorerTurn));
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
}
