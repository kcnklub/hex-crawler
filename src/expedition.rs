//! An expedition: encounters played one after another by one party, until one ends in defeat.
//! After each won encounter every explorer still standing makes a vitality roll to heal normal
//! wounds, then goes into the next encounter with the wounds left. Explorers removed during an
//! encounter are gone for the rest of the expedition. Pure; table.rs deals each encounter.

use serde::{Deserialize, Serialize};

use crate::encounter::{Encounter, Health, Member, stats};
use crate::rng::Rng;

/// A vitality die heals one normal wound on this face or higher.
const VITALITY_HEALS_ON: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    /// Encounters won so far.
    pub cleared: u32,
    /// The vitality rolls made before the encounter now being played, in explorer order.
    /// Empty in the first encounter.
    pub recovery: Vec<VitalityRoll>,
}

/// One explorer's vitality roll between two encounters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VitalityRoll {
    pub explorer: String,
    pub dice: Vec<u8>,
    pub healed: usize,
}

impl VitalityRoll {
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
    /// The encounter being played, counted from 1.
    pub fn encounter_number(&self) -> u32 {
        self.cleared + 1
    }

    /// After `won`, an encounter the party won: the expedition one encounter on, and the
    /// explorers still standing with what their vitality rolls left of their wounds.
    pub fn after_victory(&self, won: &Encounter, rng: &mut impl Rng) -> (Expedition, Vec<Member>) {
        let mut recovery = Vec::new();
        let mut party = Vec::new();
        for unit in &won.units {
            let Health::Explorer(mut wounds) = unit.health else {
                continue;
            };
            let s = stats(unit.kind);
            let count = s.vitality_dice().expect("an explorer has vitality dice");
            let dice: Vec<u8> = (0..count).map(|_| rng.d6()).collect();
            let heals = dice.iter().filter(|&&d| d >= VITALITY_HEALS_ON).count();
            let healed = heals.min(wounds.normal);
            wounds.normal -= healed;
            recovery.push(VitalityRoll {
                explorer: s.name.to_string(),
                dice,
                healed,
            });
            party.push(Member {
                kind: unit.kind,
                wounds,
            });
        }
        let next = Expedition {
            cleared: self.cleared + 1,
            recovery,
        };
        (next, party)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Kind, Wounds};
    use crate::enemy_turn::testing::{h, hurt, line_board};
    use crate::rng::doubles::Script;

    /// An encounter on a corridor with these explorers and no enemies, as a won one looks.
    fn won(wounds: &[(usize, usize)]) -> Encounter {
        let units = (wounds.iter().zip(1..))
            .map(|(&w, id)| hurt(id, Kind::Explorer, h(id as i32), w))
            .collect();
        let mut encounter = Encounter::with_units(line_board(12), units, &mut Script(vec![]));
        encounter.end(crate::stats::Ending::Victory);
        encounter
    }

    /// The d6 faces each explorer rolls, in order, as `Script` values.
    fn faces(faces: &[u32]) -> Script {
        Script(faces.iter().map(|f| f - 1).collect())
    }

    fn carried(party: &[Member]) -> Vec<Wounds> {
        party.iter().map(|m| m.wounds).collect()
    }

    #[test]
    fn a_four_or_more_heals_one_normal_wound_and_never_a_grievous_one() {
        let start = Expedition::default();
        let (next, party) =
            start.after_victory(&won(&[(2, 1), (0, 1), (1, 0)]), &mut faces(&[4, 6, 3]));
        assert_eq!(
            carried(&party),
            [
                Wounds {
                    normal: 1,
                    grievous: 1
                },
                Wounds {
                    normal: 0,
                    grievous: 1
                },
                Wounds {
                    normal: 1,
                    grievous: 0
                },
            ]
        );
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
    fn each_win_counts_up_and_only_explorers_still_standing_go_on() {
        let start = Expedition::default();
        assert_eq!(start.encounter_number(), 1);
        let (second, party) = start.after_victory(&won(&[(0, 0), (1, 0)]), &mut faces(&[1, 1]));
        assert_eq!((second.cleared, second.encounter_number()), (1, 2));
        assert_eq!(party.len(), 2);
        let (third, party) = second.after_victory(&won(&[(3, 0)]), &mut faces(&[1]));
        assert_eq!((third.cleared, party.len()), (2, 1));
        assert_eq!(third.recovery.len(), 1, "only this win's rolls are kept");
    }
}
