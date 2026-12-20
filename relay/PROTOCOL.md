# Relay protocol

The relay passes text between the players at one table. It never reads the game's messages.
The host's game still decides everything.

The rules on this page live once, in Rust, in the `hex-crawler-relay` crate in this folder:
`src/lib.rs` holds the paths, limits, messages and close codes, and `src/table.rs` decides what
each socket event means for the table. Three programs use them: the Cloudflare Worker in
`relay-worker/`, the stand-in relay in `src/local.rs` that the tests and `local-relay` run, and
the game's `src/net.rs`. `tests/protocol.rs` checks a running relay against this page.

## Endpoints

The Worker serves the browser build at `/` and opens WebSockets at two paths. `<relay>` is the
Worker's address, such as `wss://hex-crawler.example.workers.dev`, or `ws://127.0.0.1:8787`
under `wrangler dev`.

| Path | Who | What happens |
| --- | --- | --- |
| `<relay>/host` | The host | Opens a new table with a fresh room code. |
| `<relay>/join/<code>` | A friend | Joins the table with that code. The code is not case sensitive. |

A room code is 4 letters from `ABCDEFGHJKLMNPQRSTUVWXYZ`. I and O are left out, because they
look like 1 and 0.

## Messages

Every WebSocket message is one text message. Binary messages close the socket.

**Heartbeat, on every socket.** Each player sends `ping` every 2 seconds. The relay answers
`pong` without waking the table. A player who hears nothing, not even `pong`, for 10 seconds
treats the connection as lost. Every 10 seconds the relay closes each socket that has sent no
`ping` in the last 10 seconds, so a silent socket closes within 20 seconds.

**A friend's socket.** Every message other than `ping` and `pong` is one game line. The relay
passes each one, unchanged, both ways. A game line is at most 256 KiB.

**The host's socket.** The host talks to every friend over its one socket, so each message is a
JSON object that names the friend by number. Wrapping a game line in JSON can double its size,
so the host may send messages up to 1 MiB. The relay picks the numbers. They start at 1 and
never repeat within a table.

| Direction | Message | Meaning |
| --- | --- | --- |
| relay to host | `{"room":"KXPM"}` | The table is open. Always the first message. |
| relay to host | `{"joined":1}` | Friend 1 connected. |
| relay to host | `{"from":1,"line":"…"}` | Friend 1 sent this game line. |
| relay to host | `{"left":1}` | Friend 1's socket closed. |
| host to relay | `{"to":1,"line":"…"}` | Send this game line to friend 1. |
| host to relay | `{"close":1}` | Hang up on friend 1. No `left` follows. |

A `to` or `close` for a friend who already left does nothing.

## Closing

The relay closes sockets with these codes. The reason is text for the player to read.

| Code | When | Reason |
| --- | --- | --- |
| 4000 | The host left. Sent to every friend. | `The host left the table.` |
| 4001 | The host sent `close`. | `The host closed the connection.` |
| 4004 | `/join/<code>` for a table with no host. | `No table has the code KXPM.` |
| 4008 | No `ping` for 10 seconds. | `Timed out.` |
| 1009 | A friend's message over 256 KiB, or the host's over 1 MiB. | `Message too big.` |
| 1003 | A binary message. | `Text messages only.` |
