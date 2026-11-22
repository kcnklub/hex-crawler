//! What must hold after every step. Reads only the game's public API: the audit checks the
//! contract any caller can observe, not the implementation. `check` holds the rules of one state,
//! `check_step` the rules that relate a state to the next.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::game::{ActionError, DICE_PER_ACTIVATION, Game, Kind, Phase, UnitId, stats};
use crate::hex::{Hex, Terrain};

use super::policy::Decision;

/// Declares `Violation` together with `name()` and `ALL_NAMES`, so the three cannot drift apart.
macro_rules! violations {
    ($($(#[$doc:meta])* $name:ident $({ $($f:ident : $t:ty),* $(,)? })?),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum Violation { $($(#[$doc])* $name $({ $($f: $t),* })?),* }

        impl Violation {
            /// Stable identifier: the report clusters failures by it.
            pub fn name(&self) -> &'static str {
                match self { $(Violation::$name { .. } => stringify!($name)),* }
            }

            pub const ALL_NAMES: &'static [&'static str] = &[$(stringify!($name)),*];
        }
    };
}

violations! {
    DuplicateId { id: UnitId },
    Stacked { a: UnitId, b: UnitId, at: Hex },
    /// Off the board or on a blocked hex.
    OffFloor { unit: UnitId, at: Hex },
    /// hp <= 0 but still in `units` (damage must remove it).
    Lingering { unit: UnitId, hp: i32 },
    OverMax { unit: UnitId, hp: i32 },
    /// Victory iff no drones, Defeat iff no explorers, and a live phase needs both sides.
    WrongPhase { phase: &'static str, explorers: usize, drones: usize },
    /// A living unit missing from this round's order, or a duplicate in it.
    BadRound { round: u32 },
    /// The active unit is missing, of the wrong kind, or not `round.order[round.index]`.
    WrongActor { unit: UnitId },
    /// Dice count != DICE_PER_ACTIVATION or a face outside 1..=6.
    BadDice { dice: Vec<u8> },
    /// `selected_die` points past the dice or at a spent die, or is set between harness steps.
    BadSelection { index: usize },
    /// The legal list offered it, the game refused it: the queries and the mutators disagree.
    AdvertisedRejected { decision: Decision, error: ActionError },
    /// The game accepted a decision its queries did not offer.
    UnadvertisedAccepted { decision: Decision },
    RejectedChangedState,
    UnitAppeared { unit: UnitId },
    /// No rule heals.
    HpRose { unit: UnitId, before: i32, after: i32 },
    /// Only the actor of a move or of a drone step may change position.
    WrongUnitMoved { unit: UnitId },
    MovedTooFar { unit: UnitId, steps: u32, allowed: u32 },
    /// An attack may cost only its target 1 or 2 hp, a drone step only one explorer 1 hp, and
    /// anything else costs nobody.
    UnexpectedDamage { unit: UnitId, amount: i32 },
    /// An accepted step left (terminal, round, index, spent dice) unchanged or lower.
    NoProgress,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hex = |h: &Hex| format!("({},{})", h.q, h.r);
        match self {
            Violation::DuplicateId { id } => write!(f, "two units have id {id}"),
            Violation::Stacked { a, b, at } => write!(f, "units {a} and {b} share {}", hex(at)),
            Violation::OffFloor { unit, at } => write!(f, "unit {unit} stands off the floor at {}", hex(at)),
            Violation::Lingering { unit, hp } => write!(f, "unit {unit} has {hp} hp but is still on the board"),
            Violation::OverMax { unit, hp } => write!(f, "unit {unit} has {hp} hp, above its maximum"),
            Violation::WrongPhase { phase, explorers, drones } => {
                write!(f, "phase {phase} with {explorers} explorers and {drones} drones")
            }
            Violation::BadRound { round } => write!(f, "round {round}'s order does not hold every living unit once"),
            Violation::WrongActor { unit } => write!(f, "active unit {unit} is missing, the wrong kind, or not next in order"),
            Violation::BadDice { dice } => write!(f, "bad dice {dice:?}"),
            Violation::BadSelection { index } => write!(f, "die {index} is selected"),
            Violation::AdvertisedRejected { decision, error } => write!(f, "legal {decision} rejected: {error:?}"),
            Violation::UnadvertisedAccepted { decision } => write!(f, "{decision} accepted but not offered"),
            Violation::RejectedChangedState => write!(f, "a rejected decision changed the game"),
            Violation::UnitAppeared { unit } => write!(f, "unit {unit} appeared"),
            Violation::HpRose { unit, before, after } => write!(f, "unit {unit} hp rose from {before} to {after}"),
            Violation::WrongUnitMoved { unit } => write!(f, "unit {unit} moved out of turn"),
            Violation::MovedTooFar { unit, steps, allowed } => {
                write!(f, "unit {unit} moved {steps} hexes, allowed {allowed}")
            }
            Violation::UnexpectedDamage { unit, amount } => write!(f, "unit {unit} lost {amount} hp unexpectedly"),
            Violation::NoProgress => write!(f, "a step did not advance the game"),
        }
    }
}

/// Every single-state invariant, first failure wins, in declaration order.
pub fn check(game: &Game) -> Result<(), Violation> {
    let mut ids = BTreeSet::new();
    let mut spots: BTreeMap<Hex, UnitId> = BTreeMap::new();
    for u in &game.units {
        if !ids.insert(u.id) {
            return Err(Violation::DuplicateId { id: u.id });
        }
        if let Some(a) = spots.insert(u.pos, u.id) {
            return Err(Violation::Stacked { a, b: u.id, at: u.pos });
        }
        if game.board.terrain(u.pos) != Some(Terrain::Open) {
            return Err(Violation::OffFloor { unit: u.id, at: u.pos });
        }
        if u.hp <= 0 {
            return Err(Violation::Lingering { unit: u.id, hp: u.hp });
        }
        if u.hp > stats(u.kind).max_hp {
            return Err(Violation::OverMax { unit: u.id, hp: u.hp });
        }
    }

    let count = |k: Kind| game.units.iter().filter(|u| u.kind == k).count();
    let (explorers, drones) = (count(Kind::Explorer), count(Kind::Drone));
    let (phase, consistent, actor) = match &game.phase {
        Phase::ExplorerActivation { unit, .. } => ("explorer activation", explorers > 0 && drones > 0, Some((*unit, Kind::Explorer))),
        Phase::EnemyActivation { unit, .. } => ("enemy activation", explorers > 0 && drones > 0, Some((*unit, Kind::Drone))),
        Phase::Victory => ("victory", drones == 0, None),
        Phase::Defeat => ("defeat", explorers == 0, None),
    };
    if !consistent {
        return Err(Violation::WrongPhase { phase, explorers, drones });
    }

    let order = &game.round.order;
    let distinct: BTreeSet<UnitId> = order.iter().copied().collect();
    if distinct.len() != order.len() || !ids.is_subset(&distinct) {
        return Err(Violation::BadRound { round: game.round.number });
    }

    if let Some((unit, kind)) = actor {
        let is_kind = game.unit(unit).is_some_and(|u| u.kind == kind);
        if !is_kind || order.get(game.round.index) != Some(&unit) {
            return Err(Violation::WrongActor { unit });
        }
    }

    if let Phase::ExplorerActivation { dice, selected_die, .. } = &game.phase {
        if dice.len() != DICE_PER_ACTIVATION || dice.iter().any(|d| !(1..=6).contains(&d.value)) {
            return Err(Violation::BadDice { dice: dice.iter().map(|d| d.value).collect() });
        }
        if let Some(i) = *selected_die
            && dice.get(i).is_none_or(|d| d.spent)
        {
            return Err(Violation::BadSelection { index: i });
        }
    }
    Ok(())
}

/// One unit of play: an explorer decision or a drone's whole activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Explorer {
        unit: UnitId,
        decision: Decision,
        /// Whether the harness's legal list offered `decision`.
        advertised: bool,
        result: Result<(), ActionError>,
    },
    Drone {
        unit: UnitId,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct SnapUnit {
    id: UnitId,
    kind: Kind,
    pos: Hex,
    hp: i32,
}

/// Everything `check_step` compares: eight units, the round and the phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    units: Vec<SnapUnit>,
    round: u32,
    order: Vec<UnitId>,
    index: usize,
    phase: Phase,
}

impl Snapshot {
    pub fn of(game: &Game) -> Snapshot {
        Snapshot {
            units: game.units.iter().map(|u| SnapUnit { id: u.id, kind: u.kind, pos: u.pos, hp: u.hp }).collect(),
            round: game.round.number,
            order: game.round.order.clone(),
            index: game.round.index,
            phase: game.phase.clone(),
        }
    }

    fn unit(&self, id: UnitId) -> Option<&SnapUnit> {
        self.units.iter().find(|u| u.id == id)
    }

    /// Strictly increases on every accepted step.
    fn progress(&self) -> (bool, u32, usize, usize) {
        let spent = match &self.phase {
            Phase::ExplorerActivation { dice, .. } => dice.iter().filter(|d| d.spent).count(),
            _ => 0,
        };
        (matches!(self.phase, Phase::Victory | Phase::Defeat), self.round, self.index, spent)
    }
}

/// The rules that relate the state before a step to the state after it.
pub fn check_step(before: &Snapshot, step: &Step, after: &Snapshot) -> Result<(), Violation> {
    if let Step::Explorer { decision, advertised, result, .. } = *step {
        match result {
            Err(_) if before != after => return Err(Violation::RejectedChangedState),
            Err(error) if advertised => return Err(Violation::AdvertisedRejected { decision, error }),
            Err(_) => return Ok(()),
            Ok(()) if !advertised => return Err(Violation::UnadvertisedAccepted { decision }),
            Ok(()) => {}
        }
    }

    for u in &after.units {
        let was = before.unit(u.id).ok_or(Violation::UnitAppeared { unit: u.id })?;
        if u.hp > was.hp {
            return Err(Violation::HpRose { unit: u.id, before: was.hp, after: u.hp });
        }
    }

    let mover = match *step {
        Step::Explorer { unit, decision: Decision::Move { .. }, .. } | Step::Drone { unit } => Some(unit),
        Step::Explorer { .. } => None,
    };
    let mut hurt = 0;
    for was in &before.units {
        let now = after.unit(was.id);
        let amount = was.hp - now.map_or(0, |u| u.hp);
        if amount != 0 {
            hurt += 1;
            let allowed = match *step {
                Step::Explorer { decision: Decision::Attack { target, .. }, .. } => was.id == target && (1..=2).contains(&amount),
                Step::Drone { .. } => was.kind == Kind::Explorer && amount == 1,
                Step::Explorer { .. } => false,
            };
            if !allowed || hurt > 1 {
                return Err(Violation::UnexpectedDamage { unit: was.id, amount });
            }
        }
        if let Some(now) = now
            && now.pos != was.pos
        {
            if mover != Some(was.id) {
                return Err(Violation::WrongUnitMoved { unit: was.id });
            }
            let (steps, allowed) = (was.pos.distance(now.pos), stats(was.kind).move_hexes);
            if steps > allowed {
                return Err(Violation::MovedTooFar { unit: was.id, steps, allowed });
            }
        }
    }

    if let Phase::ExplorerActivation { selected_die: Some(index), .. } = after.phase {
        return Err(Violation::BadSelection { index });
    }
    if after.progress() <= before.progress() {
        return Err(Violation::NoProgress);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Pcg;

    /// The first seeded game whose opening activation is an explorer's.
    fn fresh() -> Game {
        (0..)
            .map(|s| Game::new(&mut Pcg::seeded(s)))
            .find(|g| matches!(g.phase, Phase::ExplorerActivation { .. }))
            .unwrap()
    }

    fn active(g: &Game) -> UnitId {
        g.active_unit().unwrap()
    }

    fn dice(g: &mut Game) -> &mut Vec<crate::game::Die> {
        match &mut g.phase {
            Phase::ExplorerActivation { dice, .. } => dice,
            _ => unreachable!("fresh() opens on an explorer"),
        }
    }

    fn select(g: &mut Game, index: usize) {
        if let Phase::ExplorerActivation { selected_die, .. } = &mut g.phase {
            *selected_die = Some(index);
        }
    }

    type Corruption = (&'static str, fn(&mut Game));

    const CORRUPTIONS: &[Corruption] = &[
        ("DuplicateId", |g| g.units[3].id = g.units[0].id),
        ("Stacked", |g| g.units[1].pos = g.units[0].pos),
        ("OffFloor", |g| g.units[0].pos = Hex::new(9_999, 9_999)),
        ("OffFloor", |g| {
            g.units[0].pos = g.board.cells().find(|(_, c)| c.terrain == Terrain::Blocked).expect("maps have walls").0;
        }),
        ("Lingering", |g| g.units[0].hp = 0),
        ("OverMax", |g| g.units[0].hp = 99),
        ("WrongPhase", |g| g.phase = Phase::Victory),
        ("WrongPhase", |g| g.units.retain(|u| u.kind == Kind::Explorer)),
        ("BadRound", |g| g.round.order.clear()),
        ("BadRound", |g| g.round.order.push(g.round.order[0])),
        ("WrongActor", |g| {
            let id = active(g);
            g.units.retain(|u| u.id != id);
        }),
        ("WrongActor", |g| g.round.index += 1),
        ("BadDice", |g| dice(g)[0].value = 7),
        ("BadDice", |g| {
            dice(g).pop();
        }),
        ("BadSelection", |g| select(g, 9)),
        ("BadSelection", |g| {
            dice(g)[2].spent = true;
            select(g, 2);
        }),
    ];

    #[test]
    fn check_catches_each_corruption_under_its_own_name() {
        assert_eq!(check(&fresh()), Ok(()));
        for (name, corrupt) in CORRUPTIONS {
            let mut g = fresh();
            corrupt(&mut g);
            let err = check(&g).expect_err(name);
            assert_eq!(err.name(), *name, "{err}");
        }
    }

    /// One (name, before, step, after) per step rule, each after state one tweak away from a
    /// clean step.
    fn step_cases() -> Vec<(&'static str, Snapshot, Step, Snapshot)> {
        let g = fresh();
        let actor = active(&g);
        let before = Snapshot::of(&g);
        let decision = Decision::Move { die: 0, to: Hex::new(0, 0) };
        let moved = Step::Explorer { unit: actor, decision, advertised: true, result: Ok(()) };
        let rejected = |advertised| Step::Explorer { unit: actor, decision, advertised, result: Err(ActionError::OutOfReach) };
        let me = g.units.iter().position(|u| u.id == actor).unwrap();
        let other = g.units.iter().position(|u| u.id != actor).unwrap();
        let after = |tweak: &dyn Fn(&mut Snapshot)| {
            let mut s = before.clone();
            tweak(&mut s);
            s
        };
        let spend = |s: &mut Snapshot| {
            if let Phase::ExplorerActivation { dice, .. } = &mut s.phase {
                dice[0].spent = true;
            }
        };
        vec![
            ("AdvertisedRejected", before.clone(), rejected(true), before.clone()),
            ("UnadvertisedAccepted", before.clone(), Step::Explorer { unit: actor, decision, advertised: false, result: Ok(()) }, after(&spend)),
            ("RejectedChangedState", before.clone(), rejected(false), after(&|s| s.index += 1)),
            ("UnitAppeared", before.clone(), moved, after(&|s| s.units.push(SnapUnit { id: 99, kind: Kind::Drone, pos: Hex::new(0, 0), hp: 1 }))),
            ("HpRose", before.clone(), moved, after(&|s| s.units[me].hp += 1)),
            ("UnexpectedDamage", before.clone(), moved, after(&|s| s.units[other].hp -= 1)),
            ("WrongUnitMoved", before.clone(), moved, after(&|s| s.units[other].pos = Hex::new(500, 500))),
            ("MovedTooFar", before.clone(), moved, after(&|s| s.units[me].pos = Hex::new(500, 500))),
            ("BadSelection", before.clone(), moved, after(&|s| {
                spend(s);
                if let Phase::ExplorerActivation { selected_die, .. } = &mut s.phase {
                    *selected_die = Some(1);
                }
            })),
            ("NoProgress", before.clone(), moved, before.clone()),
        ]
    }

    #[test]
    fn check_step_catches_each_step_rule_under_its_own_name() {
        for (name, before, step, after) in step_cases() {
            let err = check_step(&before, &step, &after).expect_err(name);
            assert_eq!(err.name(), name, "{err}");
        }
    }

    #[test]
    fn every_violation_has_a_corruption_or_a_step_case() {
        let covered: BTreeSet<&str> = CORRUPTIONS.iter().map(|(n, _)| *n).chain(step_cases().into_iter().map(|c| c.0)).collect();
        let all: BTreeSet<&str> = Violation::ALL_NAMES.iter().copied().collect();
        assert_eq!(covered, all, "a violation was added without a corruption or a step case");
    }

    #[test]
    fn real_play_passes_every_check() {
        for seed in 0..20 {
            let mut rng = Pcg::seeded(seed);
            let mut game = Game::new(&mut rng);
            assert_eq!(check(&game), Ok(()), "seed {seed} opening");
            for _ in 0..300 {
                let before = Snapshot::of(&game);
                let step = match game.phase {
                    Phase::Victory | Phase::Defeat => break,
                    Phase::EnemyActivation { unit, .. } => {
                        game.update(f32::INFINITY, &mut rng);
                        Step::Drone { unit }
                    }
                    Phase::ExplorerActivation { unit, .. } => {
                        let (decision, result) = match game.move_targets_with(0).last().copied() {
                            Some(to) => {
                                game.select_die(0);
                                (Decision::Move { die: 0, to }, game.try_move(to))
                            }
                            None => {
                                game.end_activation(&mut rng);
                                (Decision::End, Ok(()))
                            }
                        };
                        Step::Explorer { unit, decision, advertised: true, result }
                    }
                };
                assert_eq!(check(&game), Ok(()), "seed {seed} after {step:?}");
                assert_eq!(check_step(&before, &step, &Snapshot::of(&game)), Ok(()), "seed {seed} {step:?}");
            }
        }
    }
}
