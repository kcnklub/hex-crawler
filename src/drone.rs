//! The Spindle Drone card: its d20 behaviour table, its Aim and Alert actions, the threat level
//! and its weapon.

use serde::{Deserialize, Serialize};

use crate::attack::{Attack, AttackBand, AttackTable, D6, D8, D12, Dice, Reach, WeaponKind};
use crate::encounter::Size;
use crate::enemy::{Card, Column::*, Weapon};
use crate::enemy_turn::{
    ADVANCE, Action, Condition, FALL_BACK, HOLD, ONSLAUGHT, Pick, SNEAK, Step,
};

pub const CARD: Card = Card {
    name: "Spindle Drone",
    plural: "Drones",
    label: "D",
    max_wounds: 3,
    size: Size::Small,
    max_move_distance: 2,
    columns: &[
        (
            Hidden,
            &[(3, HOLD), (12, SNEAK), (19, ADVANCE), (20, ALERT)],
        ),
        (Engaged, &[(6, FALL_BACK), (19, ONSLAUGHT), (20, ALERT)]),
        (InCover, &[(6, AIM), (19, ONSLAUGHT), (20, ALERT)]),
        (
            Close,
            &[(3, FALL_BACK), (9, AIM), (19, ONSLAUGHT), (20, ALERT)],
        ),
        (
            Other,
            &[
                (3, FALL_BACK),
                (9, AIM),
                (15, ONSLAUGHT),
                (19, ADVANCE),
                (20, ALERT),
            ],
        ),
    ],
    weapon_name: "Pulse",
    weapon: Weapon::ByThreat(&PULSE),
    rolls_per_attack: 1,
    raises_threat_when_destroyed: true,
    wound_save: None,
};

pub const AIM: Action = Action {
    name: "Aim",
    rules: "Attacks the furthest explorer in reach and sight.",
    steps: &[Step::Attack(Pick::Furthest)],
};

pub const ALERT: Action = Action {
    name: "Alert",
    rules: "Raises the threat level by 1, then makes an Onslaught; when the threat is already at its top, it makes an Onslaught that re-rolls each miss instead.",
    steps: &[Step::If {
        when: Condition::ThreatAtMax,
        then: &[Step::Do {
            action: &ONSLAUGHT,
            reroll_misses: true,
        }],
        otherwise: &[
            Step::RaiseThreat,
            Step::Do {
                action: &ONSLAUGHT,
                reroll_misses: false,
            },
        ],
    }],
};

/// The drone pulse reaches as far at threat 3 as at threat 0, only its die grows. No source we
/// found gives the card's exact profile, so this table is a house rule.
const fn pulse(table: AttackTable) -> Attack {
    Attack {
        weapon: WeaponKind::Gun,
        table,
        hit_damage: 1,
        crit_damage: 2,
        volleys: &[],
        torrent: false,
    }
}

const PULSE: [Attack; Threat::LEVELS] = [
    pulse(AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(6),
        dice: Some(Dice::One(D6)),
    }])),
    pulse(AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(6),
        dice: Some(Dice::One(D8)),
    }])),
    pulse(AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(6),
        dice: Some(Dice::One(D12)),
    }])),
    pulse(AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(6),
        dice: Some(Dice::One(D12)),
    }])),
];

/// One alert level shared by every Spindle Drone in the encounter, 0 to 3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Threat(u8);

impl Threat {
    pub const LEVELS: usize = 4;

    pub fn level(self) -> u8 {
        self.0
    }

    pub fn is_max(self) -> bool {
        self.0 as usize == Threat::LEVELS - 1
    }

    /// One level higher, or `None` at the top.
    pub fn raised(self) -> Option<Threat> {
        (!self.is_max()).then_some(Threat(self.0 + 1))
    }
}

impl TryFrom<u8> for Threat {
    type Error = String;

    fn try_from(level: u8) -> Result<Threat, String> {
        if (level as usize) < Threat::LEVELS {
            Ok(Threat(level))
        } else {
            Err(format!("threat level {level} is above 3"))
        }
    }
}

impl From<Threat> for u8 {
    fn from(t: Threat) -> u8 {
        t.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Kind, Unit};
    use crate::enemy_turn::Action;
    use crate::enemy_turn::testing::*;

    #[test]
    fn the_table_matches_the_card() {
        let column = |c| (1..=20).map(|r| CARD.behaviour(c, r)).collect::<Vec<_>>();
        let spread = |runs: &[(usize, Action)]| {
            runs.iter()
                .flat_map(|&(n, a)| std::iter::repeat_n(a, n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            column(Hidden),
            spread(&[(3, HOLD), (9, SNEAK), (7, ADVANCE), (1, ALERT)])
        );
        assert_eq!(
            column(Engaged),
            spread(&[(6, FALL_BACK), (13, ONSLAUGHT), (1, ALERT)])
        );
        assert_eq!(
            column(InCover),
            spread(&[(6, AIM), (13, ONSLAUGHT), (1, ALERT)])
        );
        assert_eq!(
            column(Close),
            spread(&[(3, FALL_BACK), (6, AIM), (10, ONSLAUGHT), (1, ALERT)])
        );
        assert_eq!(
            column(Other),
            spread(&[
                (3, FALL_BACK),
                (6, AIM),
                (6, ONSLAUGHT),
                (4, ADVANCE),
                (1, ALERT)
            ])
        );
    }

    #[test]
    fn threat_rises_to_3_and_no_further() {
        let levels: Vec<u8> = std::iter::successors(Some(Threat::default()), |t| t.raised())
            .map(Threat::level)
            .collect();
        assert_eq!(levels, [0, 1, 2, 3]);
    }

    #[test]
    fn the_pulse_die_grows_with_threat_and_reaches_6_hexes() {
        let faces: Vec<u8> = (0..=3)
            .map(|l| CARD.weapon.faces(Threat::try_from(l).unwrap()))
            .collect();
        assert_eq!(faces, [6, 8, 12, 12]);
        assert_eq!(CARD.weapon.max_reach(), 6);
    }

    #[test]
    fn a_threat_above_3_does_not_read_back() {
        assert_eq!(serde_json::to_string(&Threat(2)).unwrap(), "2");
        assert!(serde_json::from_str::<Threat>("4").is_err());
    }

    #[test]
    fn a_close_drone_aims_at_the_furthest_explorer_it_sees() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(8)),
            Unit::new(3, Kind::DRONE, h(3)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 3, vec![d20(4), d6(5), defence(1)]);
        assert!(logged(&encounter, "Spindle Drone 3 rolls 4 (Close): Aim"));
        assert_eq!(
            (wounds(&encounter, 1), wounds(&encounter, 2)),
            ((0, 0), (1, 0))
        );
    }

    #[test]
    fn alert_raises_the_threat_then_shoots_twice_with_the_bigger_die() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(20), d6(1), d6(7), defence(1)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 rolls 20 (Engaged): Alert"
        ));
        assert!(logged(&encounter, "Threat level rises to 1"));
        assert_eq!(encounter.threat.level(), 1);
        assert!(
            logged(&encounter, "Spindle Drone 2 crits Explorer 1 (rolled 7)"),
            "a d8 crits on 7"
        );
        assert_eq!(
            wounds(&encounter, 1),
            (0, 1),
            "a crit is one grievous wound"
        );
    }

    #[test]
    fn alert_at_threat_3_re_rolls_each_miss_and_raises_nothing() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        encounter.threat = Threat::try_from(3).unwrap();
        acts(
            &mut encounter,
            2,
            vec![d20(20), d6(1), d6(9), defence(1), d6(5), defence(1)],
        );
        assert!(logged(
            &encounter,
            "Spindle Drone 2 misses Explorer 1 (rolled 1)"
        ));
        assert!(logged(
            &encounter,
            "Spindle Drone 2 crits Explorer 1 (re-rolled 9)"
        ));
        assert!(logged(
            &encounter,
            "Spindle Drone 2 hits Explorer 1 (rolled 5)"
        ));
        assert_eq!(wounds(&encounter, 1), (1, 1));
        assert_eq!(encounter.threat.level(), 3);
        assert!(
            !encounter
                .log
                .iter()
                .any(|l| l.text.starts_with("Threat level"))
        );
    }

    #[test]
    fn at_threat_1_the_pulse_rolls_a_d8_and_a_7_crits_for_2() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        encounter.threat = Threat::try_from(1).unwrap();
        acts(&mut encounter, 2, vec![d20(10), d6(7), defence(1), d6(4)]);
        assert!(logged(
            &encounter,
            "Spindle Drone 2 crits Explorer 1 (rolled 7)"
        ));
        assert!(logged(
            &encounter,
            "Spindle Drone 2 misses Explorer 1 (rolled 4)"
        ));
        assert_eq!(wounds(&encounter, 1), (0, 1));
    }

    #[test]
    fn a_hit_on_an_explorer_with_every_wound_taken_removes_them_from_the_board() {
        let units = vec![
            hurt(1, Kind::Explorer, h(0), (2, 1)),
            Unit::new(2, Kind::DRONE, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(1), d6(5), defence(1)]);
        assert_eq!(
            wounds(&encounter, 1),
            (3, 1),
            "the last wound leaves them standing"
        );
        acts(&mut encounter, 2, vec![d20(1), d6(5), defence(1)]);
        assert!(encounter.unit(1).is_none());
        assert!(logged(
            &encounter,
            "Explorer 1 has no wounds left and is removed from the board"
        ));
    }
}
