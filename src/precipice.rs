//! Precipice, the station the party returns to between expeditions. An explorer removed during
//! the expedition first makes a recovery roll, and some die. Everyone alive makes a vitality
//! roll. Explorers who have not died yet replace the dead, and the campaign is lost when there
//! are too few of them. Then each can spend their archeotech on gear at the market. Pure;
//! table.rs decides when the party arrives and leaves, and who may choose and buy.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::encounter::{Kind, Member, UnitId, stats};
use crate::expedition::VitalityRoll;
use crate::gear::Gear;
use crate::rng::Rng;
use crate::roster::ROSTER;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Precipice {
    /// Encounters won on the expedition the party is back from.
    pub cleared: u32,
    pub visitors: Vec<Visitor>,
    /// The name of the player who plays each visitor, by the unit id the visitor's place in the
    /// party gives them.
    pub seats: BTreeMap<UnitId, String>,
    /// Everyone who has died in this campaign. They never come back.
    pub dead: Vec<Kind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visitor {
    /// The explorer in this place now: the replacement when the one who came back died, or the
    /// dead explorer when nobody was left to replace them.
    pub member: Member,
    /// The roll made on arrival for the explorer in this place, if they had been removed.
    pub recovery: Option<RecoveryRoll>,
    /// The roll made on arrival by an explorer who lived.
    pub vitality: Option<VitalityRoll>,
}

impl Visitor {
    /// Whether the explorer who came back to this place died here.
    pub fn died(&self) -> bool {
        self.recovery.as_ref().is_some_and(RecoveryRoll::died)
    }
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
    /// The party arrives after `cleared` won encounters. `dead` died earlier in the campaign.
    pub fn arrive(
        mut party: Vec<Member>,
        mut dead: Vec<Kind>,
        cleared: u32,
        seats: BTreeMap<UnitId, String>,
        rng: &mut impl Rng,
    ) -> Precipice {
        let mut visitors = Vec::new();
        for mut member in party.drain(..) {
            let recovery = member.removed.then(|| RecoveryRoll {
                explorer: stats(member.kind).name.to_string(),
                roll: rng.d20(),
                grievous: member.wounds.grievous,
            });
            let died = recovery.as_ref().is_some_and(RecoveryRoll::died);
            if died {
                dead.push(member.kind);
            }
            member.removed = died;
            let vitality = (!died).then(|| VitalityRoll::make(&mut member, rng));
            visitors.push(Visitor {
                member,
                recovery,
                vitality,
            });
        }
        let mut precipice = Precipice {
            cleared,
            visitors,
            seats,
            dead,
        };
        for id in 1..=precipice.visitors.len() as UnitId {
            if let Some(first) = precipice.next_replacement(id) {
                precipice.replace(id, first);
            }
        }
        precipice
    }

    /// Whether someone died with nobody left to replace them, which loses the campaign.
    pub fn is_lost(&self) -> bool {
        let still_here = |v: &Visitor| self.dead.contains(&v.member.kind);
        self.visitors.iter().any(still_here)
    }

    /// The next explorer, in roster order, who could take the place of the dead one in place
    /// `id`. `None` when nobody died there or nobody else is left.
    pub fn next_replacement(&self, id: UnitId) -> Option<Kind> {
        let now = self.visitor(id).filter(|v| v.died())?.member.kind;
        let roster = || ROSTER.characters().iter().map(Kind::Character);
        let mut after_now = roster().skip_while(|&k| k != now).chain(roster());
        after_now.find(|&k| self.is_free(k))
    }

    /// `kind` takes the place of the explorer who died in place `id`, carrying nothing. Does
    /// nothing when nobody died there or `kind` is dead or in the party.
    pub fn replace(&mut self, id: UnitId, kind: Kind) {
        if self.is_free(kind) && self.visitor(id).is_some_and(Visitor::died) {
            self.visitors[id as usize - 1].member = Member::new(kind);
        }
    }

    /// Whether `kind` is a roster explorer who is neither dead nor in the party.
    fn is_free(&self, kind: Kind) -> bool {
        let in_roster = (ROSTER.characters().iter()).any(|c| Kind::Character(c) == kind);
        let here = self.visitors.iter().any(|v| v.member.kind == kind);
        in_roster && !here && !self.dead.contains(&kind)
    }

    /// Whether visitor `id` has the archeotech for `gear` and a use for it: a second piece of
    /// lasting gear would do nothing.
    pub fn can_buy(&self, id: UnitId, gear: Gear) -> bool {
        !self.is_lost()
            && self.visitor(id).is_some_and(|v| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Pack, Wounds};
    use crate::rng::doubles::Script;

    fn explorer(i: usize) -> Kind {
        Kind::Character(&ROSTER.characters()[i])
    }

    /// The first four roster explorers, each carrying 5 archeotech with these (normal, grievous)
    /// wounds. `removed` lists who was removed, from 0.
    fn party(wounds: [(usize, usize); 4], removed: &[usize]) -> Vec<Member> {
        (wounds.into_iter().enumerate())
            .map(|(i, (normal, grievous))| Member {
                wounds: Wounds { normal, grievous },
                pack: Pack {
                    archeotech: 5,
                    gear: vec![Gear::ShurikenDiscs],
                },
                removed: removed.contains(&i),
                ..Member::new(explorer(i))
            })
            .collect()
    }

    /// The party arrives and rolls these die faces, in order.
    fn arrive(party: Vec<Member>, dead: &[usize], faces: &[u32]) -> Precipice {
        let dead = dead.iter().map(|&i| explorer(i)).collect();
        let mut rolls = Script(faces.iter().map(|f| f - 1).collect());
        Precipice::arrive(party, dead, 2, BTreeMap::new(), &mut rolls)
    }

    fn kinds(visit: &Precipice) -> Vec<Kind> {
        visit.visitors.iter().map(|v| v.member.kind).collect()
    }

    #[test]
    fn everyone_alive_makes_a_vitality_roll_and_keeps_their_other_wounds() {
        let hurt = [(2, 1), (2, 0), (0, 2), (1, 3)];
        // The fourth was removed, and their 4 on the d20 beats 3 grievous wounds.
        let visit = arrive(party(hurt, &[3]), &[], &[4, 3, 6, 4, 5]);
        let wounds: Vec<(usize, usize)> = (visit.visitors.iter())
            .map(|v| (v.member.wounds.normal, v.member.wounds.grievous))
            .collect();
        assert_eq!(wounds, [(1, 1), (2, 0), (0, 2), (0, 3)]);
        for (i, v) in visit.visitors.iter().enumerate() {
            assert_eq!(
                v.recovery.is_some(),
                i == 3,
                "only a removed explorer rolls"
            );
            assert_eq!(v.member.pack.archeotech, 5);
            assert!(!v.member.removed && v.vitality.is_some());
        }
        assert!(!visit.is_lost());
        assert!(visit.next_replacement(1).is_none(), "nobody died");
    }

    #[test]
    fn a_roll_of_their_grievous_wounds_or_less_kills_and_the_player_chooses_who_replaces_them() {
        let hurt = [(0, 0), (2, 2), (0, 0), (0, 0)];
        let mut visit = arrive(party(hurt, &[1]), &[5], &[1, 2, 1, 1]);
        assert!(visit.visitors[1].died(), "2 against 2");
        assert_eq!(visit.dead, [explorer(5), explorer(1)]);
        assert_eq!(visit.visitors[1].member, Member::new(explorer(4)));
        assert!(visit.visitors[1].vitality.is_none());

        for (id, kind, why) in [
            (2, 1, "the dead stay dead"),
            (2, 5, "the ones from earlier too"),
            (2, 0, "already in the party"),
            (1, 6, "nobody died there"),
            (9, 6, "no such place"),
        ] {
            visit.replace(id, explorer(kind));
            assert_eq!(kinds(&visit), [0, 4, 2, 3].map(explorer), "{why}");
        }
        assert_eq!(visit.next_replacement(2), Some(explorer(6)));
        visit.replace(2, explorer(6));
        assert_eq!(kinds(&visit), [0, 6, 2, 3].map(explorer));
        assert_eq!(visit.next_replacement(2), Some(explorer(4)), "back around");
    }

    #[test]
    fn a_visitor_buys_gear_with_their_own_archeotech_and_keeps_the_change() {
        let mut visit = arrive(party([(0, 0); 4], &[]), &[], &[1, 1, 1, 1]);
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
    fn the_campaign_is_lost_once_someone_dies_with_nobody_left_to_replace_them() {
        let hurt = [(0, 4), (0, 0), (0, 0), (0, 4)];
        let dies = |removed: &[usize], dead: &[usize], faces: &[u32]| {
            arrive(party(hurt, removed), dead, faces)
        };
        let last = dies(&[0], &[4, 5], &[1, 1, 1, 1]);
        assert!(!last.is_lost(), "one is left");
        assert_eq!(kinds(&last), [6, 1, 2, 3].map(explorer));
        assert!(last.next_replacement(1).is_none(), "and no other");

        assert!(dies(&[0], &[4, 5, 6], &[1, 1, 1, 1]).is_lost());
        assert!(dies(&[0, 3], &[4, 5], &[1, 1, 1, 1]).is_lost());
        assert!(
            !dies(&[], &[4, 5, 6], &[1, 1, 1, 1]).is_lost(),
            "no one died"
        );
    }
}
