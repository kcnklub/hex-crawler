//! Tests that play whole encounters from many seeds and check, after every step, what must hold in
//! any encounter. They find rule bugs nobody has written a test for yet: a unit that never acts, a
//! full hex, a crash, or a table that changes on its way to a joiner.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::board::Terrain;
use crate::encounter::{
    DieRef, Encounter, Health, MAX_DESTINY_PER_TURN, Phase, Side, UnitId, fits_together, stats,
};
use crate::rng::Rng;
use crate::rng::doubles::Lcg;
use crate::roster::Party;
use crate::stats::Ending;

/// How the explorers play.
#[derive(Clone, Copy)]
enum Explorers {
    /// Each spends every die it can on a random use.
    ActAtRandom,
    /// Each ends its turn at once, so only the enemies change anything.
    Pass,
}

/// An encounter still going after this many rounds is stuck.
const MAX_ROUNDS: u32 = 100;
/// Reading a table back is slow, so only this many steps of each encounter do it.
const STEPS_READ_BACK: usize = 80;

fn step(encounter: &mut Encounter, explorers: Explorers, rng: &mut Lcg) {
    let Phase::ExplorerActivation {
        dice,
        selected_die,
        destiny_spent,
        ..
    } = &encounter.phase
    else {
        return encounter.update(1.0, rng);
    };
    if let Explorers::Pass = explorers {
        return encounter.end_activation(rng);
    }
    if let Some(&chosen) = rng.choose(&encounter.uses()) {
        let used = encounter.use_ability(chosen, rng);
        assert!(used.is_ok(), "an offered use was refused: {chosen:?}");
        return;
    }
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
        None => encounter.end_activation(rng),
    }
}

fn check_board(encounter: &Encounter) {
    let ids: BTreeSet<UnitId> = encounter.units.iter().map(|u| u.id).collect();
    assert_eq!(ids.len(), encounter.units.len(), "two units share an id");
    for u in &encounter.units {
        let terrain = encounter.board.terrain(u.pos);
        assert_eq!(
            terrain,
            Some(Terrain::Open),
            "{} is off the floor",
            u.label()
        );
        let taken = match u.health {
            Health::Enemy(wounds) => wounds,
            Health::Explorer(w) => w.taken(),
        };
        let max = stats(u.kind).max_wounds();
        assert!(taken <= max, "{} has {taken} of {max} wounds", u.label());
    }
    for (hex, units) in encounter.stacks() {
        assert!(fits_together(&units), "too many units on {hex:?}");
    }
    let left = |side| (encounter.units.iter()).any(|u| stats(u.kind).side() == side);
    match &encounter.phase {
        Phase::Over(finished) => {
            let ending = match left(Side::Explorers) {
                true => Ending::Victory,
                false => Ending::Defeat,
            };
            assert_eq!(finished.outcome, ending);
            assert!(!(left(Side::Explorers) && left(Side::Enemies)));
        }
        // The last blow shows for a moment before the encounter ends.
        Phase::EnemyActivation { acted: true, .. } => {}
        phase => assert!(
            left(Side::Explorers) && left(Side::Enemies),
            "one side is gone but the encounter goes on: {phase:?}"
        ),
    }
}

/// `encounter` as a joiner gets it.
pub fn read_back(encounter: &Encounter) -> Encounter {
    let json = serde_json::to_string(encounter).unwrap();
    let back: Encounter = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&back).unwrap(), json);
    let (offered, read) = (encounter.uses(), back.uses());
    assert_eq!(read.len(), offered.len());
    assert!(offered.iter().all(|u| read.contains(u)));
    back
}

/// Plays the encounter from `seed` to its end, calling `each` before every step.
fn play(seed: u64, explorers: Explorers, mut each: impl FnMut(usize, &mut Encounter)) -> Encounter {
    let mut rng = Lcg(seed);
    let mut encounter = Encounter::new(Party::Random, &mut rng);
    for n in 0.. {
        check_board(&encounter);
        if let Phase::Over(_) = encounter.phase {
            break;
        }
        assert!(
            encounter.round.number <= MAX_ROUNDS,
            "seed {seed} is still going after {MAX_ROUNDS} rounds: somebody never acts"
        );
        each(n, &mut encounter);
        step(&mut encounter, explorers, &mut rng);
    }
    encounter
}

fn play_seeds(seeds: std::ops::Range<u64>) {
    for seed in seeds {
        play(seed, Explorers::ActAtRandom, |n, encounter| {
            if n < STEPS_READ_BACK {
                *encounter = read_back(encounter);
            }
        });
        let passed = play(seed, Explorers::Pass, |_, _| {});
        let Phase::Over(finished) = &passed.phase else {
            unreachable!("play stops at the end")
        };
        assert_eq!(finished.outcome, Ending::Defeat, "seed {seed}");
    }
}

/// One test for each run of seeds, so they run side by side.
macro_rules! play_seeds {
    ($($name:ident: $seeds:expr),+ $(,)?) => {
        $(#[test]
        fn $name() {
            play_seeds($seeds);
        })+
    };
}

play_seeds! {
    encounters_play_to_their_end_0: 0..25,
    encounters_play_to_their_end_1: 25..50,
    encounters_play_to_their_end_2: 50..75,
    encounters_play_to_their_end_3: 75..100,
    encounters_play_to_their_end_4: 100..125,
    encounters_play_to_their_end_5: 125..150,
    encounters_play_to_their_end_6: 150..175,
    encounters_play_to_their_end_7: 175..200,
}

/// Adds every path in `value` with the type found there, such as `units[].pos.q: number`.
fn add_shape(path: &str, value: &Value, shape: &mut BTreeSet<String>) {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(items) => {
            for item in items {
                add_shape(&format!("{path}[]"), item, shape);
            }
            return;
        }
        Value::Object(fields) => {
            for (name, field) in fields {
                // These maps have a unit, an ability or an action as the key. A new one of those
                // is not a new shape.
                let by_name = [".units", ".abilities", ".actions", ".seats"];
                let name = match by_name.iter().any(|map| path.ends_with(map)) {
                    true => "*",
                    false => name,
                };
                add_shape(&format!("{path}.{name}"), field, shape);
            }
            return;
        }
    };
    shape.insert(format!("{path}: {kind}"));
}

/// A host and a joiner with the same version must be able to read each other's tables, and
/// `session.rs` compares only the version.
#[test]
fn a_change_to_what_a_table_sends_raises_the_version() {
    const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/table_shape.txt");
    let mut shape = BTreeSet::new();
    for seed in 0..12 {
        for explorers in [Explorers::ActAtRandom, Explorers::Pass] {
            let mut add = |encounter: &Encounter| {
                add_shape("", &serde_json::to_value(encounter).unwrap(), &mut shape)
            };
            let end = play(seed, explorers, |n, encounter| {
                if n % 10 == 0 {
                    add(encounter);
                }
            });
            add(&end);
        }
    }
    let mut table = crate::table::Table::new("Host".to_string());
    table.deal_new_encounter(Party::Random, &mut Lcg(0));
    let mut table = serde_json::to_value(&table).unwrap();
    table["deal"]["encounter"] = Value::Null;
    add_shape("table", &table, &mut shape);

    let version = format!("version {}", env!("CARGO_PKG_VERSION"));
    let now: Vec<String> = [version].into_iter().chain(shape).collect();
    let saved: Vec<&str> = include_str!("table_shape.txt").lines().collect();
    let gone = saved.iter().filter(|line| !now.iter().any(|n| n == *line));
    let new = now.iter().filter(|line| !saved.contains(&line.as_str()));
    let changed: Vec<String> = (gone.map(|line| format!("- {line}")))
        .chain(new.map(|line| format!("+ {line}")))
        .collect();
    let changed = changed.join("\n");
    assert!(
        changed.is_empty() || now[0] != saved[0],
        "a table is sent differently now, so older builds cannot read it. Raise `version` in \
         Cargo.toml, then run this test with UPDATE_TABLE_SHAPE=1.\n{changed}"
    );
    if std::env::var_os("UPDATE_TABLE_SHAPE").is_some() {
        #[expect(
            clippy::disallowed_methods,
            reason = "replaces the file it is asked to replace"
        )]
        std::fs::write(FILE, now.join("\n") + "\n").unwrap();
        return;
    }
    assert!(
        changed.is_empty(),
        "the version is new, so run this test with UPDATE_TABLE_SHAPE=1 to save what a table \
         looks like in it.\n{changed}"
    );
}
