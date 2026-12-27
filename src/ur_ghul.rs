//! The Ur-Ghul card: its d20 behaviour table, its Pounce action, its claws and its Frenzied
//! rule.

use crate::attack::{Attack, AttackBand, AttackTable, D8, Dice, Reach, WeaponKind};
use crate::encounter::Size;
use crate::enemy::{Card, Column::*, Weapon};
use crate::enemy_turn::{Action, CHARGE, Condition, FALL_BACK, HOLD, ONSLAUGHT, RUSH, SNEAK, Step};

/// A house rule: no source gives the Ur-Ghul card's weapon. Claws reach an adjacent explorer and
/// roll one d8, 1 damage on a hit and 2 on a crit.
const CLAWS: Attack = Attack {
    weapon: WeaponKind::Claws,
    table: AttackTable::new(&[AttackBand {
        max_distance: Reach::Hexes(1),
        dice: Some(Dice::One(D8)),
    }]),
    hit_damage: 1,
    crit_damage: 2,
    volleys: &[],
    torrent: false,
};

pub const POUNCE: Action = Action {
    name: "Pounce",
    rules: "Makes an Onslaught when next to an explorer it sees, or else a Charge; either way each attack roll that misses is rolled again.",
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
    max_wounds: 3,
    size: Size::Small,
    max_move_distance: 3,
    columns: &[
        (Hidden, &[(3, HOLD), (9, SNEAK), (19, CHARGE), (20, RUSH)]),
        (Engaged, &[(6, FALL_BACK), (19, ONSLAUGHT), (20, POUNCE)]),
        (Close, &[(6, FALL_BACK), (19, CHARGE), (20, POUNCE)]),
        (Other, &[(9, FALL_BACK), (20, RUSH)]),
    ],
    weapon_name: "Claws",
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
    use crate::board::Traffic;
    use crate::drone::Threat;
    use crate::encounter::{Kind, Unit};
    use crate::enemy::Column;
    use crate::enemy_turn::Action;
    use crate::enemy_turn::testing::*;
    use crate::hex::Hex;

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
    fn the_card_reads_move_3_hp_3_small_three_rolls_and_d8_claws_at_1_hex() {
        assert_eq!(
            (CARD.max_move_distance, CARD.max_wounds, CARD.size),
            (3, 3, Size::Small)
        );
        assert_eq!(CARD.rolls_per_attack, 3, "Frenzied");
        assert_eq!(CARD.weapon.max_reach(), 1);
        for level in 0..=3 {
            let threat = Threat::try_from(level).unwrap();
            let claws = CARD.weapon.attack(threat);
            assert_eq!(CARD.weapon.faces(threat), 8, "the claws ignore the threat");
            assert_eq!(
                (claws.damage(Outcome::Hit), claws.damage(Outcome::Crit)),
                (1, 2)
            );
        }
    }

    #[test]
    fn a_hidden_ur_ghul_holds_on_a_low_roll() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::UR_GHUL, Hex::new(0, -2)),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(3)]);
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 3 (Hidden): Hold"));
        assert_eq!(encounter.unit(2).unwrap().pos, Hex::new(0, -2));
    }

    #[test]
    fn a_sneaking_ur_ghul_gets_up_to_3_hexes_closer_unseen() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(4, -2);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::UR_GHUL, start),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(4)]);
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 4 (Hidden): Sneak"));
        let end = encounter.unit(2).unwrap().pos;
        let walk = encounter
            .board
            .walk_distances(&[explorer], u32::MAX, &Traffic::default());
        assert!(walk[&end] < walk[&start], "{end:?} is no closer");
        assert!(start.distance(end) <= 3, "{end:?} is past a move of 3");
        assert!(
            !encounter.board.has_line_of_sight(explorer, end),
            "{end:?} is seen"
        );
    }

    #[test]
    fn a_hidden_ur_ghul_out_of_reach_charges_twice_and_does_not_attack() {
        let units = vec![
            Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            Unit::new(2, Kind::UR_GHUL, Hex::new(0, -2)),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(10)]);
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 10 (Hidden): Charge"));
        assert_eq!(count_logged(&encounter, "Ur-Ghul 2 charges"), 2);
        assert_eq!(
            encounter.unit(2).unwrap().pos,
            Hex::new(6, -2),
            "two moves of 3"
        );
        assert_eq!(wounds(&encounter, 1), (0, 0));
    }

    #[test]
    fn a_close_ur_ghul_charges_next_to_an_explorer_and_attacks_three_times() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(3)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![d20(10), d6(5), defence(1), d6(7), defence(1), d6(1)],
        );
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 10 (Close): Charge"));
        assert_eq!(count_logged(&encounter, "Ur-Ghul 2 charges"), 1);
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert!(logged(&encounter, "Ur-Ghul 2 hits Explorer 1 (rolled 5)"));
        assert!(logged(&encounter, "Ur-Ghul 2 crits Explorer 1 (rolled 7)"));
        assert!(logged(&encounter, "Ur-Ghul 2 misses Explorer 1 (rolled 1)"));
        assert_eq!(wounds(&encounter, 1), (1, 1));
    }

    #[test]
    fn an_ur_ghul_in_the_open_rushes_then_charges_into_an_attack() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(7)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![d20(10), d6(5), defence(1), d6(1), d6(1)],
        );
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 10 (Other): Rush"));
        let moves: Vec<&str> = encounter
            .log
            .iter()
            .filter(|l| *l == "Ur-Ghul 2 rushes" || *l == "Ur-Ghul 2 charges")
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(moves, ["Ur-Ghul 2 rushes", "Ur-Ghul 2 charges"]);
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert_eq!(wounds(&encounter, 1), (1, 0));
    }

    #[test]
    fn an_engaged_ur_ghul_falls_back_up_to_6_hexes_out_of_sight() {
        let explorer = Hex::new(6, 0);
        let start = Hex::new(6, -1);
        let units = vec![
            Unit::new(1, Kind::Explorer, explorer),
            Unit::new(2, Kind::UR_GHUL, start),
        ];
        let mut encounter = table(hook_board(), units);
        acts(&mut encounter, 2, vec![d20(4)]);
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 4 (Engaged): Fall back"));
        let end = encounter.unit(2).unwrap().pos;
        assert!(!encounter.board.has_line_of_sight(explorer, end), "{end:?}");
        let walk = encounter
            .board
            .walk_distances(&[start], u32::MAX, &Traffic::default());
        assert!(walk[&end] <= 6, "{end:?} is past twice a move of 3");
        assert_eq!(wounds(&encounter, 1), (0, 0));
    }

    #[test]
    fn an_ur_ghul_with_nowhere_to_hide_attacks_three_times_instead() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![d20(1), d6(7), defence(1), d6(5), defence(1), d6(1)],
        );
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 1 (Engaged): Fall back"));
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert_eq!(wounds(&encounter, 1), (1, 1));
    }

    #[test]
    fn onslaught_is_two_frenzied_attacks_and_a_kill_passes_the_rest_to_the_next_explorer() {
        let units = vec![
            out_of_wounds(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(2)),
            Unit::new(3, Kind::UR_GHUL, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        let draws = vec![
            d20(7),
            d6(7),
            defence(1),
            d6(5),
            defence(1),
            d6(1),
            d6(1),
            d6(1),
            d6(7),
            defence(1),
        ];
        acts(&mut encounter, 3, draws);
        assert!(logged(&encounter, "Ur-Ghul 3 rolls 7 (Engaged): Onslaught"));
        assert!(logged(&encounter, "Ur-Ghul 3 crits Explorer 1 (rolled 7)"));
        assert!(
            encounter.unit(1).is_none(),
            "explorer 1 is removed from the board"
        );
        assert!(logged(&encounter, "Ur-Ghul 3 hits Explorer 2 (rolled 5)"));
        assert!(logged(&encounter, "Ur-Ghul 3 crits Explorer 2 (rolled 7)"));
        assert_eq!(wounds(&encounter, 2), (1, 1));
    }

    #[test]
    fn frenzied_rolls_stop_when_no_explorer_is_left_in_reach() {
        let units = vec![
            out_of_wounds(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::Explorer, h(10)),
            Unit::new(3, Kind::UR_GHUL, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(&mut encounter, 3, vec![d20(7), d6(7), defence(1)]);
        assert!(
            encounter.unit(1).is_none(),
            "explorer 1 is removed from the board"
        );
        let strikes = encounter
            .log
            .iter()
            .filter(|l| l.text.starts_with("Ur-Ghul 3 ") && l.text.contains(" Explorer "))
            .count();
        assert_eq!(strikes, 1, "no roll is made with nobody in reach");
        assert_eq!(wounds(&encounter, 2), (0, 0));
    }

    #[test]
    fn pounce_next_to_an_explorer_is_an_onslaught_that_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(1)),
        ];
        let mut encounter = table(line_board(12), units);
        let draws = vec![
            d20(20),
            d6(1),
            d6(5),
            defence(1),
            d6(2),
            d6(3),
            d6(4),
            d6(1),
            d6(1),
            d6(7),
            defence(1),
            d6(1),
            d6(1),
            d6(1),
            d6(1),
        ];
        acts(&mut encounter, 2, draws);
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 20 (Engaged): Pounce"));
        assert!(logged(
            &encounter,
            "Ur-Ghul 2 hits Explorer 1 (re-rolled 5)"
        ));
        assert!(logged(
            &encounter,
            "Ur-Ghul 2 crits Explorer 1 (re-rolled 7)"
        ));
        assert_eq!(count_logged(&encounter, "Ur-Ghul 2 charges"), 0);
        assert_eq!(wounds(&encounter, 1), (1, 1));
    }

    #[test]
    fn pounce_out_of_reach_charges_and_re_rolls_each_miss() {
        let units = vec![
            Unit::new(1, Kind::Explorer, h(0)),
            Unit::new(2, Kind::UR_GHUL, h(3)),
        ];
        let mut encounter = table(line_board(12), units);
        acts(
            &mut encounter,
            2,
            vec![
                d20(20),
                d6(1),
                d6(5),
                defence(1),
                d6(5),
                defence(1),
                d6(5),
                defence(1),
            ],
        );
        assert!(logged(&encounter, "Ur-Ghul 2 rolls 20 (Close): Pounce"));
        assert!(logged(&encounter, "Ur-Ghul 2 charges"));
        assert_eq!(encounter.unit(2).unwrap().pos, h(1));
        assert!(logged(
            &encounter,
            "Ur-Ghul 2 hits Explorer 1 (re-rolled 5)"
        ));
        assert_eq!(wounds(&encounter, 1), (3, 0));
    }
}
