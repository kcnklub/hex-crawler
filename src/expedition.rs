//! An expedition: encounters played one after another by one party, until the players return to
//! Precipice after a win or a defeat loses the campaign. When they press on after a win, every
//! explorer still standing makes a vitality roll to heal normal wounds, then goes into the next
//! encounter with the wounds left. An explorer removed during an encounter is out until the
//! party is back at Precipice (precipice.rs). Pure; table.rs deals each encounter.

use serde::{Deserialize, Serialize};

use crate::encounter::{Encounter, Kind, Member, stats};
use crate::rng::Rng;

/// A vitality die heals one normal wound on this face or higher.
const VITALITY_HEALS_ON: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    /// Encounters won so far.
    pub cleared: u32,
    /// The vitality rolls made before the encounter now being played, in explorer order.
    /// Empty in the first encounter.
    pub recovery: Vec<VitalityRoll>,
    /// The whole party as it went into the encounter now being played, removed members too.
    pub party: Vec<Member>,
    /// Everyone who died earlier in the campaign.
    pub dead: Vec<Kind>,
}

/// One explorer's vitality roll, made before the next encounter or on the return to Precipice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VitalityRoll {
    pub explorer: String,
    pub dice: Vec<u8>,
    pub healed: usize,
}

impl VitalityRoll {
    /// `member` rolls their vitality dice and heals.
    pub fn make(member: &mut Member, rng: &mut impl Rng) -> VitalityRoll {
        let s = stats(member.kind);
        let count = s.vitality_dice().expect("an explorer has vitality dice");
        let dice: Vec<u8> = (0..count).map(|_| rng.d6()).collect();
        let heals = dice.iter().filter(|&&d| d >= VITALITY_HEALS_ON).count();
        let healed = heals.min(member.wounds.normal);
        member.wounds.normal -= healed;
        VitalityRoll {
            explorer: s.name.to_string(),
            dice,
            healed,
        }
    }

    /// The roll for the log, such as "Janus Draik's vitality roll: 5. 1 wound healed."
    pub fn line(&self) -> String {
        let faces: Vec<String> = self.dice.iter().map(u8::to_string).collect();
        let healed = match self.healed {
            0 => "No wounds healed".to_string(),
            1 => "1 wound healed".to_string(),
            n => format!("{n} wounds healed"),
        };
        format!(
            "{}'s vitality roll: {}. {healed}.",
            self.explorer,
            faces.join(" ")
        )
    }
}

impl Expedition {
    pub fn begin(party: Vec<Member>, dead: Vec<Kind>) -> Expedition {
        Expedition {
            cleared: 0,
            recovery: Vec::new(),
            party,
            dead,
        }
    }

    /// The encounter being played, counted from 1.
    pub fn encounter_number(&self) -> u32 {
        self.cleared + 1
    }

    /// The party as `encounter`, this expedition's current one, has left it.
    pub fn party_after(&self, encounter: &Encounter) -> Vec<Member> {
        (self.party.iter().zip(1..))
            .map(|(member, id)| {
                let standing = encounter.unit(id);
                let fallen = || encounter.fallen.iter().find(|u| u.id == id);
                let Some(unit) = standing.or_else(fallen) else {
                    return member.clone();
                };
                Member {
                    kind: member.kind,
                    wounds: unit.wounds().expect("a party member is an explorer"),
                    pack: encounter.packs[&id].clone(),
                    removed: standing.is_none(),
                }
            })
            .collect()
    }

    /// The expedition one encounter on after `won`, an encounter the party won: the explorers
    /// still standing keep what their vitality rolls leave of their wounds.
    pub fn press_on(&self, won: &Encounter, rng: &mut impl Rng) -> Expedition {
        let mut party = self.party_after(won);
        let standing = party.iter_mut().filter(|m| !m.removed);
        let recovery = standing.map(|m| VitalityRoll::make(m, rng)).collect();
        Expedition {
            cleared: self.cleared + 1,
            recovery,
            party,
            dead: self.dead.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Pack, Unit, Wounds};
    use crate::enemy_turn::testing::{h, hurt, line_board};
    use crate::rng::doubles::Script;

    fn wounds(normal: usize, grievous: usize) -> Wounds {
        Wounds { normal, grievous }
    }

    /// An expedition of as many explorers as `taken`, and its encounter just won, with each
    /// explorer's wounds. `None` is an explorer removed with 3 normal wounds and 1 grievous.
    fn won(taken: &[Option<(usize, usize)>]) -> (Expedition, Encounter) {
        let party = taken.iter().map(|_| Member::new(Kind::Explorer)).collect();
        let mut standing: Vec<Unit> = Vec::new();
        let mut fallen = Vec::new();
        for (&w, id) in taken.iter().zip(1..) {
            let unit = |w| hurt(id, Kind::Explorer, h(id as i32), w);
            match w {
                Some(w) => standing.push(unit(w)),
                None => fallen.push(unit((3, 1))),
            }
        }
        let mut encounter = Encounter::with_units(line_board(12), standing, &mut Script(vec![]));
        for unit in fallen {
            encounter.packs.insert(unit.id, Pack::default());
            encounter.fallen.push(unit);
        }
        encounter.end(crate::stats::Ending::Victory);
        (Expedition::begin(party, Vec::new()), encounter)
    }

    /// The d6 faces each explorer rolls, in order, as `Script` values.
    fn faces(faces: &[u32]) -> Script {
        Script(faces.iter().map(|f| f - 1).collect())
    }

    #[test]
    fn a_four_or_more_heals_one_normal_wound_and_never_a_grievous_one() {
        let (start, won) = won(&[Some((2, 1)), Some((0, 1)), Some((1, 0))]);
        let next = start.press_on(&won, &mut faces(&[4, 6, 3]));
        let carried: Vec<Wounds> = next.party.iter().map(|m| m.wounds).collect();
        assert_eq!(carried, [wounds(1, 1), wounds(0, 1), wounds(1, 0)]);
        let healed: Vec<usize> = next.recovery.iter().map(|r| r.healed).collect();
        assert_eq!(healed, [1, 0, 0], "a 6 with no normal wound heals nothing");
        assert_eq!(
            next.recovery[0].line(),
            "Explorer's vitality roll: 4. 1 wound healed."
        );
        assert_eq!(
            next.recovery[2].line(),
            "Explorer's vitality roll: 3. No wounds healed."
        );
    }

    #[test]
    fn each_win_counts_up_and_a_removed_explorer_keeps_their_place_without_rolling() {
        let (start, first) = won(&[Some((0, 0)), None, Some((1, 0))]);
        assert_eq!(start.encounter_number(), 1);
        let second = start.press_on(&first, &mut faces(&[1, 1]));
        assert_eq!((second.cleared, second.encounter_number()), (1, 2));
        let removed: Vec<bool> = second.party.iter().map(|m| m.removed).collect();
        assert_eq!(removed, [false, true, false]);
        assert_eq!(second.party[1].wounds, wounds(3, 1), "as when removed");
        assert_eq!(second.recovery.len(), 2, "one roll per explorer standing");

        let next = Encounter::new(&second.party, &mut crate::rng::doubles::Lcg(3));
        assert_eq!(next.explorers(), [1, 3], "explorers keep their ids");
        let third = second.press_on(&next, &mut faces(&[1, 1]));
        assert!(third.party[1].removed, "still out an encounter later");
        assert_eq!(third.party[1].wounds, wounds(3, 1));
    }

    #[test]
    fn archeotech_goes_with_its_explorer_even_when_they_are_removed() {
        let (start, mut won) = won(&[Some((0, 0)), None]);
        won.packs.get_mut(&1).unwrap().archeotech = 2;
        won.packs.get_mut(&2).unwrap().archeotech = 5;
        let next = start.press_on(&won, &mut faces(&[1]));
        let carried: Vec<u32> = next.party.iter().map(|m| m.pack.archeotech).collect();
        assert_eq!(carried, [2, 5]);
    }
}
