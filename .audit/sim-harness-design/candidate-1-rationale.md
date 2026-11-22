# Candidate 1: playtest harness

## Problem

The user wants to run thousands of headless games with an AI in the explorer's seat. The goal is to measure difficulty and to surface bugs that only appear in volume. Five things in the current code make the shape non-obvious.

- The crate is binary-only. `main.rs` owns every `mod` line, and `#[macroquad::main]` opens a window before any of our code runs.
- The only production RNG is `MacroRng`. It wraps quad_rand's process-global state, so it can't give each of thousands of games running on several threads its own stream.
- `move_targets()` returns a std `HashSet`, which iterates in a different random order in every process (and for every instance). A policy that iterates it breaks run-to-run reproducibility.
- Nothing bounds a game. There is no round cap, and nothing forces `end_activation`.
- The game has many unchecked invariants (`phase` is `pub`, `selected()` indexes unchecked, hp can go below zero), and `Command::apply` drops every error.

Two constraints must hold. The window game must build and behave the same. A sim seed must relate cleanly to `HEX_CRAWLER_SEED`.

Measured on a throwaway prototype, single thread, this machine (12 cores). `Game::new` costs 1.8 ms in release, almost all of it map generation. A full game with a naive greedy explorer costs 2.2 ms in release and about 23 ms in debug. That greedy won 987 of 1000 games, and 13 games ran past round 200. So 1000 games take about 2.2 s on one thread, and 10000 games across 3 policies need threads to land in a few seconds.

## Usage (caller's view)

```
$ cargo run --release --bin sim -- --games 10000
hex-crawler sim  seeds 0..10000  policies random,greedy,idle  max-rounds 200  stall-rounds 30

policy greedy  10000 games
  victory           9871   98.7%
  defeat              63    0.6%
  round cap            0    0.0%
  stalled             66    0.7%
  panic                0    0.0%
  invariant            0    0.0%
  illegal command      0    0.0%
  win rate          99.4%  95% CI [99.2%, 99.5%]  over 9934 decided games
  rounds            min 3  p10 5  p50 8  p90 14  max 61  mean 9.1      (decided games)
  explorer hp       at victory: p10 6  p50 11  p90 14  of 16   survivors 1:1% 2:4% 3:21% 4:74%
  findings
    stalled  seed 112   no hp lost for 30 rounds (round 47)
             cargo run --release --bin sim -- --replay 112 --policy greedy
    ... 65 more stalled (all seeds: --csv)

policy random  10000 games
  ...
  findings
    panic  called `Option::unwrap()` on a `None` value  at src/game.rs:305:41  (2 games)
      seed 4411  cargo run --release --bin sim -- --replay 4411 --policy random
      seed 8120  cargo run --release --bin sim -- --replay 8120 --policy random
```

The numbers are illustrative. Timing goes to stderr only (`30000 games in 2.4s on 12 threads`). The exit status is 0 when clean, 1 when any panic, invariant violation or illegal command occurred, and 2 for bad arguments. `--csv PATH` writes one row per game: policy, seed, class, rounds, steps, explorers_left, explorer_hp, fingerprint, detail.

`--replay 112 --policy greedy` prints a header with the matching `HEX_CRAWLER_SEED=112` window command. It then prints one line per step, each followed by the log lines that step produced, and ends with the outcome and the game's fingerprint.

Call sites:

```rust
// cargo test: 500 seeds under every shipped policy
let report = sim::run(&Batch::new(0..500));
assert!(!report.has_failures(), "{report}");

// a new policy: one struct, one entry in the one registry
pub struct Coward;
impl Policy for Coward {
    fn name(&self) -> &'static str { "coward" }
    fn decide(&self, turn: &Turn, _: &mut Pcg) -> Decision { /* reads turn.legal */ }
}
pub const POLICIES: &[&dyn Policy] = &[&Random, &Greedy, &Idle, &Coward];

// any test auditing a state it built
sim::invariant::check(&Game::with_units(board, units, &mut Zero)).unwrap();
```

## Shape

**Module map.** `src/lib.rs` holds every windowless module: `game`, `hex`, `map`, `rng`, `hud`, `view` and the new `sim`. The `hex-crawler` binary keeps `main.rs` and `render.rs`, the only code that needs a window. Because `main.rs` writes `use hex_crawler::{game, hex, hud, rng, view};` at its root, every `crate::game` path inside `render.rs` still resolves, so `render.rs` changes only its `HashSet` import. `hud` and `view` move into the lib because their tests depend on `#[cfg(test)]` items in `rng` and `hex`, which a bin's tests can't see across a crate boundary. `Cargo.toml` gains `default-run = "hex-crawler"` so plain `cargo run` still opens the window. No new dependencies.

`sim/` has four files. `mod.rs` owns the runner, the taxonomy and the public entry points. `policy.rs` owns the explorer's seat. `invariant.rs` owns what must hold. `report.rs` turns results into text. Tracing any flow (CLI to runner to policy or audit) touches at most three files.

**Rng and seeds.** `rng::Pcg` is a 25-line PCG32 with quad_rand's seeding and range mapping. The prototype verified that it matches `macroquad::rand::RandGenerator` draw for draw and builds the same `Game::new` for 5 seeds, and a unit test pins that. The window replaces `srand` plus `MacroRng` with `Pcg::seeded(seed)`. That deletes the global-state generator and leaves the window's behavior byte-for-byte the same. `Seed(s).game_rng()` is `Pcg::seeded(s)`, so sim seed s is the map and opening roll that `HEX_CRAWLER_SEED=s` shows. `Seed::policy_rng()` is a second stream derived from the same number. A policy that rolls its own dice therefore can't shift the game's dice, and every policy faces the same map and first roll for a given seed.

**Step.** A step is one explorer `Decision` (a move, an attack, or end) or one drone's whole activation (`update(f32::INFINITY)`). `Decision` is game-level. Die selection is UI state, so it isn't a step. The runner's private `apply` is the one translation from a decision to `select_die` + `try_move` / `try_attack` / `end_activation`, the same public mutators the window uses. The audit runs before the first step and after every step.

**Policy interface.** `trait Policy: Sync { fn name(&self); fn decide(&self, &Turn, &mut Pcg) -> Decision }`. `Turn` exists only during an explorer activation, so `unit` and `dice` aren't `Option`s. Its `legal: Vec<Decision>` is sorted, with `End` always last, so a policy never needs a hash-ordered collection. Each guarantee comes from the type system or the runner, not from convention.

- **No mutation.** `Turn` holds `&Game`.
- **No peeking at future dice.** The game's `Pcg` is owned by the runner and never lent.
- **No skipping validation.** The runner applies and judges every decision.
- **No cross-game state.** With `&self` plus `Sync`, one instance serves every thread. `Cell` and `RefCell` don't compile in a `Sync` policy.
- **Determinism.** A policy's decision is a pure function of (seed, policy, game history).

**Failure taxonomy.** `Outcome` has seven variants: `Victory`, `Defeat`, `RoundCap`, `Stalled`, `Panic { message, location }`, `Invariant(Violation)` and `Illegal { decision, error }`. `Class` is the fieldless key used for report rows and `is_failure`. Legality is judged twice and compared: once by the harness's `legal` list (built from the game's own per-die queries) and once by the game's mutators. When both reject a decision, it's `Illegal`, a policy bug. When they disagree, it's `Violation::AdvertisedRejected` or `UnadvertisedAccepted`, a game bug where the queries and the mutators diverge. `Violation` has 14 variants, each carrying its evidence. `invariant::check(&Game)` reads only the public API and holds the single-state rules. `Watch` adds the step-to-step rules: total hp never rises, every step advances `(terminal, round, index, spent dice)`, and selection is empty between steps.

**Bounds.** Termination needs no step cap. An activation allows at most `DICE_PER_ACTIVATION` legal spends before `End` is the only legal move, and an illegal decision ends the game. So every round is finite, and `max_rounds` (default 200) bounds the game. Stall detection uses total hp across both sides. No rule heals, so total hp only falls, and a flat total means nobody hit anybody. `stall_rounds` (default 30) flat rounds gives `Stalled`, kept distinct from `RoundCap` (a slow game that is still making progress).

**Panics.** `catch_unwind` wraps setup too, so a map-generator panic is caught. A progress tracker outside the closure keeps rounds, steps and hp as of the last completed step. The `sim` binary installs a quiet hook that records `file:line:col` in a thread-local. The library never touches the global hook, because `cargo test` shares one process across tests.

**Parallelism.** `std::thread::scope` workers pull job indices from one `AtomicUsize` and keep results in their own `Vec`. The merge sorts by job index at the read boundary (per separate-before-serializing-shared-state). The only shared write is the counter, and it decides who computes a job, never what the job computes.

**Report.** `Report` stores the raw `GameResult`s in seed order and derives every statistic in `Display`. Every class row is printed, even at zero, with fixed precision. Win rate is victories over decided games, with a Wilson 95% interval. Rounds are nearest-rank percentiles. Bug-class findings list every game, grouped by distinct detail in `BTreeMap` order, each with its seed and its `replay_command`. The CLI parser is tested to round-trip `replay_command`, so the two can't drift. Each result carries an FNV-1a `fingerprint` of its step sequence. It shows up in the CSV and in replay, so a fingerprint change for a fixed seed across commits flags a behavior change.

**game.rs changes**, all behavior-preserving:

1. `move_targets` and `Board::reachable` return `BTreeSet`. This fixes the HashSet trap at its source instead of asking every policy to sort (per fix-root-causes).
2. New `move_targets_with(die)` and `attack_targets_with(die)`. The selected-die queries become one-liners over them, so the rules stay in game.rs.
3. `DICE_PER_ACTIVATION` becomes `pub`.
4. `ActionError` derives `Clone, Copy`.

`selected()` switches to `dice.get(i)`, so a corrupt index reads as "no die" and the audit reports it instead of crashing.

**Interface depth.** The public surface is `run`, `replay`, `replay_command`, `record_panics`, `Batch`, `Limits`, `Seed`, the `Policy` trait with `Turn` and `Decision`, `Outcome` / `Class` / `Violation`, and `Report`. Behind it sit the threading, the panic capture, the two-stream determinism, the legality cross-check, the audit, stall detection and the statistics. A caller states what to play, never how it gets played (per boundary-discipline: the CLI parses flags into `Batch`, and everything inside trusts the types). `Step`, `Event`, `apply`, `play_with` and `Watch` are private, so an agent can't build a second runner from them.

## Synthesis decision

Left for arena.

## Tradeoffs accepted

- We accept `hud` and `view` moving into the lib, and the lib depending on macroquad for `math` and camera types. In exchange, every test keeps compiling unchanged and no file moves. A macroquad-free rules crate would mean splitting a workspace.
- We accept changing `reachable` and `move_targets` to `BTreeSet` (slightly slower lookups on sets of about 37 hexes). In exchange, no public game query can leak hash order, for policies, the window, or future callers.
- We accept a game-level `Decision` that differs from `hud::Command`. In exchange, a step means something in the game, and policies never juggle selection across calls. The UI path stays click-level because clicks are click-level.
- We accept that the invariant checker uses only the public API, so it can't see private state. In exchange, it audits the contract, and rewriting game internals never breaks it (per test-behavior-not-implementation).
- We accept an `Idle` policy that looks trivial. It measures the drones alone and exercises their pathing in volume for five lines of code.
- We accept that a stack overflow or abort inside one game kills the whole batch without a report. `catch_unwind` can't catch either one. The known trigger (`with_units` with no units) can't come from `Game::new`.
- We accept a debug-mode 500-seed test costing about 3 s on 12 cores (about 23 ms per game, measured), in exchange for it running under plain `cargo test`.

## Alternatives considered

- **Sim as a subcommand of the one binary**, using a hand-written `fn main` that skips the macroquad window when given `sim`. It needs no lib split. It lost because `cargo test` couldn't reach the runner from an integration test, the window binary would own CLI parsing for two programs, and the DoD names `--bin sim`.
- **`#[path = "../game.rs"] mod game;` inside `src/bin/sim.rs`.** This compiles the modules twice with different `cfg(test)` views and brings dead-code warnings under clippy. Two copies of one module is the "two ways to do one task" red flag.
- **The policy picks an index into `legal`.** This makes illegal decisions unrepresentable, but it also removes the cross-check that catches the game's queries and mutators disagreeing, and the DoD wants illegal commands caught as their own class. Returning a `Decision` keeps policies just as simple (`*rng.choose(&turn.legal)`) and leaves the harness as the judge.
- **A harness-side rules oracle** (the harness computes reachability itself instead of calling `move_targets_with`). That would be a truly independent check, but it hand-syncs the movement rules in two files. The first rule change (cover is drawn but unread today) would flood the report with false violations.
- **Per-game policy instances with `&mut self`.** These allow memory across a game, but construction becomes a factory, and determinism then depends on every policy resetting correctly. Stateless `&self` makes cross-game state impossible to compile.

## Open questions and risks

- Should the window's R restart reseed with `seed + 1` and print it, so that every game in a session can be replayed by the sim? Today the second game in a session can't be reproduced from the seed alone. This design keeps that behavior unchanged.
- Is 200 rounds and 30 flat rounds the right default? The prototype greedy pushed 1.3% of games past 200 rounds. Whether those are stalls or slow wins is the first thing the harness should answer.
- If one bug fires in thousands of games, "every failure listed" floods stdout. Should bug classes cap at N lines per distinct detail, with the CSV holding the rest?
- Should `clippy.toml` disallow `HashSet`/`HashMap` outside `hex.rs` internals, so the determinism rule is enforced at build time and not only by the thread-count and two-process tests?
- Should `Lcg` in `rng::doubles` be deleted now that `Pcg` covers seeded test games?
- The prototype greedy's 98.7% win rate suggests the current game is easy for a simple heuristic. Is that a design concern for the user, or is the user expecting the drones to be tuned later?

## Next implementation step

Land the lib split, the `Pcg` swap in `main.rs`, and the `BTreeSet` changes as their own commit, with the `pcg_replays_macroquads_generator` test proving the window is unchanged. Then fill in `play_with` against `every_class_is_reachable_and_gets_its_own_row`.
