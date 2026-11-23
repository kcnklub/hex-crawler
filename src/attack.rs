use crate::rng::Rng;

/// One row of the attack table: attacks out to `max_distance` hexes hit on a d6 roll of
/// `min_hit_roll` or more, and crit on `min_crit_roll` or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackOdds {
    pub max_distance: u32,
    pub min_hit_roll: u8,
    pub min_crit_roll: u8,
}

const ATTACK_ODDS: [AttackOdds; 3] = [
    AttackOdds {
        max_distance: 1,
        min_hit_roll: 1,
        min_crit_roll: 6,
    },
    AttackOdds {
        max_distance: 3,
        min_hit_roll: 3,
        min_crit_roll: 6,
    },
    AttackOdds {
        max_distance: 6,
        min_hit_roll: 5,
        min_crit_roll: 6,
    },
];

const HIT_DAMAGE: i32 = 1;
const CRIT_DAMAGE: i32 = 3;

pub const MAX_ATTACK_DISTANCE: u32 = ATTACK_ODDS[ATTACK_ODDS.len() - 1].max_distance;

const _: () = check_table(&ATTACK_ODDS);

const fn check_table(rows: &[AttackOdds]) {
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
}

/// The odds for an attack at `distance` hexes, or `None` past `MAX_ATTACK_DISTANCE`.
pub fn odds_at(distance: u32) -> Option<AttackOdds> {
    ATTACK_ODDS
        .into_iter()
        .find(|row| distance <= row.max_distance)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Miss,
    Hit,
    Crit,
}

impl Outcome {
    pub fn damage(self) -> i32 {
        match self {
            Outcome::Miss => 0,
            Outcome::Hit => HIT_DAMAGE,
            Outcome::Crit => CRIT_DAMAGE,
        }
    }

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

/// The attack rules the side panel prints, one line per table row. `min_attack_die` is the
/// action die an attack needs.
pub fn rules_lines(min_attack_die: u8) -> Vec<String> {
    let at_least = |face: u8| {
        if face == 6 {
            "6".to_string()
        } else {
            format!("{face}+")
        }
    };
    let header =
        format!("Attack: die {min_attack_die}+, up to {MAX_ATTACK_DISTANCE} hexes in sight");
    let rows = ATTACK_ODDS.iter().scan(1, |min_distance, row| {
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
    });
    let damage = format!("  hit {HIT_DAMAGE} damage, crit {CRIT_DAMAGE}");
    std::iter::once(header)
        .chain(rows)
        .chain([damage])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::doubles::Script;

    fn misses(distance: u32) -> u8 {
        odds_at(distance).unwrap().min_hit_roll - 1
    }

    #[test]
    fn odds_at_uses_the_first_row_that_reaches_the_distance() {
        assert_eq!(odds_at(1), Some(ATTACK_ODDS[0]));
        assert_eq!(odds_at(2), Some(ATTACK_ODDS[1]));
        assert_eq!(odds_at(3), Some(ATTACK_ODDS[1]));
        assert_eq!(odds_at(4), Some(ATTACK_ODDS[2]));
        assert_eq!(odds_at(MAX_ATTACK_DISTANCE), Some(ATTACK_ODDS[2]));
        assert_eq!(odds_at(MAX_ATTACK_DISTANCE + 1), None);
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
            [Outcome::Miss, Outcome::Hit, Outcome::Crit].map(Outcome::damage),
            [0, 1, 3]
        );
    }

    #[test]
    fn roll_draws_one_d6_and_reports_the_face() {
        let mut rng = Script(vec![4, 0]);
        assert_eq!(
            ATTACK_ODDS[1].roll(&mut rng),
            AttackRoll {
                roll: 5,
                outcome: Outcome::Hit
            }
        );
        assert_eq!(rng.0, [0], "one draw per attack");
    }

    #[test]
    fn rules_lines_list_every_row_of_the_table() {
        assert_eq!(
            rules_lines(3),
            [
                "Attack: die 3+, up to 6 hexes in sight",
                "  1 hex: always hits, crit on 6",
                "  2-3 hexes: hit on 3+, crit on 6",
                "  4-6 hexes: hit on 5+, crit on 6",
                "  hit 1 damage, crit 3",
            ]
        );
    }
}
