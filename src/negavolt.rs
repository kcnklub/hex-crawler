//! The Negavolt Cultist card: its d20 behaviour table, its Recharge and Fury actions, its
//! Electro-Goad and its wound save, the Voltagheist Field.

use crate::attack::{Attack, AttackBand, AttackTable, D8, Dice, Reach, WeaponKind};
use crate::encounter::Size;
use crate::enemy::{Card, Column::*, Weapon, WoundSave};
use crate::enemy_turn::{ADVANCE, Action, CHARGE, Condition, HOLD, ONSLAUGHT, RUSH, Step};

const ELECTRO_GOAD: Attack = Attack {
    weapon: WeaponKind::Blade,
    table: AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(1),
        dice: Some(Dice::One(D8)),
    }]),
    hit_damage: 1,
    crit_damage: 2,
    volleys: &[],
    torrent: false,
};

pub const RECHARGE: Action = Action {
    name: "Recharge",
    rules: "Removes 1 of its wounds when it has taken any, or else makes an Advance.",
    steps: &[Step::If {
        when: Condition::Wounded,
        then: &[Step::Heal {
            wounds: 1,
            verb: "recharges",
        }],
        otherwise: &[Step::Do {
            action: &ADVANCE,
            reroll_misses: false,
        }],
    }],
};

pub const FURY: Action = Action {
    name: "Fury",
    rules: "Makes an Onslaught that re-rolls each miss.",
    steps: &[Step::Do {
        action: &ONSLAUGHT,
        reroll_misses: true,
    }],
};

pub const CARD: Card = Card {
    name: "Negavolt Cultist",
    plural: "Negavolt Cultists",
    label: "NC",
    max_wounds: 2,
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
    weapon_name: "Electro-goad",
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
    use crate::encounter::{Kind, Throw, Unit};
    use crate::enemy::Column;
    use crate::enemy_turn::Action;
    use crate::enemy_turn::testing::*;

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
            (CARD.max_move_distance, CARD.max_wounds, CARD.size),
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

    #[test]
    fn recharge_heals_a_wounded_negavolt_cultist_by_1() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            wounded(2, Kind::NEGAVOLT, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(2)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 2 (Engaged): Recharge"
        ));
        assert!(logged(&encounter, "Negavolt Cultist 2 recharges"));
        assert_eq!(
            (wounds(&encounter, 1), enemy_wounds(&encounter, 2)),
            ((0, 0), 0)
        );
    }

    #[test]
    fn recharge_at_full_hp_advances_and_attacks() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::NEGAVOLT, h(3)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 2, vec![d20(1), d6(5), defence(1)]);
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 1 (Other): Recharge"
        ));
        assert!(!logged(&encounter, "Negavolt Cultist 2 recharges"));
        assert!(logged(&encounter, "Negavolt Cultist 2 advances"));
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 hits Explorer 1 (rolled 5)"
        ));
        assert_eq!(
            (wounds(&encounter, 1), enemy_wounds(&encounter, 2)),
            ((1, 0), 0)
        );
    }

    #[test]
    fn fury_is_an_onslaught_that_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::NEGAVOLT, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![d20(20), d6(1), d6(5), defence(1), d6(4), d6(7), defence(1)],
        );
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 rolls 20 (Engaged): Fury"
        ));
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 hits Explorer 1 (re-rolled 5)"
        ));
        assert!(logged(
            &encounter,
            "Negavolt Cultist 2 crits Explorer 1 (re-rolled 7)"
        ));
        assert_eq!(
            wounds(&encounter, 1),
            (1, 1),
            "its crit for 2 is still one grievous wound"
        );
        let faces: Vec<Vec<(u8, Outcome, bool)>> = (encounter.strikes.iter())
            .map(|s| {
                (s.throws.iter())
                    .filter_map(|&t| match t {
                        Throw::Attack {
                            face,
                            outcome,
                            reroll,
                            ..
                        } => Some((face, outcome, reroll)),
                        Throw::Defence { .. } => None,
                        Throw::Save { .. } => panic!("an explorer rolls no wound save"),
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            faces,
            [
                [(1, Outcome::Miss, false), (5, Outcome::Hit, true)],
                [(4, Outcome::Miss, false), (7, Outcome::Crit, true)],
            ],
            "each strike shows its miss and then its re-roll, before the defence roll"
        );
    }
}
