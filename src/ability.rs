//! What an explorer can spend an action die on: move, attack or heal, and the loadout of
//! abilities each explorer kind has. Pure data plus the side-panel rules text; game.rs decides
//! targets and carries the abilities out.

use serde::{Deserialize, Serialize};

use crate::attack::Attack;
#[cfg(test)]
use crate::attack::{ActionDie, AttackBand, AttackTable, D6, Dice, Reach};
use crate::game::UnitId;
use crate::hex::Hex;

/// The most abilities one explorer can have; the HUD has one ability key for each.
pub const MAX_ABILITIES: usize = 5;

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
    /// Roll the dice for the target's distance against an enemy in sight.
    Attack(Attack),
    /// Remove up to `wounds` normal wounds from the user, or from every explorer `reach` covers.
    Heal { wounds: usize, reach: HealReach },
}

/// Who a heal reaches: only the user, or every explorer within `max_distance` of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealReach {
    SelfOnly,
    Friends { max_distance: u32 },
}

/// What an ability is used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

    /// The side-panel lines for this ability, without an attack's damage; `Loadout::rules_lines`
    /// places that.
    pub fn rules_lines(self) -> Vec<String> {
        let cost = match self.min_die {
            1 => "any die".to_string(),
            6 => "die 6".to_string(),
            min_die => format!("die {min_die}+"),
        };
        let header = |reach: String| format!("{}: {cost}, {reach}", self.name);
        match self.effect {
            Effect::Move { max_distance } => vec![header(format!("up to {}", hexes(max_distance)))],
            Effect::Attack(attack) => std::iter::once(header(attack.table.reach_line()))
                .chain(attack.rules_lines())
                .collect(),
            Effect::Heal {
                wounds,
                reach: HealReach::SelfOnly,
            } => vec![
                header("yourself only".into()),
                format!("  removes {}", count_wounds(wounds)),
            ],
            Effect::Heal {
                wounds,
                reach: HealReach::Friends { max_distance },
            } => vec![
                header(format!(
                    "you and explorers up to {} away",
                    hexes(max_distance)
                )),
                format!("  removes {} from each", count_wounds(wounds)),
            ],
        }
    }
}

fn count_wounds(n: usize) -> String {
    if n == 1 {
        "1 wound".into()
    } else {
        format!("{n} wounds")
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
                Effect::Heal { wounds, .. } => {
                    assert!(wounds >= 1, "a heal must remove at least 1 wound")
                }
                Effect::Attack(attack) => {
                    let volleys = attack.volleys;
                    assert!(
                        !attack.torrent || volleys.is_empty(),
                        "a torrent attack has no volleys, so no enemy is rolled against twice"
                    );
                    assert!(
                        volleys.is_empty() || volleys[0].min_die == ability.min_die,
                        "an ability's min_die is its first volley's min_die"
                    );
                    let mut v = 0;
                    while v < volleys.len() {
                        assert!(volleys[v].attacks >= 1, "a volley has at least 1 attack");
                        assert!(volleys[v].min_die <= 6, "min_die must be a d6 face");
                        assert!(
                            v == 0 || volleys[v].min_die > volleys[v - 1].min_die,
                            "volleys must cost more in order"
                        );
                        v += 1;
                    }
                }
            }
            i += 1;
        }
        Loadout { abilities }
    }

    pub fn rules_lines(self) -> Vec<String> {
        let attacks = || {
            self.abilities.iter().filter_map(|a| match a.effect {
                Effect::Attack(attack) => Some(attack.damage_line()),
                _ => None,
            })
        };
        let first = attacks().next();
        let shared = attacks().all(|line| Some(line) == first);
        let mut lines = Vec::new();
        for ability in self.abilities {
            lines.extend(ability.rules_lines());
            if let (false, Effect::Attack(attack)) = (shared, ability.effect) {
                lines.push(format!("  {}", attack.damage_line()));
            }
        }
        if shared && let Some(damage) = first {
            lines.push(format!("Every attack: {damage}"));
        }
        lines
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

#[cfg(test)]
pub const EXPLORER_ATTACK: Attack = Attack {
    table: AttackTable::new(&[
        AttackBand {
            max_distance: Reach::Hexes(1),
            dice: Some(Dice::One(ActionDie {
                faces: 6,
                miss_faces: 0,
                hit_faces: 5,
            })),
        },
        AttackBand {
            max_distance: Reach::Hexes(3),
            dice: Some(Dice::One(ActionDie {
                faces: 6,
                miss_faces: 2,
                hit_faces: 3,
            })),
        },
        AttackBand {
            max_distance: Reach::Hexes(6),
            dice: Some(Dice::One(D6)),
        },
    ]),
    hit_damage: 1,
    crit_damage: 3,
    torrent: false,
    volleys: &[],
};

pub const fn move_up_to(max_distance: u32) -> Ability {
    Ability {
        name: "Move",
        min_die: 1,
        effect: Effect::Move { max_distance },
    }
}

#[cfg(test)]
pub const MOVE: Ability = move_up_to(3);
#[cfg(test)]
pub const ATTACK: Ability = Ability {
    name: "Attack",
    min_die: 3,
    effect: Effect::Attack(EXPLORER_ATTACK),
};
pub const HEAL: Ability = Ability {
    name: "Heal",
    min_die: 1,
    effect: Effect::Heal {
        wounds: 1,
        reach: HealReach::SelfOnly,
    },
};
#[cfg(test)]
pub const EXPLORER_ABILITIES: Loadout = Loadout::new(&[MOVE, ATTACK, HEAL]);

#[cfg(test)]
pub const HEAVY_ATTACK: Ability = Ability {
    name: "Heavy attack",
    min_die: 3,
    effect: Effect::Attack(Attack {
        table: AttackTable::new(&[AttackBand {
            max_distance: Reach::Hexes(1),
            dice: Some(Dice::One(ActionDie {
                faces: 6,
                miss_faces: 0,
                hit_faces: 5,
            })),
        }]),
        hit_damage: 2,
        crit_damage: 4,
        torrent: false,
        volleys: &[],
    }),
};

#[cfg(test)]
pub const HEAL_FRIENDS: Ability = Ability {
    name: "Heal friends",
    min_die: 6,
    effect: Effect::Heal {
        wounds: 1,
        reach: HealReach::Friends { max_distance: 1 },
    },
};

#[cfg(test)]
pub const TEST_ABILITIES: Loadout = Loadout::new(&[MOVE, ATTACK, HEAVY_ATTACK, HEAL, HEAL_FRIENDS]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_rules_list_move_attack_and_heal() {
        assert_eq!(
            EXPLORER_ABILITIES.rules_lines(),
            [
                "Move: any die, up to 3 hexes",
                "Attack: die 3+, up to 6 hexes in sight",
                "  1 hex: always hits, crit on 6",
                "  2-3 hexes: hit on 3+, crit on 6",
                "  4-6 hexes: hit on 5+, crit on 6",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn attacks_with_different_damage_each_name_their_own() {
        let lines = Loadout::new(&[ATTACK, HEAVY_ATTACK]).rules_lines();
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.contains("damage"))
                .collect::<Vec<_>>(),
            ["  hit 1 damage, crit 3", "  hit 2 damage, crit 4"]
        );
        assert_eq!(lines.last().unwrap(), "  hit 2 damage, crit 4");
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
    fn max_move_distance_is_the_longest_move() {
        assert_eq!(EXPLORER_ABILITIES.max_move_distance(), 3);
        assert_eq!(Loadout::new(&[ATTACK]).max_move_distance(), 0);
    }

    #[test]
    #[should_panic(expected = "1 to MAX_ABILITIES")]
    fn a_loadout_past_max_abilities_is_rejected() {
        Loadout::new(&[MOVE, MOVE, MOVE, MOVE, MOVE, MOVE]);
    }

    #[test]
    #[should_panic(expected = "first volley's min_die")]
    fn a_volley_cheaper_than_its_ability_is_rejected() {
        Loadout::new(&[Ability {
            min_die: 4,
            effect: Effect::Attack(Attack {
                volleys: &[crate::attack::Volley {
                    min_die: 3,
                    attacks: 2,
                    reroll_misses: false,
                }],
                ..EXPLORER_ATTACK
            }),
            ..ATTACK
        }]);
    }
}
