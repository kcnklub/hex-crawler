//! What an explorer can spend an action die on: move, attack or heal, and the loadout of
//! abilities each explorer kind has. Pure data plus `Facts`, the rules as typed values for the
//! ability cards to draw, and in tests the rules as text to check against each printed card;
//! encounter.rs decides targets and carries the abilities out.

use serde::{Deserialize, Serialize};

use crate::attack::{Attack, Chance, Dice};
#[cfg(test)]
use crate::attack::{AttackBand, AttackTable, D6, D8, D12, Reach, WeaponKind};
use crate::encounter::UnitId;
use crate::hex::Hex;
use crate::hud::ABILITY_KEYS;

/// The most abilities one explorer can have of their own.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Target {
    Hex(Hex),
    Unit(UnitId),
}

#[cfg(test)]
fn hexes(n: u32) -> String {
    if n == 1 {
        "1 hex".to_string()
    } else {
        format!("{n} hexes")
    }
}

/// The die an ability takes, as the player reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cost {
    AnyDie,
    AtLeast(u8),
    Six,
}

impl Cost {
    pub fn of(min_die: u8) -> Cost {
        match min_die {
            1 => Cost::AnyDie,
            6 => Cost::Six,
            min_die => Cost::AtLeast(min_die),
        }
    }

    #[cfg(test)]
    /// As in "any die", "die 3+" or "die 6".
    pub fn label(self) -> String {
        match self {
            Cost::AnyDie => "any die".to_string(),
            Cost::AtLeast(min_die) => format!("die {min_die}+"),
            Cost::Six => "die 6".to_string(),
        }
    }
}

/// One ability's rules as values, ready to draw. Derived from the ability's data, so it
/// says the same as `Ability::rules_lines`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub name: &'static str,
    /// The key to hold for this ability, from `hud::ABILITY_KEYS`.
    pub key: &'static str,
    pub cost: Cost,
    pub effect: EffectFacts,
    pub once_a_round: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectFacts {
    Move { max_distance: u32 },
    Attack(AttackFacts),
    Heal { wounds: usize, reach: HealReach },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttackFacts {
    /// Where the attack reaches, as in "up to 6 hexes in sight".
    pub reach: String,
    /// Nearest first, from the first band that rolls.
    pub bands: Vec<BandFacts>,
    /// Empty when every die buys one attack.
    pub volleys: Vec<VolleyFacts>,
    /// Also rolls once against every other enemy in the target's hex.
    pub torrent: bool,
    pub hit_damage: usize,
    pub crit_damage: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BandFacts {
    /// As in "1 hex", "2-3 hexes" or "4+ hexes".
    pub distance: String,
    /// `None` when this band cannot attack.
    pub roll: Option<RollFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollFacts {
    pub dice: Dice,
    /// A hit or a crit.
    pub hit: Chance,
    pub crit: Chance,
}

/// The attacks a die from `min_die` to `max_die` buys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolleyFacts {
    pub min_die: u8,
    pub max_die: u8,
    pub attacks: u32,
    pub reroll_misses: bool,
}

fn attack_facts(attack: Attack) -> AttackFacts {
    AttackFacts {
        reach: attack.table.reach_line(),
        bands: attack
            .table
            .labelled_bands()
            .map(|(distance, dice)| BandFacts {
                distance,
                roll: dice.map(|dice| RollFacts {
                    dice,
                    hit: dice.hit_chance(),
                    crit: dice.crit_chance(),
                }),
            })
            .collect(),
        volleys: attack
            .volley_ranges()
            .map(|(v, max_die)| VolleyFacts {
                min_die: v.min_die,
                max_die,
                attacks: v.attacks,
                reroll_misses: v.reroll_misses,
            })
            .collect(),
        torrent: attack.torrent,
        hit_damage: attack.hit_damage,
        crit_damage: attack.crit_damage,
    }
}

impl Ability {
    pub fn can_pay(self, die: u8) -> bool {
        die >= self.min_die
    }

    /// This ability's facts when it is card `slot` of a hand.
    pub fn facts(self, slot: usize) -> Facts {
        Facts {
            name: self.name,
            key: ABILITY_KEYS[slot].1,
            cost: Cost::of(self.min_die),
            effect: match self.effect {
                Effect::Move { max_distance } => EffectFacts::Move { max_distance },
                Effect::Attack(attack) => EffectFacts::Attack(attack_facts(attack)),
                Effect::Heal { wounds, reach } => EffectFacts::Heal { wounds, reach },
            },
            once_a_round: false,
        }
    }

    #[cfg(test)]
    /// The rules text for this ability, without an attack's damage; `Loadout::rules_lines`
    /// places that.
    pub fn rules_lines(self) -> Vec<String> {
        let cost = Cost::of(self.min_die).label();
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

#[cfg(test)]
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

    #[cfg(test)]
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

    /// Every ability's facts, in loadout order.
    pub fn facts(self) -> Vec<Facts> {
        (self.abilities.iter().enumerate())
            .map(|(slot, a)| a.facts(slot))
            .collect()
    }

    pub fn abilities(self) -> &'static [Ability] {
        self.abilities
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
    weapon: WeaponKind::Gun,
    table: AttackTable::new(&[
        AttackBand {
            max_distance: Reach::Hexes(1),
            dice: Some(Dice::One(D12)),
        },
        AttackBand {
            max_distance: Reach::Hexes(3),
            dice: Some(Dice::One(D8)),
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

/// The name of the move every explorer has. UR-025's Rush also moves, but is not a Move.
pub const MOVE_NAME: &str = "Move";

pub const fn move_up_to(max_distance: u32) -> Ability {
    Ability {
        name: MOVE_NAME,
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
        weapon: WeaponKind::Blade,
        table: AttackTable::new(&[AttackBand {
            max_distance: Reach::Hexes(1),
            dice: Some(Dice::One(D12)),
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
                "  1 hex: d12, hit on 5+, crit on 9+",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
                "  4-6 hexes: hit on 5+, crit on 6",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn facts_give_taddeus_his_keys_costs_bands_odds_and_volleys() {
        let facts = crate::roster::TADDEUS_THE_PURIFIER.loadout.facts();
        let summary: Vec<(&str, &str, Cost)> =
            facts.iter().map(|f| (f.name, f.key, f.cost)).collect();
        assert_eq!(
            summary,
            [
                ("Move", "Z", Cost::AnyDie),
                ("Servo-stubber", "X", Cost::AtLeast(3)),
                ("Power Maul & Laspistol", "C", Cost::AnyDie),
                ("Rallying Cry", "V", Cost::Six),
                ("Heal", "B", Cost::AnyDie),
            ]
        );
        assert_eq!(facts[0].effect, EffectFacts::Move { max_distance: 2 });
        let chance = |ways, out_of| Chance { ways, out_of };
        assert_eq!(
            facts[1].effect,
            EffectFacts::Attack(AttackFacts {
                reach: "2+ hexes in sight".into(),
                bands: vec![
                    BandFacts {
                        distance: "2-3 hexes".into(),
                        roll: Some(RollFacts {
                            dice: Dice::BestOfTwo(D8),
                            hit: chance(48, 64),
                            crit: chance(28, 64),
                        }),
                    },
                    BandFacts {
                        distance: "4+ hexes".into(),
                        roll: Some(RollFacts {
                            dice: Dice::One(D8),
                            hit: chance(1, 2),
                            crit: chance(1, 4),
                        }),
                    },
                ],
                volleys: vec![
                    VolleyFacts {
                        min_die: 3,
                        max_die: 4,
                        attacks: 1,
                        reroll_misses: false,
                    },
                    VolleyFacts {
                        min_die: 5,
                        max_die: 6,
                        attacks: 2,
                        reroll_misses: false,
                    },
                ],
                torrent: false,
                hit_damage: 1,
                crit_damage: 3,
            })
        );
        assert_eq!(
            facts[3].effect,
            EffectFacts::Heal {
                wounds: 1,
                reach: HealReach::Friends { max_distance: 1 }
            }
        );
    }

    /// Every explorer's facts name the same bands, volleys and torrent as its rules text.
    #[test]
    fn facts_match_the_rules_lines_for_every_roster_explorer() {
        for c in crate::roster::ROSTER.characters() {
            for (ability, f) in c.loadout.abilities().iter().zip(c.loadout.facts()) {
                let lines = ability.rules_lines();
                assert!(
                    lines[0].starts_with(&format!("{}: {}, ", f.name, f.cost.label())),
                    "{}",
                    lines[0]
                );
                let EffectFacts::Attack(a) = f.effect else {
                    continue;
                };
                let band_labels: Vec<&str> = lines[1..]
                    .iter()
                    .filter_map(|l| l.trim().split_once(": "))
                    .filter(|(label, _)| label.contains("hex"))
                    .map(|(label, _)| label)
                    .collect();
                let distances: Vec<&str> = a.bands.iter().map(|b| b.distance.as_str()).collect();
                assert_eq!(distances, band_labels, "{}", f.name);
                for (band, line) in a
                    .bands
                    .iter()
                    .zip(&lines[1 + !a.volleys.is_empty() as usize..])
                {
                    assert_eq!(band.roll.is_none(), line.ends_with("no attack"), "{line}");
                }
                let volley_line = !lines[1].contains("hex");
                assert_eq!(!a.volleys.is_empty(), volley_line, "{}", f.name);
                assert_eq!(a.torrent, lines.last().unwrap().contains("also attacks"));
                let damage = format!("hit {} damage, crit {}", a.hit_damage, a.crit_damage);
                assert!(c.loadout.rules_lines().iter().any(|l| l.contains(&damage)));
            }
        }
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
