# Multiplayer synthesis

Goal: friends play together for free. One Windows/Linux download; any player hosts from inside it; others join by IP.

## Base: candidate 1 (Opus)

Scored against the rubric (1 joiner cannot mutate, 2 one ownership rule, 3 small surface with private wire types, 4 portable assets, 5 few deps and a small diff, 6 one rule for restart and disconnect):

| Criterion | C1 | C2 |
| --- | --- | --- |
| 1 Joiner can't mutate | yes, no `&mut Game` exposed | yes |
| 2 One ownership rule | `Table::controller()` | `Seating::may_act` + Stamp |
| 3 Surface | 7 methods | ~12 methods |
| 4 Assets | embed 3 glb + 14 png, textures read from the glb (~14.5 MB) | embed everything (~27 MB) |
| 5 Code/deps | serde_json (already in Cargo.lock) + derives on the game's own types, `try_new` constructors | ~300-line hand codec + golden test |
| 6 Restart/disconnect | host takes over; rejoin by name gets seats back; latecomers watch | host takes over; no rejoin; cap 4 |

C1 wins on 3, 4 and 5 and has the friendlier disconnect story (a dropped wifi rejoins). C2's strongest point is that a derived Deserialize can bypass `Board::new` checks; C1 already answers that with `Board::try_new` / `Edge::try_between`.

Cross-judge skipped: every model in the configured judge pool is a Claude model, the same family as the parent.

## Grafts from candidate 2

1. Activation `Stamp { deal, round, turn_index, unit }` on every command; the host drops stale ones. This stops a double-pressed Space ending the same owner's next explorer.
2. The host answers every received command with a snapshot to that peer, even when the bytes did not change. This makes C1's die-selection prediction safe when the host rejects it.
3. Liveness: a heartbeat every 2 s when quiet, and a peer counts as dead after 10 s of silence. Cap each line at 256 KiB.
4. CLI args `hex-crawler host` / `hex-crawler join <ip[:port]>` instead of env vars for the two-process check (also a friend convenience).
5. A release-build panic hook that writes `hex-crawler-crash.log` beside the exe.
6. The release job runs `cargo test` before packaging; it builds on ubuntu-22.04 and windows-latest, with `workflow_dispatch` producing artifacts without publishing.

## Rejected

- C2 hand codec: more code to maintain for safety C1 gets from `try_new`.
- C2 cap of 4 with refused late joins: C1 lets latecomers watch. The player cap is the user's call (open question).

## PR order (each ends in a check)

1. Embed assets. Check: unit tests, then the release exe copied to an empty dir draws the board.
2. Release workflow, no console on Windows, panic log, PLAYING.md (port forward / Tailscale / firewall prompt). Check: workflow_dispatch run builds both archives.
3. Serialize the game (derives, try_new, by_label). Check: round trip over 200 seeds, plus malformed input returns Err.
4. table.rs (players, seats, controller, stamp). Check: unit tests.
5. main loop on a solo `Session`, no behavior change. Check: tests, then a manual solo game.
6. net.rs Link. Check: loopback socket tests.
7. Host/join roles plus CLI args. Check: two sessions in one test over 127.0.0.1:0, then two processes on localhost.
8. Menu and lobby UI. Check: full click-through on localhost.
