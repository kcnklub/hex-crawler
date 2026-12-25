//! Who sits at a hosted table, whether they are in the lobby, in an encounter or at Precipice,
//! which explorers each player plays, and who may act right now. The host owns the one
//! live `Table` and sends it whole; joiners replace theirs with it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::encounter::{Encounter, Kind, LineKind, LogLine, Member, Phase, UnitId};
use crate::expedition::Expedition;
use crate::gear::Gear;
use crate::precipice::Precipice;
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

/// Where the players are.
#[derive(Serialize, Deserialize)]
enum Place {
    Lobby,
    /// Playing an encounter, or looking at how it ended.
    Encounter(Box<Deal>),
    Precipice(Precipice),
}

/// What the host does to move the table on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// From the lobby or Precipice: start an expedition.
    Begin,
    /// After a victory: go on to the expedition's next encounter.
    PressOn,
    /// After a victory: end the expedition at Precipice.
    Return,
    /// After the campaign is lost, by a defeat or at Precipice: start over with new explorers.
    NewCampaign,
}

#[derive(Serialize, Deserialize)]
#[serde(try_from = "TableParts")]
pub struct Table {
    /// `players[0]` is the host; the rest are in join order.
    players: Vec<Player>,
    /// How many encounters this table has dealt.
    deals: u32,
    place: Place,
}

#[derive(Deserialize)]
struct TableParts {
    players: Vec<Player>,
    deals: u32,
    place: Place,
}

impl TryFrom<TableParts> for Table {
    type Error = &'static str;
    fn try_from(parts: TableParts) -> Result<Table, &'static str> {
        if parts.players.is_empty() {
            return Err("a table has a host");
        }
        Ok(Table {
            players: parts.players,
            deals: parts.deals,
            place: parts.place,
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
            deals: 0,
            place: Place::Lobby,
        }
    }

    pub fn host(&self) -> &str {
        &self.players[0].name
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn deal(&self) -> Option<&Deal> {
        match &self.place {
            Place::Encounter(deal) => Some(deal),
            _ => None,
        }
    }

    pub fn precipice(&self) -> Option<&Precipice> {
        match &self.place {
            Place::Precipice(precipice) => Some(precipice),
            _ => None,
        }
    }

    pub fn encounter_mut(&mut self) -> Option<&mut Encounter> {
        match &mut self.place {
            Place::Encounter(deal) => Some(&mut deal.encounter),
            _ => None,
        }
    }

    /// A player arrives. A name that dropped earlier is connected again and keeps its seats. A
    /// new name joins at the end and watches until the next expedition begins. A name that is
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
        let owner = self
            .deal()
            .and_then(|d| self.owner_during(&d.encounter.phase));
        let Some(away) = owner.map(|p| p.name.clone()) else {
            return;
        };
        for p in &mut self.players {
            if p.name == away && p.presence == Presence::Away {
                p.presence = Presence::Covered;
            }
        }
    }

    /// The steps the host can take now, the main one first. None while an encounter is on.
    pub fn steps(&self) -> &'static [Step] {
        match &self.place {
            Place::Precipice(precipice) if precipice.is_lost() => &[Step::NewCampaign],
            Place::Lobby | Place::Precipice(_) => &[Step::Begin],
            Place::Encounter(deal) => match deal.encounter.outcome() {
                Some(Ending::Victory) => &[Step::PressOn, Step::Return],
                Some(Ending::Defeat) => &[Step::NewCampaign],
                None => &[],
            },
        }
    }

    /// Moves the table on by `step`, or does nothing when it is not one of `steps`.
    /// Disconnected players are dropped first. A new campaign deals `party`, and so does
    /// beginning from the lobby.
    ///
    /// Beginning an expedition and returning to Precipice each deal the explorers to the players
    /// in join order, round-robin. Pressing on keeps every explorer with their player, and deals
    /// out only those whose player has left.
    pub fn take(&mut self, step: Step, party: Party, rng: &mut impl Rng) {
        if !self.steps().contains(&step) {
            return;
        }
        self.players.retain(|p| p.presence == Presence::Here);
        self.place = match (std::mem::replace(&mut self.place, Place::Lobby), step) {
            (Place::Encounter(d), Step::PressOn) => {
                let next = d.expedition.press_on(&d.encounter, rng);
                self.encounter_of(next, d.seats, rng)
            }
            (Place::Encounter(d), Step::Return) => {
                let cleared = d.expedition.cleared + 1;
                let party = d.expedition.party_after(&d.encounter);
                let seats = self.seats(party.len(), &BTreeMap::new());
                let dead = d.expedition.dead;
                Place::Precipice(Precipice::arrive(party, dead, cleared, seats, rng))
            }
            (Place::Precipice(precipice), Step::Begin) => {
                let expedition = Expedition::begin(precipice.party(), precipice.dead);
                self.encounter_of(expedition, BTreeMap::new(), rng)
            }
            _ => {
                let party = Member::fresh(party, rng);
                let expedition = Expedition::begin(party, Vec::new());
                self.encounter_of(expedition, BTreeMap::new(), rng)
            }
        };
    }

    /// The next encounter of `expedition`. `kept` seats stay as they are.
    fn encounter_of(
        &mut self,
        expedition: Expedition,
        kept: BTreeMap<UnitId, String>,
        rng: &mut impl Rng,
    ) -> Place {
        let mut encounter = Encounter::new(&expedition.party, rng);
        let opening = std::iter::once(LogLine {
            kind: LineKind::Round,
            text: format!("Encounter {}", expedition.encounter_number()),
        })
        .chain(expedition.recovery.iter().map(|roll| LogLine {
            kind: LineKind::Event,
            text: roll.line(),
        }));
        encounter.log.splice(0..0, opening);
        self.deals += 1;
        Place::Encounter(Box::new(Deal {
            number: self.deals,
            encounter,
            seats: self.seats(expedition.party.len(), &kept),
            expedition,
        }))
    }

    /// A player for each place in a party of `size`: the one in `kept` while they are still
    /// here, else the players in join order, round-robin.
    fn seats(&self, size: usize, kept: &BTreeMap<UnitId, String>) -> BTreeMap<UnitId, String> {
        let mut names = self.players.iter().map(|p| p.name.clone()).cycle();
        (1..=size as UnitId)
            .map(|id| {
                let owner = kept.get(&id).filter(|o| self.is_connected(o)).cloned();
                (
                    id,
                    owner.unwrap_or_else(|| names.next().expect("a table has a host")),
                )
            })
            .collect()
    }

    /// The one player who may act now: the host in the lobby, at Precipice and after an encounter
    /// ends, the owner of the active explorer (or the host once they took over), nobody while that
    /// owner is away or enemies act.
    pub fn controller(&self) -> Option<&str> {
        match self.deal() {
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
        let name = self.deal()?.seats.get(unit)?;
        self.players.iter().find(|p| p.name == *name)
    }

    pub fn control_for(&self, name: &str) -> Control<'_> {
        match self.deal() {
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

    /// The current activation, or `None` outside an encounter and after it ends.
    pub fn stamp(&self) -> Option<Stamp> {
        let deal = self.deal()?;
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

    /// Whether `name` acts for the explorer in place `unit` at Precipice: the player who plays
    /// them, or the host while that player is away.
    pub fn may_act_for(&self, name: &str, unit: UnitId) -> bool {
        let owner = self.precipice().and_then(|p| p.seats.get(&unit));
        owner.is_some_and(|owner| match self.is_connected(owner) {
            true => owner == name,
            false => name == self.host(),
        })
    }

    /// `name` chooses `kind` to replace the explorer who died in place `unit`. Does nothing when
    /// they may not or `kind` cannot.
    pub fn replace(&mut self, name: &str, unit: UnitId, kind: Kind) {
        if self.may_act_for(name, unit)
            && let Place::Precipice(precipice) = &mut self.place
        {
            precipice.replace(unit, kind);
        }
    }

    /// `name` buys `gear` at Precipice for the explorer in place `unit`. Does nothing when they
    /// may not or cannot.
    pub fn buy(&mut self, name: &str, unit: UnitId, gear: Gear) {
        if self.may_act_for(name, unit)
            && let Place::Precipice(precipice) = &mut self.place
        {
            precipice.buy(unit, gear);
        }
    }

    fn is_connected(&self, name: &str) -> bool {
        (self.players.iter()).any(|p| p.presence == Presence::Here && p.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Bonus, Die, Health, Side, Wound, Wounds, stats};
    use crate::rng::doubles::{Lcg, Script};

    fn begin(table: &mut Table, seed: u64) {
        table.take(Step::Begin, Party::Random, &mut Lcg(seed));
    }

    /// Ends the encounter by `outcome`, then takes `step`.
    fn finish(table: &mut Table, outcome: Ending, step: Step, seed: u64) {
        encounter(table).end(outcome);
        table.take(step, Party::Random, &mut Lcg(seed));
    }

    /// Wounds explorer `id` until they are removed from the board.
    fn remove(encounter: &mut Encounter, id: UnitId) {
        let enemies = |u: &&crate::encounter::Unit| stats(u.kind).side() == Side::Enemies;
        let by = encounter.units.iter().find(enemies).unwrap().id;
        while encounter.unit(id).is_some() {
            encounter.wound(id, Wound::Normal, by);
        }
    }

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
            bonus: Bonus::default(),
        };
    }

    #[test]
    fn a_turn_still_on_the_board_belongs_to_its_own_player_not_the_away_one_after_it() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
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
            begin(&mut table, 1);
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
    fn pressing_on_keeps_the_survivors_wounds_and_players() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
        let names: Vec<&str> = party(&table).iter().map(|p| p.0).collect();
        let won = encounter(&mut table);
        won.units[0].health = Health::Explorer(Wounds {
            normal: 2,
            grievous: 1,
        });
        remove(won, 2);
        won.end(Ending::Victory);

        table.take(Step::PressOn, Party::Random, &mut Script(vec![5]));
        let deal = table.deal().unwrap();
        assert_eq!(deal.expedition.encounter_number(), 2);
        assert_eq!(
            party(&table),
            [(names[0], 1, 1), (names[2], 0, 0), (names[3], 0, 0)],
            "the 6 heals one normal wound; the removed explorer is out"
        );
        let owners: Vec<&str> = (deal.encounter.explorers().iter())
            .map(|id| deal.seats[id].as_str())
            .collect();
        assert_eq!(owners, ["host", "host", "a"]);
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
        begin(&mut table, 1);
        table.drop_player("a");
        finish(&mut table, Ending::Victory, Step::PressOn, 2);
        assert_eq!(seats(&table), ["host"; 4]);
    }

    #[test]
    fn a_win_offers_going_on_or_home_and_a_defeat_only_a_new_campaign() {
        let mut table = table_of(&["host"]);
        assert_eq!(table.steps(), [Step::Begin]);
        begin(&mut table, 1);
        assert!(table.steps().is_empty(), "mid-encounter");
        table.take(Step::Return, Party::Random, &mut Lcg(1));
        assert!(table.precipice().is_none(), "no leaving mid-encounter");

        encounter(&mut table).end(Ending::Victory);
        assert_eq!(table.steps(), [Step::PressOn, Step::Return]);
        encounter(&mut table).end(Ending::Defeat);
        assert_eq!(table.steps(), [Step::NewCampaign]);
        for step in [Step::PressOn, Step::Return] {
            table.take(step, Party::Random, &mut Lcg(1));
            assert_eq!(table.deal().unwrap().number, 1, "no {step:?} after one");
        }
    }

    #[test]
    fn the_party_comes_home_and_sets_out_again_with_its_wounds_and_archeotech() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
        let names: Vec<&str> = party(&table).iter().map(|p| p.0).collect();
        let fought = encounter(&mut table);
        fought.units[0].health = Health::Explorer(Wounds {
            normal: 2,
            grievous: 2,
        });
        let max_wounds = stats(fought.unit(2).unwrap().kind).max_wounds();
        fought.packs.get_mut(&1).unwrap().archeotech = 4;
        fought.packs.get_mut(&2).unwrap().archeotech = 7;
        remove(fought, 2);
        fought.end(Ending::Victory);
        // A 5 heals one of the first explorer's wounds. The second lives, as nobody dies with
        // no grievous wounds, and heals nothing on a 1.
        table.take(Step::Return, Party::Random, &mut Script(vec![4, 0, 0]));

        let precipice = table.precipice().expect("home");
        assert_eq!(precipice.cleared, 1);
        assert_eq!(precipice.seats[&2], "a", "the removed one is a's again");
        assert_eq!(table.controller(), Some("host"));
        assert_eq!(table.steps(), [Step::Begin]);

        begin(&mut table, 6);
        let deal = table.deal().unwrap();
        assert_eq!(deal.number, 2);
        assert_eq!(deal.expedition.encounter_number(), 1);
        assert_eq!(deal.encounter.log[0].text, "Encounter 1");
        let wounds = [(1, 2), (max_wounds, 0), (0, 0), (0, 0)];
        let expected: Vec<_> = names
            .iter()
            .zip(wounds)
            .map(|(&n, w)| (n, w.0, w.1))
            .collect();
        assert_eq!(party(&table), expected, "the same four, still wounded");
        let found: Vec<u32> = (deal.encounter.packs.values())
            .map(|p| p.archeotech)
            .collect();
        assert_eq!(found, [4, 7, 0, 0]);
    }

    /// Kills explorer `id` with grievous wounds, wins and goes to Precipice, where they roll a 1.
    fn come_home_without(table: &mut Table, id: UnitId) {
        let fought = encounter(table);
        while fought.unit(id).is_some() {
            let enemies = |u: &&crate::encounter::Unit| stats(u.kind).side() == Side::Enemies;
            let by = fought.units.iter().find(enemies).unwrap().id;
            fought.wound(id, Wound::Grievous, by);
        }
        fought.end(Ending::Victory);
        table.take(Step::Return, Party::Random, &mut Script(vec![]));
    }

    #[test]
    fn only_the_dead_explorers_player_chooses_a_replacement_or_the_host_while_they_are_away() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
        come_home_without(&mut table, 2);
        let here = |table: &Table| table.precipice().unwrap().visitors[1].member.kind;
        let next = |table: &Table| table.precipice().unwrap().next_replacement(2).unwrap();
        let (first, second) = (here(&table), next(&table));
        table.replace("host", 2, second);
        assert_eq!(here(&table), first, "a plays them");
        table.replace("a", 2, second);
        assert_eq!(here(&table), second);
        table.drop_player("a");
        let third = next(&table);
        table.replace("host", 2, third);
        assert_eq!(here(&table), third);

        begin(&mut table, 3);
        assert_eq!(party(&table)[1].0, stats(third).name);
    }

    #[test]
    fn the_dead_stay_dead_until_the_fourth_death_loses_the_campaign() {
        let mut table = table_of(&["host"]);
        begin(&mut table, 1);
        let mut dead = Vec::new();
        for deaths in 1..=4 {
            dead.push(party(&table)[0].0);
            come_home_without(&mut table, 1);
            let lost = deaths == 4;
            assert_eq!(table.precipice().unwrap().is_lost(), lost, "{deaths} dead");
            if !lost {
                assert_eq!(table.steps(), [Step::Begin]);
                begin(&mut table, deaths);
                assert!(party(&table).iter().all(|p| !dead.contains(&p.0)));
            }
        }
        assert_eq!(table.steps(), [Step::NewCampaign]);
        begin(&mut table, 9);
        assert!(table.deal().is_none(), "no expedition without a full party");
        table.take(Step::NewCampaign, Party::Random, &mut Lcg(9));
        let deal = table.deal().unwrap();
        assert!(deal.expedition.dead.is_empty());
        assert!(party(&table).iter().all(|p| (p.1, p.2) == (0, 0)));
    }

    #[test]
    fn the_host_controls_the_lobby_and_the_end_and_nobody_controls_enemies() {
        let mut table = table_of(&["host", "a"]);
        assert_eq!(table.controller(), Some("host"));
        assert_eq!(table.control_for("a"), Control::Waiting("host"));
        begin(&mut table, 1);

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
        begin(&mut table, 1);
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
        begin(&mut table, 1);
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
    fn only_an_explorers_player_spends_their_archeotech_or_the_host_while_they_are_away() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
        for pack in encounter(&mut table).packs.values_mut() {
            pack.archeotech = 10;
        }
        table.buy("host", 1, Gear::ShurikenDiscs);
        assert_eq!(encounter(&mut table).packs[&1].archeotech, 10, "not here");
        finish(&mut table, Ending::Victory, Step::Return, 2);
        let gear = |table: &Table| -> Vec<usize> {
            let visitors = &table.precipice().unwrap().visitors;
            visitors.iter().map(|v| v.member.pack.gear.len()).collect()
        };
        table.buy("host", 1, Gear::ShurikenDiscs);
        table.buy("host", 2, Gear::ShurikenDiscs);
        table.buy("a", 3, Gear::ShurikenDiscs);
        table.buy("a", 4, Gear::ShurikenDiscs);
        assert_eq!(gear(&table), [1, 0, 0, 1]);
        table.drop_player("a");
        table.buy("host", 2, Gear::ShurikenDiscs);
        assert_eq!(gear(&table), [1, 1, 0, 1]);

        begin(&mut table, 3);
        let carried: Vec<usize> = (encounter(&mut table).packs.values())
            .map(|p| p.gear.len())
            .collect();
        assert_eq!(carried, [1, 1, 0, 1], "gear goes on the next expedition");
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
    fn a_latecomer_watches_until_the_next_expedition() {
        let mut table = table_of(&["host"]);
        begin(&mut table, 1);
        table.seat("late").unwrap();
        assert!(!seats(&table).contains(&"late"));
        finish(&mut table, Ending::Victory, Step::PressOn, 2);
        assert!(!seats(&table).contains(&"late"));
        finish(&mut table, Ending::Victory, Step::Return, 3);
        begin(&mut table, 4);
        assert!(seats(&table).contains(&"late"));
    }

    #[test]
    fn a_new_expedition_drops_absent_players_and_counts_up() {
        let mut table = table_of(&["host", "a", "b"]);
        begin(&mut table, 1);
        table.drop_player("a");
        finish(&mut table, Ending::Victory, Step::Return, 2);
        begin(&mut table, 3);
        let names: Vec<&str> = table.players().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["host", "b"]);
        assert_eq!(seats(&table), ["host", "b", "host", "b"]);
        assert_eq!(table.deal().unwrap().number, 2);
    }

    #[test]
    fn the_host_accepts_only_the_controller_for_the_current_activation() {
        let mut table = table_of(&["host", "a"]);
        begin(&mut table, 1);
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
        begin(&mut table, 4);
        table.drop_player("a");
        let read_back = |table: &Table| {
            let json = serde_json::to_string(table).unwrap();
            let back: Table = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
            back
        };
        let back = read_back(&table);
        assert_eq!(back.players(), table.players());
        assert_eq!(back.stamp(), table.stamp());
        remove(encounter(&mut table), 1);
        finish(&mut table, Ending::Victory, Step::Return, 5);
        assert_eq!(read_back(&table).precipice(), table.precipice());

        let no_host = r#"{"players":[],"deals":0,"place":"Lobby"}"#;
        assert!(serde_json::from_str::<Table>(no_host).is_err());
        assert!(
            serde_json::from_str::<Table>(
                &no_host.replace("[]", r#"[{"name":"a","presence":"Here"}]"#)
            )
            .is_ok()
        );
        assert!(serde_json::from_str::<Table>("not json").is_err());
    }
}
