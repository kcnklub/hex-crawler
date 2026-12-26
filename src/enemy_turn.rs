//! One enemy's turn: it rolls the d20, reads the column of its card for where it stands, and
//! does the action it rolled. Actions are named lists of steps. Actions more than one card uses
//! live here; an action only one card uses lives in that card's file.

use std::cmp::Reverse;

use crate::board::Footing;
use crate::encounter::{Encounter, LineKind, Side, UnitId, stats};
use crate::enemy::{Card, Column};
use crate::hex::Hex;
use crate::rng::Rng;
use crate::stats::Event;

/// A named thing an enemy does on its turn, as its card's behaviour table names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    /// What the steps do, in one plain sentence, for the enemy card popup.
    pub rules: &'static str,
    pub steps: &'static [Step],
}

/// One piece of an action, done in order with the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Moves up to the card's move toward the closest explorer by walking distance, logged as
    /// "<enemy> <verb>".
    MoveToward(&'static str),
    /// Moves up to the card's move closer to an explorer through hexes no explorer sees.
    Sneak,
    /// Moves up to twice the card's move to the unseen hex farthest from the explorers, or
    /// attacks the closest explorer when there is no such hex.
    FallBack,
    /// One attack of the card's weapon, at an explorer in reach and sight.
    Attack(Pick),
    /// Removes up to `wounds` wounds from the enemy, logged as "<enemy> <verb>".
    Heal {
        wounds: usize,
        verb: &'static str,
    },
    RaiseThreat,
    /// Does another action. With `reroll_misses`, every attack roll in it that misses is rolled
    /// again.
    Do {
        action: &'static Action,
        reroll_misses: bool,
    },
    If {
        when: Condition,
        then: &'static [Step],
        otherwise: &'static [Step],
    },
}

/// Which explorer an attack goes at, among those in reach and sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Closest,
    Furthest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// Next to an explorer it sees.
    Engaged,
    ThreatAtMax,
    /// Has taken at least one wound.
    Wounded,
}

pub const HOLD: Action = Action {
    name: "Hold",
    rules: "Stays where it is and does nothing.",
    steps: &[],
};

pub const SNEAK: Action = Action {
    name: "Sneak",
    rules: "Moves up to its move closer to an explorer, only through hexes no explorer can see.",
    steps: &[Step::Sneak],
};

pub const ADVANCE: Action = Action {
    name: "Advance",
    rules: "Moves up to its move toward the closest explorer, then attacks the closest explorer in reach and sight.",
    steps: &[Step::MoveToward("advances"), Step::Attack(Pick::Closest)],
};

pub const CHARGE: Action = Action {
    name: "Charge",
    rules: "Moves up to its move toward the closest explorer, then attacks the closest explorer if it is now next to one it sees, or else moves up to its move again.",
    steps: &[
        Step::MoveToward("charges"),
        Step::If {
            when: Condition::Engaged,
            then: &[Step::Attack(Pick::Closest)],
            otherwise: &[Step::MoveToward("charges")],
        },
    ],
};

pub const RUSH: Action = Action {
    name: "Rush",
    rules: "Moves up to its move toward the closest explorer, then makes a Charge.",
    steps: &[
        Step::MoveToward("rushes"),
        Step::Do {
            action: &CHARGE,
            reroll_misses: false,
        },
    ],
};

pub const FALL_BACK: Action = Action {
    name: "Fall back",
    rules: "Moves up to twice its move to the hex no explorer sees that is farthest from the explorers, or attacks the closest explorer in reach and sight when there is no such hex.",
    steps: &[Step::FallBack],
};

pub const ONSLAUGHT: Action = Action {
    name: "Onslaught",
    rules: "Attacks the closest explorer in reach and sight twice, picking the closest again for the second attack.",
    steps: &[Step::Attack(Pick::Closest), Step::Attack(Pick::Closest)],
};

/// The enemy `id` takes its turn: it rolls the d20 and does what its card says.
pub fn act(encounter: &mut Encounter, id: UnitId, rng: &mut impl Rng) {
    let card = card(encounter, id);
    let enemy = encounter.unit(id).unwrap();
    let (label, pos) = (enemy.label(), enemy.pos);
    let roll = rng.d20();
    let column = column(encounter, card, pos);
    let action = card.behaviour(column, roll);
    encounter.events.push(Event::EnemyAction {
        unit: encounter.who(id),
        roll,
        action: action.name.to_string(),
    });
    encounter.say_as(
        LineKind::Activation,
        format!("{label} rolls {roll} ({}): {}", column.name(), action.name),
    );
    perform(encounter, id, action.steps, false, rng);
}

fn perform(
    encounter: &mut Encounter,
    id: UnitId,
    steps: &[Step],
    reroll_misses: bool,
    rng: &mut impl Rng,
) {
    for &step in steps {
        match step {
            Step::MoveToward(verb) => move_toward(encounter, id, verb),
            Step::Sneak => sneak(encounter, id),
            Step::FallBack => fall_back(encounter, id, reroll_misses, rng),
            Step::Attack(pick) => attack(encounter, id, pick, reroll_misses, rng),
            Step::Heal { wounds, verb } => {
                encounter.heal_enemy(id, wounds);
                let label = encounter.unit(id).unwrap().label();
                encounter.say(format!("{label} {verb}"));
            }
            Step::RaiseThreat => encounter.raise_threat(),
            Step::Do {
                action,
                reroll_misses: reroll,
            } => perform(encounter, id, action.steps, reroll_misses || reroll, rng),
            Step::If {
                when,
                then,
                otherwise,
            } => {
                let steps = if holds(encounter, id, when) {
                    then
                } else {
                    otherwise
                };
                perform(encounter, id, steps, reroll_misses, rng);
            }
        }
    }
}

fn holds(encounter: &Encounter, id: UnitId, condition: Condition) -> bool {
    match condition {
        Condition::Engaged => {
            in_situation(encounter, Column::Engaged, encounter.unit(id).unwrap().pos)
        }
        Condition::ThreatAtMax => encounter.threat.is_max(),
        Condition::Wounded => encounter.unit(id).unwrap().enemy_wounds() > Some(0),
    }
}

fn card(encounter: &Encounter, id: UnitId) -> &'static Card {
    stats(encounter.unit(id).expect("a living enemy").kind)
        .card()
        .expect("an enemy")
}

fn explorer_hexes(encounter: &Encounter) -> Vec<Hex> {
    encounter
        .units
        .iter()
        .filter(|u| stats(u.kind).side() == Side::Explorers)
        .map(|u| u.pos)
        .collect()
}

fn seen_by_an_explorer(encounter: &Encounter, hex: Hex) -> bool {
    explorer_hexes(encounter)
        .into_iter()
        .any(|e| encounter.board.has_line_of_sight(e, hex))
}

/// In cover from `foe` when an edge of the enemy's own hex is cover and the hex across it is
/// nearer the foe.
fn in_cover_from(encounter: &Encounter, pos: Hex, foe: Hex) -> bool {
    pos.neighbors()
        .into_iter()
        .any(|n| encounter.board.cover_between(pos, n) && n.distance(foe) < pos.distance(foe))
}

/// Whether `column`'s situation holds for an enemy on `pos`.
fn in_situation(encounter: &Encounter, column: Column, pos: Hex) -> bool {
    let visible: Vec<Hex> = explorer_hexes(encounter)
        .into_iter()
        .filter(|&e| encounter.board.has_line_of_sight(pos, e))
        .collect();
    let closest = visible.iter().map(|e| e.distance(pos)).min();
    match column {
        Column::Hidden => visible.is_empty(),
        Column::Engaged => closest == Some(1),
        Column::InCover => visible.iter().all(|&e| in_cover_from(encounter, pos, e)),
        Column::Close => matches!(closest, Some(2 | 3)),
        Column::Other => true,
    }
}

/// The first of the card's columns whose situation holds.
fn column(encounter: &Encounter, card: &Card, pos: Hex) -> Column {
    card.columns
        .iter()
        .map(|&(c, _)| c)
        .find(|&c| in_situation(encounter, c, pos))
        .expect("a card's last column is Other")
}

fn move_toward(encounter: &mut Encounter, id: UnitId, verb: &str) {
    let pos = encounter.unit(id).unwrap().pos;
    let dest = encounter.board.step_toward(
        pos,
        &explorer_hexes(encounter),
        card(encounter, id).max_move_distance,
        &encounter.traffic(id),
    );
    encounter.move_unit(id, dest, verb);
}

fn sneak(encounter: &mut Encounter, id: UnitId) {
    let pos = encounter.unit(id).unwrap().pos;
    let max_distance = card(encounter, id).max_move_distance;
    let traffic = encounter.traffic(id);
    let mut unseen_route = traffic.clone();
    unseen_route.extend(
        encounter
            .board
            .reachable(pos, max_distance, &traffic)
            .into_iter()
            .filter(|&h| seen_by_an_explorer(encounter, h))
            .map(|h| (h, Footing::Wall)),
    );
    let dest = encounter.board.step_toward_by(
        pos,
        &explorer_hexes(encounter),
        max_distance,
        &traffic,
        &unseen_route,
    );
    encounter.move_unit(id, dest, "sneaks");
}

fn fall_back(encounter: &mut Encounter, id: UnitId, reroll_misses: bool, rng: &mut impl Rng) {
    let pos = encounter.unit(id).unwrap().pos;
    let explorers = explorer_hexes(encounter);
    let farthest_unseen = encounter
        .board
        .reachable(
            pos,
            2 * card(encounter, id).max_move_distance,
            &encounter.traffic(id),
        )
        .into_iter()
        .filter(|&h| !seen_by_an_explorer(encounter, h))
        .max_by_key(|&h| {
            let nearest = explorers.iter().map(|&e| e.distance(h)).min();
            (nearest, Reverse(h))
        });
    match farthest_unseen {
        Some(dest) => encounter.move_unit(id, dest, "falls back"),
        None => attack(encounter, id, Pick::Closest, reroll_misses, rng),
    }
}

/// One attack of the card's `rolls_per_attack` rolls, each at a freshly picked explorer in
/// reach and sight. It stops early once none is left.
fn attack(
    encounter: &mut Encounter,
    id: UnitId,
    pick: Pick,
    reroll_misses: bool,
    rng: &mut impl Rng,
) {
    for _ in 0..card(encounter, id).rolls_per_attack {
        if !roll_at(encounter, id, pick, reroll_misses, rng) {
            return;
        }
    }
}

/// One roll of the card's weapon at the closest or furthest explorer in reach and sight. Ties
/// go to the lowest id. False when no explorer is in reach and sight.
fn roll_at(
    encounter: &mut Encounter,
    id: UnitId,
    pick: Pick,
    reroll_misses: bool,
    rng: &mut impl Rng,
) -> bool {
    let weapon = card(encounter, id).weapon.attack(encounter.threat);
    let pos = encounter.unit(id).unwrap().pos;
    let in_reach = encounter
        .attack_targets(id, weapon)
        .into_iter()
        .map(|t| (encounter.unit(t).unwrap().pos.distance(pos), t));
    let target = if pick == Pick::Furthest {
        in_reach.max_by_key(|&(d, t)| (d, Reverse(t)))
    } else {
        in_reach.min()
    };
    let Some((distance, victim)) = target else {
        return false;
    };
    let dice = weapon.table.dice_at(distance).expect("a target in reach");
    encounter.strike(id, victim, weapon, dice, reroll_misses, rng);
    true
}

/// What card tests share: boards, scripted dice, and one enemy turn.
#[cfg(test)]
pub(crate) mod testing {
    use crate::board::{Board, Cell, Terrain};
    use crate::encounter::{Encounter, Health, Kind, Unit, UnitId, Wounds, stats};
    use crate::hex::Hex;
    use crate::rng::doubles::Script;

    /// A straight corridor of open hexes from q = 0.
    pub fn line_board(len: i32) -> Board {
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

    pub fn h(q: i32) -> Hex {
        Hex::new(q, 0)
    }

    /// Two corridors joined at q = 6. The void between them blocks sight.
    pub fn hook_board() -> Board {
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

    /// The scripted draw that rolls `face` on the d20.
    pub fn d20(face: u32) -> u32 {
        face - 1
    }

    /// The scripted draw that rolls `face` on an attack die of any size.
    pub fn d6(face: u32) -> u32 {
        face - 1
    }

    /// The scripted draw that rolls `face` on an explorer's d8 defence die; 1 fails.
    pub fn defence(face: u32) -> u32 {
        face - 1
    }

    pub fn table(board: Board, units: Vec<Unit>) -> Encounter {
        Encounter::with_units(board, units, &mut Script(vec![]))
    }

    /// The enemy `id` takes its turn on exactly these draws.
    pub fn acts(encounter: &mut Encounter, id: UnitId, draws: Vec<u32>) {
        let mut rng = Script(draws);
        super::act(encounter, id, &mut rng);
        assert!(rng.0.is_empty(), "left over draws {:?}", rng.0);
    }

    /// An explorer with 1 normal wound, or an enemy one wound from destroyed.
    pub fn wounded(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        let unit = Unit::new(id, kind, pos);
        match unit.health {
            Health::Explorer(_) => hurt(id, kind, pos, (1, 0)),
            Health::Enemy(_) => Unit {
                health: Health::Enemy(stats(kind).max_wounds() - 1),
                ..unit
            },
        }
    }

    /// An explorer who has taken these (normal, grievous) wounds.
    pub fn hurt(id: UnitId, kind: Kind, pos: Hex, (normal, grievous): (usize, usize)) -> Unit {
        Unit {
            health: Health::Explorer(Wounds { normal, grievous }),
            ..Unit::new(id, kind, pos)
        }
    }

    /// An explorer who has taken as many normal wounds as they have action dice.
    pub fn out_of_wounds(id: UnitId, kind: Kind, pos: Hex) -> Unit {
        hurt(id, kind, pos, (stats(kind).max_wounds(), 0))
    }

    /// How many wounds the enemy has taken.
    pub fn enemy_wounds(encounter: &Encounter, id: UnitId) -> usize {
        encounter
            .unit(id)
            .unwrap()
            .enemy_wounds()
            .expect("an enemy")
    }

    /// The explorer's (normal, grievous) wounds.
    pub fn wounds(encounter: &Encounter, id: UnitId) -> (usize, usize) {
        let w = encounter.unit(id).unwrap().wounds().expect("an explorer");
        (w.normal, w.grievous)
    }

    pub fn logged(encounter: &Encounter, line: &str) -> bool {
        encounter.log.iter().any(|l| l == line)
    }

    pub fn count_logged(encounter: &Encounter, line: &str) -> usize {
        encounter.log.iter().filter(|l| *l == line).count()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use crate::board::{Board, Traffic};
    use crate::drone;
    use crate::encounter::{Kind, Unit};
    use crate::hex::{Edge, Hex};

    #[test]
    fn advance_steps_toward_the_nearest_explorer_and_shoots_it() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(11)),
            Unit::new(3, Kind::DRONE, h(6)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 3, vec![d20(16), d6(5), defence(1)]);
        assert_eq!(encounter.unit(3).unwrap().pos, h(8));
        assert!(logged(
            &encounter,
            "Spindle Drone 3 rolls 16 (Other): Advance"
        ));
        assert_eq!(
            (wounds(&encounter, 1), wounds(&encounter, 2)),
            ((0, 0), (1, 0))
        );
    }

    #[test]
    fn advance_walks_around_to_an_explorer_it_can_reach() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::Explorer, Hex::new(1, 0)),
            Unit::new(3, Kind::DRONE, Hex::new(0, -2)),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 3, vec![d20(13)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 3 rolls 13 (Hidden): Advance"
        ));
        assert_eq!(encounter.unit(3).unwrap().pos, Hex::new(2, -2));
    }

    #[test]
    fn a_hidden_drone_holds_on_a_low_roll() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::DRONE, Hex::new(0, -2)),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(3)]);
        assert!(logged(&encounter, "Spindle Drone 2 rolls 3 (Hidden): Hold"));
        assert_eq!(encounter.unit(2).unwrap().pos, Hex::new(0, -2));
    }

    #[test]
    fn a_sneaking_drone_gets_closer_without_being_seen() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(4, -2);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::DRONE, start),
        ];
        let mut encounter = table(hook_board(), units);
        let open_step = encounter.board.step_toward(
            start,
            &[explorer],
            drone::CARD.max_move_distance,
            &Traffic::default(),
        );
        assert!(
            encounter.board.has_line_of_sight(explorer, open_step),
            "the test needs the open path to end in sight"
        );
        acts(&mut encounter, 2, vec![d20(4)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 rolls 4 (Hidden): Sneak"
        ));
        let end = encounter.unit(2).unwrap().pos;
        let walk = encounter
            .board
            .walk_distances(&[explorer], u32::MAX, &Traffic::default());
        assert!(walk[&end] < walk[&start], "{end:?} is no closer");
        assert!(
            !encounter.board.has_line_of_sight(explorer, end),
            "{end:?} is seen"
        );
    }

    #[test]
    fn an_engaged_drone_falls_back_out_of_sight_when_it_can() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(6, 0)),
            Unit::new(2, Kind::DRONE, Hex::new(6, -1)),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(6)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 rolls 6 (Engaged): Fall back"
        ));
        let end = encounter.unit(2).unwrap().pos;
        assert!(
            !encounter.board.has_line_of_sight(Hex::new(6, 0), end),
            "{end:?}"
        );
        assert!(Hex::new(6, -1).distance(end) <= 2 * drone::CARD.max_move_distance);
        assert_eq!(wounds(&encounter, 1), (0, 0));
    }

    #[test]
    fn an_engaged_drone_with_nowhere_to_hide_shoots_instead() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(1), d6(6), defence(1)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 rolls 1 (Engaged): Fall back"
        ));
        assert!(logged(
            &encounter,
            "Spindle Drone 2 crits Explorer 1 (rolled 6)"
        ));
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert_eq!(wounds(&encounter, 1), (0, 1));
    }

    #[test]
    fn a_drone_behind_cover_from_every_explorer_reads_the_in_cover_column() {
        let board = Board::new(line_board(12).cells(), [Edge::between(h(5), h(4))]);
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(5)),
        ];
        let mut encounter = table(board, units);
        acts(&mut encounter, 2, vec![d20(1), d6(1)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 rolls 1 (In cover): Aim"
        ));
    }

    #[test]
    fn onslaught_shoots_the_closest_explorer_twice_without_moving() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(3)),
            Unit::new(3, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            3,
            vec![d20(10), d6(5), defence(1), d6(6), defence(1)],
        );
        assert!(logged(
            &encounter,
            "Spindle Drone 3 rolls 10 (Engaged): Onslaught"
        ));
        assert_eq!(encounter.unit(3).unwrap().pos, h(1));
        assert_eq!(
            (wounds(&encounter, 1), wounds(&encounter, 2)),
            ((1, 1), (0, 0))
        );
    }

    #[test]
    fn advancing_drone_joins_a_friend_on_its_way_and_shoots() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(2)),
            Unit::new(3, Kind::DRONE, h(4)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 3, vec![d20(16), d6(6), defence(1)]);
        assert_eq!(encounter.unit(3).unwrap().pos, h(2));
        assert_eq!(encounter.stacks()[&h(2)].len(), 2);
        assert_eq!(wounds(&encounter, 1), (0, 1));
    }
}
