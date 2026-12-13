//! The Spindle Drone card: its d20 behaviour table, its threat level and its weapon.

use serde::{Deserialize, Serialize};

use crate::attack::{Attack, AttackBand, AttackTable, D6, D8, D12, Dice, Reach};
use crate::enemy::{Action::*, Card, Column::*, Weapon};
use crate::game::Size;
use crate::roster::Rgb;

pub const CARD: Card = Card {
    name: "Spindle Drone",
    plural: "Drones",
    label: "D",
    color: Rgb(230, 89, 77),
    max_hp: 3,
    size: Size::Small,
    max_move_distance: 2,
    columns: &[
        (
            Hidden,
            &[(3, Hold), (12, Sneak), (19, Advance), (20, Alert)],
        ),
        (Engaged, &[(6, FallBack), (19, Onslaught), (20, Alert)]),
        (InCover, &[(6, Aim), (19, Onslaught), (20, Alert)]),
        (
            Close,
            &[(3, FallBack), (9, Aim), (19, Onslaught), (20, Alert)],
        ),
        (
            Other,
            &[
                (3, FallBack),
                (9, Aim),
                (15, Onslaught),
                (19, Advance),
                (20, Alert),
            ],
        ),
    ],
    weapon: Weapon::ByThreat(&PULSE),
    rolls_per_attack: 1,
    raises_threat_when_destroyed: true,
};

/// The drone pulse reaches as far at threat 3 as at threat 0, only its die grows. No source we
/// found gives the card's exact profile, so this table is a house rule.
const fn pulse(table: AttackTable) -> Attack {
    Attack {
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

/// One alert level shared by every Spindle Drone in the game, 0 to 3.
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
    use crate::enemy::Action;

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
            spread(&[(3, Hold), (9, Sneak), (7, Advance), (1, Alert)])
        );
        assert_eq!(
            column(Engaged),
            spread(&[(6, FallBack), (13, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(InCover),
            spread(&[(6, Aim), (13, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(Close),
            spread(&[(3, FallBack), (6, Aim), (10, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(Other),
            spread(&[
                (3, FallBack),
                (6, Aim),
                (6, Onslaught),
                (4, Advance),
                (1, Alert)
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
}
