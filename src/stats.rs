//! What happened in one encounter, kept for the stats file saved when it ends: the events
//! encounter.rs records as it plays, `summarize` to count them by round and in total, and `Report`,
//! the file itself. Pure; session.rs writes the file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::attack::Outcome;
use crate::encounter::{GroupId, Side, UnitId};

/// A unit as the stats name it. `name` is the explorer's character name or the enemy card's
/// name, so stats from many encounters add up by kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    pub id: UnitId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    Victory,
    Defeat,
}

/// One thing that happened in an encounter, in the order it happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// A unit on the board when the encounter starts. `group` is `None` for an explorer.
    Placed {
        unit: Who,
        side: Side,
        group: Option<GroupId>,
    },
    /// `destiny` holds the Destiny dice kept after removing every face that came up twice.
    RoundStarted {
        number: u32,
        destiny: Vec<u8>,
    },
    /// An explorer's activation with the action dice they rolled, or an enemy's turn with none.
    Activated {
        unit: Who,
        dice: Vec<u8>,
    },
    /// The d20 an enemy rolled on its turn and the action it read from its card.
    EnemyAction {
        unit: Who,
        roll: u8,
        action: String,
    },
    /// `die` is `None` for a free action. `destiny` is true when the die spent was a Destiny die.
    AbilityUsed {
        unit: Who,
        ability: String,
        die: Option<u8>,
        destiny: bool,
    },
    /// One attack roll, with the outcome that stands after any re-roll.
    Attacked {
        attacker: Who,
        victim: Who,
        outcome: Outcome,
        rerolled: bool,
        distance: u32,
    },
    /// An explorer's defence roll against an attack that landed: `attack` is what the attack
    /// rolled and `left` what stood after the defence.
    Defended {
        unit: Who,
        attack: Outcome,
        left: Outcome,
    },
    /// The struck unit's wound save negated the wound.
    WoundSaved {
        unit: Who,
    },
    /// `wounds` counts only the wounds the unit had left to take.
    Wounded {
        unit: Who,
        by: Who,
        wounds: usize,
        grievous: bool,
    },
    Healed {
        unit: Who,
        by: Who,
        wounds: usize,
    },
    /// An enemy destroyed, or an explorer removed from the board.
    Destroyed {
        unit: Who,
        by: Who,
    },
    ThreatRaised {
        level: u8,
    },
    /// A piece of one-use gear used up, and whether a Destiny die paid for it.
    GearUsed {
        unit: Who,
        gear: String,
        destiny: bool,
    },
    /// The archeotech an explorer found after a victory, and the d6 rolled for it.
    ArcheotechFound {
        unit: Who,
        roll: u8,
        worth: u32,
    },
    Ended {
        outcome: Ending,
    },
}

/// Attack rolls one kind of unit made, by the outcome that stood.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attacks {
    pub misses: u32,
    pub hits: u32,
    pub crits: u32,
    /// Misses rolled again, whatever the second roll gave.
    pub rerolls: u32,
}

/// Defence rolls one kind of unit made against attacks that landed, by what they did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Defences {
    /// The attack missed after all.
    pub blocked: u32,
    /// A crit came down to a hit.
    pub crits_turned_to_hits: u32,
    /// The attack stood as rolled.
    pub failed: u32,
}

/// Everything one kind of unit did and had done to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindTally {
    pub activations: u32,
    pub action_dice_rolled: u32,
    /// Dice spent on each ability, by ability name.
    pub abilities: BTreeMap<String, u32>,
    /// Enemy turns spent on each action, by action name.
    pub actions: BTreeMap<String, u32>,
    /// Counted as the attack rolled, before any defence roll.
    pub attacks: Attacks,
    pub defences: Defences,
    /// Normal wounds; grievous ones are counted apart.
    pub wounds_dealt: u32,
    pub grievous_wounds_dealt: u32,
    /// Normal wounds; grievous ones are counted apart.
    pub wounds_taken: u32,
    pub grievous_wounds_taken: u32,
    pub wounds_saved: u32,
    pub wounds_healed_given: u32,
    pub wounds_healed_received: u32,
    pub kills: u32,
    pub times_destroyed: u32,
    pub destiny_dice_spent: u32,
}

/// One round's counts, or the whole encounter's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub destiny_dice_rolled: u32,
    pub destiny_dice_spent: u32,
    pub threat_at_end: u8,
    /// By unit kind name.
    pub units: BTreeMap<String, KindTally>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub rounds: Vec<Tally>,
    pub total: Tally,
}

/// A finished encounter as its end screen shows it, kept in the encounter's ended phase so every
/// window at the table has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finished {
    pub outcome: Ending,
    pub party: Vec<String>,
    /// The enemy card name of each group, in group order.
    pub enemies: Vec<String>,
    pub summary: Summary,
}

/// The stats file for one finished encounter. The summary is for reading; the events are kept so
/// questions nobody has asked yet can still be answered from old files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub version: String,
    pub outcome: Ending,
    pub rounds_played: u32,
    pub party: Vec<String>,
    /// The enemy card name of each group, in group order.
    pub enemies: Vec<String>,
    pub summary: Summary,
    pub events: Vec<Event>,
}

impl KindTally {
    fn add(&mut self, other: &KindTally) {
        self.activations += other.activations;
        self.action_dice_rolled += other.action_dice_rolled;
        add_counts(&mut self.abilities, &other.abilities);
        add_counts(&mut self.actions, &other.actions);
        self.attacks.misses += other.attacks.misses;
        self.attacks.hits += other.attacks.hits;
        self.attacks.crits += other.attacks.crits;
        self.attacks.rerolls += other.attacks.rerolls;
        self.defences.blocked += other.defences.blocked;
        self.defences.crits_turned_to_hits += other.defences.crits_turned_to_hits;
        self.defences.failed += other.defences.failed;
        self.wounds_dealt += other.wounds_dealt;
        self.grievous_wounds_dealt += other.grievous_wounds_dealt;
        self.wounds_taken += other.wounds_taken;
        self.grievous_wounds_taken += other.grievous_wounds_taken;
        self.wounds_saved += other.wounds_saved;
        self.wounds_healed_given += other.wounds_healed_given;
        self.wounds_healed_received += other.wounds_healed_received;
        self.kills += other.kills;
        self.times_destroyed += other.times_destroyed;
        self.destiny_dice_spent += other.destiny_dice_spent;
    }
}

fn add_counts(into: &mut BTreeMap<String, u32>, from: &BTreeMap<String, u32>) {
    for (name, n) in from {
        *into.entry(name.clone()).or_default() += n;
    }
}

impl Tally {
    /// Adds a later stretch of play: every count sums, and the threat is the later one.
    fn add(&mut self, later: &Tally) {
        self.destiny_dice_rolled += later.destiny_dice_rolled;
        self.destiny_dice_spent += later.destiny_dice_spent;
        self.threat_at_end = later.threat_at_end;
        for (name, kind) in &later.units {
            self.units.entry(name.clone()).or_default().add(kind);
        }
    }

    fn of(&mut self, who: &Who) -> &mut KindTally {
        self.units.entry(who.name.clone()).or_default()
    }

    fn count(&mut self, event: &Event) {
        match event {
            Event::Placed { .. }
            | Event::RoundStarted { .. }
            | Event::ArcheotechFound { .. }
            | Event::Ended { .. } => {}
            Event::Activated { unit, dice } => {
                let kind = self.of(unit);
                kind.activations += 1;
                kind.action_dice_rolled += dice.len() as u32;
            }
            Event::EnemyAction { unit, action, .. } => {
                *self.of(unit).actions.entry(action.clone()).or_default() += 1;
            }
            Event::AbilityUsed {
                unit,
                ability,
                destiny,
                ..
            } => {
                let kind = self.of(unit);
                *kind.abilities.entry(ability.clone()).or_default() += 1;
                kind.destiny_dice_spent += u32::from(*destiny);
                self.destiny_dice_spent += u32::from(*destiny);
            }
            Event::GearUsed { unit, destiny, .. } => {
                self.of(unit).destiny_dice_spent += u32::from(*destiny);
                self.destiny_dice_spent += u32::from(*destiny);
            }
            Event::Attacked {
                attacker,
                outcome,
                rerolled,
                ..
            } => {
                let attacks = &mut self.of(attacker).attacks;
                match outcome {
                    Outcome::Miss => attacks.misses += 1,
                    Outcome::Hit => attacks.hits += 1,
                    Outcome::Crit => attacks.crits += 1,
                }
                attacks.rerolls += u32::from(*rerolled);
            }
            Event::Defended { unit, attack, left } => {
                let defences = &mut self.of(unit).defences;
                match (attack, left) {
                    (_, Outcome::Miss) => defences.blocked += 1,
                    (Outcome::Crit, Outcome::Hit) => defences.crits_turned_to_hits += 1,
                    _ => defences.failed += 1,
                }
            }
            Event::WoundSaved { unit } => self.of(unit).wounds_saved += 1,
            Event::Wounded {
                unit,
                by,
                wounds,
                grievous,
            } => {
                let n = *wounds as u32;
                if *grievous {
                    self.of(by).grievous_wounds_dealt += n;
                    self.of(unit).grievous_wounds_taken += n;
                } else {
                    self.of(by).wounds_dealt += n;
                    self.of(unit).wounds_taken += n;
                }
            }
            Event::Healed { unit, by, wounds } => {
                self.of(by).wounds_healed_given += *wounds as u32;
                self.of(unit).wounds_healed_received += *wounds as u32;
            }
            Event::Destroyed { unit, by } => {
                self.of(by).kills += 1;
                self.of(unit).times_destroyed += 1;
            }
            Event::ThreatRaised { level } => self.threat_at_end = *level,
        }
    }
}

/// Counts the events round by round. Events before the first round starts count in no round.
pub fn summarize(events: &[Event]) -> Summary {
    let mut rounds: Vec<Tally> = Vec::new();
    for event in events {
        if let Event::RoundStarted { destiny, .. } = event {
            let threat = rounds.last().map_or(0, |r| r.threat_at_end);
            rounds.push(Tally {
                destiny_dice_rolled: destiny.len() as u32,
                threat_at_end: threat,
                ..Tally::default()
            });
        }
        if let Some(round) = rounds.last_mut() {
            round.count(event);
        }
    }
    let mut total = Tally::default();
    for round in &rounds {
        total.add(round);
    }
    Summary { rounds, total }
}

impl Finished {
    pub fn new(outcome: Ending, events: &[Event]) -> Finished {
        let party = events
            .iter()
            .filter_map(|e| match e {
                Event::Placed {
                    unit,
                    side: Side::Explorers,
                    ..
                } => Some(unit.name.clone()),
                _ => None,
            })
            .collect();
        let mut groups: BTreeMap<GroupId, String> = BTreeMap::new();
        for event in events {
            if let Event::Placed {
                unit,
                side: Side::Enemies,
                group: Some(g),
            } = event
            {
                groups.entry(*g).or_insert_with(|| unit.name.clone());
            }
        }
        Finished {
            outcome,
            party,
            enemies: groups.into_values().collect(),
            summary: summarize(events),
        }
    }

    /// Each enemy card once, in the order of its first group.
    pub fn enemy_kinds(&self) -> Vec<&str> {
        let mut kinds: Vec<&str> = Vec::new();
        for name in &self.enemies {
            if !kinds.contains(&name.as_str()) {
                kinds.push(name);
            }
        }
        kinds
    }
}

impl Report {
    /// The report for an encounter whose events end with `Ended`, else `None`.
    pub fn new(version: &str, events: Vec<Event>) -> Option<Report> {
        let outcome = events.iter().find_map(|e| match e {
            Event::Ended { outcome } => Some(*outcome),
            _ => None,
        })?;
        let Finished {
            outcome,
            party,
            enemies,
            summary,
        } = Finished::new(outcome, &events);
        Some(Report {
            version: version.to_string(),
            outcome,
            rounds_played: summary.rounds.len() as u32,
            party,
            enemies,
            summary,
            events,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(id: UnitId, name: &str) -> Who {
        Who {
            id,
            name: name.to_string(),
        }
    }

    fn janus() -> Who {
        who(1, "Janus Draik")
    }

    fn drone(id: UnitId) -> Who {
        who(id, "Spindle Drone")
    }

    fn scripted_encounter() -> Vec<Event> {
        vec![
            Event::Placed {
                unit: janus(),
                side: Side::Explorers,
                group: None,
            },
            Event::Placed {
                unit: drone(2),
                side: Side::Enemies,
                group: Some(1),
            },
            Event::Placed {
                unit: drone(3),
                side: Side::Enemies,
                group: Some(1),
            },
            Event::RoundStarted {
                number: 1,
                destiny: vec![2, 5, 6],
            },
            Event::Activated {
                unit: janus(),
                dice: vec![6, 4, 1, 3],
            },
            Event::AbilityUsed {
                unit: janus(),
                ability: "Rapier".into(),
                die: Some(6),
                destiny: false,
            },
            Event::Attacked {
                attacker: janus(),
                victim: drone(2),
                outcome: Outcome::Crit,
                rerolled: false,
                distance: 1,
            },
            Event::Wounded {
                unit: drone(2),
                by: janus(),
                wounds: 2,
                grievous: false,
            },
            Event::Destroyed {
                unit: drone(2),
                by: janus(),
            },
            Event::ThreatRaised { level: 1 },
            Event::AbilityUsed {
                unit: janus(),
                ability: "Rapier".into(),
                die: Some(5),
                destiny: true,
            },
            Event::Attacked {
                attacker: janus(),
                victim: drone(3),
                outcome: Outcome::Miss,
                rerolled: true,
                distance: 2,
            },
            Event::Activated {
                unit: drone(3),
                dice: vec![],
            },
            Event::EnemyAction {
                unit: drone(3),
                roll: 14,
                action: "Advance".into(),
            },
            Event::Attacked {
                attacker: drone(3),
                victim: janus(),
                outcome: Outcome::Crit,
                rerolled: false,
                distance: 1,
            },
            Event::Wounded {
                unit: janus(),
                by: drone(3),
                wounds: 1,
                grievous: true,
            },
            Event::RoundStarted {
                number: 2,
                destiny: vec![],
            },
            Event::Activated {
                unit: janus(),
                dice: vec![2, 2, 3],
            },
            Event::AbilityUsed {
                unit: janus(),
                ability: "Heal".into(),
                die: Some(2),
                destiny: false,
            },
            Event::Healed {
                unit: janus(),
                by: janus(),
                wounds: 1,
            },
            Event::AbilityUsed {
                unit: janus(),
                ability: "Rapier".into(),
                die: Some(3),
                destiny: false,
            },
            Event::Attacked {
                attacker: janus(),
                victim: drone(3),
                outcome: Outcome::Hit,
                rerolled: false,
                distance: 1,
            },
            Event::WoundSaved { unit: drone(3) },
            Event::Ended {
                outcome: Ending::Defeat,
            },
        ]
    }

    #[test]
    fn each_round_counts_only_its_own_events_per_unit_kind() {
        let summary = summarize(&scripted_encounter());
        assert_eq!(summary.rounds.len(), 2);
        let (first, second) = (&summary.rounds[0], &summary.rounds[1]);

        assert_eq!(first.destiny_dice_rolled, 3);
        assert_eq!(first.destiny_dice_spent, 1);
        assert_eq!(first.threat_at_end, 1);
        let janus = &first.units["Janus Draik"];
        assert_eq!(janus.destiny_dice_spent, 1);
        assert_eq!(janus.activations, 1);
        assert_eq!(janus.action_dice_rolled, 4);
        assert_eq!(janus.abilities, BTreeMap::from([("Rapier".into(), 2)]));
        assert_eq!(
            janus.attacks,
            Attacks {
                misses: 1,
                hits: 0,
                crits: 1,
                rerolls: 1
            }
        );
        assert_eq!((janus.wounds_dealt, janus.kills), (2, 1));
        assert_eq!((janus.wounds_taken, janus.grievous_wounds_taken), (0, 1));
        let drones = &first.units["Spindle Drone"];
        assert_eq!(drones.activations, 1);
        assert_eq!(drones.action_dice_rolled, 0);
        assert_eq!(drones.actions, BTreeMap::from([("Advance".into(), 1)]));
        assert_eq!((drones.wounds_taken, drones.times_destroyed), (2, 1));
        assert_eq!(drones.grievous_wounds_dealt, 1);

        assert_eq!(second.destiny_dice_rolled, 0);
        assert_eq!(
            second.threat_at_end, 1,
            "the threat carries into the next round"
        );
        let janus = &second.units["Janus Draik"];
        assert_eq!(
            janus.abilities,
            BTreeMap::from([("Heal".into(), 1), ("Rapier".into(), 1)])
        );
        assert_eq!(
            (janus.wounds_healed_given, janus.wounds_healed_received),
            (1, 1)
        );
        assert_eq!(second.units["Spindle Drone"].wounds_saved, 1);
        assert_eq!(second.units["Spindle Drone"].activations, 0);
    }

    #[test]
    fn the_total_is_the_sum_of_the_rounds() {
        let summary = summarize(&scripted_encounter());
        let janus = &summary.total.units["Janus Draik"];
        assert_eq!(janus.activations, 2);
        assert_eq!(janus.action_dice_rolled, 7);
        assert_eq!(
            janus.abilities,
            BTreeMap::from([("Heal".into(), 1), ("Rapier".into(), 3)])
        );
        assert_eq!(
            (
                janus.attacks.misses,
                janus.attacks.hits,
                janus.attacks.crits
            ),
            (1, 1, 1)
        );
        assert_eq!(summary.total.destiny_dice_rolled, 3);
        assert_eq!(summary.total.destiny_dice_spent, 1);
        assert_eq!(summary.total.threat_at_end, 1);
        assert_eq!(summary.total.units["Spindle Drone"].wounds_saved, 1);
    }

    #[test]
    fn a_report_names_the_party_one_card_per_group_and_the_outcome() {
        let report = Report::new("0.1.0", scripted_encounter()).unwrap();
        assert_eq!(report.outcome, Ending::Defeat);
        assert_eq!(report.rounds_played, 2);
        assert_eq!(report.party, ["Janus Draik"]);
        assert_eq!(report.enemies, ["Spindle Drone"]);
        let json = serde_json::to_string_pretty(&report).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    }

    #[test]
    fn a_finished_encounter_names_each_enemy_card_once_in_group_order() {
        let mut events = scripted_encounter();
        for (id, group, name) in [(4, 2, "Ur-Ghul"), (5, 3, "Spindle Drone")] {
            events.insert(
                3,
                Event::Placed {
                    unit: who(id, name),
                    side: Side::Enemies,
                    group: Some(group),
                },
            );
        }
        let finished = Finished::new(Ending::Victory, &events);
        assert_eq!(finished.party, ["Janus Draik"]);
        assert_eq!(
            finished.enemies,
            ["Spindle Drone", "Ur-Ghul", "Spindle Drone"]
        );
        assert_eq!(finished.enemy_kinds(), ["Spindle Drone", "Ur-Ghul"]);
    }

    #[test]
    fn an_encounter_still_going_has_no_report() {
        let mut events = scripted_encounter();
        events.pop();
        assert_eq!(Report::new("0.1.0", events), None);
    }

    #[test]
    fn defence_rolls_count_as_blocked_crit_turned_to_a_hit_or_failed() {
        let defend = |attack, left| Event::Defended {
            unit: janus(),
            attack,
            left,
        };
        let events = [
            Event::RoundStarted {
                number: 1,
                destiny: vec![],
            },
            defend(Outcome::Hit, Outcome::Miss),
            defend(Outcome::Crit, Outcome::Miss),
            defend(Outcome::Crit, Outcome::Hit),
            defend(Outcome::Hit, Outcome::Hit),
            defend(Outcome::Crit, Outcome::Crit),
        ];
        let defences = &summarize(&events).total.units["Janus Draik"].defences;
        assert_eq!(
            *defences,
            Defences {
                blocked: 2,
                crits_turned_to_hits: 1,
                failed: 2,
            }
        );
    }
}
