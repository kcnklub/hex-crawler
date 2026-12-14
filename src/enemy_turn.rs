//! One enemy's turn: it rolls the d20, reads the column of its card for where it stands, and
//! does the action it rolled. Actions are named lists of steps. The rulebook actions any card
//! may use live here; an action only one card uses lives in that card's file.

use std::cmp::Reverse;

use crate::board::Footing;
use crate::enemy::{Card, Column};
use crate::game::{Game, Side, UnitId, stats};
use crate::hex::Hex;
use crate::rng::Rng;

/// A named thing an enemy does on its turn, as its card's behaviour table names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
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
    /// Heals the enemy by `hp`, logged as "<enemy> <verb>".
    Heal {
        hp: i32,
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
    /// Below its card's max hp.
    Wounded,
}

pub const HOLD: Action = Action {
    name: "Hold",
    steps: &[],
};

pub const SNEAK: Action = Action {
    name: "Sneak",
    steps: &[Step::Sneak],
};

pub const ADVANCE: Action = Action {
    name: "Advance",
    steps: &[Step::MoveToward("advances"), Step::Attack(Pick::Closest)],
};

/// Moves, then attacks if it is now next to an explorer, or else moves again.
pub const CHARGE: Action = Action {
    name: "Charge",
    steps: &[
        Step::MoveToward("charges"),
        Step::If {
            when: Condition::Engaged,
            then: &[Step::Attack(Pick::Closest)],
            otherwise: &[Step::MoveToward("charges")],
        },
    ],
};

/// Moves, then makes a Charge.
pub const RUSH: Action = Action {
    name: "Rush",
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
    steps: &[Step::FallBack],
};

/// Two attacks at the closest explorer, picked again for the second in case the first died.
pub const ONSLAUGHT: Action = Action {
    name: "Onslaught",
    steps: &[Step::Attack(Pick::Closest), Step::Attack(Pick::Closest)],
};

/// The enemy `id` takes its turn: it rolls the d20 and does what its card says.
pub fn act(game: &mut Game, id: UnitId, rng: &mut impl Rng) {
    let card = card(game, id);
    let enemy = game.unit(id).unwrap();
    let (label, pos) = (enemy.label(), enemy.pos);
    let roll = rng.d20();
    let column = column(game, card, pos);
    let action = card.behaviour(column, roll);
    game.say(format!(
        "{label} rolls {roll} ({}): {}",
        column.name(),
        action.name
    ));
    perform(game, id, action.steps, false, rng);
}

fn perform(game: &mut Game, id: UnitId, steps: &[Step], reroll_misses: bool, rng: &mut impl Rng) {
    for &step in steps {
        match step {
            Step::MoveToward(verb) => move_toward(game, id, verb),
            Step::Sneak => sneak(game, id),
            Step::FallBack => fall_back(game, id, reroll_misses, rng),
            Step::Attack(pick) => attack(game, id, pick, reroll_misses, rng),
            Step::Heal { hp, verb } => {
                game.change_hp(id, hp);
                let label = game.unit(id).unwrap().label();
                game.say(format!("{label} {verb}"));
            }
            Step::RaiseThreat => game.raise_threat(),
            Step::Do {
                action,
                reroll_misses: reroll,
            } => perform(game, id, action.steps, reroll_misses || reroll, rng),
            Step::If {
                when,
                then,
                otherwise,
            } => {
                let steps = if holds(game, id, when) {
                    then
                } else {
                    otherwise
                };
                perform(game, id, steps, reroll_misses, rng);
            }
        }
    }
}

fn holds(game: &Game, id: UnitId, condition: Condition) -> bool {
    match condition {
        Condition::Engaged => in_situation(game, Column::Engaged, game.unit(id).unwrap().pos),
        Condition::ThreatAtMax => game.threat.is_max(),
        Condition::Wounded => game.unit(id).unwrap().hp < card(game, id).max_hp,
    }
}

fn card(game: &Game, id: UnitId) -> &'static Card {
    stats(game.unit(id).expect("a living enemy").kind)
        .card()
        .expect("an enemy")
}

fn explorer_hexes(game: &Game) -> Vec<Hex> {
    game.units
        .iter()
        .filter(|u| stats(u.kind).side() == Side::Explorers)
        .map(|u| u.pos)
        .collect()
}

fn seen_by_an_explorer(game: &Game, hex: Hex) -> bool {
    explorer_hexes(game)
        .into_iter()
        .any(|e| game.board.has_line_of_sight(e, hex))
}

/// In cover from `foe` when an edge of the enemy's own hex is cover and the hex across it is
/// nearer the foe.
fn in_cover_from(game: &Game, pos: Hex, foe: Hex) -> bool {
    pos.neighbors()
        .into_iter()
        .any(|n| game.board.cover_between(pos, n) && n.distance(foe) < pos.distance(foe))
}

/// Whether `column`'s situation holds for an enemy on `pos`.
fn in_situation(game: &Game, column: Column, pos: Hex) -> bool {
    let visible: Vec<Hex> = explorer_hexes(game)
        .into_iter()
        .filter(|&e| game.board.has_line_of_sight(pos, e))
        .collect();
    let closest = visible.iter().map(|e| e.distance(pos)).min();
    match column {
        Column::Hidden => visible.is_empty(),
        Column::Engaged => closest == Some(1),
        Column::InCover => visible.iter().all(|&e| in_cover_from(game, pos, e)),
        Column::Close => matches!(closest, Some(2 | 3)),
        Column::Other => true,
    }
}

/// The first of the card's columns whose situation holds.
fn column(game: &Game, card: &Card, pos: Hex) -> Column {
    card.columns
        .iter()
        .map(|&(c, _)| c)
        .find(|&c| in_situation(game, c, pos))
        .expect("a card's last column is Other")
}

fn move_toward(game: &mut Game, id: UnitId, verb: &str) {
    let pos = game.unit(id).unwrap().pos;
    let dest = game.board.step_toward(
        pos,
        &explorer_hexes(game),
        card(game, id).max_move_distance,
        &game.traffic(id),
    );
    game.move_unit(id, dest, verb);
}

fn sneak(game: &mut Game, id: UnitId) {
    let pos = game.unit(id).unwrap().pos;
    let max_distance = card(game, id).max_move_distance;
    let traffic = game.traffic(id);
    let mut unseen_route = traffic.clone();
    unseen_route.extend(
        game.board
            .reachable(pos, max_distance, &traffic)
            .into_iter()
            .filter(|&h| seen_by_an_explorer(game, h))
            .map(|h| (h, Footing::Wall)),
    );
    let dest = game.board.step_toward_by(
        pos,
        &explorer_hexes(game),
        max_distance,
        &traffic,
        &unseen_route,
    );
    game.move_unit(id, dest, "sneaks");
}

fn fall_back(game: &mut Game, id: UnitId, reroll_misses: bool, rng: &mut impl Rng) {
    let pos = game.unit(id).unwrap().pos;
    let explorers = explorer_hexes(game);
    let farthest_unseen = game
        .board
        .reachable(pos, 2 * card(game, id).max_move_distance, &game.traffic(id))
        .into_iter()
        .filter(|&h| !seen_by_an_explorer(game, h))
        .max_by_key(|&h| {
            let nearest = explorers.iter().map(|&e| e.distance(h)).min();
            (nearest, Reverse(h))
        });
    match farthest_unseen {
        Some(dest) => game.move_unit(id, dest, "falls back"),
        None => attack(game, id, Pick::Closest, reroll_misses, rng),
    }
}

/// One attack of the card's `rolls_per_attack` rolls, each at a freshly picked explorer in
/// reach and sight. It stops early once none is left.
fn attack(game: &mut Game, id: UnitId, pick: Pick, reroll_misses: bool, rng: &mut impl Rng) {
    for _ in 0..card(game, id).rolls_per_attack {
        if !roll_at(game, id, pick, reroll_misses, rng) {
            return;
        }
    }
}

/// One roll of the card's weapon at the closest or furthest explorer in reach and sight. Ties
/// go to the lowest id. False when no explorer is in reach and sight.
fn roll_at(
    game: &mut Game,
    id: UnitId,
    pick: Pick,
    reroll_misses: bool,
    rng: &mut impl Rng,
) -> bool {
    let weapon = card(game, id).weapon.attack(game.threat);
    let pos = game.unit(id).unwrap().pos;
    let in_reach = game
        .attack_targets(id, weapon)
        .into_iter()
        .map(|t| (game.unit(t).unwrap().pos.distance(pos), t));
    let target = if pick == Pick::Furthest {
        in_reach.max_by_key(|&(d, t)| (d, Reverse(t)))
    } else {
        in_reach.min()
    };
    let Some((distance, victim)) = target else {
        return false;
    };
    let dice = weapon.table.dice_at(distance).expect("a target in reach");
    let label = game.unit(id).unwrap().label();
    game.strike(&label, victim, weapon, dice, reroll_misses, rng);
    true
}
