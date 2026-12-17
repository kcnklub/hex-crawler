//! Who sits at a hosted table, which explorers each player plays, and who may act right now.
//! The host owns the one live `Table` and sends it whole; joiners replace theirs with it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::encounter::{Encounter, LineKind, LogLine, Member, Phase, Side, UnitId, stats};
use crate::expedition::Expedition;
use crate::rng::Rng;
use crate::roster::Party;
use crate::stats::Ending;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub presence: Presence,
}

/// Whether a player is at the table and, if not, who plays their explorers. Joining again under
/// the same name makes them `Here`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    Here,
    /// Their connection dropped. The table waits on their explorers' turns.
    Away,
    /// Their connection dropped and the host took over their explorers.
    Covered,
}

/// One encounter in progress and who plays what in it.
#[derive(Serialize, Deserialize)]
pub struct Deal {
    /// Counts deals at this table from 1, so a command sent during an earlier encounter is stale.
    pub number: u32,
    pub encounter: Encounter,
    /// Explorer id to the name of the player who plays it.
    pub seats: BTreeMap<UnitId, String>,
    /// The expedition this encounter is part of.
    pub expedition: Expedition,
}

/// The activation a command was sent for. The host drops a command whose stamp is not the
/// current one, so a double-pressed End cannot also end the next activation, even when the
/// same player owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub deal: u32,
    pub round: u32,
    pub turn_index: usize,
    pub unit: UnitId,
}

#[derive(Serialize, Deserialize)]
#[serde(try_from = "TableParts")]
pub struct Table {
    /// `players[0]` is the host; the rest are in join order.
    players: Vec<Player>,
    /// `None` is the lobby.
    deal: Option<Deal>,
}

#[derive(Deserialize)]
struct TableParts {
    players: Vec<Player>,
    deal: Option<Deal>,
}

impl TryFrom<TableParts> for Table {
    type Error = &'static str;
    fn try_from(parts: TableParts) -> Result<Table, &'static str> {
        if parts.players.is_empty() {
            return Err("a table has a host");
        }
        Ok(Table {
            players: parts.players,
            deal: parts.deal,
        })
    }
}

/// What one player may do right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control<'a> {
    You,
    Waiting(&'a str),
    /// Nobody may act: it is the turn of a player who is away. Only the host can take over.
    Away {
        player: &'a str,
        can_take_over: bool,
    },
    Enemies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameTaken;

impl Table {
    pub fn new(host: String) -> Table {
        Table {
            players: vec![Player {
                name: host,
                presence: Presence::Here,
            }],
            deal: None,
        }
    }

    pub fn host(&self) -> &str {
        &self.players[0].name
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn deal(&self) -> Option<&Deal> {
        self.deal.as_ref()
    }

    pub fn encounter_mut(&mut self) -> Option<&mut Encounter> {
        self.deal.as_mut().map(|d| &mut d.encounter)
    }

    /// A player arrives. A name that dropped earlier is connected again and keeps its seats. A
    /// new name joins at the end and, mid-encounter, watches until the next deal. A name that is
    /// connected already is refused, so nobody can act as another player.
    pub fn seat(&mut self, name: &str) -> Result<(), NameTaken> {
        match self.players.iter_mut().find(|p| p.name == name) {
            Some(p) if p.presence == Presence::Here => Err(NameTaken),
            Some(p) => {
                p.presence = Presence::Here;
                Ok(())
            }
            None => {
                self.players.push(Player {
                    name: name.to_string(),
                    presence: Presence::Here,
                });
                Ok(())
            }
        }
    }

    /// A player's connection closed. The host never drops: the table ends with them.
    pub fn drop_player(&mut self, name: &str) {
        if let Some(p) = self.players[1..].iter_mut().find(|p| p.name == name) {
            p.presence = Presence::Away;
        }
    }

    /// The host takes over the explorers of the away player whose turn it is, until that player
    /// comes back. Does nothing on any other turn.
    pub fn take_over(&mut self) {
        let owner = (self.deal.as_ref()).and_then(|d| self.owner_during(&d.encounter.phase));
        let Some(away) = owner.map(|p| p.name.clone()) else {
            return;
        };
        for p in &mut self.players {
            if p.name == away && p.presence == Presence::Away {
                p.presence = Presence::Covered;
            }
        }
    }

    /// Deals the next encounter, from the lobby or after one ends. After a victory the
    /// expedition goes on: the explorers still standing make their vitality rolls and keep
    /// their players while those are connected. Otherwise a new expedition starts with
    /// `party`. Disconnected players are dropped first, and explorers without a player are
    /// dealt, in id order, to the players in join order, round-robin.
    pub fn deal_encounter(&mut self, party: Party, rng: &mut impl Rng) {
        self.players.retain(|p| p.presence == Presence::Here);
        let number = self.deal.as_ref().map_or(1, |d| d.number + 1);
        let (expedition, members, owners) = match self.deal.take() {
            Some(d) if d.encounter.outcome() == Some(Ending::Victory) => {
                let (expedition, members) = d.expedition.after_victory(&d.encounter, rng);
                let owners = explorer_ids(&d.encounter)
                    .map(|id| d.seats.get(&id).filter(|o| self.is_connected(o)).cloned())
                    .collect();
                (expedition, members, owners)
            }
            _ => (Expedition::default(), Member::fresh(party, rng), Vec::new()),
        };
        let mut encounter = Encounter::new(&members, rng);
        let opening = std::iter::once(LogLine {
            kind: LineKind::Round,
            text: format!("Encounter {}", expedition.encounter_number()),
        })
        .chain(expedition.recovery.iter().map(|roll| LogLine {
            kind: LineKind::Event,
            text: roll.line(),
        }));
        encounter.log.splice(0..0, opening);
        let mut names = self.players.iter().map(|p| p.name.clone()).cycle();
        let mut owners = owners.into_iter();
        let seats = explorer_ids(&encounter)
            .map(|id| {
                let owner = owners.next().flatten();
                (
                    id,
                    owner.unwrap_or_else(|| names.next().expect("a table has a host")),
                )
            })
            .collect();
        self.deal = Some(Deal {
            number,
            encounter,
            seats,
            expedition,
        });
    }

    /// The one player who may act now: the host in the lobby and after an encounter ends, the owner
    /// of the active explorer (or the host once they took over), nobody while that owner is away
    /// or enemies act.
    pub fn controller(&self) -> Option<&str> {
        match &self.deal {
            Some(deal) => self.controller_during(&deal.encounter.phase),
            None => Some(self.host()),
        }
    }

    fn controller_during(&self, phase: &Phase) -> Option<&str> {
        match phase {
            Phase::Over(_) => Some(self.host()),
            Phase::EnemyActivation { .. } => None,
            Phase::ExplorerActivation { .. } => {
                let owner = self.owner_during(phase)?;
                match owner.presence {
                    Presence::Here => Some(&owner.name),
                    Presence::Away => None,
                    Presence::Covered => Some(self.host()),
                }
            }
        }
    }

    /// The player who was dealt the explorer whose turn `phase` is, here or not.
    pub fn owner_during(&self, phase: &Phase) -> Option<&Player> {
        let Phase::ExplorerActivation { unit, .. } = phase else {
            return None;
        };
        let name = self.deal.as_ref()?.seats.get(unit)?;
        self.players.iter().find(|p| p.name == *name)
    }

    pub fn control_for(&self, name: &str) -> Control<'_> {
        match &self.deal {
            Some(deal) => self.control_during(&deal.encounter.phase, name),
            None if name == self.host() => Control::You,
            None => Control::Waiting(self.host()),
        }
    }

    /// What `name` could do while the encounter was in `phase`. The board can still show a phase
    /// that has passed, while the dice that ended it play.
    pub fn control_during(&self, phase: &Phase, name: &str) -> Control<'_> {
        match (self.controller_during(phase), self.owner_during(phase)) {
            (Some(p), _) if p == name => Control::You,
            (Some(p), _) => Control::Waiting(p),
            (None, Some(owner)) => Control::Away {
                player: &owner.name,
                can_take_over: name == self.host(),
            },
            (None, None) => Control::Enemies,
        }
    }

    /// The current activation, or `None` in the lobby and after an encounter ends.
    pub fn stamp(&self) -> Option<Stamp> {
        let deal = self.deal.as_ref()?;
        Some(Stamp {
            deal: deal.number,
            round: deal.encounter.round.number,
            turn_index: deal.encounter.round.index,
            unit: deal.encounter.active_unit()?,
        })
    }

    /// Whether the host applies a command from `sender` sent for the activation `stamp`.
    pub fn accepts(&self, sender: &str, stamp: Stamp) -> bool {
        self.controller() == Some(sender) && self.stamp() == Some(stamp)
    }

    fn is_connected(&self, name: &str) -> bool {
        (self.players.iter()).any(|p| p.presence == Presence::Here && p.name == name)
    }
}

/// The explorers' ids in id order.
fn explorer_ids(encounter: &Encounter) -> impl Iterator<Item = UnitId> {
    let mut ids: Vec<UnitId> = (encounter.units.iter())
        .filter(|u| stats(u.kind).side() == Side::Explorers)
        .map(|u| u.id)
        .collect();
    ids.sort();
    ids.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Die, Health, Wounds};
    use crate::rng::doubles::{Lcg, Script};

    fn table_of(names: &[&str]) -> Table {
        let mut table = Table::new(names[0].to_string());
        for name in &names[1..] {
            table.seat(name).unwrap();
        }
        table
    }

    fn seats(table: &Table) -> Vec<&str> {
        table
            .deal()
            .unwrap()
            .seats
            .values()
            .map(String::as_str)
            .collect()
    }

    fn encounter(table: &mut Table) -> &mut Encounter {
        table.encounter_mut().unwrap()
    }

    fn activate(table: &mut Table, unit: UnitId) {
        encounter(table).phase = Phase::ExplorerActivation {
            unit,
            dice: vec![Die {
                value: 1,
                spent: false,
            }],
            selected_die: None,
            destiny_spent: 0,
        };
    }

    #[test]
    fn a_turn_still_on_the_board_belongs_to_its_own_player_not_the_away_one_after_it() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let turn_of = |table: &Table, name: &str| {
            let seats = &table.deal().unwrap().seats;
            *seats.iter().find(|(_, owner)| *owner == name).unwrap().0
        };
        let (hosts, theirs) = (turn_of(&table, "host"), turn_of(&table, "a"));
        activate(&mut table, hosts);
        let shown = table.deal().unwrap().encounter.phase.clone();
        activate(&mut table, theirs);
        table.drop_player("a");
        assert_eq!(table.control_during(&shown, "host"), Control::You);
        assert_eq!(
            table.control_for("host"),
            Control::Away {
                player: "a",
                can_take_over: true,
            }
        );
    }

    #[test]
    fn explorers_are_dealt_round_robin_in_join_order() {
        let cases: [(&[&str], [&str; 4]); 5] = [
            (&["host"], ["host", "host", "host", "host"]),
            (&["host", "a"], ["host", "a", "host", "a"]),
            (&["host", "a", "b"], ["host", "a", "b", "host"]),
            (&["host", "a", "b", "c"], ["host", "a", "b", "c"]),
            (&["host", "a", "b", "c", "d"], ["host", "a", "b", "c"]),
        ];
        for (names, expected) in cases {
            let mut table = table_of(names);
            table.deal_encounter(Party::Random, &mut Lcg(1));
            assert_eq!(seats(&table), expected, "{} players", names.len());
            let explorer_ids: Vec<UnitId> = table.deal().unwrap().seats.keys().copied().collect();
            let mut alive: Vec<UnitId> = table
                .deal()
                .unwrap()
                .encounter
                .units
                .iter()
                .filter(|u| stats(u.kind).side() == Side::Explorers)
                .map(|u| u.id)
                .collect();
            alive.sort();
            assert_eq!(explorer_ids, alive);
        }
    }

    /// The explorers' names and (normal, grievous) wounds, in id order.
    fn party(table: &Table) -> Vec<(&'static str, usize, usize)> {
        let encounter = &table.deal().unwrap().encounter;
        (encounter.units.iter())
            .filter_map(|u| match u.health {
                Health::Explorer(w) => Some((stats(u.kind).name, w.normal, w.grievous)),
                Health::Enemy(_) => None,
            })
            .collect()
    }

    #[test]
    fn after_a_victory_the_survivors_go_on_with_their_wounds_and_their_players() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let ids: Vec<UnitId> = table.deal().unwrap().seats.keys().copied().collect();
        let names: Vec<&str> = party(&table).iter().map(|p| p.0).collect();
        let won = encounter(&mut table);
        won.units
            .retain(|u| u.id != ids[1] && stats(u.kind).side() == Side::Explorers);
        won.units[0].health = Health::Explorer(Wounds {
            normal: 2,
            grievous: 1,
        });
        won.end(Ending::Victory);

        table.deal_encounter(Party::Random, &mut Script(vec![5]));
        let deal = table.deal().unwrap();
        assert_eq!(deal.expedition.encounter_number(), 2);
        assert_eq!(
            party(&table),
            [(names[0], 1, 1), (names[2], 0, 0), (names[3], 0, 0)],
            "the 6 heals one normal wound; the removed explorer is gone"
        );
        assert_eq!(seats(&table), ["host", "host", "a"]);
        let log: Vec<&str> = deal.encounter.log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            log[..4],
            [
                "Encounter 2".to_string(),
                format!("{}'s vitality roll: 6. 1 wound healed.", names[0]),
                format!("{}'s vitality roll: 1. No wounds healed.", names[2]),
                format!("{}'s vitality roll: 1. No wounds healed.", names[3]),
            ]
        );
    }

    #[test]
    fn a_survivor_whose_player_left_goes_to_the_players_still_here() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let won = encounter(&mut table);
        won.units
            .retain(|u| stats(u.kind).side() == Side::Explorers);
        won.end(Ending::Victory);
        table.drop_player("a");
        table.deal_encounter(Party::Random, &mut Lcg(2));
        assert_eq!(seats(&table), ["host"; 4]);
    }

    #[test]
    fn a_defeat_ends_the_expedition_and_the_next_deal_starts_a_fresh_one() {
        let mut table = table_of(&["host"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let won = encounter(&mut table);
        won.units
            .retain(|u| stats(u.kind).side() == Side::Explorers);
        won.end(Ending::Victory);
        table.deal_encounter(Party::Random, &mut Lcg(2));
        let lost = encounter(&mut table);
        lost.units[0].health = Health::Explorer(Wounds {
            normal: 1,
            grievous: 0,
        });
        lost.end(Ending::Defeat);
        assert_eq!(table.deal().unwrap().expedition.cleared, 1);

        table.deal_encounter(Party::Random, &mut Lcg(3));
        let deal = table.deal().unwrap();
        assert_eq!(deal.expedition, Expedition::default());
        assert_eq!(party(&table).len(), 4);
        assert!(party(&table).iter().all(|&(_, n, g)| (n, g) == (0, 0)));
        assert_eq!(deal.encounter.log[0].text, "Encounter 1");
    }

    #[test]
    fn the_host_controls_the_lobby_and_the_end_and_nobody_controls_enemies() {
        let mut table = table_of(&["host", "a"]);
        assert_eq!(table.controller(), Some("host"));
        assert_eq!(table.control_for("a"), Control::Waiting("host"));
        table.deal_encounter(Party::Random, &mut Lcg(1));

        let a_explorer = *table.deal().unwrap().seats.keys().nth(1).unwrap();
        activate(&mut table, a_explorer);
        assert_eq!(table.controller(), Some("a"));
        assert_eq!(table.control_for("a"), Control::You);
        assert_eq!(table.control_for("host"), Control::Waiting("a"));

        encounter(&mut table).phase = Phase::EnemyActivation {
            unit: 99,
            timer: 0.0,
            acted: false,
        };
        assert_eq!(table.controller(), None);
        assert_eq!(table.control_for("host"), Control::Enemies);

        for outcome in [Ending::Victory, Ending::Defeat] {
            encounter(&mut table).end(outcome);
            assert_eq!(table.controller(), Some("host"));
            assert_eq!(table.control_for("a"), Control::Waiting("host"));
        }
    }

    #[test]
    fn a_dropped_players_turn_waits_for_them_and_they_rejoin_with_their_seats() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let before = seats(&table).join(",");
        let a_explorer = *table.deal().unwrap().seats.keys().nth(1).unwrap();
        activate(&mut table, a_explorer);

        table.drop_player("a");
        assert_ne!(table.control_for("host"), Control::You);
        assert!(!table.accepts("host", table.stamp().unwrap()));
        table.seat("a").unwrap();
        assert_eq!(table.control_for("a"), Control::You);
        assert_eq!(seats(&table).join(","), before);
    }

    #[test]
    fn the_host_takes_over_an_away_player_until_they_are_back() {
        let mut table = table_of(&["host", "a", "b"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let ids: Vec<UnitId> = table.deal().unwrap().seats.keys().copied().collect();
        activate(&mut table, ids[1]);
        table.take_over();
        assert_eq!(table.control_for("a"), Control::You, "a is here");

        table.drop_player("a");
        table.drop_player("b");
        for (name, can_take_over) in [("host", true), ("b", false)] {
            let away = Control::Away {
                player: "a",
                can_take_over,
            };
            assert_eq!(table.control_for(name), away);
        }
        table.take_over();
        assert_eq!(table.control_for("host"), Control::You);
        assert!(table.accepts("host", table.stamp().unwrap()));

        activate(&mut table, ids[2]);
        assert_ne!(table.control_for("host"), Control::You, "b's turn waits");

        activate(&mut table, ids[1]);
        assert_eq!(table.control_for("host"), Control::You, "a's next turn");
        table.seat("a").unwrap();
        assert_eq!(table.control_for("a"), Control::You);
        table.drop_player("a");
        assert_ne!(table.control_for("host"), Control::You, "away again");
    }

    #[test]
    fn a_connected_name_is_refused_and_the_host_never_drops() {
        let mut table = table_of(&["host", "a"]);
        assert_eq!(table.seat("a"), Err(NameTaken));
        assert_eq!(table.seat("host"), Err(NameTaken));
        table.drop_player("host");
        assert_eq!(table.seat("host"), Err(NameTaken));
        assert_eq!(table.players().len(), 2);
    }

    #[test]
    fn a_latecomer_watches_until_the_next_deal() {
        let mut table = table_of(&["host"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        table.seat("late").unwrap();
        assert!(!seats(&table).contains(&"late"));
        table.deal_encounter(Party::Random, &mut Lcg(2));
        assert!(seats(&table).contains(&"late"));
    }

    #[test]
    fn a_new_deal_drops_absent_players_and_counts_up() {
        let mut table = table_of(&["host", "a", "b"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        table.drop_player("a");
        table.deal_encounter(Party::Random, &mut Lcg(2));
        let names: Vec<&str> = table.players().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["host", "b"]);
        assert_eq!(seats(&table), ["host", "b", "host", "b"]);
        assert_eq!(table.deal().unwrap().number, 2);
    }

    #[test]
    fn the_host_accepts_only_the_controller_for_the_current_activation() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(1));
        let ids: Vec<UnitId> = table.deal().unwrap().seats.keys().copied().collect();
        activate(&mut table, ids[1]);
        let now = table.stamp().unwrap();
        assert!(table.accepts("a", now));
        assert!(!table.accepts("host", now));
        assert!(!table.accepts("b", now));

        activate(&mut table, ids[3]);
        assert!(!table.accepts("a", now));
        assert!(table.accepts("a", table.stamp().unwrap()));

        let restarted = Stamp {
            deal: now.deal + 1,
            ..table.stamp().unwrap()
        };
        assert!(!table.accepts("a", restarted));
    }

    #[test]
    fn a_table_reads_back_whole_and_refuses_one_without_a_host() {
        let mut table = table_of(&["host", "a"]);
        table.deal_encounter(Party::Random, &mut Lcg(4));
        table.drop_player("a");
        let json = serde_json::to_string(&table).unwrap();
        let back: Table = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
        assert_eq!(back.players(), table.players());
        assert_eq!(back.stamp(), table.stamp());

        assert!(serde_json::from_str::<Table>(r#"{"players":[],"deal":null}"#).is_err());
        assert!(serde_json::from_str::<Table>("not json").is_err());
    }
}
