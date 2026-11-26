# Candidate 2: multiplayer for Hex Crawler

Sketch files sit next to this one: `usage.rs` (caller's view, written first), `seating.rs`, `command.rs`, `net_session.rs` (net/mod.rs plus the host and client state machines), `net_wire.rs`, `net_link.rs`, `assets.rs`, `menu.rs`, `release.yml`. Nothing was compiled or run (cargo is off limits). Claims about the source were read from the files. Claims about macroquad/miniquad behaviour that I did not read are marked "verify".

## Problem

Friends should play one game together from one downloadable client. Any player can Host, others Join by typing an IP. The host runs the only `Game` and RNG. Joiners send `Command`s and swap in whole-state snapshots. Explorers are dealt in join order (round-robin when players are fewer than explorers), only the owner acts, and the host re-validates. Windows and Linux builds come from a free GitHub Actions job. No game rule changes. New names are plain ("enemy", "distance", `min_`/`max_`).

Constraints from the source that shape the design:

- `Game` has no derives and no serde. `Board::new` asserts on bad cover edges and `Edge::between` panics on non-neighbours, so a naive derived deserializer can panic on a bad packet. `Kind::Character(&'static Character)` cannot be derived at all.
- `Command::apply` already ignores invalid commands (hud.rs:166), so the host can apply untrusted commands once it has checked who sent them.
- Nothing is animated, and every renderer derives its data from `Game` plus static tables. Replacing the whole `Game` between frames is safe as long as it is one atomic swap (`render` unwraps `game.unit(id)`).
- `Aim::resolve` already returns `Aim::Nothing` when there is no active loadout (hud.rs:233), which is where an ownership gate naturally sits. `read_keyboard_command` and `draw_controls` do not have one.
- Assets are read from disk through `env!("CARGO_MANIFEST_DIR")` in four files (floor, walls, lighting, render). A shipped exe would panic on a friend's machine.
- ~27 MB of assets. The board is ~64 hexes, so a full snapshot is a couple of KiB.

## Usage (caller's view)

See `usage.rs`. The headline: after the menu, main.rs has no Local/Host/Join branch. It holds a `Session` and asks it five things.

```rust
let mut session = Session::local(&name, &mut rng);        // or Session::host(&name, 7777)? / Session::join(&name, "1.2.3.4")
match session.stage() {                                    // Connecting | Lobby | Playing | Ended(reason)
    Stage::Playing => { /* the existing frame body */ }
    ...
}
let control = session.control();                           // Yours | Waiting{player} | Enemies | Over{can_restart}
let aim = if control.is_yours() { Aim::resolve(..session.game()..) } else { Aim::Nothing };
session.submit(command);                                   // host: validate+apply. joiner: stamp+send.
session.pump(get_frame_time(), &mut rng);                  // replaces game.update(dt, rng)
draw_hud(session.game(), &hud, aim, &art, &control);
```

Launch shortcuts skip the menu: `hex-crawler solo | host | join <ip[:port]>`. They are the two-process check and also a convenience for friends.

HUD for a joiner whose turn it is not: dice drawn read-only, the End button replaced by "Waiting for Sam...", side-panel status "JD 1's activation (Sam)". After a game: "Waiting for Kyle to start a new game" instead of "Press R".

## Shape

### Data first

Three small domain types carry the whole feature.

- `Seating { players: Vec<Player>, owner: BTreeMap<UnitId, PlayerId> }` (seating.rs). Ownership is data, not a rule recomputed from unit ids. Dealing is one pure function (`deal`, round-robin in join order). A disconnect is one edit (`drop_player`: their explorers go to the host). The table travels in every snapshot, so there is nothing to keep in sync (single source of truth, per model-the-domain). `may_act(game, who)` is the one ownership rule. The host calls it to decide, every client calls it (through `control`) to draw. The HUD cannot show a button the host will refuse, because both run the same function over the same bytes.
- `Match { number, game, seating }` (net/mod.rs, crate-private). The thing that is replicated. The host owns the real one. A joiner holds the newest copy. `number` increments on every new game, so a restart is detectable (camera reset) and commands aimed at the previous game are stale.
- `Stamp { game_number, round, turn_index, unit }` (command.rs). Names the activation a command was issued for. The host drops a command whose stamp is not current. Ownership alone is not enough: a player who owns two explorers who double-presses Space (or whose click lands while the snapshot that ended the turn is still in flight) would end their next activation as well, and that one is also theirs. Latency makes this likely over a real network. The stamp makes the command idempotent per activation, per make-operations-idempotent.

### Replication: always the whole game, deduped by bytes

Every snapshot carries the board, units, round, phase, seating, game number and the last 40 log lines. No delta, no "board once", no revision counter. Measured by reading: ~64 cells at 6 bytes, cover edges, ~12 to 30 units at ~16 bytes, 40 log lines at ~40 bytes: roughly 2 to 3 KiB (a guess from sizes; the golden test will print the real number). The host encodes each frame and sends only when the bytes differ from what it last sent that peer, or when that peer just sent it a command. That second rule is what makes "no prediction" safe: a rejected command still gets a fresh snapshot back, so a joiner never sits on a local guess. The enemy `timer` is not sent (a joiner never ticks the game, and nothing renders it), so enemy countdown frames produce identical bytes and no traffic. Encoding ~2 KiB per frame is microseconds against a 16 ms frame.

Why this over deltas: a late joiner, a dropped-and-reordered frame and a restart are all the same case, "replace everything". Whole-state replacement is idempotent and has no drift. The cost is bandwidth we do not need to save.

### Wire format: hand-rolled, private

`wire.rs` has a `Writer`/`Reader` pair (u8/u16/u32/i32/str, little-endian) and `encode_match`/`decode_match` placed next to each other. No new dependency, so `Cargo.lock` barely moves and `--locked` CI is unaffected. The deciding reason is not size. It is that every decode must be "parse, then construct": check cover edges sit between Open cells before `Board::new`, check neighbours before `Edge::between`, check the active unit exists, check the round index. A hostile or mismatched packet returns `Err(WireError)` instead of panicking. serde would still need hand-written `Deserialize` for `Board`, `Kind`, `Edge` and `Phase`, so its saving is smaller than it looks here.

`Kind` travels as `stats(kind).label` (`"JD"`, `"D"`), which the roster already enforces unique at compile time, decoded by a new `Kind::from_label`. No second table of ids to hand-sync. Test-only kinds encode fine and decode to an error, which is correct.

Layout stability is enforced by structure, not prose: a golden-bytes test of one fixed-seed match fails when the layout changes, and its failure message says "bump `WIRE_VERSION`". The handshake refuses a different version and tells both sides the crate versions ("The host is running 0.2.0; you have 0.1.0").

Wire types (`Message`, `Refusal`, `WireError`, frames) are private to `net`. `Session` exposes `Stage`, `Lobby`, `Control`, `Player` and nothing else.

### Transport: nonblocking std TCP, polled in the frame loop, no threads except the dial

`Link` wraps a `TcpStream` with `set_nonblocking(true)` and `set_nodelay(true)`, a pure `FrameReader` (u32 length prefix, 256 KiB cap) and an outbox for partial writes. `Host::pump` and `Client::pump` run once per frame. The only thread is the dial: resolving a typed name and `connect_timeout(5 s)` can block for seconds, so `Session::join` returns at once in `Stage::Connecting` and polls a channel.

Why this matters beyond taste: with no threads and no locks, a `Host` and a `Client` can sit in one test process on `127.0.0.1:0` and be pumped alternately. That makes the real protocol testable in `cargo test` with real sockets, deterministic and fast (see PR order). Windows needs no `cfg`: `WSAEWOULDBLOCK` surfaces as `ErrorKind::WouldBlock`.

Liveness: heartbeat every 2 s when quiet, peer dead after 10 s of silence (a power-cut friend does not hold the host for minutes). Backlog cap 4 MiB drops a peer that stops reading.

TCP, because command order matters (SelectDie then Use must arrive in order) and the load is a few messages a second.

### Local, Host and Join: two machines, not three

`Session::local` is `Host` with no listener and a solo `Seating`. There is no `Local` branch anywhere after construction. Single player runs the same `submit` path (`may_act` is true for the only player), the same `control()` (always `Yours` on explorer turns), the same HUD. That deletes "two ways to do one task" before it can exist and means every single-player test exercises the code that multiplayer relies on. The cost is that `Session::local` pays for a `Seating` it does not need. The seating is small.

`Session` is an enum over `Host | Client | Ended`. `stage()` is the only thing main branches on, and it is a UI choice (which screen), not a mode choice.

### Lobby and flow

Menu -> (Host) Lobby -> Playing, or (Join) Connecting -> Lobby -> Playing, or Play alone -> Playing.

- Host lobby shows the player list in join order, the LAN address with port (`net::lan_address`: a UDP socket "connected" to a public address, which sends nothing and reveals the chosen local IP), and Start. Joiner lobby shows the list and "Waiting for Kyle to start...".
- Max 4 players (`MAX_PLAYERS = EXPLORERS`). A fifth gets `Refused::Full`. Joining after Start gets `Refused::AlreadyStarted`.
- Start: host runs `Game::new(rng)`, deals seating from the current list, bumps `number`, and the next frame's snapshot moves every joiner to Playing.
- Names are typed in the menu (default from `USER`/`USERNAME`). The host de-duplicates silently ("Sam 2").
- Address box accepts `ip`, `ip:port`, `name[:port]`. Ctrl+V pastes through miniquad's clipboard (verify that `miniquad::window::clipboard_get` exists in the pinned 0.4.x; if not, drop paste and nothing else changes). Port default 7777.

### Restart and disconnect rules

- Restart: Victory/Defeat only, host only (`Control::Over { can_restart }`). Joiner R does nothing and the HUD says so. Restart makes a new map, reuses the same players, re-deals seating among those still connected, bumps `number`.
- Joiner drops (EOF, error, timeout): in the lobby they leave the list. In a game, `drop_player` hands their explorers to the host and the game continues. If the dropped explorer was active, the game simply waits for the host (no skipped turn, no new rule). A dropped joiner cannot rejoin a running game in this version.
- Host drops or quits: every joiner gets `Ended("Host left the game.")` within 10 s (immediately on a clean TCP close) and returns to the menu with that notice. The game is lost. There is no host migration.
- Closing the window is leaving. There is no in-game Esc menu in v1.

### Client-side gate and HUD

The gate is advisory UX. The host's check is the rule. Both are `Seating::may_act`.

- `Aim::resolve` is skipped (`Aim::Nothing`) unless `control.is_yours()`. That also stops hover rings for non-owners.
- `read_keyboard_command` is called only when `is_yours()`.
- `draw_hud` gains one parameter, `&Control`. `draw_controls` draws dice read-only and swaps the End button for the waiting text. `draw_side_panel` and `draw_banner` read the same enum for their wording. No player names are threaded anywhere else.
- `game.uses()` (the target highlights) is still computed and drawn for everyone, so watchers see what the active player sees. That follows "click die, see all targets" without a second code path.

### Assets: embed

All glb and png under `assets/floor`, `assets/walls`, `assets/explorers` are `include_bytes!`'d through one `assets!` macro that writes the enum, the paths and the embedded bytes from a single list, so nothing is hand-synced. `load_glb` takes `&[u8]` (`gltf::import_slice`), textures use `Texture2D::from_file_with_format`. Result: one exe, no assets folder to lose, and the same bytes everywhere. `HEX_CRAWLER_ASSETS=<dir>` reads from disk for art iteration and the existing `HEX_CRAWLER_ART_DIR` keeps working. `.blend` files and Python are not embedded. A test checks the table against the folder and against the roster labels. Expected exe size ~30 to 35 MB (27 MB assets plus the engine; a guess, measured in PR 1). Release builds also set `windows_subsystem = "windows"` (no console window behind the game) plus a panic hook that writes `hex-crawler-crash.log` beside the exe, so a friend has something to send back.

### Release workflow

`release.yml` (sketch included). Tag `vX.Y.Z` (checked against `Cargo.toml`) builds on `windows-latest` and `ubuntu-22.04` (oldest hosted glibc, so it runs on more friends' distros), runs `cargo test --release` first (this includes the loopback host+join tests), zips the Windows exe with `HOW-TO-PLAY.txt` (Host, port 7777, Tailscale, firewall prompt), tars the Linux one (keeps the exec bit), and a second job runs `gh release create` with `contents: write` only on that job. No third-party release action. `workflow_dispatch` builds the same files as run artifacts without publishing, so the workflow is verified before the first tag.

### Depth and leakage

`Session` has about a dozen methods and hides: sockets, framing, handshake, version check, snapshot encoding, change detection, validation, seating changes on disconnect, heartbeats, the dial thread and the disconnect rules. A caller never coordinates two methods to finish one job (`submit` is validate-or-send, `pump` is read-or-tick). `net` imports only `command`, `game`, `seating` and `rng`. Nothing outside `net` can name a wire type.

### Changes to existing files (the whole list)

`game.rs`: `EXPLORERS` and `ENEMY_DELAY` become `pub const`, plus `Kind::from_label`. `hud.rs`: `Command` leaves (to `command.rs`). `rng.rs`: `MacroRng` moves in from main.rs. `render.rs`: `draw_hud`/`draw_controls`/`draw_side_panel`/`draw_banner` take `&Control`. `baked.rs`, `floor.rs`, `walls.rs`, `lighting.rs`, `render.rs` (`Art`): load from `assets`. `main.rs`: holds a `Session`. No rule, cost, range or amount changes.

## Synthesis decision

Left to arena. This candidate's bets, for comparison: polled nonblocking TCP with no threads, hand-rolled codec, always-full snapshots deduped by bytes, `Seating` as replicated data, activation stamps, one `Session` for local/host/join, embedded assets.

## Tradeoffs accepted

- We accept sending ~2 to 3 KiB snapshots instead of deltas, in exchange for no drift, no board-once state, and trivially correct late join and restart.
- We accept a hand-written codec (~300 lines plus tests) instead of serde, in exchange for zero new dependencies and decode that returns `Err` instead of panicking on `Board::new`/`Edge::between`. We pay for it with hand-maintained encode/decode pairs. The golden and round-trip tests are the guard.
- We accept no client-side prediction, in exchange for one code path. A die click costs one round trip (a few ms on a LAN, maybe 30 to 80 ms over Tailscale). If it feels bad, the fix is a local `select_die` on the mirror (deterministic, no RNG, and always overwritten by the reply snapshot).
- We accept that a joiner's game is lost when the host leaves, in exchange for not building host migration.
- We accept host takeover of a leaver's explorers, in exchange for a rule that needs no new UI. The host may end up playing two or three explorers.
- We accept 30+ MB exe and slower incremental rebuilds when assets change (cargo reruns on changed `include_bytes!` files), in exchange for a one-file download. `HEX_CRAWLER_ASSETS` keeps art iteration fast.
- We accept TCP over a hole-punching or relay scheme: friends must port-forward 7777 or use Tailscale/ZeroTier (documented in `HOW-TO-PLAY.txt`). A relay would be a paid server.
- We accept the host encoding the snapshot every frame to detect change, instead of threading a revision counter through `game.rs`. It is microseconds, and it keeps `game.rs` free of network concerns.
- `Command` moves from hud.rs to command.rs. That is churn in two files for the sake of `net` not depending on the HUD. It is done in one commit with no re-export.

## Alternatives considered

1. **serde + bincode (or postcard) with derives.** Lost on interface depth at the boundary: `Game`, `Board`, `Phase`, `Round`, `Unit` would all grow derives, `Kind` and `Board` still need manual impls, and a derived `Deserialize` for `Board` bypasses `Board::new`'s checks or panics through them. It would also add a dependency tree to every build. It wins on less code for the easy structs, which are not the hard part here.
2. **Thread per connection with mpsc channels, blocking I/O.** Simpler socket code, but it adds a nondeterministic boundary between the game and the network (ordering between channels and the frame, shutdown, join-handles), and it cannot be tested with two sessions pumped in one test. Rejected. The one blocking operation that remains (dial) gets one short-lived thread.
3. **Lockstep: send only commands plus the seed, every machine runs the game.** Rejected by the fixed decision (host-authoritative, snapshots), and it would also need the RNG draw order identical on every machine, including `Game::update` timing. Noted because it is the cheapest in bandwidth and the most fragile.
4. **Send deltas or events** (unit moved, hp changed). Smaller messages, but every `Game` mutation then needs an event, and every missed or reordered event is permanent drift. Rejected because there is nothing to save.
5. **Exe-relative `assets/` folder in the zip.** Smaller exe, easy art swaps. Lost because a friend who moves or extracts only the exe gets a panic (`expect("load glb")`), and the failure is on a machine we cannot see. Embedding turns a class of support problems into a bigger file. (Kept the disk override for development.)
6. **A `Mode` enum threaded through main.rs** (`Local | Host | Join`) with `if mode.is_host()` at each call site. Rejected as shallow: every branch point repeats the knowledge of who owns the game. The same knowledge is in `Session` once.
7. **Ownership recomputed from unit id (`(id-1) % players`).** Smaller, but it cannot express "the host took over Sam's explorers" and would need a second mechanism for it. The table is data.
8. **A relay or matchmaking server.** Out: costs money, which the user ruled out.

## Open questions and risks

- Should a disconnected joiner be able to reclaim their seat on rejoin (by name)? That needs a "disconnected but remembered" player state. This design says no for v1.
- When a leaver's explorers go to the host, is the host playing 2 to 3 explorers acceptable, or should they spread among the remaining joiners?
- Is `miniquad::window::clipboard_get` available in the locked macroquad 0.4.x? (verify; paste is a nicety, not required.)
- Does macroquad keep running `next_frame` and delivering input while the window is unfocused? If a host's window pauses when unfocused, joiners will see heartbeats stop. (Unchecked in the findings. Needs a two-window test on Linux and Windows.)
- Will the Windows firewall prompt be a problem the first time someone hosts? Documented in `HOW-TO-PLAY.txt`, but untested.
- The 10 s timeout and 2 s heartbeat are guesses. Are they right for friends on mobile hotspots?
- Is a 4-player cap right if the roster of explorers per game grows later? It is tied to `EXPLORERS` on purpose.
- Windows build is unverified until PR 2's `workflow_dispatch` run. If gltf or macroquad fails on `windows-latest` we find out before any network code exists.

## PR order (each unit ends in a check)

1. **Embed assets.** `assets.rs`, migrate the four loaders, drop `CARGO_MANIFEST_DIR` use. No behaviour change. Verify: existing tests; the table-vs-folder test; run the built exe copied to an empty directory and see the board draw (the only check that proves the point).
2. **Release workflow + `HOW-TO-PLAY.txt` + `windows_subsystem` + panic hook.** Verify: `workflow_dispatch` run produces both archives; unzip the Windows one on a Windows machine (or ask a friend) and see the single-player game. This finds Windows compile problems early.
3. **Seating, command.rs move, `Session::local`, `Control`, HUD param.** Pure refactor for single-player. Verify: unit tests for `deal`/`may_act`/`drop_player`/`Stamp`; single-player plays as before (visual); the HUD text change is visible only with 2+ players, so a test over `Seating::control` stands in for it.
4. **Wire codec.** `wire.rs` alone, no sockets. Verify: round-trip over 200 seeds, golden bytes, truncation and byte-flip fuzz (no panic), inconsistent-snapshot rejections.
5. **Link.** `FrameReader`, `Link`, `Listener`, `dial`. Verify: framing one-byte-at-a-time, oversize rejected, loopback send/poll both ways, backlog cap trips.
6. **Host and Client state machines + `Session::host/join` + CLI `host`/`join`.** Verify with two `Session`s in one test over `127.0.0.1:0` (join -> lobby -> start -> same game on both -> non-owner command ignored -> stale stamp ignored -> joiner drop reassigns -> host drop ends -> restart bumps `number`). Then the two-process check, which is the real artifact: `hex-crawler host` in one window, `hex-crawler join 127.0.0.1` in another, play one round, kill one side, watch the other react. (Not run during this design: the machine is in use.)
7. **Menu and lobby screens.** `TextField` and `clean_address` are pure and tested; the screens are checked by eye. Verify: full flow through the buttons on localhost.
8. **First tag** (`v0.1.0`) after a friend downloads the actual release asset and joins over Tailscale or a forwarded port.

## Next implementation step

Open PR 1: add `assets.rs` with the `assets!` table and change `baked::load_glb`/`load_albedo` to take bytes, so the four `CARGO_MANIFEST_DIR` call sites disappear before any network code exists.

## Red-flag screen

- Shallow module: `Session` hides sockets, wire, handshake, validation and disconnect rules behind ~12 methods. `main.rs` does not coordinate stages of one operation.
- Information leakage: wire types are private to `net`; `Kind` wire id is the existing label; `Control` is the only thing the HUD learns about ownership.
- Temporal decomposition: no load/validate/send stages as separate modules. `Host::admit` owns "who may do what now", `wire.rs` owns "what the bytes mean".
- Pass-through: `Session::submit` is not a forwarder. It branches on role (apply vs stamp-and-send).
- Split ownership: the `Game` has one owner per process (host/local `Host`, joiner `Client`), and the joiner's copy is replaced wholesale. Seating has one owner (`Seating`).
- Two ways to do one task: local and hosted play share one `submit` path. `Command` moves rather than being re-exported.
- Importable internals: `net`'s submodules are private; a stray `use crate::net::wire` fails the build.
- Hand-synced list: `assets!` generates enum, paths and bytes from one line each; the one residual list (files on disk vs table) is guarded by a test that fails when they disagree. Wire layout is guarded by the golden test.
