//! The Negavolt Cultist card: its d20 behaviour table, its Electro-Goad and its wound
//! save, the Voltagheist Field.

use crate::attack::{Attack, AttackBand, AttackTable, D8, Dice, Reach};
use crate::enemy::{Card, Column::*, Weapon, WoundSave};
use crate::enemy_turn::{ADVANCE, Action, CHARGE, Condition, HOLD, ONSLAUGHT, RUSH, Step};
use crate::game::Size;

const ELECTRO_GOAD: Attack = Attack {
    table: AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(1),
        dice: Some(Dice::One(D8)),
    }]),
    hit_damage: 1,
    crit_damage: 2,
    volleys: &[],
    torrent: false,
};

/// Heals 1 hp when wounded, or else makes an Advance.
pub const RECHARGE: Action = Action {
    name: "Recharge",
    steps: &[Step::If {
        when: Condition::Wounded,
        then: &[Step::Heal {
            hp: 1,
            verb: "recharges",
        }],
        otherwise: &[Step::Do {
            action: &ADVANCE,
            reroll_misses: false,
        }],
    }],
};

/// An Onslaught that re-rolls each miss.
pub const FURY: Action = Action {
    name: "Fury",
    steps: &[Step::Do {
        action: &ONSLAUGHT,
        reroll_misses: true,
    }],
};

pub const CARD: Card = Card {
    name: "Negavolt Cultist",
    plural: "Negavolt Cultists",
    label: "NC",
    max_hp: 2,
    size: Size::Large,
    max_move_distance: 3,
    columns: &[
        (
            Hidden,
            &[(3, RECHARGE), (6, HOLD), (19, CHARGE), (20, RUSH)],
        ),
        (Engaged, &[(3, RECHARGE), (19, ONSLAUGHT), (20, FURY)]),
        (Other, &[(3, RECHARGE), (19, CHARGE), (20, RUSH)]),
    ],
    weapon: Weapon::Fixed(ELECTRO_GOAD),
    rolls_per_attack: 1,
    raises_threat_when_destroyed: false,
    wound_save: Some(VOLTAGHEIST_FIELD),
};

const VOLTAGHEIST_FIELD: WoundSave = WoundSave {
    min_total: 20,
    bonus_per_nearby_same_kind: 2,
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
            [Hidden, Engaged, Other],
            "no In cover or Close column"
        );
        let column = |c| (1..=20).map(|r| CARD.behaviour(c, r)).collect::<Vec<_>>();
        let spread = |runs: &[(usize, Action)]| {
            runs.iter()
                .flat_map(|&(n, a)| std::iter::repeat_n(a, n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            column(Hidden),
            spread(&[(3, RECHARGE), (3, HOLD), (13, CHARGE), (1, RUSH)])
        );
        assert_eq!(
            column(Engaged),
            spread(&[(3, RECHARGE), (16, ONSLAUGHT), (1, FURY)])
        );
        assert_eq!(
            column(Other),
            spread(&[(3, RECHARGE), (16, CHARGE), (1, RUSH)])
        );
    }

    #[test]
    fn the_card_reads_move_3_hp_2_large_one_roll_and_a_d8_goad_at_1_hex() {
        assert_eq!(
            (CARD.max_move_distance, CARD.max_hp, CARD.size),
            (3, 2, Size::Large)
        );
        assert_eq!(
            (CARD.rolls_per_attack, CARD.raises_threat_when_destroyed),
            (1, false),
            "one roll, and the threat stays when it dies"
        );
        assert_eq!(CARD.weapon.max_reach(), 1);
        for level in 0..=3 {
            let threat = Threat::try_from(level).unwrap();
            let goad = CARD.weapon.attack(threat);
            assert_eq!(CARD.weapon.faces(threat), 8, "the goad ignores the threat");
            assert_eq!(
                (goad.damage(Outcome::Hit), goad.damage(Outcome::Crit)),
                (1, 2)
            );
            assert!(goad.volleys.is_empty() && !goad.torrent);
        }
    }

    #[test]
    fn the_rules_line_reads_one_attack_of_d8_at_1_hex() {
        assert_eq!(
            CARD.rules_line(Threat::default()),
            "Negavolt Cultists: move 3, 1 attack of d8 at 1 hex"
        );
    }
}
