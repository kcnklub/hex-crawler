//! The Ur-Ghul card: its d20 behaviour table, its claws and its Frenzied rule.

use crate::attack::{Attack, AttackBand, AttackTable, D6, Dice, Reach};
use crate::enemy::{Action::*, Card, Column::*, Weapon};
use crate::game::Size;
use crate::roster::Rgb;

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

pub const CARD: Card = Card {
    name: "Ur-Ghul",
    plural: "Ur-Ghuls",
    label: "UG",
    color: Rgb(150, 190, 215),
    max_hp: 3,
    size: Size::Small,
    max_move_distance: 3,
    columns: &[
        (Hidden, &[(3, Hold), (9, Sneak), (19, Charge), (20, Rush)]),
        (Engaged, &[(6, FallBack), (19, Onslaught), (20, Pounce)]),
        (Close, &[(6, FallBack), (19, Charge), (20, Pounce)]),
        (Other, &[(9, FallBack), (20, Rush)]),
    ],
    weapon: Weapon::Fixed(CLAWS),
    // Frenzied: each time an Ur-Ghul attacks, it makes three attacks.
    rolls_per_attack: 3,
    raises_threat_when_destroyed: false,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::Outcome;
    use crate::drone::Threat;
    use crate::enemy::{Action, Column};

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
            spread(&[(3, Hold), (6, Sneak), (10, Charge), (1, Rush)])
        );
        assert_eq!(
            column(Engaged),
            spread(&[(6, FallBack), (13, Onslaught), (1, Pounce)])
        );
        assert_eq!(
            column(Close),
            spread(&[(6, FallBack), (13, Charge), (1, Pounce)])
        );
        assert_eq!(column(Other), spread(&[(9, FallBack), (11, Rush)]));
    }

    #[test]
    fn the_card_reads_move_3_hp_3_small_three_rolls_and_d6_claws_at_1_hex() {
        assert_eq!(
            (CARD.max_move_distance, CARD.max_hp, CARD.size),
            (3, 3, Size::Small)
        );
        assert_eq!(CARD.rolls_per_attack, 3, "Frenzied");
        assert!(!CARD.raises_threat_when_destroyed);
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
