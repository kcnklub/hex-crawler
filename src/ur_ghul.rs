//! The Ur-Ghul card: its d20 behaviour table, its claws and its Frenzied rule.

use crate::attack::{Attack, AttackBand, AttackTable, D6, Dice, Reach};
use crate::enemy::{Card, Column::*, Weapon};
use crate::enemy_turn::{Action, CHARGE, Condition, FALL_BACK, HOLD, ONSLAUGHT, RUSH, SNEAK, Step};
use crate::game::Size;

/// A house rule: no source gives the Ur-Ghul card's weapon. Claws reach an adjacent explorer and
/// roll one d6, 1 damage on a hit and 2 on a crit.
const CLAWS: Attack = Attack {
    table: AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(1),
        dice: Some(Dice::One(D6)),
    }]),
    hit_damage: 1,
    crit_damage: 2,
    volleys: &[],
    torrent: false,
};

/// An Onslaught when next to an explorer, else a Charge. Either way each miss is rolled again.
pub const POUNCE: Action = Action {
    name: "Pounce",
    steps: &[Step::If {
        when: Condition::Engaged,
        then: &[Step::Do {
            action: &ONSLAUGHT,
            reroll_misses: true,
        }],
        otherwise: &[Step::Do {
            action: &CHARGE,
            reroll_misses: true,
        }],
    }],
};

pub const CARD: Card = Card {
    name: "Ur-Ghul",
    plural: "Ur-Ghuls",
    label: "UG",
    max_hp: 3,
    size: Size::Small,
    max_move_distance: 3,
    columns: &[
        (Hidden, &[(3, HOLD), (9, SNEAK), (19, CHARGE), (20, RUSH)]),
        (Engaged, &[(6, FALL_BACK), (19, ONSLAUGHT), (20, POUNCE)]),
        (Close, &[(6, FALL_BACK), (19, CHARGE), (20, POUNCE)]),
        (Other, &[(9, FALL_BACK), (20, RUSH)]),
    ],
    weapon: Weapon::Fixed(CLAWS),
    // Frenzied: each time an Ur-Ghul attacks, it makes three attacks.
    rolls_per_attack: 3,
    raises_threat_when_destroyed: false,
    wound_save: None,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::Outcome;
    use crate::drone::Threat;
    use crate::enemy::Column;
    use crate::enemy_turn::Action;

    #[test]
    fn the_table_matches_the_card() {
        let columns: Vec<Column> = CARD.columns.iter().map(|&(c, _)| c).collect();
        assert_eq!(
            columns,
            [Hidden, Engaged, Close, Other],
            "no In cover column"
        );
        let column = |c| (1..=20).map(|r| CARD.behaviour(c, r)).collect::<Vec<_>>();
        let spread = |runs: &[(usize, Action)]| {
            runs.iter()
                .flat_map(|&(n, a)| std::iter::repeat_n(a, n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            column(Hidden),
            spread(&[(3, HOLD), (6, SNEAK), (10, CHARGE), (1, RUSH)])
        );
        assert_eq!(
            column(Engaged),
            spread(&[(6, FALL_BACK), (13, ONSLAUGHT), (1, POUNCE)])
        );
        assert_eq!(
            column(Close),
            spread(&[(6, FALL_BACK), (13, CHARGE), (1, POUNCE)])
        );
        assert_eq!(column(Other), spread(&[(9, FALL_BACK), (11, RUSH)]));
    }

    #[test]
    fn the_card_reads_move_3_hp_3_small_three_rolls_and_d6_claws_at_1_hex() {
        assert_eq!(
            (CARD.max_move_distance, CARD.max_hp, CARD.size),
            (3, 3, Size::Small)
        );
        assert_eq!(CARD.rolls_per_attack, 3, "Frenzied");
        assert_eq!(CARD.weapon.max_reach(), 1);
        for level in 0..=3 {
            let threat = Threat::try_from(level).unwrap();
            let claws = CARD.weapon.attack(threat);
            assert_eq!(CARD.weapon.faces(threat), 6, "the claws ignore the threat");
            assert_eq!(
                (claws.damage(Outcome::Hit), claws.damage(Outcome::Crit)),
                (1, 2)
            );
        }
    }
}
