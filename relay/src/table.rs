//! One table's rules: who is seated, and what each socket event means for everyone at the
//! table. Every event returns the sends and closes the relay must carry out.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Close, FromHost, MAX_HOST_MESSAGE, MAX_LINE, ToHost};

/// Who holds a socket at a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Seat {
    Host,
    /// A friend, by the number the relay gave them.
    Friend(u32),
}

/// What the relay must do after an event, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// Send this text on the open socket at this seat.
    Send(Seat, String),
    /// Close the open socket at this seat from the relay's side. Its own close event later
    /// changes nothing.
    Close(Seat, Close),
}

/// `/host` reached a room code whose table already has a host.
#[derive(Debug, PartialEq, Eq)]
pub struct RoomTaken;

/// The seats whose sockets are open, and the number the next friend gets. The Worker rebuilds
/// it from its sockets for every event, because a Durable Object can lose its memory between
/// events.
#[derive(Debug, Default)]
pub struct Table {
    host: bool,
    friends: BTreeSet<u32>,
    /// Zero on a table no host has opened yet.
    next_friend: u32,
}

impl Table {
    /// The table with these seats open, whose next friend gets the number `next_friend`.
    pub fn rebuild(open: impl IntoIterator<Item = Seat>, next_friend: u32) -> Table {
        let mut table = Table {
            next_friend,
            ..Table::default()
        };
        for seat in open {
            match seat {
                Seat::Host => table.host = true,
                Seat::Friend(number) => {
                    table.friends.insert(number);
                }
            }
        }
        table
    }

    /// The number the next friend to join gets. Numbers start at 1 and never repeat within a
    /// table, so the Worker keeps this between events.
    pub fn next_friend(&self) -> u32 {
        self.next_friend
    }

    /// The host opened the table with room code `code`.
    pub fn open(&mut self, code: &str) -> Result<Vec<Effect>, RoomTaken> {
        if self.host {
            return Err(RoomTaken);
        }
        self.host = true;
        self.next_friend = 1;
        let room = ToHost::Room {
            room: code.to_string(),
        };
        Ok(vec![Effect::Send(Seat::Host, room.to_json())])
    }

    /// A friend asked to join the table with room code `code`. Returns their number, or why
    /// the relay closes their socket at once.
    pub fn join(&mut self, code: &str) -> Result<(u32, Vec<Effect>), Close> {
        if !self.host {
            return Err(Close::NoTable(code.to_string()));
        }
        let number = self.next_friend;
        self.next_friend += 1;
        self.friends.insert(number);
        Ok((number, self.to_host(ToHost::Joined { joined: number })))
    }

    /// The socket at `from` sent a text message other than `PING`.
    pub fn text(&mut self, from: Seat, text: &str) -> Vec<Effect> {
        if !self.is_open(from) {
            return Vec::new();
        }
        let max = match from {
            Seat::Host => MAX_HOST_MESSAGE,
            Seat::Friend(_) => MAX_LINE,
        };
        if text.len() > max {
            return self.hang_up(from, Close::TooBig);
        }
        let Seat::Friend(number) = from else {
            return self.host_asks(text);
        };
        self.to_host(ToHost::From {
            from: number,
            line: text.to_string(),
        })
    }

    /// The socket at `from` sent a binary message.
    pub fn binary(&mut self, from: Seat) -> Vec<Effect> {
        self.hang_up(from, Close::TextOnly)
    }

    /// The socket at `seat` closed from the player's end, or failed.
    pub fn closed(&mut self, seat: Seat) -> Vec<Effect> {
        self.leave(seat)
    }

    /// The socket at `seat` sent no `PING` for longer than `MAX_SILENCE`.
    pub fn timed_out(&mut self, seat: Seat) -> Vec<Effect> {
        self.hang_up(seat, Close::TimedOut)
    }

    fn is_open(&self, seat: Seat) -> bool {
        match seat {
            Seat::Host => self.host,
            Seat::Friend(number) => self.friends.contains(&number),
        }
    }

    /// What the host's message asks for. Anything that is not a `FromHost` does nothing.
    fn host_asks(&mut self, text: &str) -> Vec<Effect> {
        match serde_json::from_str(text) {
            Ok(FromHost::To { to, line }) if self.friends.contains(&to) => {
                vec![Effect::Send(Seat::Friend(to), line)]
            }
            Ok(FromHost::Close { close }) if self.friends.remove(&close) => {
                vec![Effect::Close(Seat::Friend(close), Close::HostClosed)]
            }
            _ => Vec::new(),
        }
    }

    /// Closes the socket at `seat` and tells the others it left.
    fn hang_up(&mut self, seat: Seat, why: Close) -> Vec<Effect> {
        if !self.is_open(seat) {
            return Vec::new();
        }
        let mut effects = self.leave(seat);
        effects.push(Effect::Close(seat, why));
        effects
    }

    /// What `seat` leaving means for the others: the table ends with its host, and the host
    /// hears when a friend goes.
    fn leave(&mut self, seat: Seat) -> Vec<Effect> {
        match seat {
            Seat::Host if std::mem::take(&mut self.host) => std::mem::take(&mut self.friends)
                .into_iter()
                .map(|number| Effect::Close(Seat::Friend(number), Close::HostLeft))
                .collect(),
            Seat::Friend(number) if self.friends.remove(&number) => {
                self.to_host(ToHost::Left { left: number })
            }
            _ => Vec::new(),
        }
    }

    fn to_host(&self, message: ToHost) -> Vec<Effect> {
        if self.host {
            vec![Effect::Send(Seat::Host, message.to_json())]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(seat: Seat, text: &str) -> Effect {
        Effect::Send(seat, text.to_string())
    }

    /// A table opened as "KXPM" with `friends` friends joined.
    fn table(friends: u32) -> Table {
        let mut table = Table::default();
        table.open("KXPM").unwrap();
        for _ in 0..friends {
            table.join("KXPM").unwrap();
        }
        table
    }

    #[test]
    fn opening_tells_the_host_its_room_code() {
        let mut table = Table::default();
        assert_eq!(
            table.open("KXPM"),
            Ok(vec![send(Seat::Host, r#"{"room":"KXPM"}"#)])
        );
        assert_eq!(table.open("KXPM"), Err(RoomTaken));
    }

    #[test]
    fn friends_are_numbered_from_one_and_the_host_hears_each_join() {
        let mut table = table(0);
        assert_eq!(
            table.join("KXPM"),
            Ok((1, vec![send(Seat::Host, r#"{"joined":1}"#)]))
        );
        assert_eq!(
            table.join("KXPM"),
            Ok((2, vec![send(Seat::Host, r#"{"joined":2}"#)]))
        );
    }

    #[test]
    fn joining_a_table_with_no_host_is_refused_with_the_code() {
        let mut table = Table::default();
        assert_eq!(table.join("ZZZZ"), Err(Close::NoTable("ZZZZ".to_string())));
        let mut table = table_after_host_left();
        assert_eq!(table.join("KXPM"), Err(Close::NoTable("KXPM".to_string())));
    }

    fn table_after_host_left() -> Table {
        let mut table = table(1);
        table.closed(Seat::Host);
        table
    }

    #[test]
    fn a_friends_line_reaches_the_host_wrapped() {
        let mut table = table(1);
        assert_eq!(
            table.text(Seat::Friend(1), r#"{"Hello":{}}"#),
            [send(Seat::Host, r#"{"from":1,"line":"{\"Hello\":{}}"}"#)]
        );
    }

    #[test]
    fn the_hosts_line_reaches_the_friend_unwrapped() {
        let mut table = table(1);
        assert_eq!(
            table.text(Seat::Host, r#"{"to":1,"line":"{\"Table\":{}}"}"#),
            [send(Seat::Friend(1), r#"{"Table":{}}"#)]
        );
    }

    #[test]
    fn host_messages_for_nobody_or_that_are_not_commands_do_nothing() {
        let mut table = table(1);
        for junk in [
            r#"{"to":99,"line":"nobody"}"#,
            r#"{"close":99}"#,
            "null",
            "7",
            r#""text""#,
            "{not json",
        ] {
            assert_eq!(table.text(Seat::Host, junk), [], "{junk}");
        }
    }

    #[test]
    fn the_host_hanging_up_on_a_friend_closes_them_without_a_left() {
        let mut table = table(1);
        assert_eq!(
            table.text(Seat::Host, r#"{"close":1}"#),
            [Effect::Close(Seat::Friend(1), Close::HostClosed)]
        );
        assert_eq!(table.closed(Seat::Friend(1)), []);
        assert_eq!(table.text(Seat::Friend(1), "late"), []);
        assert_eq!(table.text(Seat::Host, r#"{"to":1,"line":"x"}"#), []);
    }

    #[test]
    fn a_friend_leaving_is_told_to_the_host_once_and_numbers_never_repeat() {
        let mut table = table(1);
        assert_eq!(
            table.closed(Seat::Friend(1)),
            [send(Seat::Host, r#"{"left":1}"#)]
        );
        assert_eq!(table.closed(Seat::Friend(1)), []);
        assert_eq!(table.join("KXPM").unwrap().0, 2);
    }

    #[test]
    fn the_host_leaving_closes_every_friend() {
        let mut table = table(2);
        assert_eq!(
            table.closed(Seat::Host),
            [
                Effect::Close(Seat::Friend(1), Close::HostLeft),
                Effect::Close(Seat::Friend(2), Close::HostLeft),
            ]
        );
        assert_eq!(table.closed(Seat::Friend(1)), []);
    }

    #[test]
    fn a_friends_message_over_256_kib_closes_them_and_the_host_hears() {
        let mut table = table(1);
        assert_eq!(table.text(Seat::Friend(1), &"x".repeat(MAX_LINE)).len(), 1);
        assert_eq!(
            table.text(Seat::Friend(1), &"x".repeat(MAX_LINE + 1)),
            [
                send(Seat::Host, r#"{"left":1}"#),
                Effect::Close(Seat::Friend(1), Close::TooBig),
            ]
        );
    }

    #[test]
    fn the_hosts_message_may_reach_1_mib_and_no_more() {
        let mut table = table(1);
        let line = "\"".repeat(200 * 1024);
        let wrapped = FromHost::To {
            to: 1,
            line: line.clone(),
        }
        .to_json();
        assert!(wrapped.len() > MAX_LINE && wrapped.len() <= MAX_HOST_MESSAGE);
        assert_eq!(
            table.text(Seat::Host, &wrapped),
            [send(Seat::Friend(1), &line)]
        );
        assert_eq!(
            table.text(Seat::Host, &"x".repeat(MAX_HOST_MESSAGE + 1)),
            [
                Effect::Close(Seat::Friend(1), Close::HostLeft),
                Effect::Close(Seat::Host, Close::TooBig),
            ]
        );
    }

    #[test]
    fn a_binary_message_closes_the_sender_and_the_others_hear() {
        let mut table = table(1);
        assert_eq!(
            table.binary(Seat::Friend(1)),
            [
                send(Seat::Host, r#"{"left":1}"#),
                Effect::Close(Seat::Friend(1), Close::TextOnly),
            ]
        );
    }

    #[test]
    fn a_silent_friend_times_out_and_the_host_hears() {
        let mut table = table(1);
        assert_eq!(
            table.timed_out(Seat::Friend(1)),
            [
                send(Seat::Host, r#"{"left":1}"#),
                Effect::Close(Seat::Friend(1), Close::TimedOut),
            ]
        );
        assert_eq!(table.timed_out(Seat::Friend(1)), []);
    }

    #[test]
    fn a_rebuilt_table_follows_the_same_rules() {
        let mut table = Table::rebuild([Seat::Host, Seat::Friend(3)], 4);
        assert_eq!(
            table.text(Seat::Friend(3), "hi"),
            [send(Seat::Host, r#"{"from":3,"line":"hi"}"#)]
        );
        assert_eq!(table.join("KXPM").unwrap().0, 4);
        assert_eq!(table.next_friend(), 5);
        assert_eq!(
            Table::rebuild([], 7).join("KXPM").map(|j| j.0),
            Err(Close::NoTable("KXPM".into()))
        );
    }

    /// A player's program can send anything, and one table's panic would end it for everyone.
    #[test]
    fn broken_messages_never_panic_or_reach_a_closed_seat() {
        let whole = [
            r#"{"to":1,"line":"hi"}"#,
            r#"{"close":2}"#,
            r#"{"to":4294967295,"line":"\u0000\ud83d\ude00"}"#,
            "null",
            "[]",
        ];
        let mut texts: Vec<String> = Vec::new();
        for text in whole {
            for at in 0..=text.len() {
                texts.push(text[..at].to_string());
                for piece in ["null", "-1", "1e99", "\"", "{", "}", "[", ",", "\u{1F600}"] {
                    texts.push(format!("{}{piece}{}", &text[..at], &text[at..]));
                    texts.push(format!("{}{piece}", &text[..at]));
                }
            }
        }
        for text in &texts {
            for from in [Seat::Host, Seat::Friend(1), Seat::Friend(9)] {
                let mut table = table(2);
                for effect in table.text(from, text) {
                    let (Effect::Send(seat, _) | Effect::Close(seat, _)) = effect;
                    let open = [Seat::Host, Seat::Friend(1), Seat::Friend(2)];
                    assert!(open.contains(&seat), "{text} reached {seat:?}");
                }
            }
        }
    }
}
