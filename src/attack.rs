//! How an attack is rolled: hit dice with miss, hit and crit faces, range bands, damage, extra
//! attacks on high dice, and the rules text for each. Pure; game.rs chooses targets, checks
//! line of sight and applies damage.

use crate::rng::Rng;

/// A die whose lowest `miss_faces` miss, the next `hit_faces` hit, and the rest crit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionDie {
    pub faces: u8,
    pub miss_faces: u8,
    pub hit_faces: u8,
}

pub const D6: ActionDie = ActionDie {
    faces: 6,
    miss_faces: 4,
    hit_faces: 1,
};
pub const D8: ActionDie = ActionDie {
    faces: 8,
    miss_faces: 4,
    hit_faces: 2,
};
pub const D12: ActionDie = ActionDie {
    faces: 12,
    miss_faces: 4,
    hit_faces: 4,
};

impl ActionDie {
    const fn min_hit_face(self) -> u8 {
        self.miss_faces + 1
    }

    const fn min_crit_face(self) -> u8 {
        self.miss_faces + self.hit_faces + 1
    }

    pub fn outcome(self, face: u8) -> Outcome {
        if face >= self.min_crit_face() {
            Outcome::Crit
        } else if face >= self.min_hit_face() {
            Outcome::Hit
        } else {
            Outcome::Miss
        }
    }

    pub fn roll(self, rng: &mut impl Rng) -> AttackRoll {
        let roll = rng.below(self.faces as u32) as u8 + 1;
        AttackRoll {
            roll,
            outcome: self.outcome(roll),
        }
    }

    pub fn rules(self) -> String {
        let at_least = |face: u8| {
            if face == self.faces {
                face.to_string()
            } else {
                format!("{face}+")
            }
        };
        let hit = if self.miss_faces == 0 {
            "always hits".to_string()
        } else {
            format!("hit on {}", at_least(self.min_hit_face()))
        };
        format!("{hit}, crit on {}", at_least(self.min_crit_face()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dice {
    One(ActionDie),
    /// Roll the die twice and keep the better outcome, the first roll on a tie.
    BestOfTwo(ActionDie),
}

impl Dice {
    pub fn roll(self, rng: &mut impl Rng) -> AttackRoll {
        match self {
            Dice::One(die) => die.roll(rng),
            Dice::BestOfTwo(die) => {
                let (first, second) = (die.roll(rng), die.roll(rng));
                if second.outcome > first.outcome {
                    second
                } else {
                    first
                }
            }
        }
    }

    fn rules(self) -> String {
        match self {
            Dice::One(die) if die.faces == 6 => die.rules(),
            Dice::One(die) => format!("d{}, {}", die.faces, die.rules()),
            Dice::BestOfTwo(die) => format!("best of 2 d{}, {}", die.faces, die.rules()),
        }
    }

    /// The dice as a table cell names them, as in "d6" or "best of 2 d8".
    pub fn name(self) -> String {
        match self {
            Dice::One(die) => format!("d{}", die.faces),
            Dice::BestOfTwo(die) => format!("best of 2 d{}", die.faces),
        }
    }

    pub const fn die(self) -> ActionDie {
        match self {
            Dice::One(die) | Dice::BestOfTwo(die) => die,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Hexes(u32),
    AnyInSight,
}

fn distance_label(from: u32, to: Reach) -> String {
    match (from, to) {
        (from, Reach::AnyInSight) => format!("{from}+ hexes"),
        (1, Reach::Hexes(1)) => "1 hex".to_string(),
        (from, Reach::Hexes(to)) if from == to => format!("{to} hexes"),
        (from, Reach::Hexes(to)) => format!("{from}-{to} hexes"),
    }
}

impl Reach {
    pub const fn covers(self, distance: u32) -> bool {
        match self {
            Reach::Hexes(max) => distance <= max,
            Reach::AnyInSight => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackBand {
    pub max_distance: Reach,
    /// `None` means no attack at this range.
    pub dice: Option<Dice>,
}

/// Bands nearest first. A distance uses the first band that covers it. Built only by
/// `AttackTable::new`, so a bad table in a const fails the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackTable {
    bands: &'static [AttackBand],
}

impl AttackTable {
    pub const fn new(bands: &'static [AttackBand]) -> AttackTable {
        let mut has_dice = false;
        let mut nearer_max = 0;
        let mut i = 0;
        while i < bands.len() {
            let band = bands[i];
            match band.max_distance {
                Reach::Hexes(max) => {
                    assert!(max > nearer_max, "bands must reach farther in order");
                    nearer_max = max;
                }
                Reach::AnyInSight => assert!(
                    i == bands.len() - 1,
                    "only the last band can reach any distance in sight"
                ),
            }
            if let Some(dice) = band.dice {
                let die = dice.die();
                assert!(
                    die.miss_faces + die.hit_faces < die.faces,
                    "a die needs at least one face that crits"
                );
                has_dice = true;
            }
            i += 1;
        }
        assert!(has_dice, "a table needs at least one band that rolls");
        AttackTable { bands }
    }

    pub const fn max_distance(self) -> Reach {
        let mut i = self.bands.len();
        while i > 0 {
            i -= 1;
            if self.bands[i].dice.is_some() {
                return self.bands[i].max_distance;
            }
        }
        unreachable!()
    }

    pub fn dice_at(self, distance: u32) -> Option<Dice> {
        self.bands
            .iter()
            .find(|band| band.max_distance.covers(distance))
            .and_then(|band| band.dice)
    }

    /// Where each band ends, nearest first.
    pub fn band_ends(self) -> impl Iterator<Item = Reach> {
        self.bands.iter().map(|band| band.max_distance)
    }

    fn bands_with_min_distance(self) -> impl Iterator<Item = (u32, AttackBand)> {
        self.bands.iter().scan(1, |min_distance, &band| {
            let from = *min_distance;
            if let Reach::Hexes(max) = band.max_distance {
                *min_distance = max + 1;
            }
            Some((from, band))
        })
    }

    fn min_distance(self) -> u32 {
        self.bands_with_min_distance()
            .find(|(_, band)| band.dice.is_some())
            .map(|(from, _)| from)
            .expect("a table has a band that rolls")
    }

    /// The header's reach, which names where the attack starts so `rules_lines` can leave out
    /// the nearest bands that cannot attack.
    pub fn reach_line(self) -> String {
        match (self.min_distance(), self.max_distance()) {
            (1, Reach::Hexes(1)) => "up to 1 hex in sight".to_string(),
            (1, Reach::Hexes(max)) => format!("up to {max} hexes in sight"),
            (1, Reach::AnyInSight) => "any distance in sight".to_string(),
            (min, max) => format!("{} in sight", distance_label(min, max)),
        }
    }

    pub fn rules_lines(self) -> Vec<String> {
        self.bands_with_min_distance()
            .skip_while(|(_, band)| band.dice.is_none())
            .map(|(from, band)| {
                let rules = band.dice.map_or("no attack".to_string(), Dice::rules);
                format!("  {}: {rules}", distance_label(from, band.max_distance))
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volley {
    pub min_die: u8,
    pub attacks: u32,
    /// Each attack roll that misses is rolled once more, and the second roll stands.
    pub reroll_misses: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attack {
    pub table: AttackTable,
    pub hit_damage: usize,
    pub crit_damage: usize,
    pub volleys: &'static [Volley],
    /// The attack also rolls once against every other enemy in the target's hex.
    pub torrent: bool,
}

impl Attack {
    pub fn volley(self, die: u8) -> Volley {
        self.volleys
            .iter()
            .filter(|v| die >= v.min_die)
            .max_by_key(|v| v.min_die)
            .copied()
            .unwrap_or(Volley {
                min_die: 1,
                attacks: 1,
                reroll_misses: false,
            })
    }

    fn volley_line(self) -> Option<String> {
        if self.volleys.is_empty() {
            return None;
        }
        let max_dies = self
            .volleys
            .iter()
            .skip(1)
            .map(|v| v.min_die - 1)
            .chain([6]);
        let parts: Vec<String> = self
            .volleys
            .iter()
            .zip(max_dies)
            .map(|(v, max_die)| {
                let dies = if v.min_die == max_die {
                    max_die.to_string()
                } else {
                    format!("{}-{max_die}", v.min_die)
                };
                let noun = if v.attacks == 1 { "attack" } else { "attacks" };
                let reroll = if v.reroll_misses {
                    ", re-roll a miss"
                } else {
                    ""
                };
                format!("{dies}: {} {noun}{reroll}", v.attacks)
            })
            .collect();
        Some(format!("  {}", parts.join(", ")))
    }

    pub fn damage(self, outcome: Outcome) -> usize {
        match outcome {
            Outcome::Miss => 0,
            Outcome::Hit => self.hit_damage,
            Outcome::Crit => self.crit_damage,
        }
    }

    pub fn damage_line(self) -> String {
        format!("hit {} damage, crit {}", self.hit_damage, self.crit_damage)
    }

    pub fn rules_lines(self) -> Vec<String> {
        let torrent = self
            .torrent
            .then(|| "  also attacks others in the target's hex".to_string());
        self.volley_line()
            .into_iter()
            .chain(self.table.rules_lines())
            .chain(torrent)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Miss,
    Hit,
    Crit,
}

impl Outcome {
    pub fn verb(self) -> &'static str {
        match self {
            Outcome::Miss => "misses",
            Outcome::Hit => "hits",
            Outcome::Crit => "crits",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackRoll {
    /// The face the kept die showed.
    pub roll: u8,
    pub outcome: Outcome,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::EXPLORER_ATTACK;
    use crate::rng::doubles::Script;
    use Outcome::{Crit, Hit, Miss};

    const TABLE: AttackTable = EXPLORER_ATTACK.table;

    fn faces_at(table: AttackTable, distance: u32) -> Option<Vec<Outcome>> {
        let dice = table.dice_at(distance)?;
        let Dice::One(die) = dice else {
            panic!("expected one die at {distance} hexes");
        };
        Some(
            (0..die.faces as u32)
                .map(|f| dice.roll(&mut Script(vec![f])).outcome)
                .collect(),
        )
    }

    #[test]
    fn explorer_attack_reads_each_d6_face_by_distance() {
        let near = [Hit, Hit, Hit, Hit, Hit, Crit];
        let mid = [Miss, Miss, Hit, Hit, Hit, Crit];
        let far = [Miss, Miss, Miss, Miss, Hit, Crit];
        assert_eq!(faces_at(TABLE, 1).unwrap(), near);
        assert_eq!(faces_at(TABLE, 2).unwrap(), mid);
        assert_eq!(faces_at(TABLE, 3).unwrap(), mid);
        assert_eq!(faces_at(TABLE, 4).unwrap(), far);
        assert_eq!(faces_at(TABLE, 6).unwrap(), far);
        assert_eq!(faces_at(TABLE, 7), None);
        assert_eq!(TABLE.max_distance(), Reach::Hexes(6));
    }

    #[test]
    fn a_crit_deals_three_a_hit_one_a_miss_nothing() {
        assert_eq!(
            [Miss, Hit, Crit].map(|o| EXPLORER_ATTACK.damage(o)),
            [0, 1, 3]
        );
    }

    #[test]
    fn roll_draws_one_d6_and_reports_the_face() {
        let mut rng = Script(vec![4, 0]);
        assert_eq!(
            TABLE.dice_at(2).unwrap().roll(&mut rng),
            AttackRoll {
                roll: 5,
                outcome: Hit
            }
        );
        assert_eq!(rng.0, [0], "one draw per attack");
    }

    #[test]
    fn a_d8_misses_up_to_4_hits_on_5_and_crits_from_7() {
        let rolls: Vec<AttackRoll> = [3, 4, 5, 6, 7]
            .map(|f| Dice::One(D8).roll(&mut Script(vec![f])))
            .to_vec();
        assert_eq!(
            rolls
                .iter()
                .map(|r| (r.roll, r.outcome))
                .collect::<Vec<_>>(),
            [(4, Miss), (5, Hit), (6, Hit), (7, Crit), (8, Crit)]
        );
    }

    #[test]
    fn best_of_two_rolls_both_and_keeps_the_better() {
        let kept_crit = AttackRoll {
            roll: 7,
            outcome: Crit,
        };
        let mut rng = Script(vec![0, 6, 2]);
        assert_eq!(Dice::BestOfTwo(D8).roll(&mut rng), kept_crit);
        assert_eq!(rng.0, [2], "two draws per attack");
        assert_eq!(Dice::BestOfTwo(D8).roll(&mut Script(vec![6, 0])), kept_crit);
        assert_eq!(
            Dice::BestOfTwo(D12).roll(&mut Script(vec![1, 4])).outcome,
            Hit
        );
    }

    const NO_ADJACENT_ATTACK: AttackTable = AttackTable::new(&[
        AttackBand {
            max_distance: Reach::Hexes(1),
            dice: None,
        },
        AttackBand {
            max_distance: Reach::Hexes(3),
            dice: Some(Dice::BestOfTwo(D8)),
        },
        AttackBand {
            max_distance: Reach::AnyInSight,
            dice: Some(Dice::One(D6)),
        },
    ]);

    #[test]
    fn a_band_with_no_dice_cannot_attack_at_its_distance() {
        assert_eq!(NO_ADJACENT_ATTACK.dice_at(1), None);
        assert_eq!(NO_ADJACENT_ATTACK.dice_at(2), Some(Dice::BestOfTwo(D8)));
    }

    #[test]
    fn a_band_to_any_distance_in_sight_reaches_10_hexes() {
        assert_eq!(NO_ADJACENT_ATTACK.dice_at(10), Some(Dice::One(D6)));
        assert_eq!(NO_ADJACENT_ATTACK.max_distance(), Reach::AnyInSight);
    }

    #[test]
    fn max_distance_stops_at_the_last_band_with_dice() {
        let table = AttackTable::new(&[
            AttackBand {
                max_distance: Reach::Hexes(1),
                dice: Some(Dice::One(D12)),
            },
            AttackBand {
                max_distance: Reach::AnyInSight,
                dice: None,
            },
        ]);
        assert_eq!(table.max_distance(), Reach::Hexes(1));
        assert_eq!(table.dice_at(2), None);
    }

    #[test]
    #[should_panic(expected = "at least one band that rolls")]
    fn a_table_that_never_rolls_is_rejected() {
        AttackTable::new(&[AttackBand {
            max_distance: Reach::Hexes(1),
            dice: None,
        }]);
    }

    #[test]
    fn rules_lines_list_every_row_of_the_table() {
        assert_eq!(
            EXPLORER_ATTACK.rules_lines(),
            [
                "  1 hex: always hits, crit on 6",
                "  2-3 hexes: hit on 3+, crit on 6",
                "  4-6 hexes: hit on 5+, crit on 6",
            ]
        );
    }

    #[test]
    fn rules_lines_name_other_dice_and_skip_the_nearest_bands_with_no_attack() {
        assert_eq!(NO_ADJACENT_ATTACK.reach_line(), "2+ hexes in sight");
        assert_eq!(
            NO_ADJACENT_ATTACK.rules_lines(),
            [
                "  2-3 hexes: best of 2 d8, hit on 5+, crit on 7+",
                "  4+ hexes: hit on 5+, crit on 6",
            ]
        );
        let table = AttackTable::new(&[
            AttackBand {
                max_distance: Reach::Hexes(1),
                dice: Some(Dice::One(D12)),
            },
            AttackBand {
                max_distance: Reach::Hexes(3),
                dice: Some(Dice::One(D8)),
            },
        ]);
        assert_eq!(
            table.rules_lines(),
            [
                "  1 hex: d12, hit on 5+, crit on 9+",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
            ]
        );
    }

    #[test]
    fn rules_lines_end_with_torrent() {
        let flamer = Attack {
            torrent: true,
            ..EXPLORER_ATTACK
        };
        assert_eq!(
            flamer.rules_lines().last().unwrap(),
            "  also attacks others in the target's hex"
        );
    }

    const VOLLEYS: Attack = Attack {
        volleys: &[
            Volley {
                min_die: 1,
                attacks: 1,
                reroll_misses: false,
            },
            Volley {
                min_die: 4,
                attacks: 2,
                reroll_misses: false,
            },
            Volley {
                min_die: 6,
                attacks: 3,
                reroll_misses: false,
            },
        ],
        ..EXPLORER_ATTACK
    };

    #[test]
    fn a_higher_die_buys_the_volley_of_its_tier() {
        assert_eq!(
            (1..=6)
                .map(|d| VOLLEYS.volley(d).attacks)
                .collect::<Vec<_>>(),
            [1, 1, 1, 2, 2, 3]
        );
        assert_eq!(EXPLORER_ATTACK.volley(6).attacks, 1);
    }

    #[test]
    fn rules_lines_open_with_each_volley_tier() {
        assert_eq!(
            VOLLEYS.rules_lines()[0],
            "  1-3: 1 attack, 4-5: 2 attacks, 6: 3 attacks"
        );
    }

    #[test]
    fn rules_lines_name_a_tier_that_re_rolls_a_miss() {
        let scoped = Attack {
            volleys: &[
                Volley {
                    min_die: 1,
                    attacks: 1,
                    reroll_misses: false,
                },
                Volley {
                    min_die: 4,
                    attacks: 1,
                    reroll_misses: true,
                },
            ],
            ..EXPLORER_ATTACK
        };
        assert_eq!(
            scoped.rules_lines()[0],
            "  1-3: 1 attack, 4-6: 1 attack, re-roll a miss"
        );
    }
}
