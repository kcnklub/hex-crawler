//! The playable explorers: name, size, colour, label, action dice, defence dice and abilities,
//! with each one's attacks written out in full, and how the party is dealt. Enemies are not
//! here; each one's stats are on its card (enemy.rs).

use crate::ability::{self, Ability, Effect, HealReach, Loadout};
use crate::attack::{
    Attack, AttackBand, AttackTable, D6, D8, D12, Dice, Reach, Volley, WeaponKind,
};
use crate::encounter::Size;
use crate::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub const MAX_LABEL_LEN: usize = 2;
pub const MAX_ACTION_DICE: usize = 4;
/// How many explorers every encounter has.
pub const PARTY_SIZE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Character {
    pub name: &'static str,
    pub size: Size,
    pub loadout: Loadout,
    pub action_dice: usize,
    /// How many d6 the explorer rolls for vitality after a won encounter.
    pub vitality_dice: usize,
    /// Rolled when an enemy attack lands on this explorer.
    pub defence: Dice,
    pub color: Rgb,
    /// Drawn before the unit id on its nameplate and initiative chip, such as "E" in "E1".
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Roster {
    characters: &'static [Character],
}

pub const fn same_str(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub const fn same_rgb(a: Rgb, b: Rgb) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2 == b.2
}

impl Roster {
    pub const fn new(characters: &'static [Character]) -> Roster {
        assert!(
            !characters.is_empty(),
            "a roster has at least one character"
        );
        let mut i = 0;
        while i < characters.len() {
            let c = characters[i];
            assert!(
                c.action_dice >= 1 && c.action_dice <= MAX_ACTION_DICE,
                "a character rolls 1 to MAX_ACTION_DICE action dice"
            );
            assert!(!c.name.is_empty(), "a character has a name");
            assert!(
                !c.label.is_empty() && c.label.len() <= MAX_LABEL_LEN,
                "a label has 1 to MAX_LABEL_LEN bytes"
            );
            let mut j = i + 1;
            while j < characters.len() {
                let o = characters[j];
                assert!(!same_str(c.name, o.name), "two characters share a name");
                assert!(!same_str(c.label, o.label), "two characters share a label");
                assert!(!same_rgb(c.color, o.color), "two characters share a color");
                j += 1;
            }
            i += 1;
        }
        Roster { characters }
    }

    /// The character with this label. Labels are unique, so a label names one character on the
    /// wire however the roster is reordered.
    pub fn by_label(self, label: &str) -> Option<&'static Character> {
        self.characters.iter().find(|c| c.label == label)
    }

    pub fn characters(self) -> &'static [Character] {
        self.characters
    }

    /// Shuffles the roster and fills `count` seats, starting over when the roster runs out.
    pub fn deal(self, count: usize, rng: &mut impl Rng) -> Vec<&'static Character> {
        let mut all: Vec<&'static Character> = self.characters.iter().collect();
        rng.shuffle(&mut all);
        all.into_iter().cycle().take(count).collect()
    }
}

pub const ROSTER: Roster = Roster::new(&[
    JANUS_DRAIK,
    TADDEUS_THE_PURIFIER,
    ESPERN_LOCARNO,
    PIOUS_VORNE,
    UR_025,
    DAHYAK_GREKH,
    AMALLYN_SHADOWGUIDE,
]);

/// Who plays a new encounter: a random deal from `ROSTER`, or the explorers the host picked, in
/// pick order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Party {
    Random,
    Picked([&'static Character; PARTY_SIZE]),
}

impl Party {
    /// The explorers for one encounter. `Random` deals afresh each time it is called.
    pub fn deal(self, rng: &mut impl Rng) -> Vec<&'static Character> {
        match self {
            Party::Random => ROSTER.deal(PARTY_SIZE, rng),
            Party::Picked(picked) => picked.to_vec(),
        }
    }
}

pub const JANUS_DRAIK: Character = Character {
    name: "Janus Draik",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(2),
        Ability {
            name: "Flurry of Attacks",
            min_die: 4,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::One(D8)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[
                    Volley {
                        min_die: 4,
                        attacks: 2,
                        reroll_misses: false,
                    },
                    Volley {
                        min_die: 6,
                        attacks: 3,
                        reroll_misses: false,
                    },
                ],
            }),
        },
        Ability {
            name: "Pistol & Rapier",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Gun,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: Some(Dice::One(D8)),
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::One(D8)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D6)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(232, 184, 60),
    label: "JD",
};

pub const TADDEUS_THE_PURIFIER: Character = Character {
    name: "Taddeus the Purifier",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(2),
        Ability {
            name: "Servo-stubber",
            min_die: 3,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Gun,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: None,
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::BestOfTwo(D8)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D8)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[
                    Volley {
                        min_die: 3,
                        attacks: 1,
                        reroll_misses: false,
                    },
                    Volley {
                        min_die: 5,
                        attacks: 2,
                        reroll_misses: false,
                    },
                ],
            }),
        },
        Ability {
            name: "Power Maul & Laspistol",
            min_die: 1,
            effect: Effect::Attack(Attack {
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
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D6)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        Ability {
            name: "Rallying Cry",
            min_die: 6,
            effect: Effect::Heal {
                wounds: 1,
                reach: HealReach::Friends { max_distance: 1 },
            },
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(226, 218, 196),
    label: "TP",
};

pub const ESPERN_LOCARNO: Character = Character {
    name: "Espern Locarno",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(2),
        Ability {
            name: "Force-Orb Cane",
            min_die: 4,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::One(D12)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        Ability {
            name: "The Third Eye",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Gun,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: Some(Dice::One(D8)),
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::One(D12)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D8)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(156, 112, 224),
    label: "EL",
};

pub const PIOUS_VORNE: Character = Character {
    name: "Pious Vorne",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(3),
        Ability {
            name: "Cleansing Flames",
            min_die: 6,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Flamer,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: None,
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::BestOfTwo(D12)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: true,
                volleys: &[],
            }),
        },
        Ability {
            name: "Vindictor Chainblade",
            min_die: 4,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::One(D12)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        Ability {
            name: "Vindictor Flamer",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Flamer,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: Some(Dice::One(D6)),
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::One(D12)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D6)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: true,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(66, 118, 224),
    label: "PV",
};

pub const UR_025: Character = Character {
    name: "UR-025",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(1),
        Ability {
            name: "Rush",
            min_die: 4,
            effect: Effect::Move { max_distance: 2 },
        },
        Ability {
            name: "Mk I Assault Cannon",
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
                        dice: Some(Dice::One(D12)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D8)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[
                    Volley {
                        min_die: 1,
                        attacks: 1,
                        reroll_misses: false,
                    },
                    Volley {
                        min_die: 4,
                        attacks: 2,
                        reroll_misses: false,
                    },
                    Volley {
                        min_die: 6,
                        attacks: 3,
                        reroll_misses: false,
                    },
                ],
            }),
        },
        Ability {
            name: "Power Claw",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::BestOfTwo(D8)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 3,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(64, 196, 160),
    label: "UR",
};

pub const DAHYAK_GREKH: Character = Character {
    name: "Dahyak Grekh",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(3),
        Ability {
            name: "Pistol and Rifle Blade",
            min_die: 4,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::BestOfTwo(D8)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        Ability {
            name: "Kroot Rifle",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Gun,
                table: AttackTable::new(&[
                    AttackBand {
                        max_distance: Reach::Hexes(1),
                        dice: Some(Dice::One(D8)),
                    },
                    AttackBand {
                        max_distance: Reach::Hexes(3),
                        dice: Some(Dice::One(D12)),
                    },
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D8)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(150, 196, 64),
    label: "DG",
};

pub const AMALLYN_SHADOWGUIDE: Character = Character {
    name: "Amallyn Shadowguide",
    size: Size::Medium,
    loadout: Loadout::new(&[
        ability::move_up_to(3),
        Ability {
            name: "Long Rifle",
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
                    AttackBand {
                        max_distance: Reach::AnyInSight,
                        dice: Some(Dice::One(D12)),
                    },
                ]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[
                    Volley {
                        min_die: 1,
                        attacks: 1,
                        reroll_misses: false,
                    },
                    Volley {
                        min_die: 4,
                        attacks: 1,
                        reroll_misses: true,
                    },
                ],
            }),
        },
        Ability {
            name: "Power Blade",
            min_die: 1,
            effect: Effect::Attack(Attack {
                weapon: WeaponKind::Blade,
                table: AttackTable::new(&[AttackBand {
                    max_distance: Reach::Hexes(1),
                    dice: Some(Dice::BestOfTwo(D8)),
                }]),
                hit_damage: 1,
                crit_damage: 3,
                torrent: false,
                volleys: &[],
            }),
        },
        ability::HEAL,
    ]),
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(226, 92, 196),
    label: "AS",
};

#[cfg(test)]
pub const GENERIC: Character = Character {
    name: "Explorer",
    size: Size::Medium,
    loadout: ability::EXPLORER_ABILITIES,
    action_dice: 4,
    vitality_dice: 1,
    defence: Dice::One(D8),
    color: Rgb(64, 153, 242),
    label: "E",
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::rng::doubles::Lcg;

    struct NoDraws;

    impl Rng for NoDraws {
        fn below(&mut self, _: u32) -> u32 {
            panic!("the deal drew from the rng")
        }
    }

    const fn row(name: &'static str, label: &'static str, red: u8) -> Character {
        Character {
            name,
            label,
            color: Rgb(red, 0, 0),
            ..GENERIC
        }
    }

    #[test]
    fn janus_draik_rules_match_his_card() {
        assert_eq!(
            JANUS_DRAIK.loadout.rules_lines(),
            [
                "Move: any die, up to 2 hexes",
                "Flurry of Attacks: die 4+, up to 1 hex in sight",
                "  4-5: 2 attacks, 6: 3 attacks",
                "  1 hex: d8, hit on 5+, crit on 7+",
                "Pistol & Rapier: any die, any distance in sight",
                "  1 hex: d8, hit on 5+, crit on 7+",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
                "  4+ hexes: hit on 5+, crit on 6",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn taddeus_the_purifier_rules_match_his_card() {
        assert_eq!(
            TADDEUS_THE_PURIFIER.loadout.rules_lines(),
            [
                "Move: any die, up to 2 hexes",
                "Servo-stubber: die 3+, 2+ hexes in sight",
                "  3-4: 1 attack, 5-6: 2 attacks",
                "  2-3 hexes: best of 2 d8, hit on 5+, crit on 7+",
                "  4+ hexes: d8, hit on 5+, crit on 7+",
                "Power Maul & Laspistol: any die, any distance in sight",
                "  1 hex: d12, hit on 5+, crit on 9+",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
                "  4+ hexes: hit on 5+, crit on 6",
                "Rallying Cry: die 6, you and explorers up to 1 hex away",
                "  removes 1 wound from each",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn espern_locarno_rules_match_his_card() {
        assert_eq!(
            ESPERN_LOCARNO.loadout.rules_lines(),
            [
                "Move: any die, up to 2 hexes",
                "Force-Orb Cane: die 4+, up to 1 hex in sight",
                "  1 hex: d12, hit on 5+, crit on 9+",
                "The Third Eye: any die, any distance in sight",
                "  1 hex: d8, hit on 5+, crit on 7+",
                "  2-3 hexes: d12, hit on 5+, crit on 9+",
                "  4+ hexes: d8, hit on 5+, crit on 7+",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn pious_vorne_rules_match_her_card() {
        assert_eq!(
            PIOUS_VORNE.loadout.rules_lines(),
            [
                "Move: any die, up to 3 hexes",
                "Cleansing Flames: die 6, 2-3 hexes in sight",
                "  2-3 hexes: best of 2 d12, hit on 5+, crit on 9+",
                "  also attacks others in the target's hex",
                "Vindictor Chainblade: die 4+, up to 1 hex in sight",
                "  1 hex: d12, hit on 5+, crit on 9+",
                "Vindictor Flamer: any die, any distance in sight",
                "  1 hex: hit on 5+, crit on 6",
                "  2-3 hexes: d12, hit on 5+, crit on 9+",
                "  4+ hexes: hit on 5+, crit on 6",
                "  also attacks others in the target's hex",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn ur_025_rules_match_its_card() {
        assert_eq!(
            UR_025.loadout.rules_lines(),
            [
                "Move: any die, up to 1 hex",
                "Rush: die 4+, up to 2 hexes",
                "Mk I Assault Cannon: any die, 2+ hexes in sight",
                "  1-3: 1 attack, 4-5: 2 attacks, 6: 3 attacks",
                "  2-3 hexes: d12, hit on 5+, crit on 9+",
                "  4+ hexes: d8, hit on 5+, crit on 7+",
                "Power Claw: any die, up to 1 hex in sight",
                "  1 hex: best of 2 d8, hit on 5+, crit on 7+",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn dahyak_grekh_rules_match_his_card() {
        assert_eq!(
            DAHYAK_GREKH.loadout.rules_lines(),
            [
                "Move: any die, up to 3 hexes",
                "Pistol and Rifle Blade: die 4+, up to 1 hex in sight",
                "  1 hex: best of 2 d8, hit on 5+, crit on 7+",
                "Kroot Rifle: any die, any distance in sight",
                "  1 hex: d8, hit on 5+, crit on 7+",
                "  2-3 hexes: d12, hit on 5+, crit on 9+",
                "  4+ hexes: d8, hit on 5+, crit on 7+",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn amallyn_shadowguide_rules_match_her_card() {
        assert_eq!(
            AMALLYN_SHADOWGUIDE.loadout.rules_lines(),
            [
                "Move: any die, up to 3 hexes",
                "Long Rifle: any die, 2+ hexes in sight",
                "  1-3: 1 attack, 4-6: 1 attack, re-roll a miss",
                "  2-3 hexes: d8, hit on 5+, crit on 7+",
                "  4+ hexes: d12, hit on 5+, crit on 9+",
                "Power Blade: any die, up to 1 hex in sight",
                "  1 hex: best of 2 d8, hit on 5+, crit on 7+",
                "Heal: any die, yourself only",
                "  removes 1 wound",
                "Every attack: hit 1 damage, crit 3",
            ]
        );
    }

    #[test]
    fn a_one_row_roster_deals_every_seat_without_drawing_from_the_rng() {
        let party = Roster::new(&[GENERIC]).deal(4, &mut NoDraws);
        assert_eq!(party, [&GENERIC; 4]);
    }

    #[test]
    fn a_roster_of_at_least_the_party_size_deals_nobody_twice() {
        const BIG: Roster = Roster::new(&[
            row("A", "A", 1),
            row("B", "B", 2),
            row("C", "C", 3),
            row("D", "D", 4),
            row("F", "F", 5),
        ]);
        let mut parties = HashSet::new();
        for seed in 0..50 {
            let party = BIG.deal(4, &mut Lcg(seed));
            let names: Vec<&str> = party.iter().map(|c| c.name).collect();
            assert_eq!(names.iter().collect::<HashSet<_>>().len(), 4, "{names:?}");
            parties.insert(names);
        }
        assert!(parties.len() > 1, "the deal ignores the rng");
    }

    #[test]
    fn a_short_roster_still_fills_every_seat_evenly() {
        const SHORT: Roster = Roster::new(&[row("A", "A", 1), row("B", "B", 2)]);
        let party = SHORT.deal(4, &mut Lcg(3));
        assert_eq!(party.len(), 4);
        assert_eq!(party.iter().filter(|c| c.name == "A").count(), 2);
    }

    #[test]
    #[should_panic(expected = "share a name")]
    fn a_roster_rejects_a_repeated_name() {
        Roster::new(Vec::leak(vec![row("A", "A", 1), row("A", "B", 2)]));
    }

    #[test]
    #[should_panic(expected = "share a label")]
    fn a_roster_rejects_a_repeated_label() {
        Roster::new(Vec::leak(vec![row("A", "A", 1), row("B", "A", 2)]));
    }

    #[test]
    #[should_panic(expected = "share a color")]
    fn a_roster_rejects_a_repeated_color() {
        Roster::new(Vec::leak(vec![row("A", "A", 1), row("B", "B", 1)]));
    }

    #[test]
    #[should_panic(expected = "1 to MAX_LABEL_LEN")]
    fn a_roster_rejects_a_label_past_max_label_len() {
        Roster::new(Vec::leak(vec![row("A", "ABC", 1)]));
    }

    #[test]
    #[should_panic(expected = "1 to MAX_ACTION_DICE")]
    fn a_roster_rejects_more_action_dice_than_the_tray_holds() {
        Roster::new(Vec::leak(vec![Character {
            action_dice: MAX_ACTION_DICE + 1,
            ..GENERIC
        }]));
    }

    #[test]
    #[should_panic(expected = "at least one character")]
    fn a_roster_rejects_an_empty_table() {
        Roster::new(&[]);
    }

    #[test]
    fn every_character_has_explorer_art_and_every_art_has_a_character() {
        let roster: HashSet<&str> = ROSTER.characters.iter().map(|c| c.label).collect();
        let art: HashSet<&str> = crate::assets::EXPLORERS.iter().map(|e| e.label).collect();
        assert_eq!(roster, art);
        assert_eq!(
            art.len(),
            crate::assets::EXPLORERS.len(),
            "art labels are unique"
        );
    }
}
