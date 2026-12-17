//! An enemy card written out for the hover popup, front and back, from what the game runs for
//! it: stats, weapon dice by range, special rules, the behaviour table and what each action
//! does. Plain text only; render.rs draws it.

use crate::attack::{Attack, Reach};
use crate::drone::Threat;
use crate::encounter::Size;
use crate::enemy::{Card, Weapon};
use crate::enemy_turn::{Action, Step};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub name: &'static str,
    /// `(heading, value)`, as in `("Move", "2")`.
    pub stats: [(&'static str, String); 3],
    /// One heading per range column, as in "1-6" or "7+".
    pub ranges: Vec<String>,
    pub weapon_rows: Vec<WeaponRow>,
    /// Damage and what each die needs to hit and crit, under the weapon table.
    pub weapon_lines: Vec<String>,
    pub special_rules: Vec<String>,
    /// `(name, situation)` per behaviour column, in the order the card checks them.
    pub columns: Vec<(&'static str, &'static str)>,
    pub behaviour_rows: Vec<BehaviourRow>,
    /// "<Name>: <rules>" for every action on the table, then every action those do.
    pub action_lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponRow {
    pub label: String,
    /// One per range column: the dice rolled there, or "N/A".
    pub cells: Vec<String>,
    /// The row the weapon uses at the current threat level.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviourRow {
    /// The d20 rolls, as in "4-6" or "20".
    pub rolls: String,
    /// One action name per column.
    pub actions: Vec<&'static str>,
}

impl Card {
    pub fn sheet(&self, threat: Threat) -> Sheet {
        let attacks: Vec<(String, Attack, bool)> = match self.weapon {
            Weapon::Fixed(attack) => vec![(self.weapon_name.to_string(), attack, true)],
            Weapon::ByThreat(attacks) => attacks
                .iter()
                .enumerate()
                .map(|(level, &attack)| {
                    let label = format!("{}, threat {level}", self.weapon_name);
                    (label, attack, level == threat.level() as usize)
                })
                .collect(),
        };
        let ranges = range_columns(attacks.iter().map(|(_, a, _)| *a));
        let weapon_rows = attacks
            .iter()
            .map(|(label, attack, current)| WeaponRow {
                label: label.clone(),
                cells: ranges
                    .iter()
                    .map(|&(from, _)| {
                        attack
                            .table
                            .dice_at(from)
                            .map_or("N/A".into(), |d| d.name())
                    })
                    .collect(),
                current: *current,
            })
            .collect();
        Sheet {
            name: self.name,
            stats: [
                ("Move", self.max_move_distance.to_string()),
                ("Wounds", self.max_wounds.to_string()),
                ("Size", size_name(self.size).to_string()),
            ],
            ranges: ranges
                .iter()
                .map(|&(from, to)| range_label(from, to))
                .collect(),
            weapon_rows,
            weapon_lines: weapon_lines(attacks.iter().map(|(_, a, _)| *a)),
            special_rules: self.special_rules(),
            columns: self
                .columns
                .iter()
                .map(|&(c, _)| (c.name(), c.situation()))
                .collect(),
            behaviour_rows: self.behaviour_rows(),
            action_lines: self
                .actions()
                .iter()
                .map(|a| format!("{}: {}", a.name, a.rules))
                .collect(),
        }
    }

    fn special_rules(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.rolls_per_attack > 1 {
            lines.push(format!(
                "Each attack makes {} attack rolls, one after another, picking the target \
                 again for each.",
                self.rolls_per_attack
            ));
        }
        if let Some(save) = self.wound_save {
            lines.push(format!(
                "Each time a hit or crit would wound it, it rolls a d20 and adds {} for each \
                 other {} within 1 hex. On {} or more the hit deals no damage.",
                save.bonus_per_nearby_same_kind, self.name, save.min_total
            ));
        }
        if self.raises_threat_when_destroyed {
            lines.push(format!(
                "When it is destroyed, the threat level rises by 1, up to {}.",
                Threat::LEVELS - 1
            ));
        }
        lines
    }

    /// `(lowest, highest)` d20 roll of each run that gives the same action in every column.
    fn roll_runs(&self) -> Vec<(u8, u8)> {
        let mut ends: Vec<u8> = self
            .columns
            .iter()
            .flat_map(|(_, bands)| bands.iter().map(|&(max_roll, _)| max_roll))
            .collect();
        ends.sort_unstable();
        ends.dedup();
        let starts: Vec<u8> = std::iter::once(1)
            .chain(ends.iter().map(|e| e + 1))
            .collect();
        starts.into_iter().zip(ends).collect()
    }

    fn behaviour_rows(&self) -> Vec<BehaviourRow> {
        self.roll_runs()
            .into_iter()
            .map(|(from, to)| BehaviourRow {
                rolls: if from == to {
                    to.to_string()
                } else {
                    format!("{from}-{to}")
                },
                actions: self
                    .columns
                    .iter()
                    .map(|&(c, _)| self.behaviour(c, from).name)
                    .collect(),
            })
            .collect()
    }

    /// Each action on the table in reading order, row by row, then each action they do.
    fn actions(&self) -> Vec<Action> {
        let mut actions: Vec<Action> = Vec::new();
        for (from, _) in self.roll_runs() {
            for &(c, _) in self.columns {
                let action = self.behaviour(c, from);
                if !actions.contains(&action) {
                    actions.push(action);
                }
            }
        }
        let mut i = 0;
        while i < actions.len() {
            for done in done_by(actions[i].steps) {
                if !actions.contains(&done) {
                    actions.push(done);
                }
            }
            i += 1;
        }
        actions
    }
}

fn done_by(steps: &[Step]) -> Vec<Action> {
    steps
        .iter()
        .flat_map(|step| match *step {
            Step::Do { action, .. } => vec![*action],
            Step::If {
                then, otherwise, ..
            } => [done_by(then), done_by(otherwise)].concat(),
            _ => vec![],
        })
        .collect()
}

/// `(first, last)` distance of each range column: a column ends wherever any of the tables
/// changes dice, and the last runs to any distance, so a weapon with a reach in hexes ends
/// with a column it cannot attack in.
fn range_columns(attacks: impl Iterator<Item = Attack>) -> Vec<(u32, Reach)> {
    let mut ends: Vec<u32> = attacks
        .flat_map(|a| a.table.band_ends())
        .filter_map(|end| match end {
            Reach::Hexes(max) => Some(max),
            Reach::AnyInSight => None,
        })
        .collect();
    ends.sort_unstable();
    ends.dedup();
    let mut columns: Vec<(u32, Reach)> = Vec::new();
    let mut from = 1;
    for max in ends {
        columns.push((from, Reach::Hexes(max)));
        from = max + 1;
    }
    columns.push((from, Reach::AnyInSight));
    columns
}

fn range_label(from: u32, to: Reach) -> String {
    match to {
        Reach::AnyInSight => format!("{from}+"),
        Reach::Hexes(to) if to == from => to.to_string(),
        Reach::Hexes(to) => format!("{from}-{to}"),
    }
}

/// The damage line, then what each die the weapon rolls needs to hit and crit.
fn weapon_lines(attacks: impl Iterator<Item = Attack>) -> Vec<String> {
    let mut lines = vec![
        "Damage: after the explorer's defence roll, a hit gives a wound, a crit a grievous wound."
            .to_string(),
    ];
    let mut dice = Vec::new();
    for attack in attacks {
        for (from, _) in range_columns(std::iter::once(attack)) {
            if let Some(d) = attack.table.dice_at(from)
                && !dice.contains(&d)
            {
                dice.push(d);
            }
        }
    }
    lines.extend(
        dice.iter()
            .map(|d| format!("{}: {}.", d.name(), d.die().rules())),
    );
    lines
}

fn size_name(size: Size) -> &'static str {
    match size {
        Size::Small => "Small",
        Size::Medium => "Medium",
        Size::Large => "Large",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enemy::CARDS;
    use crate::{drone, negavolt, ur_ghul};

    fn threat(level: u8) -> Threat {
        Threat::try_from(level).unwrap()
    }

    #[test]
    fn the_ur_ghul_back_lists_each_run_of_rolls_with_its_action_per_column() {
        let sheet = ur_ghul::CARD.sheet(Threat::default());
        let names: Vec<&str> = sheet.columns.iter().map(|&(n, _)| n).collect();
        assert_eq!(names, ["Hidden", "Engaged", "Close", "Other"]);
        let rows: Vec<(&str, Vec<&str>)> = sheet
            .behaviour_rows
            .iter()
            .map(|r| (r.rolls.as_str(), r.actions.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("1-3", vec!["Hold", "Fall back", "Fall back", "Fall back"]),
                ("4-6", vec!["Sneak", "Fall back", "Fall back", "Fall back"]),
                ("7-9", vec!["Sneak", "Onslaught", "Charge", "Fall back"]),
                ("10-19", vec!["Charge", "Onslaught", "Charge", "Rush"]),
                ("20", vec!["Rush", "Pounce", "Pounce", "Rush"]),
            ]
        );
    }

    #[test]
    fn the_drone_front_has_a_pulse_row_per_threat_level_with_the_current_one_marked() {
        let sheet = drone::CARD.sheet(threat(2));
        assert_eq!(sheet.ranges, ["1-6", "7+"]);
        let rows: Vec<(&str, Vec<&str>, bool)> = sheet
            .weapon_rows
            .iter()
            .map(|r| {
                let cells = r.cells.iter().map(String::as_str).collect();
                (r.label.as_str(), cells, r.current)
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("Pulse, threat 0", vec!["d6", "N/A"], false),
                ("Pulse, threat 1", vec!["d8", "N/A"], false),
                ("Pulse, threat 2", vec!["d12", "N/A"], true),
                ("Pulse, threat 3", vec!["d12", "N/A"], false),
            ]
        );
        assert!(
            sheet
                .special_rules
                .iter()
                .any(|l| l.contains("destroyed") && l.contains("threat"))
        );
    }

    #[test]
    fn the_negavolt_special_rules_give_its_wound_save() {
        let sheet = negavolt::CARD.sheet(Threat::default());
        assert_eq!(
            sheet.special_rules,
            [
                "Each time a hit or crit would wound it, it rolls a d20 and adds 2 for each other \
              Negavolt Cultist within 1 hex. On 20 or more the hit deals no damage."
            ]
        );
    }

    #[test]
    fn the_ur_ghul_special_rules_give_its_three_rolls_per_attack() {
        let sheet = ur_ghul::CARD.sheet(Threat::default());
        assert_eq!(sheet.special_rules.len(), 1);
        assert!(sheet.special_rules[0].starts_with("Each attack makes 3 attack rolls"));
    }

    #[test]
    fn every_action_on_a_card_gets_exactly_one_line() {
        for card in CARDS.iter() {
            let sheet = card.sheet(Threat::default());
            let mut expected: Vec<&str> = card
                .columns
                .iter()
                .flat_map(|(_, bands)| bands.iter().map(|(_, a)| a.name))
                .collect();
            expected.sort_unstable();
            expected.dedup();
            for name in &expected {
                let lines = sheet
                    .action_lines
                    .iter()
                    .filter(|l| l.starts_with(&format!("{name}: ")))
                    .count();
                assert_eq!(lines, 1, "{}: {name}", card.name);
            }
            let mut names: Vec<&str> = sheet
                .action_lines
                .iter()
                .map(|l| l.split(": ").next().unwrap())
                .collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), sheet.action_lines.len(), "{}", card.name);
        }
    }

    #[test]
    fn the_negavolt_lists_advance_because_recharge_does_one() {
        let sheet = negavolt::CARD.sheet(Threat::default());
        assert!(
            sheet.action_lines.last().unwrap().starts_with("Advance: "),
            "{:?}",
            sheet.action_lines
        );
    }

    #[test]
    fn a_fixed_weapon_has_one_row_and_no_attack_past_its_reach() {
        let sheet = ur_ghul::CARD.sheet(threat(3));
        assert_eq!(sheet.ranges, ["1", "2+"]);
        assert_eq!(sheet.weapon_rows.len(), 1);
        assert_eq!(sheet.weapon_rows[0].label, "Claws");
        assert_eq!(sheet.weapon_rows[0].cells, ["d8", "N/A"]);
        assert_eq!(
            sheet.stats,
            [
                ("Move", "3".to_string()),
                ("Wounds", "3".to_string()),
                ("Size", "Small".to_string())
            ]
        );
    }
}
