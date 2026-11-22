# Playtest harness: candidate 2

Shape in one line: **a `lib.rs` split, one RNG type shared with the window, a stateless `Policy` that picks from a pre-enumerated legal-command list, a single step loop that checks invariants after every step, and order-independent integer tallies so the report is byte-identical for any thread count.**

The sketch type-checks and was partly run in a scratch copy of the worktree (81 lib tests plus one integration test pass, `clippy --all-targets` shows only dead-code warnings for the unwired CLI). The `todo!()` bodies are `Trace::render`, `Report::to_text/to_json`, `parse_args`/`main` and the hang watchdog. Everything on the hot path (`play_game`, `check_state`/`check_step`, `Tally`, `run_campaign`, the four policies) is real code. See `sketch.rs`; the edits to existing files are in `existing-files.diff`.

## Problem

Nothing has measured this game: win rate, length and stall frequency are unknown, and the rules have unchecked invariants (unique positions, active unit alive, `selected_die` in range, hp bounds). The user wants thousands of AI-played games to surface difficulty problems, bugs and error states that hand-written tests miss, then a PR to review tomorrow.

Constraints from grounding that shape the design:
- The crate is binary-only, so nothing outside `main.rs` can reach `game`.
- `MacroRng` wraps macroquad's process-global PRNG. That is neither per-game nor thread-safe, and `Rng` doubles are `#[cfg(test)]`.
- `select_die` fails silently, `Command::apply` swallows errors, and rejected commands are invisible.
- `move_targets()` is a std `HashSet`, so iteration order differs per process. Any policy that iterates it breaks reproducibility.
- Draw count depends on explorer choices, so policy randomness must not share the dice stream.
- Spending all dice does not end an activation, there is no round cap, and an AI that never ends turns hangs.
- The window must build and behave the same.

## Usage (caller's view)

The full CLI transcript and three in-code call sites are at the top of `sketch.rs`. In brief:

```
cargo run --release --bin sim -- --games 10000                 # report on stdout, timing on stderr
cargo run --release --bin sim -- --games 10000 --policy greedy --format json
cargo run --release --bin sim -- --replay 8123461 --policy greedy --max-rounds 100 --stall-rounds 25 --max-commands 64
HEX_CRAWLER_SEED=8123461 cargo run                             # same map and opening dice in the window
```

```rust
let report = run_campaign(&Campaign { games: 500, ..Campaign::default() });
assert_eq!(report.bug_count(), 0, "{}", report.to_text());        // the cargo test

impl Policy for Flanker { fn name(&self) -> &'static str { "flanker" }                  // a new policy:
                          fn choose(&self, v: &View<'_>, rng: &mut PolicyRng) -> Command { .. } }  // one impl + one REGISTRY line

let r = replay(GameSpec { seed: 8123461, policy: &Greedy }, &Limits::default());  // a failure from a report
```

Each failure cluster in the report prints its replay command with every limit flag spelled out. A changed limit changes outcomes, so the replay must carry them.

## Shape

**Reaching the game: `src/lib.rs` plus `src/bin/sim.rs`.**
- `lib.rs` declares every module; `main.rs` becomes the window only and imports `hex_crawler::..`.
- `src/bin/sim.rs` is three lines.
- Cargo gets `default-run = "hex-crawler"` so bare `cargo run` still opens the window, plus explicit `[[bin]]` entries.
- Integration tests (`tests/sim_replay.rs`) use only the public API, as an outside caller would.
- `render` and `view` move into the lib too, so their `crate::` imports and tests stay untouched.
- The sim binary does not link a window: macroquad's X11 loading is at runtime, and the harness ran headless in the prototype.

**RNG and seeds: one type, `QuadRng`.**
- `QuadRng::seeded(s)` is macroquad's own `RandGenerator`, one instance per game. A unit test pins that `seeded(s)` draws exactly what `srand(s)` then `gen_range(0, n)` draws.
- The window switches from `srand` plus `MacroRng` to `QuadRng::seeded`, so there is one production RNG and the same stream.
- A harness game seed is therefore a valid `HEX_CRAWLER_SEED`: same map, same opening dice, and any later command sequence reproduces the same game. A trace's `Command` lines are a script you can replay by hand in the window.
- Campaign game `i` has seed `game_seed(base, i)` = splitmix64 of `base + i * golden`, so adjacent games are not adjacent PCG states. `--seed` is the campaign base. `--replay` takes the game seed itself, so the printed number is the whole story.
- Every policy plays the same game seed: identical maps and openings, so policies are compared head to head.
- The policy has its own stream (`PolicyRng`, a distinct newtype seeded from `splitmix(seed ^ K)`). A policy that draws more or fewer numbers cannot shift the dice.

**Policy: a stateless function of what the human sees.**

```rust
trait Policy: Sync { fn name(&self)->&'static str; fn contract(&self)->Contract;
                     fn choose(&self, view:&View, rng:&mut PolicyRng) -> Command; }
```
- It receives a `View` (private fields, only the harness can build one) with the board, units, the active explorer's dice and `legal()`: every command the game will accept, built from the game's own `move_targets`/`attack_targets` and sorted once. It returns a `Command`, the same vocabulary the UI uses.
- Mutation is impossible by borrow. The world rng is not reachable. There is no hidden information to leak, because the dice are already rolled and visible. `View` hands out no `HashSet`.
- Determinism comes from `&self` plus `Sync` (no memory between calls, so a game is a pure function of `(seed, policy, limits)` regardless of scheduling) and the sorted `legal()`.
- Two tests back it: every registry policy played twice gives identical records, and a game never depends on the thread count.
- `Contract::Legal` means any rejection is `Failure::IllegalCommand`. `Contract::Fuzz` (the `chaos` policy) emits arbitrary commands and the harness only checks that a rejection leaves the state untouched.
- Because `legal()` is derived from the game's queries and the harness feeds it back through `Game::apply`, a disagreement between enumeration and execution is itself found at volume.

**Step and invariants.**
- A step is one explorer command (rejected ones included) or one drone activation (`update(INFINITY)`). After every step the loop runs `check_state(&game)` and `check_step(&before, &step, &after)`, and once on the initial state.
- State checks cover duplicate ids and positions, off-board or blocked hexes, hp bounds, active unit alive and of the right kind, dice count, `selected_die` valid, initiative index pointing at the active unit, and phase against unit counts.
- Step checks cover the round never decreasing, no unit appearing, hp never increasing, a rejected command leaving state untouched, only the actor moving and within `move_hexes`, and damage within the rules.
- Violations are one enum, declared through a macro that also generates `name()` and `ALL_NAMES`. A unit test corrupts a real game once per state violation (and builds a snapshot pair per step violation) and asserts each is caught under its own name. A second test fails if a violation is added without a corruption case.
- The invariants live in `src/invariants.rs`, not in `sim/`. It is rules knowledge, so scenario tests or a debug window can call it.

**Failure taxonomy as types.**
- `Outcome::{Victory, Defeat, Failed(Failure)}`.
- `Failure::{RoundCap, Stall, ActivationOverrun, IllegalCommand, Invariant(Violation), Panic}`, each with its own payload.
- `Class` is the fieldless twin, with a single `ALL` list that sizes the tally array. A test pins `ALL` to declaration order.
- `Class::is_bug` is Panic, Invariant, IllegalCommand and ActivationOverrun. RoundCap and Stall are balance signals, reported but not gated on; `--strict` gates on them.
- The CLI exit code and `cargo test` gate on `is_bug`.
- Failures cluster by `(class, signature)`: the violation name, the panic site `file:line`, the rejected command shape. Ten thousand games with one bug print one cluster with a count and three seeds, not a wall.
- A panic is caught per game (`catch_unwind`; the hook records the site). The state lives outside the unwind boundary so the trace and final map still print.
- A test injects a fault per class through a `tamper(game, step)` seam, which is a no-op in production, and asserts the class.

**Cap, stall, budgets (`Guard`, in `play.rs`).**
- `RoundCap`: still running past `--max-rounds` (default 100).
- `Stall`: `--stall-rounds` (default 25) consecutive rounds with no hp lost and no unit removed. This catches kiting and body-blocking long before the cap and costs nothing.
- `ActivationOverrun`: more than `--max-commands` (64; legal play needs at most 9) in one activation.
- A hang inside the game that no budget can see (an unbounded loop in `Game`) is caught by a wall-clock watchdog, `--hang-secs`. It prints the seed and replay line to stderr and exits 3. Wall time never touches stdout.
- A stack overflow cannot be caught from inside the process.

**Parallelism: `std::thread::scope`, no dependencies.**
- Task `t` is (game `t / P`, policy `t % P`). Workers claim chunks of 16 from an `AtomicU64`.
- Each worker folds into per-policy `Tally`s, which are integer-only and have commutative, associative `merge`. Cluster examples keep the lowest campaign indices, so the fold is deterministic for any split.
- All floats (win rate, Wilson interval, means) are computed once at render time. A test compares reports at 1, 2, 5 and 16 threads for equality.
- The report holds no times, thread counts or hostnames. Those go to stderr.

**Report.**
- Per policy: all eight classes, with zero rows kept so runs diff cleanly.
- Win rate is over all games, so a failure is not a win, with a 95% Wilson interval, which is honest at 0 and 100%.
- Round distribution is exact (a `BTreeMap`) with min, p50, p90, p99, max, mean and a small histogram. Explorer hp left and survivors are reported for victories.
- Failure clusters carry the replay command. `--format json` is a hand-written ~40-line writer with fixed key order (no serde).
- `Trace` is `Off | On`, and events are built lazily, so a campaign allocates nothing for tracing. Replay turns it on and records each command before applying it, so a panic leaves the guilty command last.

**Policies shipped.**
- `random`: picks a kind of action, then a command, and ends one time in eight. It is the "a human could do this" floor.
- `greedy`: strikes the weakest adjacent drone, spends small dice to close in and keeps big ones for the strike. Straight-line distance, never retreats.
- `idle`: the difficulty floor and a Defeat-path proof.
- `chaos` (`Fuzz`): out-of-range dice, off-board hexes, dead ids, wrong-phase commands.
- The default set is every `Legal` policy. `--policy all` adds `chaos`. `REGISTRY` is the one list; names, `all` and defaults are derived from it.

**Changes to `game.rs` (small, listed in the diff).**
- `Command` moves here from `hud.rs` (the vocabulary of the rules, not of the UI), plus `Game::apply(cmd, rng) -> Result<(), ActionError>`.
- `select_die` returns `Result` (new `ActionError::{NoSuchDie, DieAlreadySpent}`). Eight test call sites gain `.unwrap()`, and `spent_die_cannot_be_reused` now asserts the real error instead of a silent no-op.
- `DICE_PER_ACTIVATION` becomes `pub`, and `ActionError` becomes `Clone + Copy`.
- `hud.rs` keeps `click -> Command`. `Command::apply` is deleted, and the window and two hud tests call `game.apply(c, rng)` and ignore the result.
- Nothing else in the rules changes. No `Clone` on `Game`, so a policy cannot look ahead by simulating.

**Interface depth.** The public surface is `run_campaign(&Campaign) -> Report`, `play_game`/`replay(spec, limits)`, `Policy`, and the data types of the result. Hidden behind it are the thread scheduler, the seed derivation, the step loop, the guard, the panic capture, the invariant suite, the clustering and the merge algebra. A caller of `run_campaign` never learns any of that. A policy author learns `View`, `Command` and `PolicyRng`, and nothing about the harness. Principles applied: `boundary-discipline` (the sim parses nothing from the world, and `View` is the only door), `encode-lessons-in-structure` (a stateless policy, an unforgeable `View`, a macro-generated violation list), `separate-before-serializing-shared-state` (per-worker tallies merged at the read boundary).

## Synthesis decision

*To be filled in by arena.* Candidate 2's distinctive commitments, for the comparison:
- the `Command`/`apply` move into `game.rs`, so one dispatch serves the UI and the harness;
- one `QuadRng` shared with the window, so a sim seed is a window seed;
- a pre-enumerated `legal()` in the `View`, so a policy cannot produce illegal commands by accident and enumerator-versus-executor disagreements are found for free;
- mergeable integer tallies;
- failure clustering by signature;
- a fault-injection seam;
- invariants as a top-level module.

## Prototype evidence

One run in the scratch copy over game seeds 0..1000, release build, 12 cores. Treat as a smoke reading, not a finding.

| Measure | Result |
|---|---|
| Win rate, `random` | 62.4% (95% CI 59.4-65.3), median 15 rounds |
| Win rate, `greedy` | 98.9% (98.0-99.4), median 3 rounds, 11 stalls |
| Win rate, `idle` | 0 wins, 96.5% Defeat, 35 Stalls (no damage for 25 rounds: drones that never reach an idle explorer; not investigated) |
| Speed, 3000 games (1000 seeds x 3 policies) | 8.0 s on 1 thread (~2.7 ms/game, ~1.8 ms of it `map::generate`), 1.3 s on 12 cores |
| First `greedy` draft | Flip-flopped between dice. The harness flagged it as `ActivationOverrun` on most seeds. This is the kind of mistake it is for. |

The `greedy` win rate means the game is easy for a competent explorer. That is the first difficulty finding.

## Tradeoffs accepted

- We accept a wider `lib.rs` (every module `pub`, `render` included) in exchange for a three-line sim binary, untouched `crate::` imports and tests that run once. `#[path]` includes would compile every module twice.
- We accept moving `Command` out of `hud.rs` and a `Result` from `select_die` (about 20 touched lines in tests and the window) in exchange for one dispatch path and visible rejections, instead of a second dispatch in the harness.
- We accept an independent oracle in `check_step` (damage 1 to 2, drone damage 1, move range from `stats`) in exchange for catching real rule regressions. A deliberate rule change makes it fail loudly, which is the intended signal.
- We accept stateless policies in exchange for guaranteed determinism and thread independence. A policy needing memory derives it from the `View` or its own rng draws, and a lookahead policy would need `Game: Clone`, which is deliberately not added.
- We accept regenerating the map once per policy (about 1.8 ms each) in exchange for no cache or `Board: Clone` plumbing. Threads cover it.
- We accept hand-written JSON and argument parsing in exchange for zero new dependencies and no `Cargo.lock` churn.
- We accept `Stall` and `RoundCap` not failing `cargo test`, only the CLI under `--strict`. They are balance signals, and gating CI on them would turn tuning into red builds.
- We accept a debug-build smoke test of 100 games rather than 500. Map generation is about 20 ms per game unoptimised, and `cargo test` grows by about 5 s.

## Alternatives considered

- **`#[path]` includes or a workspace of crates, instead of a lib split.**
  - `#[path = "../game.rs"] mod game;` in the sim bin recompiles and re-tests the rules twice and keeps two copies of the module tree, so a module added to one is missed by the other.
  - A workspace (`core` plus `window` plus `sim`) is the cleaner end state but rewrites every import and the repo layout, which is too large for this PR. The `lib.rs` split is its first step.
- **Harness-owned dispatch and a policy that returns macro-actions (`Play { die, action }`), instead of `Command` plus `legal()`.**
  - It would hide select-then-act from policies, but it creates a second vocabulary and a second dispatch beside the UI's. Two ways to do one task, and the enumerator would have to reimplement the move and attack rules.
- **Stateful policy (`&mut self`, a fresh instance per game).**
  - It is easier to write memoryful AI, but determinism then depends on the factory and the policy's hygiene. Rejected: nothing planned needs memory.
- **Check invariants only at game end, or add `debug_assert!`s inside `game.rs`.**
  - End-of-game misses transient violations and gives no step of origin. In-game asserts panic the window and cannot be classified per kind.
- **A flat global tally behind a `Mutex`, or `rayon`.**
  - It would serialize the hot loop (a mutex) or add a dependency. Per-worker tallies with a merge algebra are no more code and are deterministic by construction.

## Open questions and risks

- Is `Stall` (25 quiet rounds) a bug or a balance signal for you? I treated it as a signal. The 25-round default is a guess: the idle prototype stalled where drones never reached explorers, which looks like the straight-line-targeting versus walk-pathing quirk in the grounding.
- Do you want `Command` and the `select_die` signature change in this PR? The alternative is a harness-private dispatch that duplicates `apply`.
- Should release builds enable `overflow-checks` for the sim (a profile change that also affects the window), so arithmetic bugs become `Panic` instead of wrapping?
- `greedy` wins about 99%. Is the target difficulty something we should tune toward now, or only report?
- Should `Game::new` be split so a map can be cached per seed across policies (needs `Board: Clone` and an rng-state snapshot)? Only worth it if the policy count grows.
- Should the window gain a `--script trace.txt` mode to replay a trace's commands visually? The commands are already sufficient.

## Next implementation step

Land `lib.rs`, the `game.rs`/`hud.rs`/`main.rs`/`rng.rs` edits and `invariants.rs` as one behaviour-preserving commit (all existing tests green, `cargo run` still opens the window), then fill in `Report::to_text` and `parse_args` so `cargo run --release --bin sim -- --games 1000` prints its first real report.
