//! The one owner of the table on this machine. main.rs builds a `Session` from the menu choice
//! and then only calls `tick`, `screen`, `submit`, `take_over`, `take`, `replace` and `buy`.
//!
//! Playing alone is hosting with no relay, so solo play runs the host's code. A joiner never
//! runs the encounter: it sends commands and shows the last table the host sent. The host also saves
//! each finished encounter's stats file.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::encounter::{Encounter, Kind, Phase, UnitId};
use crate::gear::Gear;
use crate::hud::Command;
use crate::net::{Dial, Link, Listener};
use crate::precipice::Precipice;
use crate::rng::Rng;
use crate::roster::Party;
use crate::stats::{Ending, Report};
use crate::table::{Control, Deal, NameTaken, Player, Stamp, Step, Table};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How long the host keeps a refused guest's link open so the refusal reaches them.
const REFUSAL_LINGER: f32 = 2.0;

/// What a window shows this frame.
pub enum Screen<'a> {
    /// Joiner only: connecting, or connected with no table yet. Holds the room code.
    Connecting(&'a str),
    Lobby(Lobby<'a>),
    Play(Play<'a>),
    Precipice(AtPrecipice<'a>),
}

pub struct Lobby<'a> {
    /// The host first, then the rest in join order.
    pub players: &'a [Player],
    pub me: &'a str,
    /// `You` for the host, who may start. `Waiting(host)` for everyone else.
    pub control: Control<'a>,
    /// The code friends join with, such as "KXPM". `None` while the host's table is still
    /// opening on the relay.
    pub code: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub struct Play<'a> {
    pub table: &'a Table,
    pub me: &'a str,
    pub deal: &'a Deal,
    pub control: Control<'a>,
}

impl<'a> Play<'a> {
    /// This table as it was when its deal stood as `deal`, with who could act then.
    pub fn showing(self, deal: &'a Deal) -> Play<'a> {
        Play {
            deal,
            control: (self.table).control_during(&deal.encounter.phase, self.me),
            ..self
        }
    }

    /// The steps this window's player can take now.
    pub fn steps(&self) -> &'static [Step] {
        match self.control {
            Control::You => self.table.steps(),
            _ => &[],
        }
    }
}

/// The table between expeditions.
pub struct AtPrecipice<'a> {
    pub table: &'a Table,
    pub precipice: &'a Precipice,
    pub me: &'a str,
    /// `You` for the host, who starts the next expedition. `Waiting(host)` for everyone else.
    pub control: Control<'a>,
}

impl AtPrecipice<'_> {
    /// Whether this window's player acts for the explorer in place `visitor`, from 0.
    pub fn may_act_for(&self, visitor: usize) -> bool {
        self.table.may_act_for(self.me, visitor as UnitId + 1)
    }

    /// Who replaces the dead explorer in place `visitor`, from 0, when this window's player
    /// clicks there. `None` when there is nobody else or it is not theirs to choose.
    pub fn next_replacement(&self, visitor: usize) -> Option<Kind> {
        let next = self.precipice.next_replacement(visitor as UnitId + 1);
        next.filter(|_| self.may_act_for(visitor))
    }

    /// Whose archeotech a buy here spends, from 0: `picked` while this player acts for them,
    /// else the first explorer they act for. `None` for a player with no explorer.
    pub fn buyer(&self, picked: Option<usize>) -> Option<usize> {
        let picked = picked.filter(|&v| self.may_act_for(v));
        picked.or_else(|| (0..self.precipice.visitors.len()).find(|&v| self.may_act_for(v)))
    }
}

/// Why a table ended, in words for the menu's notice line.
#[derive(Debug)]
pub struct Ended(pub String);

pub struct Session {
    me: String,
    role: Role,
}

enum Role {
    Host(Host),
    Join(Join),
}

struct Host {
    table: Table,
    /// Who every encounter at this table deals. Joiners never see it.
    party: Party,
    rng: MacroRng,
    /// `None` when playing alone.
    listener: Option<Listener>,
    guests: Vec<Guest>,
    /// Where finished encounters' stats files go. `None` saves none.
    stats_dir: Option<PathBuf>,
    /// The last deal whose end has been handled, so each encounter is saved once.
    saved_deal: Option<u32>,
}

struct Guest {
    link: Link,
    state: GuestState,
}

enum GuestState {
    /// Connected, no Hello yet.
    Greeting,
    Seated {
        name: String,
        /// The last table line sent to them. A frame whose encoding equals it sends nothing.
        sent: Option<String>,
    },
    /// Refused. Dropped once they hang up or `REFUSAL_LINGER` passes.
    Leaving { age: f32 },
}

struct Join {
    code: String,
    hello: String,
    connection: Connection,
    /// The host's latest table. `None` until the first one arrives.
    table: Option<Table>,
}

enum Connection {
    Dialing(Dial),
    Open(Link),
}

#[derive(Serialize, Deserialize)]
enum ToHost {
    Hello {
        version: String,
        name: String,
    },
    Command {
        stamp: Stamp,
        command: Command,
    },
    /// Choose `kind` to replace the explorer who died in place `unit`, at Precipice.
    Replace {
        unit: UnitId,
        kind: Kind,
    },
    /// Buy `gear` at Precipice for the explorer in place `unit`.
    Buy {
        unit: UnitId,
        gear: Gear,
    },
}

/// Generic so the host sends a borrowed table and the joiner reads an owned one.
#[derive(Serialize, Deserialize)]
enum ToJoiner<T> {
    Table(T),
    Refused(String),
}

/// The live generator, macroquad's, seeded by `Session::local` and `Session::host`.
pub struct MacroRng;

impl Rng for MacroRng {
    fn below(&mut self, n: u32) -> u32 {
        macroquad::rand::gen_range(0, n)
    }
}

fn encode(message: &impl Serialize) -> String {
    serde_json::to_string(message).expect("wire messages always encode")
}

impl Session {
    /// A table of one, dealt at once, with no socket.
    pub fn local(me: String, party: Party, seed: u64, stats_dir: Option<PathBuf>) -> Session {
        let mut session = Session::hosting(me, party, seed, None, stats_dir);
        session.take(Step::Begin);
        session
    }

    /// Opens a lobby and starts opening its table on the relay at `relay`. A relay that cannot
    /// be reached ends a later `tick`.
    pub fn host(
        me: String,
        party: Party,
        seed: u64,
        relay: &str,
        stats_dir: Option<PathBuf>,
    ) -> Session {
        let listener = Listener::open(relay);
        Session::hosting(me, party, seed, Some(listener), stats_dir)
    }

    fn hosting(
        me: String,
        party: Party,
        seed: u64,
        listener: Option<Listener>,
        stats_dir: Option<PathBuf>,
    ) -> Session {
        macroquad::rand::srand(seed);
        Session {
            role: Role::Host(Host {
                table: Table::new(me.clone()),
                party,
                rng: MacroRng,
                listener,
                guests: Vec::new(),
                stats_dir,
                saved_deal: None,
            }),
            me,
        }
    }

    /// Starts connecting to the table with room code `code` on the relay at `relay`, and
    /// returns at once. A relay that cannot be reached, or a code with no table, ends a later
    /// `tick`.
    pub fn join(me: String, relay: &str, code: &str) -> Session {
        Session::join_as(me, relay, code, VERSION)
    }

    fn join_as(me: String, relay: &str, code: &str, version: &str) -> Session {
        let hello = encode(&ToHost::Hello {
            version: version.to_string(),
            name: me.clone(),
        });
        Session {
            role: Role::Join(Join {
                code: code.to_string(),
                hello,
                connection: Connection::Dialing(Dial::start(relay, code)),
                table: None,
            }),
            me,
        }
    }

    /// Once per frame. The host reads its guests, applies their commands, runs the enemies'
    /// delay, then sends the table to each guest whose copy is out of date. A joiner reads the
    /// host's table. A joiner's table ends when the host's does or the connection is lost; the
    /// host's ends when its table on the relay is lost. Playing alone never ends here.
    pub fn tick(&mut self, dt: f32) -> Result<(), Ended> {
        match &mut self.role {
            Role::Host(host) => host.tick(dt),
            Role::Join(join) => join.tick(),
        }
    }

    pub fn screen(&self) -> Screen<'_> {
        let (table, code) = match &self.role {
            Role::Host(host) => (&host.table, host.listener.as_ref().and_then(Listener::code)),
            Role::Join(join) => match &join.table {
                Some(table) => (table, Some(join.code.as_str())),
                None => return Screen::Connecting(&join.code),
            },
        };
        let control = table.control_for(&self.me);
        if let Some(precipice) = table.precipice() {
            return Screen::Precipice(AtPrecipice {
                table,
                precipice,
                me: &self.me,
                control,
            });
        }
        match table.deal() {
            None => Screen::Lobby(Lobby {
                players: table.players(),
                me: &self.me,
                control,
                code,
            }),
            Some(deal) => Screen::Play(Play {
                table,
                me: &self.me,
                deal,
                control,
            }),
        }
    }

    /// What this window's player did. The host applies it if they may act now. A joiner sends
    /// it and also selects the die on its own copy at once, so the targets show without waiting
    /// for the host. The host's next table replaces that guess either way.
    pub fn submit(&mut self, command: Command) {
        match &mut self.role {
            Role::Host(host) => {
                if let Some(stamp) = host.table.stamp() {
                    host.apply_from(&self.me, stamp, command);
                }
            }
            Role::Join(join) => {
                let (Connection::Open(link), Some(table)) = (&mut join.connection, &mut join.table)
                else {
                    return;
                };
                let Some(stamp) = table.stamp() else {
                    return;
                };
                link.send_line(&encode(&ToHost::Command { stamp, command }));
                if let (Command::SelectDie(die), Some(encounter)) = (command, table.encounter_mut())
                {
                    encounter.select_die(die);
                }
            }
        }
    }

    /// The host takes over the explorers of the away player whose turn it is. Does nothing for
    /// a joiner.
    pub fn take_over(&mut self) {
        if let Role::Host(host) = &mut self.role {
            host.table.take_over();
        }
    }

    /// The host moves the table on: see `Table::take`. Does nothing for a joiner.
    pub fn take(&mut self, step: Step) {
        if let Role::Host(host) = &mut self.role {
            host.save_finished_encounter();
            host.table.take(step, host.party, &mut host.rng);
        }
    }

    /// This window's player chooses `kind` to replace the explorer who died in place `unit`. A
    /// joiner asks the host, whose next table shows it.
    pub fn replace(&mut self, unit: UnitId, kind: Kind) {
        match &mut self.role {
            Role::Host(host) => host.table.replace(&self.me, unit, kind),
            Role::Join(join) => {
                if let Connection::Open(link) = &mut join.connection {
                    link.send_line(&encode(&ToHost::Replace { unit, kind }));
                }
            }
        }
    }

    /// This window's player buys `gear` at Precipice for the explorer in place `unit`. A joiner
    /// asks the host, whose next table shows it bought.
    pub fn buy(&mut self, unit: UnitId, gear: Gear) {
        match &mut self.role {
            Role::Host(host) => host.table.buy(&self.me, unit, gear),
            Role::Join(join) => {
                if let Connection::Open(link) = &mut join.connection {
                    link.send_line(&encode(&ToHost::Buy { unit, gear }));
                }
            }
        }
    }

    /// The encounter itself when playing alone, for the screenshot hooks. `None` at a shared table.
    pub fn solo_encounter_mut(&mut self) -> Option<&mut Encounter> {
        match &mut self.role {
            Role::Host(host) if host.listener.is_none() => host.table.encounter_mut(),
            _ => None,
        }
    }
}

impl Host {
    fn tick(&mut self, dt: f32) -> Result<(), Ended> {
        if let Some(listener) = &mut self.listener {
            for link in listener.accept() {
                self.guests.push(Guest {
                    link,
                    state: GuestState::Greeting,
                });
            }
            if let Some(why) = listener.ended() {
                return Err(Ended(why.to_string()));
            }
        }
        let mut guests = std::mem::take(&mut self.guests);
        for guest in &mut guests {
            self.read(guest, dt);
        }
        guests.retain(|guest| {
            let gone = guest.link.is_closed()
                || matches!(guest.state, GuestState::Leaving { age } if age >= REFUSAL_LINGER);
            if gone && let GuestState::Seated { name, .. } = &guest.state {
                self.table.drop_player(name);
            }
            !gone
        });
        self.guests = guests;

        if let Some(encounter) = self.table.encounter_mut() {
            encounter.update(dt, &mut self.rng);
        }
        self.save_finished_encounter();
        self.send_tables();
        Ok(())
    }

    /// Saves the current deal's stats once it has ended. Runs every frame; a deal already
    /// handled, saved or not, is skipped, so a failed write is reported once and never retried.
    fn save_finished_encounter(&mut self) {
        let (Some(dir), Some(deal)) = (&self.stats_dir, self.table.deal()) else {
            return;
        };
        let ended = matches!(deal.encounter.phase, Phase::Over(_));
        if !ended || self.saved_deal == Some(deal.number) {
            return;
        }
        self.saved_deal = Some(deal.number);
        let Some(report) = Report::new(VERSION, deal.encounter.events.clone()) else {
            return;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        match write_report(dir, &report, deal.number, now) {
            Ok(path) => eprintln!("stats saved to {}", path.display()),
            Err(error) => eprintln!("could not save stats in {}: {error}", dir.display()),
        }
    }

    fn read(&mut self, guest: &mut Guest, dt: f32) {
        if let GuestState::Leaving { age } = &mut guest.state {
            *age += dt;
            guest.link.poll();
            return;
        }
        for line in guest.link.poll() {
            match serde_json::from_str::<ToHost>(&line) {
                Ok(ToHost::Hello { version, name })
                    if matches!(guest.state, GuestState::Greeting) =>
                {
                    match self.greet(&version, &name) {
                        Ok(()) => guest.state = GuestState::Seated { name, sent: None },
                        Err(reason) => {
                            let refused = ToJoiner::<&Table>::Refused(reason);
                            guest.link.send_line(&encode(&refused));
                            guest.state = GuestState::Leaving { age: 0.0 };
                            return;
                        }
                    }
                }
                Ok(ToHost::Command { stamp, command })
                    if matches!(guest.state, GuestState::Seated { .. }) =>
                {
                    if let GuestState::Seated { name, sent } = &mut guest.state {
                        self.apply_from(name, stamp, command);
                        // Always answered, so a joiner's guessed die selection never outlives
                        // a refusal.
                        *sent = None;
                    }
                }
                Ok(ToHost::Replace { unit, kind })
                    if matches!(guest.state, GuestState::Seated { .. }) =>
                {
                    if let GuestState::Seated { name, .. } = &guest.state {
                        self.table.replace(name, unit, kind);
                    }
                }
                Ok(ToHost::Buy { unit, gear })
                    if matches!(guest.state, GuestState::Seated { .. }) =>
                {
                    if let GuestState::Seated { name, .. } = &guest.state {
                        self.table.buy(name, unit, gear);
                    }
                }
                _ => {
                    if let GuestState::Seated { name, .. } = &guest.state {
                        self.table.drop_player(name);
                    }
                    guest.state = GuestState::Leaving {
                        age: REFUSAL_LINGER,
                    };
                    return;
                }
            }
        }
    }

    fn greet(&mut self, version: &str, name: &str) -> Result<(), String> {
        let host = self.table.host().to_string();
        if version != VERSION {
            return Err(format!(
                "{host} has version {VERSION} of the game and you have {version}. \
                 Everyone needs the same version."
            ));
        }
        if name.trim().is_empty() {
            return Err("Type a name before joining.".to_string());
        }
        self.table.seat(name).map_err(|NameTaken| {
            format!(
                "Someone called {name} is already at {host}'s table. Pick another name, \
                 or wait a few seconds if that was you."
            )
        })
    }

    /// The host's own check, for every command from every window including its own.
    fn apply_from(&mut self, sender: &str, stamp: Stamp, command: Command) {
        if !self.table.accepts(sender, stamp) {
            return;
        }
        if let Some(encounter) = self.table.encounter_mut() {
            command.apply(encounter, &mut self.rng);
        }
    }

    fn send_tables(&mut self) {
        let seated = |g: &Guest| matches!(g.state, GuestState::Seated { .. });
        if !self.guests.iter().any(seated) {
            return;
        }
        let line = encode(&ToJoiner::Table(&self.table));
        for guest in &mut self.guests {
            if let GuestState::Seated { sent, .. } = &mut guest.state
                && sent.as_deref() != Some(line.as_str())
            {
                guest.link.send_latest(&line);
                *sent = Some(line.clone());
            }
        }
    }
}

/// Writes `report` as pretty JSON into `dir`, named `<unix
/// milliseconds>-deal<deal>-<victory|defeat>.json`. It goes to a temporary name first and is
/// renamed into place, so a crash mid-write never leaves a half-written report under the real name.
fn write_report(dir: &Path, report: &Report, deal: u32, now: u128) -> io::Result<PathBuf> {
    let outcome = match report.outcome {
        Ending::Victory => "victory",
        Ending::Defeat => "defeat",
    };
    let name = format!("{now}-deal{deal}-{outcome}.json");
    let json = serde_json::to_string_pretty(report).expect("a report always encodes");
    std::fs::create_dir_all(dir)?;
    let (temp, path) = (dir.join(format!("{name}.tmp")), dir.join(name));
    std::fs::write(&temp, json)?;
    std::fs::rename(&temp, &path)?;
    Ok(path)
}

impl Join {
    fn tick(&mut self) -> Result<(), Ended> {
        let Join {
            code,
            hello,
            connection,
            table,
        } = self;
        if let Connection::Dialing(dial) = connection {
            match dial.poll() {
                None => return Ok(()),
                Some(Err(why)) => return Err(Ended(why)),
                Some(Ok(mut link)) => {
                    link.send_line(hello);
                    *connection = Connection::Open(link);
                }
            }
        }
        let Connection::Open(link) = connection else {
            return Ok(());
        };
        for line in link.poll() {
            match serde_json::from_str::<ToJoiner<Table>>(&line) {
                Ok(ToJoiner::Table(received)) => *table = Some(received),
                Ok(ToJoiner::Refused(reason)) => return Err(Ended(reason)),
                Err(_) => {
                    let host = table.as_ref().map_or(code.as_str(), Table::host);
                    return Err(Ended(format!(
                        "{host} sent a game this version cannot read"
                    )));
                }
            }
        }
        if link.is_closed() {
            let why = match link.close_reason() {
                Some(reason) => reason.to_string(),
                None => {
                    let host = table.as_ref().map_or(code.as_str(), Table::host);
                    format!("Lost connection to {host}")
                }
            };
            return Err(Ended(why));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::encounter::{Bonus, Die, DieRef, UnitId, Wound};
    use crate::table::Presence;

    /// The host's room code, once its table is open on the relay.
    fn code(session: &Session) -> Option<String> {
        match session.screen() {
            Screen::Lobby(lobby) => lobby.code.map(str::to_string),
            _ => None,
        }
    }

    fn host_table(session: &mut Session) -> &mut Table {
        match &mut session.role {
            Role::Host(host) => &mut host.table,
            Role::Join(_) => panic!("not the host"),
        }
    }

    /// Ticks every session until `done` holds. Fails after 3 s, or when a joiner's table ends.
    fn pump(sessions: &mut [&mut Session], done: impl Fn(&[&mut Session]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !done(sessions) {
            assert!(Instant::now() < deadline, "sessions settled in time");
            for session in sessions.iter_mut() {
                if let Err(Ended(why)) = session.tick(0.0) {
                    panic!("a table ended: {why}");
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ticks `joiner` and `others` until the joiner's table ends, and returns why.
    fn ended(joiner: &mut Session, others: &mut [&mut Session]) -> String {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(Instant::now() < deadline, "the joiner's table ended");
            for session in others.iter_mut() {
                session.tick(0.0).unwrap();
            }
            if let Err(Ended(why)) = joiner.tick(0.0) {
                return why;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn names(session: &Session) -> Vec<String> {
        let players = match session.screen() {
            Screen::Connecting(_) => return Vec::new(),
            Screen::Lobby(lobby) => lobby.players,
            Screen::Play(play) => play.table.players(),
            Screen::Precipice(at) => at.table.players(),
        };
        players
            .iter()
            .map(|p| match p.presence {
                Presence::Here => p.name.clone(),
                Presence::Away => format!("{} (away)", p.name),
                Presence::Covered => format!("{} (covered)", p.name),
            })
            .collect()
    }

    fn encoded(session: &Session) -> Option<String> {
        match session.screen() {
            Screen::Play(play) => Some(serde_json::to_string(play.table).unwrap()),
            _ => None,
        }
    }

    fn same_table(sessions: &[&mut Session]) -> bool {
        let first = encoded(sessions[0]);
        first.is_some() && sessions.iter().all(|s| encoded(s) == first)
    }

    fn control(session: &Session) -> String {
        let control = match session.screen() {
            Screen::Connecting(_) => return "connecting".to_string(),
            Screen::Lobby(lobby) => lobby.control,
            Screen::Play(play) => play.control,
            Screen::Precipice(at) => at.control,
        };
        format!("{control:?}")
    }

    fn deal_number(session: &Session) -> u32 {
        match session.screen() {
            Screen::Play(play) => play.deal.number,
            _ => 0,
        }
    }

    fn shown_phase(session: &Session) -> Phase {
        match session.screen() {
            Screen::Play(play) => play.deal.encounter.phase.clone(),
            _ => panic!("in play"),
        }
    }

    fn explorers(session: &mut Session) -> Vec<UnitId> {
        let deal = host_table(session).deal().unwrap();
        deal.seats.keys().copied().collect()
    }

    fn activate(session: &mut Session, unit: UnitId) {
        host_table(session).encounter_mut().unwrap().phase = Phase::ExplorerActivation {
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

    fn die_selected(phase: &Phase) -> bool {
        matches!(
            phase,
            Phase::ExplorerActivation {
                selected_die: Some(DieRef::Own(0)),
                ..
            }
        )
    }

    /// Where a table is: the relay it is on and its room code.
    struct Invite {
        relay: String,
        code: String,
    }

    impl Invite {
        fn join(&self, name: &str) -> Session {
            Session::join(name.to_string(), &self.relay, &self.code)
        }
    }

    /// Kyle's table on a fresh local relay, open with its room code.
    fn hosted_by_kyle() -> (Session, Invite) {
        let relay = relay::local::start(0).unwrap();
        let mut host = Session::host("Kyle".to_string(), Party::Random, 1, &relay, None);
        pump(&mut [&mut host], |s| code(s[0]).is_some());
        let code = code(&host).unwrap();
        (host, Invite { relay, code })
    }

    /// Kyle hosts, Alice joins, Kyle deals. Kyle plays explorers 0 and 2, Alice 1 and 3.
    fn dealt_pair() -> (Session, Session, Vec<UnitId>, Invite) {
        let (mut host, invite) = hosted_by_kyle();
        let mut alice = invite.join("Alice");
        pump(&mut [&mut host, &mut alice], |s| names(s[1]).len() == 2);
        host.take(Step::Begin);
        pump(&mut [&mut host, &mut alice], same_table);
        let ids = explorers(&mut host);
        (host, alice, ids, invite)
    }

    #[test]
    fn playing_alone_deals_at_once_and_every_explorer_is_yours() {
        let mut solo = Session::local("Kyle".to_string(), Party::Random, 3, None);
        solo.tick(0.0).unwrap();
        for unit in explorers(&mut solo) {
            activate(&mut solo, unit);
            assert_eq!(control(&solo), "You");
        }
        assert!(solo.solo_encounter_mut().is_some());
    }

    #[test]
    fn a_picked_party_plays_exactly_those_explorers_in_pick_order_every_encounter() {
        use crate::encounter::Kind;
        use crate::roster::{AMALLYN_SHADOWGUIDE, ESPERN_LOCARNO, JANUS_DRAIK, UR_025};
        let picked = [&UR_025, &JANUS_DRAIK, &AMALLYN_SHADOWGUIDE, &ESPERN_LOCARNO];
        let mut solo = Session::local("Kyle".to_string(), Party::Picked(picked), 3, None);
        for _ in 0..2 {
            let deal = host_table(&mut solo).deal().unwrap();
            let names: Vec<&str> = deal
                .seats
                .keys()
                .map(|&id| match deal.encounter.unit(id).unwrap().kind {
                    Kind::Character(c) => c.name,
                    other => panic!("{other:?} is not a roster explorer"),
                })
                .collect();
            assert_eq!(names, picked.map(|c| c.name));
            solo.solo_encounter_mut().unwrap().end(Ending::Defeat);
            solo.take(Step::NewCampaign);
        }
    }

    fn fresh_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hex-crawler-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn saved_files(dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Destroys every enemy, then ends an explorer's activation so the encounter sees its victory.
    /// Returns how many enemies it destroyed.
    fn win(session: &mut Session) -> usize {
        let explorer = explorers(session)[0];
        let encounter = host_table(session).encounter_mut().unwrap();
        let enemies: Vec<(UnitId, usize)> = (encounter.units.iter())
            .filter(|u| u.enemy_wounds().is_some())
            .map(|u| (u.id, crate::encounter::stats(u.kind).max_wounds()))
            .collect();
        for &(id, max) in &enemies {
            encounter.wound_enemy(id, max, explorer);
        }
        activate(session, explorer);
        let encounter = host_table(session).encounter_mut().unwrap();
        encounter.end_activation(&mut crate::rng::doubles::Zero);
        assert_eq!(encounter.outcome(), Some(Ending::Victory));
        enemies.len()
    }

    #[test]
    fn each_finished_encounter_writes_exactly_one_stats_file() {
        let dir = fresh_dir("stats");
        let mut solo = Session::local("Kyle".to_string(), Party::Random, 3, Some(dir.clone()));
        solo.tick(0.0).unwrap();
        assert_eq!(
            saved_files(&dir),
            Vec::<String>::new(),
            "nothing mid-encounter"
        );

        win(&mut solo);
        solo.tick(0.0).unwrap();
        solo.tick(0.0).unwrap();
        let saved = saved_files(&dir);
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert!(saved[0].ends_with("-deal1-victory.json"), "{saved:?}");
        let json = std::fs::read_to_string(dir.join(&saved[0])).unwrap();
        let report: Report = serde_json::from_str(&json).unwrap();
        assert_eq!(report.outcome, Ending::Victory);
        assert_eq!(report.party.len(), 4);
        assert_eq!(report.rounds_played, 1);

        solo.take(Step::PressOn);
        win(&mut solo);
        solo.tick(0.0).unwrap();
        let saved = saved_files(&dir);
        assert_eq!(saved.len(), 2, "{saved:?}");
        assert!(saved[1].ends_with("-deal2-victory.json"), "{saved:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_joiner_waits_in_the_lobby_then_sees_the_hosts_game() {
        let (mut host, invite) = hosted_by_kyle();
        let mut alice = invite.join("Alice");
        assert!(matches!(alice.screen(), Screen::Connecting(_)));
        pump(&mut [&mut host, &mut alice], |s| names(s[1]).len() == 2);
        assert_eq!(names(&host), ["Kyle", "Alice"]);
        assert_eq!(names(&alice), ["Kyle", "Alice"]);
        assert_eq!(control(&host), "You");
        assert_eq!(control(&alice), r#"Waiting("Kyle")"#);
        assert!(host.solo_encounter_mut().is_none());

        alice.take(Step::Begin);
        alice.tick(0.0).unwrap();
        assert!(
            matches!(alice.screen(), Screen::Lobby(_)),
            "only the host deals"
        );
        host.take(Step::Begin);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(deal_number(&alice), 1);
    }

    #[test]
    fn a_joiner_cannot_play_the_hosts_explorer() {
        let (mut host, mut alice, ids, _) = dealt_pair();
        activate(&mut host, ids[0]);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(control(&alice), r#"Waiting("Kyle")"#);
        let kyles_turn = shown_phase(&host);
        alice.submit(Command::SelectDie(DieRef::Own(0)));
        alice.submit(Command::EndActivation);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(shown_phase(&host), kyles_turn);
        assert_eq!(
            shown_phase(&alice),
            kyles_turn,
            "her guessed selection is undone"
        );
    }

    #[test]
    fn a_joiner_plays_their_own_explorer_and_sees_the_die_at_once() {
        let (mut host, mut alice, ids, _) = dealt_pair();
        activate(&mut host, ids[1]);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(control(&alice), "You");
        assert_eq!(control(&host), r#"Waiting("Alice")"#);

        host.submit(Command::SelectDie(DieRef::Own(0)));
        assert!(
            !die_selected(&shown_phase(&host)),
            "Kyle cannot play Alice's explorer"
        );

        alice.submit(Command::SelectDie(DieRef::Own(0)));
        assert!(
            die_selected(&shown_phase(&alice)),
            "before the host answers"
        );
        pump(&mut [&mut host, &mut alice], |s| {
            die_selected(&shown_phase(s[0])) && same_table(s)
        });
    }

    #[test]
    fn a_command_sent_for_an_earlier_activation_is_dropped() {
        let (mut host, mut alice, ids, _) = dealt_pair();
        activate(&mut host, ids[1]);
        pump(&mut [&mut host, &mut alice], same_table);
        activate(&mut host, ids[3]);
        alice.submit(Command::EndActivation);
        pump(&mut [&mut host, &mut alice], same_table);
        assert!(
            matches!(shown_phase(&host), Phase::ExplorerActivation { unit, .. } if unit == ids[3]),
            "Alice's End for her first explorer does not end her second"
        );
    }

    #[test]
    fn the_host_cannot_play_a_dropped_joiners_explorer_and_they_can_rejoin_to_play_it() {
        let (mut host, alice, ids, invite) = dealt_pair();
        activate(&mut host, ids[1]);
        drop(alice);
        pump(&mut [&mut host], |s| {
            names(s[0]) == ["Kyle", "Alice (away)"]
        });
        let alices_turn = shown_phase(&host);
        host.submit(Command::SelectDie(DieRef::Own(0)));
        host.submit(Command::EndActivation);
        assert_eq!(shown_phase(&host), alices_turn);

        host.take_over();
        host.submit(Command::SelectDie(DieRef::Own(0)));
        assert!(die_selected(&shown_phase(&host)), "once Kyle takes over");

        let mut alice = invite.join("Alice");
        pump(&mut [&mut host, &mut alice], |s| {
            names(s[0]) == ["Kyle", "Alice"] && same_table(s)
        });
        assert_eq!(control(&alice), "You");
        assert_eq!(control(&host), r#"Waiting("Alice")"#);
    }

    #[test]
    fn a_joiner_gets_the_finished_encounters_stats_with_the_table() {
        let (mut host, mut alice, _, _) = dealt_pair();
        let destroyed = win(&mut host);
        pump(&mut [&mut host, &mut alice], same_table);
        let Screen::Play(play) = alice.screen() else {
            panic!("alice is at the table");
        };
        assert!(
            play.deal.encounter.events.is_empty(),
            "joiners never get events"
        );
        let Phase::Over(finished) = &play.deal.encounter.phase else {
            panic!("alice sees the encounter over");
        };
        assert_eq!(finished.outcome, Ending::Victory);
        assert_eq!(finished.party.len(), 4);
        assert_eq!(finished.summary.rounds.len(), 1);
        let kills: u32 = finished.summary.total.units.values().map(|k| k.kills).sum();
        assert_eq!(kills as usize, destroyed);
    }

    #[test]
    fn the_host_leaving_ends_the_joiners_table() {
        let (host, mut alice, _, _) = dealt_pair();
        drop(host);
        assert_eq!(ended(&mut alice, &mut []), "The host left the table.");
    }

    #[test]
    fn dealing_again_after_an_encounter_counts_up() {
        let (mut host, mut alice, _, _) = dealt_pair();
        host.take(Step::Begin);
        assert_eq!(deal_number(&host), 1, "no new deal mid-encounter");
        host_table(&mut host)
            .encounter_mut()
            .unwrap()
            .end(Ending::Victory);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(control(&alice), r#"Waiting("Kyle")"#);
        alice.take(Step::PressOn);
        host.take(Step::PressOn);
        pump(&mut [&mut host, &mut alice], |s| deal_number(s[1]) == 2);
    }

    #[test]
    fn a_joiner_goes_to_precipice_replaces_their_dead_buys_gear_and_sets_out_with_the_host() {
        let (mut host, mut alice, _, _) = dealt_pair();
        let party = &mut host_table(&mut host).encounter_mut().unwrap();
        let by = party.units.last().unwrap().id;
        while party.unit(2).is_some() {
            party.wound(2, Wound::Grievous, by);
        }
        win(&mut host);
        let packs = &mut host_table(&mut host).encounter_mut().unwrap().packs;
        packs.values_mut().for_each(|p| p.archeotech = 3);
        let Role::Host(kyle) = &mut host.role else {
            unreachable!()
        };
        let mut lowest_rolls = crate::rng::doubles::Script(vec![]);
        kyle.table
            .take(Step::Return, Party::Random, &mut lowest_rolls);
        pump(&mut [&mut host, &mut alice], |s| {
            matches!(s[1].screen(), Screen::Precipice(_))
        });
        let Screen::Precipice(at) = alice.screen() else {
            panic!("alice is at Precipice");
        };
        assert_eq!(at.control, Control::Waiting("Kyle"));
        let found = |v: &crate::precipice::Visitor| v.member.pack.archeotech;
        let mut others = at.precipice.visitors.iter().filter(|v| !v.died());
        assert!(others.all(|v| found(v) == 3));
        let here = |s: &Session| match s.screen() {
            Screen::Precipice(at) => at.precipice.visitors[1].member.kind,
            _ => panic!("at Precipice"),
        };
        let next = at.next_replacement(1).expect("her explorer died");
        alice.replace(2, next);
        pump(&mut [&mut host, &mut alice], |s| here(s[1]) == next);
        let Screen::Precipice(at) = host.screen() else {
            panic!("the host is at Precipice");
        };
        assert!(at.next_replacement(1).is_none(), "not Kyle's to choose");
        alice.buy(1, Gear::ShurikenDiscs);
        alice.buy(4, Gear::ShurikenDiscs);
        let gear = |s: &Session, place: usize| match s.screen() {
            Screen::Precipice(at) => at.precipice.visitors[place - 1].member.pack.gear.clone(),
            _ => panic!("at Precipice"),
        };
        pump(&mut [&mut host, &mut alice], |s| !gear(s[1], 4).is_empty());
        assert!(gear(&host, 1).is_empty(), "Kyle's explorer is not hers");
        assert_eq!(gear(&host, 4), [Gear::ShurikenDiscs]);

        host.take(Step::Begin);
        pump(&mut [&mut host, &mut alice], same_table);
        assert_eq!(deal_number(&alice), 2);
    }

    #[test]
    fn a_name_already_at_the_table_is_refused() {
        let (mut host, invite) = hosted_by_kyle();
        let mut alice = invite.join("Alice");
        pump(&mut [&mut host, &mut alice], |s| names(s[1]).len() == 2);
        for name in ["Alice", "Kyle"] {
            let mut again = invite.join(name);
            let why = ended(&mut again, &mut [&mut host, &mut alice]);
            assert!(why.contains(&format!("Someone called {name}")), "{why}");
        }
        assert_eq!(names(&host), ["Kyle", "Alice"]);
    }

    #[test]
    fn a_different_version_is_refused_naming_both() {
        let (mut host, invite) = hosted_by_kyle();
        let mut old = Session::join_as("Alice".to_string(), &invite.relay, &invite.code, "0.0.1");
        let why = ended(&mut old, &mut [&mut host]);
        assert!(why.contains(VERSION) && why.contains("0.0.1"), "{why}");
        assert_eq!(names(&host), ["Kyle"]);
    }

    /// A relay address with nothing listening on it.
    fn dead_relay() -> String {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        format!("ws://127.0.0.1:{port}")
    }

    #[test]
    fn a_relay_nobody_listens_on_ends_the_joiners_table_with_the_reason() {
        let relay = dead_relay();
        let mut alice = Session::join("Alice".to_string(), &relay, "KXPZ");
        let why = ended(&mut alice, &mut []);
        let expected = format!("Could not reach the relay at {relay}/join/KXPZ: ");
        assert!(why.starts_with(&expected), "{why}");
    }

    #[test]
    fn a_relay_nobody_listens_on_ends_the_hosts_table_with_the_reason() {
        let relay = dead_relay();
        let mut host = Session::host("Kyle".to_string(), Party::Random, 1, &relay, None);
        let deadline = Instant::now() + Duration::from_secs(15);
        let why = loop {
            assert!(Instant::now() < deadline, "the host's table ended");
            if let Err(Ended(why)) = host.tick(0.0) {
                break why;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let expected = format!("Could not reach the relay at {relay}/host: ");
        assert!(why.starts_with(&expected), "{why}");
    }

    #[test]
    fn a_code_with_no_table_ends_with_the_relays_reason() {
        let relay = relay::local::start(0).unwrap();
        let mut alice = Session::join("Alice".to_string(), &relay, "ZZZZ");
        assert_eq!(ended(&mut alice, &mut []), "No table has the code ZZZZ.");
    }

    #[test]
    fn the_lobby_shows_the_room_code_once_the_relay_gives_it() {
        let relay = relay::local::start(0).unwrap();
        let mut host = Session::host("Kyle".to_string(), Party::Random, 1, &relay, None);
        assert!(matches!(
            host.screen(),
            Screen::Lobby(Lobby { code: None, .. })
        ));
        pump(&mut [&mut host], |s| code(s[0]).is_some());
        let shown = code(&host).unwrap();
        assert_eq!(shown.len(), relay::CODE_LEN);

        let mut alice = Session::join("Alice".to_string(), &relay, &shown);
        pump(&mut [&mut host, &mut alice], |s| names(s[1]).len() == 2);
        assert_eq!(code(&alice), Some(shown), "the joiner sees the same code");
    }
}
