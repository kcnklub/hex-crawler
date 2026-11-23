use crate::attack::{Attack, AttackOdds, AttackTable};
use crate::game::UnitId;
use crate::hex::Hex;

/// The most abilities one explorer can have; the HUD has one ability key for each.
pub const MAX_ABILITIES: usize = 4;

/// Something an explorer can do by spending one action die of at least `min_die`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ability {
    pub name: &'static str,
    pub min_die: u8,
    pub effect: Effect,
}

/// What an ability does. Move takes a `Target::Hex`; Attack and Heal take a `Target::Unit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Walk up to `max_distance` hexes, around walls, enemies and full friendly hexes.
    Move { max_distance: u32 },
    /// Roll one d6 against an enemy in sight, with odds by distance.
    Attack(Attack),
    /// Restore up to `hp` to a wounded friend in sight within `max_distance` hexes, the user included.
    Heal { max_distance: u32, hp: i32 },
}

/// What an ability is used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Hex(Hex),
    Unit(UnitId),
}

fn hexes(n: u32) -> String {
    if n == 1 {
        "1 hex".to_string()
    } else {
        format!("{n} hexes")
    }
}

impl Ability {
    pub fn can_pay(self, die: u8) -> bool {
        die >= self.min_die
    }

    /// The side-panel lines for this ability, such as "Move: any die, up to 3 hexes".
    pub fn rules_lines(self) -> Vec<String> {
        let cost = if self.min_die == 1 {
            "any die".to_string()
        } else {
            format!("die {}+", self.min_die)
        };
        let header = |reach: String| format!("{}: {cost}, up to {reach}", self.name);
        match self.effect {
            Effect::Move { max_distance } => vec![header(hexes(max_distance))],
            Effect::Attack(attack) => {
                let reach = format!("{} in sight", hexes(attack.table.max_distance()));
                std::iter::once(header(reach))
                    .chain(attack.rules_lines())
                    .collect()
            }
            Effect::Heal {
                max_distance: 0,
                hp,
            } => vec![
                format!("{}: {cost}, yourself only", self.name),
                format!("  restores {hp} hp"),
            ],
            Effect::Heal { max_distance, hp } => vec![
                header(format!("{} in sight", hexes(max_distance))),
                format!("  restores up to {hp} hp"),
            ],
        }
    }
}

/// The abilities of one explorer kind. A plain click on a target that two abilities fit uses the
/// earlier one. Built only by `Loadout::new`, so a bad loadout in a const fails the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loadout {
    abilities: &'static [Ability],
}

impl Loadout {
    pub const fn new(abilities: &'static [Ability]) -> Loadout {
        assert!(
            !abilities.is_empty() && abilities.len() <= MAX_ABILITIES,
            "a loadout has 1 to MAX_ABILITIES abilities"
        );
        let mut i = 0;
        while i < abilities.len() {
            let ability = abilities[i];
            assert!(
                1 <= ability.min_die && ability.min_die <= 6,
                "min_die must be a d6 face"
            );
            match ability.effect {
                Effect::Move { max_distance } => {
                    assert!(max_distance >= 1, "a move must reach at least one hex")
                }
                Effect::Heal { hp, .. } => assert!(hp >= 1, "a heal must restore at least 1 hp"),
                Effect::Attack(_) => {}
            }
            i += 1;
        }
        Loadout { abilities }
    }

    pub fn abilities(self) -> &'static [Ability] {
        self.abilities
    }

    pub fn get(self, index: usize) -> Option<&'static Ability> {
        self.abilities.get(index)
    }

    /// The longest move in the loadout, or 0 without one.
    pub const fn max_move_distance(self) -> u32 {
        let mut max = 0;
        let mut i = 0;
        while i < self.abilities.len() {
            if let Effect::Move { max_distance } = self.abilities[i].effect
                && max_distance > max
            {
                max = max_distance;
            }
            i += 1;
        }
        max
    }
}

pub const EXPLORER_ATTACK: Attack = Attack {
    table: AttackTable::new(&[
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
    ]),
    hit_damage: 1,
    crit_damage: 3,
};

pub const MOVE: Ability = Ability {
    name: "Move",
    min_die: 1,
    effect: Effect::Move { max_distance: 3 },
};
pub const ATTACK: Ability = Ability {
    name: "Attack",
    min_die: 3,
    effect: Effect::Attack(EXPLORER_ATTACK),
};
pub const HEAL: Ability = Ability {
    name: "Heal",
    min_die: 1,
    effect: Effect::Heal {
        max_distance: 0,
        hp: 1,
    },
};
pub const EXPLORER_ABILITIES: Loadout = Loadout::new(&[MOVE, ATTACK, HEAL]);

#[cfg(test)]
pub const HEAVY_ATTACK: Ability = Ability {
    name: "Heavy attack",
    min_die: 3,
    effect: Effect::Attack(Attack {
        table: AttackTable::new(&[AttackOdds {
            max_distance: 1,
            min_hit_roll: 1,
            min_crit_roll: 6,
        }]),
        hit_damage: 2,
        crit_damage: 4,
    }),
};

#[cfg(test)]
pub const RANGED_HEAL: Ability = Ability {
    name: "Ranged heal",
    min_die: 4,
    effect: Effect::Heal {
        max_distance: 2,
        hp: 2,
    },
};

#[cfg(test)]
pub const TEST_ABILITIES: Loadout = Loadout::new(&[MOVE, ATTACK, HEAVY_ATTACK, RANGED_HEAL]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_rules_list_move_attack_and_heal() {
        let lines: Vec<String> = EXPLORER_ABILITIES
            .abilities()
            .iter()
            .flat_map(|a| a.rules_lines())
            .collect();
        assert_eq!(
            lines,
            [
                "Move: any die, up to 3 hexes",
                "Attack: die 3+, up to 6 hexes in sight",
                "  1 hex: always hits, crit on 6",
                "  2-3 hexes: hit on 3+, crit on 6",
                "  4-6 hexes: hit on 5+, crit on 6",
                "  hit 1 damage, crit 3",
                "Heal: any die, yourself only",
                "  restores 1 hp",
            ]
        );
    }

    #[test]
    fn a_die_pays_for_an_ability_at_or_above_its_min_die() {
        assert_eq!(
            (1..=6).map(|d| ATTACK.can_pay(d)).collect::<Vec<_>>(),
            [false, false, true, true, true, true]
        );
        assert!((1..=6).all(|d| MOVE.can_pay(d)));
    }

    #[test]
    fn a_heal_that_reaches_friends_names_its_reach() {
        assert_eq!(
            RANGED_HEAL.rules_lines(),
            [
                "Ranged heal: die 4+, up to 2 hexes in sight",
                "  restores up to 2 hp"
            ]
        );
    }

    #[test]
    fn max_move_distance_is_the_longest_move() {
        assert_eq!(EXPLORER_ABILITIES.max_move_distance(), 3);
        assert_eq!(Loadout::new(&[ATTACK]).max_move_distance(), 0);
    }

    #[test]
    #[should_panic(expected = "1 to MAX_ABILITIES")]
    fn a_loadout_past_max_abilities_is_rejected() {
        Loadout::new(&[MOVE, MOVE, MOVE, MOVE, MOVE]);
    }
}
