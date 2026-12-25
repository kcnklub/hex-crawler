//! The gear an explorer can buy at Precipice: what each piece costs, what it does in the
//! player's words, and the ability it gives. Pure; precipice.rs sells it, and encounter.rs
//! applies what is not an ability.

use serde::{Deserialize, Serialize};

use crate::ability::{Ability, Effect, Facts, MAX_ABILITIES};
use crate::attack::{Attack, AttackBand, AttackTable, D8, Dice, Reach, WeaponKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gear {
    /// An Auto-Response Reflex Enhancer.
    ReflexEnhancer,
    ShurikenDiscs,
}

/// Everything the market at Precipice sells, dearest first. It never runs out.
pub const WARES: [Gear; 2] = [Gear::ReflexEnhancer, Gear::ShurikenDiscs];

/// The most cards one explorer can have in hand: their own abilities and the Shuriken Discs.
pub const MAX_HAND: usize = MAX_ABILITIES + 1;

/// The board game prints a triangle die for the discs, which this game reads as a d8. Their
/// Razor Edge gives a grievous wound in place of a wound, so a hit does a crit's damage.
const SHURIKEN_DISCS: Ability = Ability {
    name: "Shuriken Discs",
    min_die: 1,
    effect: Effect::Attack(Attack {
        weapon: WeaponKind::Gun,
        table: AttackTable::new(&[
            AttackBand {
                max_distance: Reach::Hexes(1),
                dice: None,
            },
            AttackBand {
                max_distance: Reach::Hexes(3),
                dice: Some(Dice::One(D8)),
            },
        ]),
        hit_damage: 3,
        crit_damage: 3,
        torrent: false,
        volleys: &[],
    }),
};

impl Gear {
    pub fn name(self) -> &'static str {
        match self {
            Gear::ReflexEnhancer => "Auto-Response Reflex Enhancer",
            Gear::ShurikenDiscs => SHURIKEN_DISCS.name,
        }
    }

    /// What it costs in archeotech.
    pub fn price(self) -> u32 {
        match self {
            Gear::ReflexEnhancer => 7,
            Gear::ShurikenDiscs => 3,
        }
    }

    /// What it does, for the market.
    pub fn rules(self) -> &'static str {
        match self {
            Gear::ReflexEnhancer => "Each turn, re-roll every 1 in your action dice.",
            Gear::ShurikenDiscs => {
                "An attack for any die, once a round. 2-3 hexes, d8. A hit does as much damage as \
                 a crit: 3."
            }
        }
    }

    /// The ability it adds to its owner's hand.
    pub fn ability(self) -> Option<Ability> {
        match self {
            Gear::ReflexEnhancer => None,
            Gear::ShurikenDiscs => Some(SHURIKEN_DISCS),
        }
    }
}

/// One card an explorer can act with: an ability of their own, or one from their gear, which
/// they can use once a round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandCard {
    pub ability: Ability,
    pub gear: Option<Gear>,
}

impl HandCard {
    /// This card's facts in place `slot` of the hand.
    pub fn facts(self, slot: usize) -> Facts {
        Facts {
            once_a_round: self.gear.is_some(),
            ..self.ability.facts(slot)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_market_lists_each_piece_of_gear_once_dearest_first() {
        let prices: Vec<u32> = WARES.iter().map(|g| g.price()).collect();
        assert!(prices.is_sorted_by(|a, b| a >= b), "{prices:?}");
        let mut wares = WARES.to_vec();
        wares.sort();
        wares.dedup();
        assert_eq!(wares.len(), WARES.len());
    }

    #[test]
    fn the_discs_reach_two_or_three_hexes_on_a_d8_and_a_hit_does_crit_damage() {
        let disc = Gear::ShurikenDiscs.ability().unwrap();
        assert_eq!(
            disc.rules_lines(),
            [
                "Shuriken Discs: any die, 2-3 hexes in sight",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
            ]
        );
        let Effect::Attack(attack) = disc.effect else {
            panic!("an attack")
        };
        assert_eq!(attack.damage_line(), "hit 3 damage, crit 3");
    }
}
