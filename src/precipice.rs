//! Precipice, the station the party returns to between expeditions. Everyone's wounds heal,
//! grievous ones too. An explorer removed during the expedition first makes a recovery roll:
//! some die and a new explorer takes their place. Then each can spend their archeotech on gear at
//! the market. Pure; table.rs decides when the party arrives and leaves, and who may buy.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::encounter::{Kind, Member, UnitId, Wounds, stats};
use crate::gear::Gear;
use crate::rng::Rng;
use crate::roster::{Character, ROSTER};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Precipice {
    /// Encounters won on the expedition the party is back from.
    pub cleared: u32,
    pub visitors: Vec<Visitor>,
    /// The name of the player who plays each visitor, by the unit id the visitor's place in the
    /// party gives them.
    pub seats: BTreeMap<UnitId, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visitor {
    pub member: Member,
    /// The roll made on arrival for the explorer in this place, if they had been removed.
    pub recovery: Option<RecoveryRoll>,
}

/// A removed explorer's d20 on the return to Precipice. They die when it shows their number of
/// grievous wounds or less.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRoll {
    pub explorer: String,
    pub roll: u8,
    pub grievous: usize,
}

impl RecoveryRoll {
    pub fn died(&self) -> bool {
        usize::from(self.roll) <= self.grievous
    }
}

impl Precipice {
    /// The party arrives after `cleared` won encounters. A dead explorer's place goes to a new
    /// one, who carries nothing.
    pub fn arrive(
        party: Vec<Member>,
        cleared: u32,
        seats: BTreeMap<UnitId, String>,
        rng: &mut impl Rng,
    ) -> Precipice {
        let rolls: Vec<Option<RecoveryRoll>> = (party.iter())
            .map(|m| {
                m.removed.then(|| RecoveryRoll {
                    explorer: stats(m.kind).name.to_string(),
                    roll: rng.d20(),
                    grievous: m.wounds.grievous,
                })
            })
            .collect();
        let died = |roll: &Option<RecoveryRoll>| roll.as_ref().is_some_and(RecoveryRoll::died);
        let (dead, alive): (Vec<_>, Vec<_>) =
            (party.iter().zip(&rolls)).partition(|(_, roll)| died(roll));
        let kinds = |members: Vec<(&Member, _)>| members.iter().map(|(m, _)| m.kind).collect();
        let mut recruits = recruits(kinds(alive), kinds(dead), rng).into_iter();
        let visitors = (party.into_iter().zip(rolls))
            .map(|(member, recovery)| {
                let member = if died(&recovery) {
                    let recruit = recruits.next().expect("the roster outnumbers the party");
                    Member::new(Kind::Character(recruit))
                } else {
                    Member {
                        wounds: Wounds::default(),
                        removed: false,
                        ..member
                    }
                };
                Visitor { member, recovery }
            })
            .collect();
        Precipice {
            cleared,
            visitors,
            seats,
        }
    }

    /// Whether visitor `id` has the archeotech for `gear` and a use for it: a second piece of
    /// lasting gear would do nothing.
    pub fn can_buy(&self, id: UnitId, gear: Gear) -> bool {
        self.visitor(id).is_some_and(|v| {
            let pack = &v.member.pack;
            pack.archeotech >= gear.price() && !(gear.is_lasting() && pack.has(gear))
        })
    }

    /// Visitor `id` pays for `gear` with their own archeotech and keeps the change. Does nothing
    /// when they cannot buy it.
    pub fn buy(&mut self, id: UnitId, gear: Gear) {
        if !self.can_buy(id, gear) {
            return;
        }
        let pack = &mut self.visitors[id as usize - 1].member.pack;
        pack.archeotech -= gear.price();
        pack.gear.push(gear);
    }

    fn visitor(&self, id: UnitId) -> Option<&Visitor> {
        self.visitors.get((id as usize).checked_sub(1)?)
    }

    pub fn party(&self) -> Vec<Member> {
        self.visitors.iter().map(|v| v.member.clone()).collect()
    }
}

/// Who can join the party, in the order they do: explorers not in it, shuffled, then as a last
/// resort the ones who just died.
fn recruits(alive: Vec<Kind>, dead: Vec<Kind>, rng: &mut impl Rng) -> Vec<&'static Character> {
    let mut recruits: Vec<&'static Character> = (ROSTER.characters().iter())
        .filter(|&c| !alive.contains(&Kind::Character(c)))
        .collect();
    rng.shuffle(&mut recruits);
    recruits.sort_by_key(|&c| dead.contains(&Kind::Character(c)));
    recruits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::Pack;
    use crate::rng::doubles::{Lcg, Script};

    /// The first four roster explorers, each carrying 5 archeotech; `removed` ones have their
    /// grievous wounds, the rest one normal and one grievous wound.
    fn party(removed: [Option<usize>; 4]) -> Vec<Member> {
        (ROSTER.characters().iter().zip(removed))
            .map(|(c, grievous)| Member {
                kind: Kind::Character(c),
                wounds: Wounds {
                    normal: 1,
                    grievous: grievous.unwrap_or(1),
                },
                pack: Pack {
                    archeotech: 5,
                    gear: vec![Gear::ShurikenDiscs],
                },
                removed: grievous.is_some(),
            })
            .collect()
    }

    fn arrive(removed: [Option<usize>; 4], rng: &mut impl Rng) -> Precipice {
        Precipice::arrive(party(removed), 2, BTreeMap::new(), rng)
    }

    #[test]
    fn everyone_heals_fully_and_only_a_removed_explorer_rolls() {
        let visit = arrive([None, Some(2), None, None], &mut Script(vec![2]));
        for (visitor, before) in visit.visitors.iter().zip(party([None; 4])) {
            assert_eq!(visitor.member.kind, before.kind);
            assert_eq!(visitor.member.wounds, Wounds::default());
            assert_eq!(visitor.member.pack.archeotech, 5);
            assert!(!visitor.member.removed);
        }
        let rolls: Vec<Option<u8>> = (visit.visitors.iter())
            .map(|v| v.recovery.as_ref().map(|r| r.roll))
            .collect();
        assert_eq!(rolls, [None, Some(3), None, None], "3 beats 2 grievous");
    }

    #[test]
    fn a_roll_of_their_grievous_wounds_or_less_kills_and_a_new_explorer_takes_the_place() {
        let visit = arrive([None, Some(2), None, None], &mut Script(vec![1]));
        let fallen = &visit.visitors[1];
        assert!(fallen.recovery.as_ref().unwrap().died(), "2 against 2");
        assert_eq!(fallen.member.pack, Pack::default(), "their finds are lost");
        let before = party([None; 4]);
        assert!(
            before.iter().all(|m| m.kind != fallen.member.kind),
            "the new explorer was not in the party"
        );
        let one = arrive([Some(0), None, None, None], &mut Script(vec![0]));
        assert!(
            !one.visitors[0].recovery.as_ref().unwrap().died(),
            "no grievous wound never kills"
        );
    }

    #[test]
    fn a_visitor_buys_gear_with_their_own_archeotech_and_keeps_the_change() {
        let mut visit = arrive([None; 4], &mut Script(vec![]));
        for v in &mut visit.visitors {
            v.member.pack.gear.clear();
        }
        let pack = |visit: &Precipice, id: usize| visit.visitors[id - 1].member.pack.clone();
        visit.buy(2, Gear::ReflexEnhancer);
        assert_eq!(pack(&visit, 2).archeotech, 5, "7 is more than they have");
        visit.buy(2, Gear::ShurikenDiscs);
        assert_eq!(pack(&visit, 2).archeotech, 2);
        assert_eq!(pack(&visit, 2).gear, [Gear::ShurikenDiscs]);
        assert_eq!(pack(&visit, 1).archeotech, 5, "nobody else pays");

        visit.visitors[1].member.pack.archeotech = 9;
        visit.buy(2, Gear::ShurikenDiscs);
        assert_eq!(pack(&visit, 2).archeotech, 9, "they have the discs");
        visit.buy(2, Gear::Wrath);
        visit.buy(2, Gear::Wrath);
        assert_eq!(pack(&visit, 2).archeotech, 5, "one-use gear can be doubled");
        visit.buy(0, Gear::ShurikenDiscs);
        visit.buy(5, Gear::ShurikenDiscs);
        assert_eq!(visit.party().len(), 4, "nobody is visitor 0 or 5");
    }

    #[test]
    fn when_the_whole_party_dies_four_different_explorers_replace_it() {
        for seed in 0..50 {
            let visit = Precipice::arrive(party([Some(20); 4]), 0, BTreeMap::new(), &mut Lcg(seed));
            let mut names: Vec<&str> = (visit.visitors.iter())
                .map(|v| stats(v.member.kind).name)
                .collect();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), 4, "seed {seed}");
        }
    }
}
