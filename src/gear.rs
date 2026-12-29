//! The gear an explorer can buy at Precipice: what each piece costs, what it does in the
//! player's words, and the ability it gives. Pure; precipice.rs sells it, and encounter.rs
//! applies what is not an ability.

use serde::{Deserialize, Serialize};

use crate::ability::{Ability, Effect, Facts, MAX_ABILITIES, MOVE_NAME};
use crate::attack::{Attack, AttackBand, AttackTable, D8, Dice, Reach, WeaponKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gear {
    /// An Auto-Response Reflex Enhancer.
    ReflexEnhancer,
    FocusingIris,
    ShurikenDiscs,
    Resolve,
    Wrath,
    CondemnorRound,
    SynInjector,
}

/// Everything the market at Precipice sells, dearest first. It never runs out.
pub const WARES: [Gear; 7] = [
    Gear::ReflexEnhancer,
    Gear::FocusingIris,
    Gear::ShurikenDiscs,
    Gear::Resolve,
    Gear::Wrath,
    Gear::CondemnorRound,
    Gear::SynInjector,
];

/// How a piece of gear is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// Never used up: it always works, or its ability is in the owner's hand.
    Lasting,
    /// Readied on the owner's turn. Their next attack uses it up.
    NextAttack,
    /// Used up at once, for a die of at least `min_die` or, with `None`, for no die. It heals
    /// `heals` of the owner's normal wounds and then gives them `then`, in order.
    Now {
        min_die: Option<u8>,
        heals: usize,
        then: &'static [FreeAction],
    },
}

/// Something an explorer may do next without paying a die.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FreeAction {
    Move,
    Attack,
}

impl FreeAction {
    pub fn name(self) -> &'static str {
        match self {
            FreeAction::Move => "Free move",
            FreeAction::Attack => "Free attack",
        }
    }

    pub fn covers(self, ability: Ability) -> bool {
        match self {
            FreeAction::Move => ability.name == MOVE_NAME,
            FreeAction::Attack => matches!(ability.effect, Effect::Attack(_)),
        }
    }
}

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
            Gear::FocusingIris => "Focusing Iris",
            Gear::ShurikenDiscs => SHURIKEN_DISCS.name,
            Gear::Resolve => "Incantation: Resolve",
            Gear::Wrath => "Incantation: Wrath",
            Gear::CondemnorRound => "Condemnor Round",
            Gear::SynInjector => "Hyskian Syn Injector",
        }
    }

    /// What it costs in archeotech.
    pub fn price(self) -> u32 {
        match self {
            Gear::ReflexEnhancer => 7,
            Gear::FocusingIris => 4,
            Gear::ShurikenDiscs => 3,
            Gear::Resolve | Gear::Wrath | Gear::CondemnorRound => 2,
            Gear::SynInjector => 1,
        }
    }

    /// What it does, for the market.
    pub fn rules(self) -> &'static str {
        match self {
            Gear::ReflexEnhancer => "Each turn, re-roll every 1 in your action dice.",
            Gear::ShurikenDiscs => {
                "An attack for any die, once a round. 2-3 hexes, d8. A hit does 3 damage, like a \
                 crit."
            }
            Gear::FocusingIris => {
                "One use. Your next attack gives every other enemy in the target's hex the same \
                 wounds."
            }
            Gear::Resolve => "One use, any die. Heal 1 wound, then move for free.",
            Gear::Wrath => "One use, die 4+. Move for free, then attack for free.",
            Gear::CondemnorRound => {
                "One use. If your next attack wounds its target, it gives 1 more wound."
            }
            Gear::SynInjector => "One use, no die. Move for free.",
        }
    }

    pub fn play(self) -> Play {
        let now = |min_die, heals, then| Play::Now {
            min_die,
            heals,
            then,
        };
        match self {
            Gear::ReflexEnhancer | Gear::ShurikenDiscs => Play::Lasting,
            Gear::FocusingIris | Gear::CondemnorRound => Play::NextAttack,
            Gear::Resolve => now(Some(1), 1, &[FreeAction::Move]),
            Gear::Wrath => now(Some(4), 0, &[FreeAction::Move, FreeAction::Attack]),
            Gear::SynInjector => now(None, 0, &[FreeAction::Move]),
        }
    }

    /// Whether its owner keeps it, so they have no use for a second one.
    pub fn is_lasting(self) -> bool {
        self.play() == Play::Lasting
    }

    /// The die it takes to play, when it takes one.
    pub fn min_die(self) -> Option<u8> {
        match self.play() {
            Play::Now { min_die, .. } => min_die,
            _ => None,
        }
    }

    /// The ability it adds to its owner's hand.
    pub fn ability(self) -> Option<Ability> {
        match self {
            Gear::ShurikenDiscs => Some(SHURIKEN_DISCS),
            _ => None,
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
    fn every_explorer_has_one_free_move_and_it_is_their_plain_move() {
        for c in crate::roster::ROSTER.characters() {
            let free: Vec<u8> = (c.loadout.abilities().iter())
                .filter(|&&a| FreeAction::Move.covers(a))
                .map(|a| a.min_die)
                .collect();
            assert_eq!(free, [1], "{}", c.name);
        }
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
