# Candidate 1: one Session owns the table, the snapshot is the game's own types

## Problem

The goal is for friends to play Hex Crawler together for free. Everyone runs one downloaded exe on Windows or Linux. Anyone can Host from inside it, and the others Join by typing the host's IP. Fixed decisions: the host runs the only `Game` and RNG. Joiners send `Command`s and replace their state with whole snapshots. Explorers are dealt in join order, round-robin. Only an explorer's owner acts on its turn, and the host checks that again. Releases come from a free GitHub Actions job. Game rules stay unchanged.

These constraints from the code shape the design:

- `Game` has no serde and no `Clone`. `Kind::Character` holds a `&'static Character`. `Board` keeps `BTreeMap<Hex, Cell>` (not a JSON object key) behind a constructor that asserts its cover rule.
- `Command::apply` is the only mutation entry and ignores illegal commands. `main.rs` calls `game.update(dt)` every frame to run the 0.7 s enemy delay. `Aim::resolve` already returns `Nothing` outside an explorer activation.
- Every asset path is `concat!(env!("CARGO_MANIFEST_DIR"), ...)`, so a shipped exe panics on a friend's machine.
- serde, serde_derive and serde_json are already in `Cargo.lock` through gltf (checked).
- Measured: each `.glb` already embeds its albedo and emission PNGs. The floor's image bufferViews are 3,302,770 and 379,825 bytes, which are the exact sizes of the loose PNG files.

## Usage (caller's view)

`sketch/main.rs` is the spec. `main` branches once, where a menu `Choice` becomes a `Session`. After that, one frame loop serves playing alone, hosting and joining:

```rust
let session = match choice {
    Choice::Alone(me) => Session::local(me, seed),
    Choice::Host(me) => Session::host(me, seed, DEFAULT_PORT)?,
    Choice::Join(me, address) => Session::join(me, &address),
};
// per frame
session.tick(get_frame_time())?;               // network in, host ticks enemies, network out
match session.screen() {
    Screen::Connecting(addr) => ...,
    Screen::Lobby(lobby) => if lobby.control == Control::You && start_clicked { session.deal() },
    Screen::Play(play) => {
        let aim = if play.control == Control::You { Aim::resolve(..) } else { Aim::Nothing };
        if let Some(c) = command { session.submit(c) }    // R after a game: session.deal()
        render::draw_hud(&play, &hud, aim, &art);          // "Waiting for Alice"
    }
}
```

`main.rs` no longer calls `game.update`. It never opens a socket and never looks up an owner. A joiner's window cannot tick the game, because the session doesn't expose `&mut Game`.

## Shape

**Data first (`table.rs`, pure).** `Table { players: Vec<Player>, deal: Option<Deal> }`. `players[0]` is the host, and the rest are in join order. `Deal { number, game: Game, seats: Seats }`. `Seats` maps an explorer `UnitId` to a `PlayerName`. `Table` is the snapshot: the host serializes it and joiners swap it in whole. The lobby and the game use the same replicated object, so the protocol has one state message, not "lobby update" plus "game update".

**One ownership rule.** `Table::controller() -> Option<&PlayerName>` returns the host in the lobby and after Victory/Defeat. In an explorer activation it returns that explorer's owner if connected, else the host. In an enemy activation it returns nobody. The client gate is `control_for(me) == Control::You`. The host's check is `controller() == Some(sender)`. The HUD's "Waiting for Alice" is `Control::Waiting(alice)`. All three read one function, so they cannot drift (per model-the-domain). Restart is not a wire command. It is `deal()`, which only `You` can trigger, and `You` after a game is always the host.

**Players are identified by name.** A dropped player is marked `connected: false`. Their explorers fall to the host through `controller`, with no extra state. Rejoining under the same name flips them back and they get their seats back. This is `Table::seat`, which is idempotent (per make-operations-idempotent). The host leaving ends the table for everyone.

**`session.rs`: two roles, not three.** `Role::Host(Host)` or `Role::Join(Join)`. Playing alone is a `Host` with `listener: None`. Solo play therefore runs the hosting code path every time someone plays, and `main.rs` has no Local branch after construction. The host owns `Table`, the RNG and the guest links. The joiner owns its last received `Table` and one `Link`.

**Change detection is derived, not signalled.** Every frame the host encodes the table and compares the bytes with the last line it sent. It sends only when they differ. No mutator has to remember to "mark dirty". That includes the `edit_game` screenshot hook and any future `Game` method. `EnemyActivation::timer` is `#[serde(skip)]`, because only the host ticks it and nothing draws it, so the 0.7 s delay sends nothing. Each snapshot is complete, so a lost or reordered one doesn't matter. `Link::send_snapshot` drops any queued snapshot not yet started, so a slow joiner never builds a backlog (per make-operations-idempotent).

**`net.rs` is private to the session.** It holds non-blocking `std::net` TCP, polled from the macroquad thread, with no shared state (per separate-before-serializing-shared-state). The one exception is `dial`, a single-use thread that hands back a connected stream so a bad IP can't freeze the window. The wire format is newline-delimited compact JSON via serde_json. That adds no new crates and is readable with `nc` while debugging. Messages are `ToHost::{Hello{version,name}, Command}` and `ToJoiner<T>::{Table(T), Refused}`. The enum is generic so the host sends `&Table` without cloning and the joiner reads `Table`, with one definition. No wire type appears in the session's public API.

**The game's own types are the snapshot.** Serde derives go on `Hex`, `Edge`, `Cell`, `Terrain`, `Unit`, `Kind`, `Die`, `Phase`, `Round`, `Turn`, `Game`, `Target`, `AbilityUse` and `Command` (`sketch/serde_edits.rs`). A few spots need custom code:

- `Kind::Character` is sent as its roster label (`ROSTER.by_label`).
- `Board` serializes as `cells` plus `cover` sequences and reads back through a new `Board::try_new`.
- `Edge` reads back through `Edge::try_between`.

Malformed input becomes an `Err` at the boundary and never a panic (per boundary-discipline). `Hello.version` is `CARGO_PKG_VERSION+HEX_CRAWLER_BUILD`, which release CI sets to the tag. A mismatch is refused with both versions named, because the snapshot's shape is the code's shape.

**Joiner prediction is one case.** `submit(SelectDie)` also calls `select_die` on the joiner's copy, so the die lights up and targets show the same frame. That keeps the "click die, see targets" feel over a 50 ms link. The next snapshot overwrites it either way. Every other command waits for the host.

**Assets (`assets.rs`).** `include_bytes!` holds the three `.glb` files and the 14 explorer PNGs, about 14.5 MB. Textures come out of the `.glb` by image name through `gltf::Glb::from_slice`. That borrows the BIN chunk, so the image bytes stay `'static` and are never decoded twice. Today `gltf::import` decodes the embedded images and throws them away. Six of the nine runtime loads go away. `assets::EXPLORERS` replaces `render::LABELS`, and a test fails if it disagrees with `ROSTER`.

**Menu and lobby (`menu.rs` pure, drawn in `render.rs`).** This follows the existing hud.rs/render.rs split. The menu has a Name box (default `USER`/`USERNAME`), Play alone, Host, a Join box (Ctrl+V pastes) and a notice line that says why you came back ("Lost connection to Kyle"). The lobby lists players in join order and shows the host the "friends join at <LAN IP>:47474 (or your Tailscale IP)" line. The host gets a Start button; joiners see "Waiting for Kyle to start". Esc anywhere returns to the menu. Joining mid-game is allowed. A new name watches until the next deal, and a dropped name gets its seats back.

**Interface depth.** `Session` has seven public methods: `local`, `host`, `join`, `tick`, `screen`, `submit` and `deal`, plus the `edit_game` hook. Behind them it hides sockets, framing, the handshake, version checks, dealing, the ownership check, change detection, joiner prediction and disconnect/rejoin. main.rs learns none of these.

**Release (`sketch/release.yml`).** A tag `v*` (or a manual run) builds on `ubuntu-22.04` and `windows-latest`. It packages `hex-crawler-linux-x86_64.tar.gz` and `hex-crawler-windows-x86_64.zip`, each holding the exe and PLAYING.md. It smoke-tests the Linux archive from an empty folder under xvfb with `HEX_CRAWLER_PICKCHECK`, then runs `gh release create`. `windows_subsystem = "windows"` in release builds stops a console window opening.

## PR order (each ends in a check)

1. **Embed assets.** Add `assets.rs`, byte loaders and the deleted `LABELS`. Check with unit tests (each glb parses and carries its images; art labels equal roster labels). Then build release, copy the exe to `mktemp -d`, run it there with `HEX_CRAWLER_PICKCHECK=1`, and confirm `strings` finds no repo path. After this PR, a copied exe runs anywhere.
2. **Release workflow, no console on Windows, PLAYING.md.** Check with a manual workflow run: both archives build and the Linux smoke step passes. A friend unzips the Windows build. After this PR, friends can download and play alone.
3. **Serialize the game.** Add the serde deps (`Cargo.lock` only gains edges, no packages), the derives, `try_new`/`try_between` and `by_label`. Check over 200 seeds through scripted play: encode, decode and encode again give identical bytes, the decoded game gives identical `uses()` and `placements()`, and malformed JSON returns `Err`.
4. **`table.rs`.** Check with unit tests for dealing with 1 to 5 players, `controller` per phase, drop to host and rejoin, name refusal, and restart dropping absent players.
5. **Session for solo play.** This restructures main.rs with no network: `Session::local`, `screen`, `submit` and `deal`, and the `Control` gate in main and the HUD. It is subtract-before-you-add. The loop takes its final shape before sockets exist. Check that existing tests pass, PICKCHECK runs, and a manual solo game plays the same as before.
6. **`net.rs` Link.** Check with loopback socket tests: split and joined lines, superseded snapshots, a half-written line completing, close detection and garbage input.
7. **Host and join, env-driven.** Add the `Host` listener, the `Join` role, a plain-text lobby, `HEX_CRAWLER_HOST=<n>` (host, auto-deal once n players are seated), `HEX_CRAWLER_JOIN=<addr>` and `HEX_CRAWLER_NAME`. Check with in-process session tests (the list in `session.rs`) and `scripts/two_players.sh`. That script builds once and starts a host (`HOST=2`) and a joiner (`JOIN=127.0.0.1`), each printing `snapshot <deal> <hash>` to stderr: the host for each line it sends, the joiner for its re-encoded table. The script asserts the hashes match and that the joiner logged the deal. Then play one manual turn per window.
8. **Menu and lobby UI.** Add `menu.rs`, `draw_menu`, `draw_lobby` and the "Waiting for" strings. Check with layout and text-field unit tests, then a manual run of the menu flow (Host, Join by typing 127.0.0.1, Start, restart, Esc, kill the joiner and rejoin).

The principles behind this order are sequence-verifiable-units and subtract-before-you-add. Each PR is useful by itself. A playable solo release ships at step 2, before any networking.

## Synthesis decision

Left for arena.

## Tradeoffs accepted

- We accept a host-side JSON encode every frame (a few KB, well under a millisecond, inferred) in exchange for change detection that no mutator can forget. Solo play skips it when there are no guests.
- We accept resending the whole board and the whole log in every snapshot in exchange for having no delta logic and nothing to resync. A 30-round log is about 30 KB per change (estimated), and changes come only on clicks and enemy moves.
- We accept that game types carry serde attributes in game.rs, board.rs, hex.rs, ability.rs and hud.rs, in exchange for having no hand-synced mirror structs. The version handshake pays for "the code's shape is the wire's shape".
- We accept that host and joiner must run the same build, in exchange for never writing a migration.
- We accept the joiner's die-selection prediction showing a one-frame flicker if an older snapshot lands between click and echo, in exchange for instant die feedback.
- We accept that playing alone runs the hosting path, in exchange for that path getting played every day.
- We accept that a joiner who arrives mid-game watches until the next deal (unless it's a rejoin), in exchange for never reshuffling seats mid-game.
- We accept a binary about 15 MB bigger, in exchange for "unzip and run" with no assets folder and no working-directory rules.

## Alternatives considered

- **A mirror `wire.rs` with snapshot DTOs and `From<&Game>`.** It keeps serde out of game files but adds a second list of every field. An agent adding `Unit::status` updates one list. Exhaustive destructuring would make the build fail, but every field change would then need edits in two places. Its interface is no smaller.
- **Local as a third role beside Host and Join.** It is simpler on day one. But solo would skip the session's dealing and ownership code, and two copies of "deal a game" drift apart. It lost on two-ways-to-do-one-task.
- **Separate lobby and game messages (`PlayerList`, `GameStarted`, `Snapshot`).** These are three idempotency stories instead of one. Replicating the whole `Table` makes the lobby free.
- **A thread per connection with blocking IO and channels.** It is easier to write reads with, but brings shared queues, joining threads at shutdown, and a writer that can block the frame on a stalled peer. Non-blocking polling fits the single-threaded macroquad loop.
- **bincode, postcard, or a hand-rolled binary format.** These add new crates or new parsing code and can't be read with `nc`. Snapshot size doesn't matter at this scale.
- **An assets folder next to the exe.** It is smaller to compile, but the game breaks when launched from a shortcut or with another working directory, or when the zip is half-extracted. Embedding removes a whole class of "it doesn't start" reports.
- **Lockstep (send commands, everyone simulates).** It is ruled out by the fixed decision. It would also need deterministic f32 timing and identical RNG on every peer.

## Open questions and risks

- When an owner drops, should the host take their explorers (this design), should play pause until they rejoin, or should the explorers be re-dealt to the remaining players? This is a product call for the user.
- With five or more players and four explorers, should the late players watch (this design), or should the lobby cap the table at four? Should the host cap connections at all, for example at 8, given a forwarded port is open to the internet? The game rules here are the user's, so this design adds no cap.
- Should `HEX_CRAWLER_STACK` and `HEX_CRAWLER_ART_DIR` survive? `edit_game` exists only for STACK. Deleting both would remove one public method and one second loading path.
- Can `xvfb-run` on GitHub's Ubuntu image open the GL context macroquad wants? This is unchecked. If it can't, the smoke test drops to a check that the binary contains no repo path.
- Does macroquad keep calling frames while the host's window is minimized or unfocused? This is unchecked. If it stops, joiners freeze until the host refocuses.
- Are the `.glb` image bytes byte-identical to the loose PNGs? Only the sizes were compared. PR 1's tests decode them, and a side-by-side screenshot settles it.
- Windows Defender SmartScreen will warn on an unsigned exe, and Windows Firewall asks the host to allow the game on first Host. Both go in PLAYING.md, along with forwarding TCP 47474 or using Tailscale.

## Next implementation step

Write `assets.rs` with `Glb::parse` and switch `FloorModels`, `WallModels`, `Lighting` and `Art` to embedded bytes, with the glb and art-label tests.
