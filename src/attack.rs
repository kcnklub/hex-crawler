use crate::rng::Rng;

/// One row of an attack table: attacks out to `max_distance` hexes hit on a d6 roll of
/// `min_hit_roll` or more, and crit on `min_crit_roll` or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackOdds {
    pub max_distance: u32,
    pub min_hit_roll: u8,
    pub min_crit_roll: u8,
}

/// The odds of one attack, nearest row first. Built only by `AttackTable::new`, so a bad table
/// in a const fails the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackTable {
    rows: &'static [AttackOdds],
}

impl AttackTable {
    pub const fn new(rows: &'static [AttackOdds]) -> AttackTable {
        assert!(
            !rows.is_empty() && rows[0].max_distance >= 1,
            "the first row must reach an adjacent enemy"
        );
        let mut i = 0;
        while i < rows.len() {
            let row = rows[i];
            assert!(
                1 <= row.min_hit_roll
                    && row.min_hit_roll <= row.min_crit_roll
                    && row.min_crit_roll <= 6,
                "rolls must be d6 faces and a crit must also be a hit"
            );
            if i > 0 {
                let nearer = rows[i - 1];
                assert!(
                    row.max_distance > nearer.max_distance,
                    "rows must reach farther in order"
                );
                assert!(
                    row.min_hit_roll >= nearer.min_hit_roll,
                    "miss chance must not fall with distance"
                );
            }
            i += 1;
        }
        AttackTable { rows }
    }

    pub const fn max_distance(self) -> u32 {
        self.rows[self.rows.len() - 1].max_distance
    }

    /// The odds for an attack at `distance` hexes, or `None` past `max_distance`.
    pub fn odds_at(self, distance: u32) -> Option<AttackOdds> {
        self.rows
            .iter()
            .copied()
            .find(|row| distance <= row.max_distance)
    }

    /// One side-panel line per row, such as "  2-3 hexes: hit on 3+, crit on 6".
    pub fn rules_lines(self) -> Vec<String> {
        let at_least = |face: u8| {
            if face == 6 {
                "6".to_string()
            } else {
                format!("{face}+")
            }
        };
        self.rows
            .iter()
            .scan(1, |min_distance, row| {
                let distance = match (*min_distance, row.max_distance) {
                    (1, 1) => "1 hex".to_string(),
                    (lo, hi) if lo == hi => format!("{hi} hexes"),
                    (lo, hi) => format!("{lo}-{hi} hexes"),
                };
                *min_distance = row.max_distance + 1;
                let hit = if row.min_hit_roll == 1 {
                    "always hits".to_string()
                } else {
                    format!("hit on {}", at_least(row.min_hit_roll))
                };
                Some(format!(
                    "  {distance}: {hit}, crit on {}",
                    at_least(row.min_crit_roll)
                ))
            })
            .collect()
    }
}

/// An attack: its odds by distance and the damage a hit and a crit deal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attack {
    pub table: AttackTable,
    pub hit_damage: i32,
    pub crit_damage: i32,
}

impl Attack {
    pub fn damage(self, outcome: Outcome) -> i32 {
        match outcome {
            Outcome::Miss => 0,
            Outcome::Hit => self.hit_damage,
            Outcome::Crit => self.crit_damage,
        }
    }

    /// The side-panel lines for the table rows and the damage.
    pub fn rules_lines(self) -> Vec<String> {
        let damage = format!(
            "  hit {} damage, crit {}",
            self.hit_damage, self.crit_damage
        );
        self.table
            .rules_lines()
            .into_iter()
            .chain([damage])
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub roll: u8,
    pub outcome: Outcome,
}

impl AttackOdds {
    pub fn outcome(self, roll: u8) -> Outcome {
        if roll >= self.min_crit_roll {
            Outcome::Crit
        } else if roll >= self.min_hit_roll {
            Outcome::Hit
        } else {
            Outcome::Miss
        }
    }

    pub fn roll(self, rng: &mut impl Rng) -> AttackRoll {
        let roll = rng.d6();
        AttackRoll {
            roll,
            outcome: self.outcome(roll),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::EXPLORER_ATTACK;
    use crate::rng::doubles::Script;

    const TABLE: AttackTable = EXPLORER_ATTACK.table;

    fn misses(distance: u32) -> u8 {
        TABLE.odds_at(distance).unwrap().min_hit_roll - 1
    }

    #[test]
    fn odds_at_uses_the_first_row_that_reaches_the_distance() {
        assert_eq!(TABLE.odds_at(1), Some(TABLE.rows[0]));
        assert_eq!(TABLE.odds_at(2), Some(TABLE.rows[1]));
        assert_eq!(TABLE.odds_at(3), Some(TABLE.rows[1]));
        assert_eq!(TABLE.odds_at(4), Some(TABLE.rows[2]));
        assert_eq!(TABLE.max_distance(), 6);
        assert_eq!(TABLE.odds_at(6), Some(TABLE.rows[2]));
        assert_eq!(TABLE.odds_at(7), None);
    }

    #[test]
    fn miss_chance_rises_with_distance() {
        assert!(misses(2) > misses(1));
        assert_eq!(misses(2), misses(3));
        assert!(misses(4) > misses(3));
    }

    #[test]
    fn outcome_reads_each_face_against_the_row() {
        let odds = AttackOdds {
            max_distance: 3,
            min_hit_roll: 3,
            min_crit_roll: 6,
        };
        let faces: Vec<Outcome> = (1..=6).map(|f| odds.outcome(f)).collect();
        use Outcome::{Crit, Hit, Miss};
        assert_eq!(faces, [Miss, Miss, Hit, Hit, Hit, Crit]);
    }

    #[test]
    fn a_crit_deals_three_a_hit_one_a_miss_nothing() {
        assert_eq!(
            [Outcome::Miss, Outcome::Hit, Outcome::Crit].map(|o| EXPLORER_ATTACK.damage(o)),
            [0, 1, 3]
        );
    }

    #[test]
    fn roll_draws_one_d6_and_reports_the_face() {
        let mut rng = Script(vec![4, 0]);
        assert_eq!(
            TABLE.rows[1].roll(&mut rng),
            AttackRoll {
                roll: 5,
                outcome: Outcome::Hit
            }
        );
        assert_eq!(rng.0, [0], "one draw per attack");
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
}
