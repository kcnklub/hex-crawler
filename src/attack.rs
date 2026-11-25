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
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no explorer rolls it yet; tests cover it")
)]
pub const D8: ActionDie = ActionDie {
    faces: 8,
    miss_faces: 4,
    hit_faces: 2,
};
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no explorer rolls it yet; tests cover it")
)]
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

    fn rules(self) -> String {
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
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no explorer rolls it yet; tests cover it")
    )]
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

    const fn die(self) -> ActionDie {
        match self {
            Dice::One(die) | Dice::BestOfTwo(die) => die,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Hexes(u32),
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no explorer rolls it yet; tests cover it")
    )]
    AnyInSight,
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

    pub fn rules_lines(self) -> Vec<String> {
        self.bands
            .iter()
            .scan(1, |min_distance, band| {
                let distance = match (*min_distance, band.max_distance) {
                    (lo, Reach::AnyInSight) => format!("{lo}+ hexes"),
                    (1, Reach::Hexes(1)) => "1 hex".to_string(),
                    (lo, Reach::Hexes(hi)) if lo == hi => format!("{hi} hexes"),
                    (lo, Reach::Hexes(hi)) => format!("{lo}-{hi} hexes"),
                };
                if let Reach::Hexes(max) = band.max_distance {
                    *min_distance = max + 1;
                }
                let rules = band.dice.map_or("no attack".to_string(), Dice::rules);
                Some(format!("  {distance}: {rules}"))
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volley {
    pub min_die: u8,
    pub attacks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attack {
    pub table: AttackTable,
    pub hit_damage: i32,
    pub crit_damage: i32,
    pub volleys: &'static [Volley],
}

impl Attack {
    pub fn attacks(self, die: u8) -> u32 {
        self.volleys
            .iter()
            .filter(|v| die >= v.min_die)
            .max_by_key(|v| v.min_die)
            .map_or(1, |v| v.attacks)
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
                format!("{dies}: {} {noun}", v.attacks)
            })
            .collect();
        Some(format!("  {}", parts.join(", ")))
    }

    pub fn damage(self, outcome: Outcome) -> i32 {
        match outcome {
            Outcome::Miss => 0,
            Outcome::Hit => self.hit_damage,
            Outcome::Crit => self.crit_damage,
        }
    }

    pub fn rules_lines(self) -> Vec<String> {
        let damage = format!(
            "  hit {} damage, crit {}",
            self.hit_damage, self.crit_damage
        );
        self.volley_line()
            .into_iter()
            .chain(self.table.rules_lines())
            .chain([damage])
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
    fn rules_lines_list_every_row_of_the_table_then_the_damage() {
        assert_eq!(
            EXPLORER_ATTACK.rules_lines(),
            [
                "  1 hex: always hits, crit on 6",
                "  2-3 hexes: hit on 3+, crit on 6",
                "  4-6 hexes: hit on 5+, crit on 6",
                "  hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn rules_lines_name_other_dice_and_bands_with_no_attack() {
        assert_eq!(
            NO_ADJACENT_ATTACK.rules_lines(),
            [
                "  1 hex: no attack",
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

    const VOLLEYS: Attack = Attack {
        volleys: &[
            Volley {
                min_die: 1,
                attacks: 1,
            },
            Volley {
                min_die: 4,
                attacks: 2,
            },
            Volley {
                min_die: 6,
                attacks: 3,
            },
        ],
        ..EXPLORER_ATTACK
    };

    #[test]
    fn a_higher_die_buys_the_volley_of_its_tier() {
        assert_eq!(
            (1..=6).map(|d| VOLLEYS.attacks(d)).collect::<Vec<_>>(),
            [1, 1, 1, 2, 2, 3]
        );
        assert_eq!(EXPLORER_ATTACK.attacks(6), 1);
    }

    #[test]
    fn rules_lines_open_with_each_volley_tier() {
        assert_eq!(
            VOLLEYS.rules_lines()[0],
            "  1-3: 1 attack, 4-5: 2 attacks, 6: 3 attacks"
        );
    }
}
