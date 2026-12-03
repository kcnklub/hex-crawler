//! The Spindle Drone card: its d20 behaviour table, its threat level and its weapon.

use serde::{Deserialize, Serialize};

use crate::attack::{Attack, AttackBand, AttackTable, D6, D8, D12, Dice, Reach};

pub const MOVE: u32 = 2;

/// The situations on the card, in the order they are checked: the first that applies picks the
/// column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    /// No line of sight to any explorer.
    Hidden,
    /// Adjacent to a visible explorer.
    Engaged,
    /// In cover from every visible explorer.
    InCover,
    /// The closest visible explorer is 2 or 3 hexes away.
    Close,
    Other,
}

impl Column {
    pub const ORDER: [Column; 5] = [
        Column::Hidden,
        Column::Engaged,
        Column::InCover,
        Column::Close,
        Column::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Column::Hidden => "Hidden",
            Column::Engaged => "Engaged",
            Column::InCover => "In cover",
            Column::Close => "Close",
            Column::Other => "Other",
        }
    }

    /// Each band is `(highest d20 roll, action)`, lowest rolls first.
    fn bands(self) -> &'static [(u8, DroneAction)] {
        use DroneAction::*;
        match self {
            Column::Hidden => &[(3, Hold), (12, Sneak), (19, Advance), (20, Alert)],
            Column::Engaged => &[(6, FallBack), (19, Onslaught), (20, Alert)],
            Column::InCover => &[(6, Aim), (19, Onslaught), (20, Alert)],
            Column::Close => &[(3, FallBack), (9, Aim), (19, Onslaught), (20, Alert)],
            Column::Other => &[
                (3, FallBack),
                (9, Aim),
                (15, Onslaught),
                (19, Advance),
                (20, Alert),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DroneAction {
    Hold,
    Sneak,
    Advance,
    FallBack,
    Aim,
    Onslaught,
    Alert,
}

impl DroneAction {
    pub fn name(self) -> &'static str {
        match self {
            DroneAction::Hold => "Hold",
            DroneAction::Sneak => "Sneak",
            DroneAction::Advance => "Advance",
            DroneAction::FallBack => "Fall back",
            DroneAction::Aim => "Aim",
            DroneAction::Onslaught => "Onslaught",
            DroneAction::Alert => "Alert",
        }
    }
}

/// The action a d20 `roll` of 1 to 20 gives in `column`.
pub fn behaviour(column: Column, roll: u8) -> DroneAction {
    column
        .bands()
        .iter()
        .find(|&&(max_roll, _)| roll <= max_roll)
        .map(|&(_, action)| action)
        .expect("the bands of every column reach 20")
}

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
    const LEVELS: usize = 4;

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

    pub fn pulse(self) -> Attack {
        PULSE[self.0 as usize]
    }

    /// The faces of the pulse's die, which is the same at every distance.
    pub fn pulse_faces(self) -> u8 {
        self.pulse()
            .table
            .dice_at(1)
            .expect("the pulse reaches an adjacent explorer")
            .die()
            .faces
    }

    /// The farthest any threat level's pulse reaches.
    pub fn max_reach() -> u32 {
        PULSE
            .iter()
            .map(|p| match p.table.max_distance() {
                Reach::Hexes(max) => max,
                Reach::AnyInSight => unreachable!("the pulse has a range"),
            })
            .max()
            .unwrap()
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
    use DroneAction::*;

    #[test]
    fn every_column_gives_one_action_for_each_roll_from_1_to_20() {
        for column in Column::ORDER {
            let bands = column.bands();
            assert!(
                bands.windows(2).all(|w| w[0].0 < w[1].0),
                "{column:?} bands rise"
            );
            assert_eq!(bands.last().unwrap().0, 20, "{column:?} ends at 20");
            assert!(bands[0].0 >= 1, "{column:?} starts at 1");
        }
    }

    #[test]
    fn the_table_matches_the_card() {
        let column = |c| (1..=20).map(|r| behaviour(c, r)).collect::<Vec<_>>();
        let spread = |runs: &[(usize, DroneAction)]| {
            runs.iter()
                .flat_map(|&(n, a)| std::iter::repeat_n(a, n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            column(Column::Hidden),
            spread(&[(3, Hold), (9, Sneak), (7, Advance), (1, Alert)])
        );
        assert_eq!(
            column(Column::Engaged),
            spread(&[(6, FallBack), (13, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(Column::InCover),
            spread(&[(6, Aim), (13, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(Column::Close),
            spread(&[(3, FallBack), (6, Aim), (10, Onslaught), (1, Alert)])
        );
        assert_eq!(
            column(Column::Other),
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
            .map(|l| Threat::try_from(l).unwrap().pulse_faces())
            .collect();
        assert_eq!(faces, [6, 8, 12, 12]);
        assert_eq!(Threat::max_reach(), 6);
    }

    #[test]
    fn a_threat_above_3_does_not_read_back() {
        assert_eq!(serde_json::to_string(&Threat(2)).unwrap(), "2");
        assert!(serde_json::from_str::<Threat>("4").is_err());
    }
}
