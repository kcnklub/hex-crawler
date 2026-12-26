//! What every enemy card holds: stats, a d20 behaviour table, a weapon and special rules.

use crate::attack::{Attack, Reach};
use crate::drone::{self, Threat};
use crate::encounter::{Role, Size, Stats};
use crate::enemy_turn::{Action, Step};
use crate::negavolt;
use crate::rng::Rng;
use crate::roster::{MAX_LABEL_LEN, Rgb, same_str};
use crate::ur_ghul;

/// Every enemy card. Each group in a new encounter is all one of these.
pub const CARDS: Cards = Cards::new(&[drone::CARD, ur_ghul::CARD, negavolt::CARD]);

const ENEMY_COLOR: Rgb = Rgb(230, 89, 77);

/// One column's `(highest d20 roll, action)` bands, lowest rolls first.
pub type Bands = &'static [(u8, Action)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub name: &'static str,
    /// The kind named as a group, as in "Drones".
    pub plural: &'static str,
    /// Never the same as an explorer's roster label.
    pub label: &'static str,
    pub max_wounds: usize,
    pub size: Size,
    pub max_move_distance: u32,
    /// The card's columns in the order they are checked. The first whose situation holds is
    /// read. The last is always `Other`.
    pub columns: &'static [(Column, Bands)],
    pub weapon_name: &'static str,
    pub weapon: Weapon,
    pub rolls_per_attack: u32,
    pub raises_threat_when_destroyed: bool,
    pub wound_save: Option<WoundSave>,
}

/// A d20 rolled each time a hit or crit would deal damage to a unit of this card. The whole
/// damage is negated when the roll plus its bonus reaches `min_total`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WoundSave {
    pub min_total: u8,
    /// Added for each other unit of the same card within 1 hex of the struck one.
    pub bonus_per_nearby_same_kind: u8,
}

impl Card {
    pub fn stats(&'static self) -> Stats {
        Stats {
            name: self.name,
            size: self.size,
            role: Role::Enemy(self),
            color: ENEMY_COLOR,
            label: self.label,
        }
    }

    /// The action a d20 `roll` of 1 to 20 gives in `column`, one of this card's columns.
    pub fn behaviour(&self, column: Column, roll: u8) -> Action {
        let (_, bands) = self
            .columns
            .iter()
            .find(|&&(c, _)| c == column)
            .expect("a column on the card");
        bands
            .iter()
            .find(|&&(max_roll, _)| roll <= max_roll)
            .map(|&(_, action)| action)
            .expect("the bands of every column reach 20")
    }

    #[cfg(test)]
    /// The card in one line, as in "Drones: move 2, threat 0 (d6)" or
    /// "Ur-Ghuls: move 3, 3 attacks of d6 at 1 hex".
    pub fn rules_line(&self, threat: Threat) -> String {
        let faces = self.weapon.faces(threat);
        let attack = match self.weapon {
            Weapon::Fixed(_) => {
                let reach = self.weapon.max_reach();
                let hexes = if reach == 1 { "hex" } else { "hexes" };
                let rolls = self.rolls_per_attack;
                let attacks = if rolls == 1 { "attack" } else { "attacks" };
                format!("{rolls} {attacks} of d{faces} at {reach} {hexes}")
            }
            Weapon::ByThreat(_) => format!("threat {} (d{faces})", threat.level()),
        };
        format!("{}: move {}, {attack}", self.plural, self.max_move_distance)
    }
}

/// Every enemy card, checked when the game is built so a broken card stops the build.
#[derive(Clone, Copy, Debug)]
pub struct Cards {
    cards: &'static [Card],
}

impl Cards {
    pub const fn new(cards: &'static [Card]) -> Cards {
        assert!(!cards.is_empty(), "there is at least one enemy card");
        let mut i = 0;
        while i < cards.len() {
            let c = cards[i];
            assert!(
                !c.name.is_empty() && !c.plural.is_empty(),
                "a card has a name and a plural"
            );
            assert!(
                !c.label.is_empty() && c.label.len() <= MAX_LABEL_LEN,
                "a label has 1 to MAX_LABEL_LEN bytes"
            );
            assert!(c.max_wounds >= 1, "a card has at least 1 max wound");
            assert!(c.max_move_distance >= 1, "a card moves at least 1 hex");
            assert!(c.rolls_per_attack >= 1, "an attack makes at least 1 roll");
            check_columns(c.columns);
            assert!(!c.weapon_name.is_empty(), "a card names its weapon");
            assert!(c.weapon.has_range(), "an enemy weapon has a range in hexes");
            let mut j = i + 1;
            while j < cards.len() {
                let o = cards[j];
                assert!(!same_str(c.name, o.name), "two cards share a name");
                assert!(!same_str(c.label, o.label), "two cards share a label");
                j += 1;
            }
            i += 1;
        }
        Cards { cards }
    }

    #[cfg(test)]
    pub fn iter(self) -> impl Iterator<Item = &'static Card> {
        self.cards.iter()
    }

    /// One card, each equally likely.
    pub fn pick(self, rng: &mut impl Rng) -> &'static Card {
        rng.choose(self.cards)
            .expect("there is at least one enemy card")
    }

    pub fn by_label(self, label: &str) -> Option<&'static Card> {
        self.cards.iter().find(|c| c.label == label)
    }
}

const fn check_columns(columns: &[(Column, Bands)]) {
    assert!(
        !columns.is_empty() && matches!(columns[columns.len() - 1].0, Column::Other),
        "a card's last column is Other"
    );
    let mut i = 0;
    while i < columns.len() {
        let (column, bands) = columns[i];
        assert!(
            !bands.is_empty() && bands[0].0 >= 1,
            "a column's bands start at 1"
        );
        let mut b = 1;
        while b < bands.len() {
            assert!(bands[b - 1].0 < bands[b].0, "a column's bands rise");
            b += 1;
        }
        assert!(bands[bands.len() - 1].0 == 20, "a column's bands end at 20");
        let mut b = 0;
        while b < bands.len() {
            check_rules(bands[b].1.steps);
            assert!(!bands[b].1.rules.is_empty(), "every action has rules text");
            b += 1;
        }
        let mut j = i + 1;
        while j < columns.len() {
            assert!(
                column as u8 != columns[j].0 as u8,
                "a card lists a column twice"
            );
            j += 1;
        }
        i += 1;
    }
}

/// Every action another action does through `Step::Do` has rules text too, as the popup lists it.
const fn check_rules(steps: &[Step]) {
    let mut i = 0;
    while i < steps.len() {
        match steps[i] {
            Step::Do { action, .. } => {
                assert!(!action.rules.is_empty(), "every action has rules text");
                check_rules(action.steps);
            }
            Step::If {
                then, otherwise, ..
            } => {
                check_rules(then);
                check_rules(otherwise);
            }
            _ => {}
        }
        i += 1;
    }
}

/// The situations a card can have a column for. A card lists the ones it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Hidden,
    Engaged,
    InCover,
    Close,
    Other,
}

impl Column {
    pub fn name(self) -> &'static str {
        match self {
            Column::Hidden => "Hidden",
            Column::Engaged => "Engaged",
            Column::InCover => "In cover",
            Column::Close => "Close",
            Column::Other => "Other",
        }
    }

    pub fn situation(self) -> &'static str {
        match self {
            Column::Hidden => "No line of sight to any explorer.",
            Column::Engaged => "Adjacent to a visible explorer.",
            Column::InCover => "In cover from every visible explorer.",
            Column::Close => "The closest visible explorer is 2 or 3 hexes away.",
            Column::Other => "None of the columns before it applies.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weapon {
    /// The same attack at every threat level.
    Fixed(Attack),
    /// One attack per threat level, 0 to 3.
    ByThreat(&'static [Attack; Threat::LEVELS]),
}

impl Weapon {
    pub fn attack(self, threat: Threat) -> Attack {
        match self {
            Weapon::Fixed(attack) => attack,
            Weapon::ByThreat(attacks) => attacks[threat.level() as usize],
        }
    }

    /// The farthest this weapon reaches at any threat level.
    pub fn max_reach(self) -> u32 {
        let reach = |a: &Attack| match a.table.max_distance() {
            Reach::Hexes(max) => max,
            Reach::AnyInSight => unreachable!("an enemy weapon has a range in hexes"),
        };
        match self {
            Weapon::Fixed(attack) => reach(&attack),
            Weapon::ByThreat(attacks) => attacks.iter().map(reach).max().unwrap(),
        }
    }

    #[cfg(test)]
    /// The faces of the die the weapon rolls at an adjacent explorer.
    pub fn faces(self, threat: Threat) -> u8 {
        self.attack(threat)
            .table
            .dice_at(1)
            .expect("an enemy weapon reaches an adjacent explorer")
            .die()
            .faces()
    }

    const fn has_range(self) -> bool {
        match self {
            Weapon::Fixed(attack) => matches!(attack.table.max_distance(), Reach::Hexes(_)),
            Weapon::ByThreat(attacks) => {
                let mut i = 0;
                while i < attacks.len() {
                    if !matches!(attacks[i].table.max_distance(), Reach::Hexes(_)) {
                        return false;
                    }
                    i += 1;
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::Effect;
    use crate::enemy_turn::{ADVANCE, HOLD};
    use crate::roster::{GENERIC, ROSTER};

    fn with_columns(columns: &'static [(Column, Bands)]) -> Card {
        Card {
            columns,
            ..drone::CARD
        }
    }

    #[test]
    #[should_panic(expected = "bands end at 20")]
    fn a_column_whose_bands_stop_short_of_20_is_rejected() {
        let card = with_columns(&[(Column::Other, &[(3, HOLD), (19, ADVANCE)])]);
        Cards::new(Vec::leak(vec![card]));
    }

    #[test]
    #[should_panic(expected = "bands rise")]
    fn a_column_whose_bands_fall_is_rejected() {
        let card = with_columns(&[(Column::Other, &[(9, HOLD), (3, ADVANCE)])]);
        Cards::new(Vec::leak(vec![card]));
    }

    #[test]
    #[should_panic(expected = "last column is Other")]
    fn a_card_whose_last_column_is_not_other_is_rejected() {
        let card = with_columns(&[(Column::Hidden, &[(20, HOLD)])]);
        Cards::new(Vec::leak(vec![card]));
    }

    #[test]
    #[should_panic(expected = "a column twice")]
    fn a_card_that_lists_a_column_twice_is_rejected() {
        let card = with_columns(&[
            (Column::Other, &[(20, HOLD)]),
            (Column::Other, &[(20, ADVANCE)]),
        ]);
        Cards::new(Vec::leak(vec![card]));
    }

    #[test]
    fn every_weapon_reaches_an_adjacent_explorer() {
        for card in CARDS.cards {
            for level in 0..=3 {
                let attack = card.weapon.attack(Threat::try_from(level).unwrap());
                assert!(attack.table.dice_at(1).is_some(), "{}", card.name);
            }
        }
    }

    #[test]
    fn every_enemy_is_drawn_in_the_drone_red() {
        for card in CARDS.iter() {
            assert_eq!(card.stats().color, Rgb(230, 89, 77), "{} is red", card.name);
        }
    }

    #[test]
    fn no_enemy_shares_a_label_with_an_explorer() {
        for card in CARDS.cards {
            assert!(ROSTER.by_label(card.label).is_none(), "{}", card.label);
            assert_ne!(card.label, GENERIC.label);
        }
    }

    #[test]
    fn a_weapon_with_one_roll_reads_as_one_attack() {
        let card = Card {
            rolls_per_attack: 1,
            ..ur_ghul::CARD
        };
        assert_eq!(
            card.rules_line(Threat::default()),
            "Ur-Ghuls: move 3, 1 attack of d8 at 1 hex"
        );
    }

    #[test]
    #[should_panic(expected = "share a label")]
    fn two_cards_with_one_label_are_rejected() {
        let other = Card {
            name: "Other",
            ..drone::CARD
        };
        Cards::new(Vec::leak(vec![drone::CARD, other]));
    }

    #[test]
    fn only_an_attack_that_reaches_no_further_than_the_next_hex_is_melee() {
        let explorers = (ROSTER.characters().iter())
            .flat_map(|c| c.loadout.abilities())
            .filter_map(|a| match a.effect {
                Effect::Attack(attack) => Some((a.name, attack)),
                _ => None,
            });
        let enemies = CARDS
            .iter()
            .map(|c| (c.weapon_name, c.weapon.attack(Threat::default())));
        for (name, attack) in explorers.chain(enemies) {
            let next_hex_only = attack.table.max_distance() == Reach::Hexes(1);
            assert_eq!(attack.weapon.is_melee(), next_hex_only, "{name}");
        }
    }
}
