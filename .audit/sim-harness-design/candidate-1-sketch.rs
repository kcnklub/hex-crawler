// Candidate 1: playtest harness for hex-crawler.
//
// Shape in one breath: the windowless modules become a library; a second binary `sim` plays
// seeds x policies on worker threads through ONE pure runner (`sim::play`) that owns the game,
// the game's Pcg stream and a separate policy stream, asks a stateless `&self` policy for one
// game-meaningful `Decision` per step, audits the game after every step, and returns a
// `GameResult` whose `Outcome` is the failure taxonomy. `Report` keeps the raw results in seed
// order and derives every statistic in `Display`, so thread scheduling cannot reach the output.
//
// ======================================================================================
// USAGE FIRST (the spec the types below are derived from)
// ======================================================================================
//
// $ cargo run --release --bin sim -- --games 10000
// hex-crawler sim  seeds 0..10000  policies random,greedy,idle  max-rounds 200  stall-rounds 30
//
// policy greedy  10000 games
//   victory           9871   98.7%
//   defeat              63    0.6%
//   round cap            0    0.0%
//   stalled             66    0.7%
//   panic                0    0.0%
//   invariant            0    0.0%
//   illegal command      0    0.0%
//   win rate          99.4%  95% CI [99.2%, 99.5%]  over 9934 decided games
//   rounds            min 3  p10 5  p50 8  p90 14  max 61  mean 9.1      (decided games)
//   explorer hp       at victory: p10 6  p50 11  p90 14  of 16   survivors 1:1% 2:4% 3:21% 4:74%
//   findings
//     stalled  seed 112   no hp lost for 30 rounds (round 47)
//              cargo run --release --bin sim -- --replay 112 --policy greedy
//     ... 65 more stalled (all seeds: --csv)
//
// policy random  10000 games
//   ...
//   findings
//     panic  called `Option::unwrap()` on a `None` value  at src/game.rs:305:41  (2 games)
//       seed 4411  cargo run --release --bin sim -- --replay 4411 --policy random
//       seed 8120  cargo run --release --bin sim -- --replay 8120 --policy random
//
// Bug classes (panic, invariant, illegal) list EVERY game, grouped under each distinct detail.
// Unfinished classes (round cap, stalled) list the first 3 seeds and a count; --csv has all.
// (numbers above are illustrative; a throwaway greedy prototype measured 98.7% wins and 1.3%
//  of games past round 200 over 1000 seeds)
//
// stderr only (never in the report, so the report stays byte-identical):
//   30000 games in 2.4s on 12 threads
//
// Exit status: 0 clean, 1 if any panic / invariant / illegal command, 2 on bad arguments.
//
// $ cargo run --release --bin sim -- --replay 112 --policy greedy
// replay seed 112  policy greedy  max-rounds 200  stall-rounds 30
// window: HEX_CRAWLER_SEED=112 cargo run --release   (same map and opening roll)
// map 342 hexes  explorers 1@(3,-2) 2@(4,-2) ...  drones 5@(-9,4) ...
// -- Round 1 --
//   #1  Explorer 3 rolls 2 5 6 1
//   #2  Explorer 3  move die 0 -> (5,-3)
//   #3  Explorer 3  end
//   #4  Spindle Drone 6  [Spindle Drone 6 advances]
//   ...
// outcome stalled: no hp lost for 30 rounds (round 47)  fingerprint 9c1f03a2d4e8b711
//
// $ cargo run --release --bin sim -- --games 2000 --policy greedy --csv /tmp/greedy.csv
//   (one row per game: policy,seed,class,rounds,steps,explorers_left,explorer_hp,fingerprint,detail)
//
// In-code call site 1: the cargo test that plays 500 seeds (src/sim/mod.rs tests)
//
//     #[test]
//     fn five_hundred_seeds_play_clean_under_every_policy() {
//         let report = sim::run(&Batch::new(0..500));
//         assert!(!report.has_failures(), "{report}");
//     }
//
// In-code call site 2: adding a policy (src/sim/policy.rs)
//
//     pub struct Coward;
//     impl Policy for Coward {
//         fn name(&self) -> &'static str { "coward" }
//         fn decide(&self, turn: &Turn, _: &mut Pcg) -> Decision {
//             // run from the nearest drone with the first legal move that increases distance
//             ...
//         }
//     }
//     pub const POLICIES: &[&dyn Policy] = &[&Random, &Greedy, &Idle, &Coward]; // one list
//
//     #[test]
//     fn coward_never_closes_distance() {
//         let game = scenario(...);                       // Game::with_units on a corridor
//         let turn = Turn::new(&game).unwrap();
//         let d = Coward.decide(&turn, &mut Pcg::seeded(0));
//         assert!(turn.legal.contains(&d));
//     }
//
// In-code call site 3: any other test auditing a state it built
//
//     let game = Game::with_units(board, units, &mut Zero);
//     sim::invariant::check(&game).unwrap();
//
// ======================================================================================

// file: Cargo.toml
// [package]
// name = "hex-crawler"
// version = "0.1.0"
// edition = "2024"
// default-run = "hex-crawler"   // NEW: two bins now; plain `cargo run` must still open the window
//
// [dependencies]
// macroquad = "0.4"             // unchanged; no new dependencies (no rayon, clap, serde)
//
// Targets are auto-discovered: lib `hex_crawler` (src/lib.rs), bin `hex-crawler` (src/main.rs),
// bin `sim` (src/bin/sim.rs), integration test tests/sim_cli.rs.

// file: src/lib.rs
//! Everything that runs without a window. The window binary adds `render` and the event loop.
pub mod game;
pub mod hex;
pub mod hud;
pub mod map;
pub mod rng;
pub mod sim;
pub mod view;

// file: src/main.rs  (diff only)
//
// - mod game; mod hex; mod hud; mod map; mod render; mod rng; mod view;
// + use hex_crawler::{game, hex, hud, rng, view};   // `crate::game` etc. keep resolving inside
// + mod render;                                      // render.rs, so render.rs needs no import edits
//
// - struct MacroRng; impl Rng for MacroRng { ... gen_range(0, n) }
// - macroquad::rand::srand(seed);
// - let mut rng = MacroRng;
// + let mut rng = rng::Pcg::seeded(seed);
//
// Everything else in main.rs is unchanged. `Pcg` reproduces quad_rand's stream bit for bit
// (verified on a throwaway prototype: same `below` values over 5 seeds x 7 ranges x 200 draws,
// and identical `Game::new` units and log), so a given HEX_CRAWLER_SEED shows the same map.
// The R restart still continues the stream, as today.

// file: src/render.rs  (diff only)
// - use std::collections::HashSet;
// + use std::collections::BTreeSet;
//   pub fn draw_world(game: &Game, spheres: &SphereMesh, moves: &BTreeSet<Hex>, ...)

// file: src/hex.rs  (diff only)
//
// Root-cause fix for the determinism trap: no public query returns a hash-ordered collection.
// `walk_distances` stays a HashMap internally because nothing iterates it in an order-sensitive way
// (deployment folds with `min`; step_toward already sorts).
//
//     /// Hexes reachable from `from` in at most `max_steps` steps, not counting `from` itself.
//     pub fn reachable(&self, from: Hex, max_steps: u32, blocked: &HashSet<Hex>) -> BTreeSet<Hex>
//
// step_toward: drop the now-redundant `candidates.sort()`; iterate the BTreeSet directly.

// file: src/game.rs  (diff only; four changes, no behavior change)
//
// 1. `move_targets` returns BTreeSet (follows hex.rs).
// 2. Per-die queries, so the harness can enumerate legal decisions without mutating selection.
//    The selected-die queries become one-liners over them (single source for the rules).
//
//     /// Hexes the active explorer could move to by spending die `die`. Empty outside an explorer
//     /// activation, or when that die is missing or spent.
//     pub fn move_targets_with(&self, die: usize) -> BTreeSet<Hex> { todo!() }
//
//     /// Drones the active explorer could attack by spending die `die`, in unit order.
//     pub fn attack_targets_with(&self, die: usize) -> Vec<UnitId> { todo!() }
//
//     pub fn move_targets(&self) -> BTreeSet<Hex> {
//         self.selected_index().map(|i| self.move_targets_with(i)).unwrap_or_default()
//     }
//     pub fn attack_targets(&self) -> Vec<UnitId> {
//         self.selected_index().map(|i| self.attack_targets_with(i)).unwrap_or_default()
//     }
//     // `selected()` keeps feeding check_selected/try_attack; it reads `dice.get(i)` instead of
//     // `dice[i]`, so a corrupt `selected_die` reads as "no die" instead of panicking. The audit
//     // still reports it as `Violation::BadSelection`.
//
// 3. `pub const DICE_PER_ACTIVATION` (was private) so the audit states the dice-count rule
//    against the game's own constant instead of a copied 4.
// 4. `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ActionError` (adds Clone, Copy) so it
//    can live inside `Outcome::Illegal`.
//
// Not changed: Game::new, with_units, update, end_activation, try_move, try_attack, select_die,
// the log, every rule. The harness drives the same public mutators the window does.

// file: src/rng.rs  (addition)

/// PCG32 with quad_rand's seeding and range mapping, owned per game. This is the only production
/// generator: the window seeds it from HEX_CRAWLER_SEED and the sim seeds it from the game's seed,
/// so a sim seed and a window seed are the same number for the same map.
#[derive(Clone, Debug)]
pub struct Pcg {
    state: u64,
}

impl Pcg {
    const MUL: u64 = 6364136223846793005;
    const INC: u64 = 1442695040888963407;

    /// Same state as `quad_rand::RandGenerator::srand(seed)`.
    pub fn seeded(seed: u64) -> Pcg {
        let mut p = Pcg { state: 0 };
        p.next_u32();
        p.state = p.state.wrapping_add(seed);
        p.next_u32();
        p
    }

    fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(Self::MUL).wrapping_add(Self::INC);
        let x = (((old >> 18) ^ old) >> 27) as u32;
        x.rotate_right((old >> 59) as u32)
    }
}

impl Rng for Pcg {
    /// quad_rand's `gen_range(0, n)` for u32: scale through f64 and truncate.
    fn below(&mut self, n: u32) -> u32 {
        (self.next_u32() as f64 / (u32::MAX as f64 + 1.0) * n as f64) as u32
    }
}

// #[cfg(test)]
// fn pcg_replays_macroquads_generator() {
//     for seed in [0, 1, 42, 1234567, u64::MAX] {
//         let reference = macroquad::rand::RandGenerator::new();
//         reference.srand(seed);
//         let mut ours = Pcg::seeded(seed);
//         for n in [1, 2, 6, 7, 37, 1000, u32::MAX] { for _ in 0..200 {
//             assert_eq!(ours.below(n), reference.gen_range(0, n), "seed {seed} n {n}");
//         }}
//     }
// }
// `doubles` (Zero, Script, Lcg) stay #[cfg(test)]; Lcg can now be deleted in favor of Pcg.

// file: src/sim/mod.rs
//! Headless playtesting: play many seeded games with a policy in the explorer's seat, audit
//! every step, and report outcomes. The runner is the only code that mutates a `Game` here.

pub mod invariant;
pub mod policy;
mod report;

use std::num::NonZeroUsize;
use std::ops::Range;

use crate::game::{ActionError, Game, Phase, UnitId};
use crate::rng::{Pcg, Rng};

pub use invariant::Violation;
pub use policy::{Decision, POLICIES, Policy, Turn};
pub use report::{PolicyRun, Proportion, Report};

/// A game's identity. `Seed(s)` plays exactly the map and opening the window shows with
/// HEX_CRAWLER_SEED=s. The policy draws from a second stream derived from the same number, so a
/// policy that rolls its own dice cannot shift the game's dice (and policies compared on one seed
/// face the same map and first roll).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seed(pub u64);

impl Seed {
    pub fn game_rng(self) -> Pcg {
        Pcg::seeded(self.0)
    }

    pub fn policy_rng(self) -> Pcg {
        // TODO: splitmix64(self.0 ^ 0x9E37_79B9_7F4A_7C15) -> Pcg::seeded. Any fixed bijection works;
        // it only has to differ from the identity so the two streams are not the same stream.
        todo!()
    }
}

/// When a game that has not ended stops being played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `RoundCap` once round `max_rounds + 1` would begin.
    pub max_rounds: u32,
    /// `Stalled` once total hp on the board (both sides) is unchanged for this many rounds.
    /// There is no healing, so total hp is a monotone progress measure: flat means nobody hit.
    pub stall_rounds: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { max_rounds: 200, stall_rounds: 30 }
    }
}

/// What a batch plays. Every policy plays every seed. `threads` changes wall time only.
pub struct Batch<'a> {
    pub seeds: Range<u64>,
    pub policies: &'a [&'a dyn Policy],
    pub limits: Limits,
    pub threads: NonZeroUsize,
}

impl Batch<'static> {
    /// All shipped policies, default limits, one thread per core.
    pub fn new(seeds: Range<u64>) -> Batch<'static> {
        // TODO: threads = std::thread::available_parallelism().unwrap_or(1)
        todo!()
    }
}

/// How one game ended. `class()` is the report row. The first two are the game's own endings;
/// the next two are the harness giving up; the last three are bugs and carry their evidence.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Victory,
    Defeat,
    RoundCap,
    Stalled,
    /// `location` is present when the CLI installed `record_panics` (file:line:col).
    Panic { message: String, location: Option<String> },
    Invariant(Violation),
    /// The game rejected the policy's decision and the harness's legal list agreed it was
    /// illegal: a policy bug. (Disagreement is a game bug and lands in `Invariant`.)
    Illegal { decision: Decision, error: ActionError },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Victory,
    Defeat,
    RoundCap,
    Stalled,
    Panic,
    Invariant,
    Illegal,
}

impl Class {
    /// Report row order. A test asserts `ALL` covers every variant via `Outcome` samples.
    pub const ALL: [Class; 7] = [
        Class::Victory, Class::Defeat, Class::RoundCap, Class::Stalled,
        Class::Panic, Class::Invariant, Class::Illegal,
    ];

    pub fn label(self) -> &'static str { todo!() } // "victory", ..., "illegal command"

    /// Bugs: fail the CLI's exit status and the 500-seed test.
    pub fn is_failure(self) -> bool {
        matches!(self, Class::Panic | Class::Invariant | Class::Illegal)
    }
}

impl Outcome {
    pub fn class(&self) -> Class { todo!() }
}

/// One played game. Fields after `outcome` are as of the last completed step, so a panic still
/// reports how far the game got.
#[derive(Clone, Debug, PartialEq)]
pub struct GameResult {
    pub seed: Seed,
    pub outcome: Outcome,
    pub rounds: u32,
    pub steps: u32,
    pub explorers_left: u8,
    pub explorer_hp: i32,
    /// FNV-1a over every step taken. Equal fingerprints mean the same game was played; a changed
    /// fingerprint for an unchanged seed and policy across commits means behavior changed.
    pub fingerprint: u64,
}

/// One unit of play: an explorer decision or a drone's whole activation. Invariants are checked
/// after each one, and the trace prints one line per step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Explorer { unit: UnitId, decision: Decision },
    Drone { unit: UnitId },
}

/// What the replay trace sees. Volume runs pass a no-op sink, which monomorphizes away.
enum Event<'a> {
    Start(&'a Game),
    Step { n: u32, step: Step, game: &'a Game, log: &'a [String] },
}

/// Plays every (policy, seed) pair. Output depends only on `seeds`, `policies` and `limits`.
pub fn run(batch: &Batch) -> Report {
    // TODO:
    // let jobs = policies.len() * seeds.len(); let next = AtomicUsize::new(0);
    // let locals: Vec<Vec<(usize, GameResult)>> = thread::scope(|s| {
    //     (0..threads).map(|_| s.spawn(|| {
    //         let mut mine = Vec::new();
    //         loop {
    //             let j = next.fetch_add(1, Relaxed); if j >= jobs { break }
    //             let (p, i) = (j / seeds.len(), j % seeds.len());
    //             mine.push((j, play(Seed(seeds.start + i as u64), policies[p], limits, &mut |_| {})));
    //         }
    //         mine
    //     })).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).collect()
    // });
    // Merge at the read boundary: concat, sort by j, split into one PolicyRun per policy.
    // Workers share nothing but the job counter; every Game, Pcg and result is per-job state.
    // A worker's join() can only fail on a panic outside catch_unwind, i.e. a harness bug: unwrap.
    todo!()
}

/// Replays one game, writing its full trace to `out`, and returns the same `GameResult` the
/// batch produced for that seed and policy. On a panic the trace is already written up to the
/// last completed step, because events stream as they happen.
pub fn replay(seed: Seed, policy: &dyn Policy, limits: Limits, out: &mut dyn std::io::Write) -> GameResult {
    // TODO: header (seed, policy, limits, the HEX_CRAWLER_SEED window line), then
    // play(seed, policy, limits, &mut |e| match e {
    //     Event::Start(g) => map size + unit placements + g.log (round 1 header and opening roll),
    //     Event::Step { n, step, log, .. } => "  #{n}  {actor}  {decision}" then each new log line,
    // }); then "outcome {class}: {detail}  fingerprint {:016x}". Write errors are ignored (stdout
    // closed by `| head` must not change the result).
    todo!()
}

/// The exact command line that replays one game. The CLI's parser is tested to round-trip it, so
/// a printed replay command can never drift from what the parser accepts. Limits are included
/// only when they differ from `Limits::default()`.
pub fn replay_command(seed: Seed, policy: &str, limits: Limits) -> String {
    todo!()
}

/// Installs a process-wide panic hook that prints nothing and records the panic location for the
/// runner. Only the `sim` binary calls this: a library must not swap a global hook under
/// `cargo test`, whose tests share the process.
pub fn record_panics() {
    // TODO: thread_local! { static LAST: Cell<Option<String>> } ; set_hook(|info| LAST.set(
    // info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())))).
    // `play` takes LAST right after catch_unwind on the same thread, so threads never mix.
    todo!()
}

fn play(seed: Seed, policy: &dyn Policy, limits: Limits, trace: &mut impl FnMut(Event)) -> GameResult {
    play_with(seed, seed.game_rng(), Game::new, policy, limits, trace)
}

/// The runner. `setup` builds the game from the game stream (map generation included, so a
/// generator panic is caught too); tests pass `Game::with_units` scenarios and scripted rngs.
fn play_with<R: Rng>(
    seed: Seed,
    mut rng: R,
    setup: impl FnOnce(&mut R) -> Game,
    policy: &dyn Policy,
    limits: Limits,
    trace: &mut impl FnMut(Event),
) -> GameResult {
    // TODO:
    // let mut seen = Progress::default();   // rounds, steps, explorers_left, explorer_hp, fnv
    // let mut policy_rng = seed.policy_rng();
    // let caught = catch_unwind(AssertUnwindSafe(|| -> Outcome {
    //     let mut game = setup(&mut rng);
    //     let mut watch = match invariant::Watch::start(&game) { Ok(w) => w, Err(v) => return Outcome::Invariant(v) };
    //     trace(Event::Start(&game)); seen.observe(&game, None);
    //     let mut quiet = Quiet::new(&game);            // total hp at last change, round of change
    //     loop {
    //         let log_from = game.log.len();
    //         let step = match &game.phase {
    //             Phase::Victory => return Outcome::Victory,
    //             Phase::Defeat => return Outcome::Defeat,
    //             Phase::EnemyActivation { unit, .. } => {
    //                 let unit = *unit;
    //                 game.update(f32::INFINITY, &mut rng);   // one drone acts, phase advances
    //                 Step::Drone { unit }
    //             }
    //             Phase::ExplorerActivation { .. } => {
    //                 let turn = Turn::new(&game).expect("explorer phase");
    //                 let decision = policy.decide(&turn, &mut policy_rng);
    //                 let advertised = turn.legal.binary_search(&decision).is_ok();
    //                 let unit = turn.unit.id;
    //                 drop(turn);
    //                 let applied = apply(&mut game, decision, &mut rng);
    //                 match (advertised, applied) {
    //                     (_, Ok(())) if !advertised => return Outcome::Invariant(Violation::UnadvertisedAccepted { decision }),
    //                     (true, Err(error)) => return Outcome::Invariant(Violation::AdvertisedRejected { decision, error }),
    //                     (false, Err(error)) => return Outcome::Illegal { decision, error },
    //                     (true, Ok(())) => {}
    //                 }
    //                 Step::Explorer { unit, decision }
    //             }
    //         };
    //         seen.observe(&game, Some(step));
    //         trace(Event::Step { n: seen.steps, step, game: &game, log: &game.log[log_from..] });
    //         if let Err(v) = watch.after(&game) { return Outcome::Invariant(v) }
    //         if game.round.number > limits.max_rounds { return Outcome::RoundCap }
    //         if quiet.rounds_without_damage(&game) >= limits.stall_rounds { return Outcome::Stalled }
    //     }
    // }));
    // let outcome = caught.unwrap_or_else(|payload| Outcome::Panic {
    //     message: payload.downcast_ref::<&str>() / ::<String>() / "non-string panic",
    //     location: LAST.take(),
    // });
    // GameResult { seed, outcome, ..seen.into() }
    //
    // Termination without a step cap: an explorer activation takes at most DICE_PER_ACTIVATION
    // legal spends before End is the only legal decision, and an illegal one ends the game, so
    // every round is finite and `max_rounds` bounds the game. `watch.after` additionally fails
    // any step that does not advance (terminal, round, index, spent dice) lexicographically.
    todo!()
}

/// The one translation from a policy's decision to the game's public mutators. Selection is
/// always None between steps (the audit checks it), so a no-op `select_die` on a bad index
/// surfaces as `NoDieSelected`.
fn apply(game: &mut Game, decision: Decision, rng: &mut impl Rng) -> Result<(), ActionError> {
    match decision {
        Decision::Move { die, to } => {
            game.select_die(die);
            game.try_move(to)
        }
        Decision::Attack { die, target } => {
            game.select_die(die);
            game.try_attack(target)
        }
        Decision::End => {
            game.end_activation(rng);
            Ok(())
        }
    }
}

// #[cfg(test)] mod tests — the behaviors the reviewer reruns:
//
// five_hundred_seeds_play_clean_under_every_policy
//     sim::run(&Batch::new(0..500)) has no failures; message is the whole report.
//     (debug build: ~23 ms/game measured on the prototype, so 1500 games is ~3 s on 12 threads)
//
// report_does_not_depend_on_thread_count
//     same Batch with threads 1 and 7: Report == Report (fingerprints included) and
//     to_string() equal. Each HashSet carries its own random keys, so any hash-order leak into
//     play shows up here as a fingerprint mismatch.
//
// replay_reproduces_the_batch_result
//     for 20 seeds x every policy: replay(seed, p, limits, &mut Vec::new()) == the batch row.
//
// every_class_is_reachable_and_gets_its_own_row
//     one play_with scenario per class, all on Game::with_units corridors:
//       Victory   explorer beside a 1 hp drone, Script rng rolling 6s, Greedy
//       Defeat    1 hp explorer beside a drone, Script rng rolling the drone a 4, Idle
//       RoundCap  long corridor, Idle, Limits { max_rounds: 1, stall_rounds: 99 }
//       Stalled   explorer and drone on two disconnected islands, Idle, stall_rounds 3
//       Panic     policy `Boom` whose decide panics
//       Invariant setup stacks two units on one hex -> Violation::Stacked at step 0
//       Illegal   policy returning Decision::Move { die: 9, to: .. } -> NoDieSelected
//     Asserts each outcome's class, that the seven classes are Class::ALL, and that a Report
//     built from the seven results shows count 1 on every row.

// file: src/sim/policy.rs
//! The explorer's seat. A policy reads an immutable view and returns one decision.

use crate::game::{Die, Game, Phase, Unit, UnitId};
use crate::hex::Hex;
use crate::rng::{Pcg, Rng};

/// One game-meaningful explorer action. Die selection is UI state and does not appear here.
/// `Ord` is the legal list's order: by variant, then die, then target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    Move { die: usize, to: Hex },
    Attack { die: usize, target: UnitId },
    End,
}

// impl Display for Decision: "move die 0 -> (5,-3)", "attack die 2 -> unit 6", "end"

/// What a policy sees on the explorer's activation. Constructible only in that phase, so `unit`
/// and `dice` need no Option. `legal` is every decision the game will accept, sorted and
/// deduplicated, `End` always last: a policy never needs to touch a hash-ordered collection.
pub struct Turn<'a> {
    pub game: &'a Game,
    pub unit: &'a Unit,
    pub dice: &'a [Die],
    pub legal: Vec<Decision>,
}

impl<'a> Turn<'a> {
    /// None outside an explorer activation.
    pub fn new(game: &'a Game) -> Option<Turn<'a>> {
        // TODO: match ExplorerActivation { unit, dice, .. }; legal = for (i, d) in dice unspent:
        //   game.move_targets_with(i) -> Move { die: i, to }, game.attack_targets_with(i) -> Attack.
        //   push End; sort (already sorted by construction per die; sort keeps the contract local).
        //   Dice with equal faces yield equal-effect decisions under different `die`; keep them,
        //   since which die is spent is itself something a policy can get wrong.
        todo!()
    }
}

/// The explorer's brain. `&self` plus `Sync` means one instance serves every thread and no game
/// can leave state behind for the next: a policy's only inputs are the turn and its own rng
/// stream, so its decisions are a pure function of (seed, policy, game history).
/// It cannot mutate the game (shared borrow), cannot see future dice (the game stream is owned by
/// the runner), and cannot skip validation (the runner applies and judges every decision).
pub trait Policy: Sync {
    /// Stable, unique, lowercase: it appears in the report and in replay commands.
    fn name(&self) -> &'static str;
    fn decide(&self, turn: &Turn<'_>, rng: &mut Pcg) -> Decision;
}

/// The one registry. The CLI's `--policy` names, `Batch::new`, and the report all derive from it.
pub const POLICIES: &[&dyn Policy] = &[&Random, &Greedy, &Idle];

pub fn by_name(name: &str) -> Option<&'static dyn Policy> {
    POLICIES.iter().copied().find(|p| p.name() == name)
}

/// Uniform over the legal list. Finds crashes: it reaches odd positions and odd die choices.
pub struct Random;

impl Policy for Random {
    fn name(&self) -> &'static str {
        "random"
    }
    fn decide(&self, turn: &Turn<'_>, rng: &mut Pcg) -> Decision {
        *rng.choose(&turn.legal).expect("End is always legal")
    }
}

/// A competent baseline for difficulty numbers. Deterministic; ignores its rng.
pub struct Greedy;

impl Policy for Greedy {
    fn name(&self) -> &'static str {
        "greedy"
    }
    fn decide(&self, turn: &Turn<'_>, _: &mut Pcg) -> Decision {
        // TODO:
        // 1. Attack if any Attack is legal: max by (die face, so a 6 deals 2), then the target
        //    with least hp, then lowest target id.
        // 2. Else close in: nearest drone by (hex distance, id). Among legal Moves that spend the
        //    lowest-faced unspent die (keep 3+ dice for attacks), take min by (distance(to, drone),
        //    to), but only if strictly closer than now.
        // 3. Else End.
        todo!()
    }
}

/// Always ends. Measures the drones alone and exercises their pathing in volume.
pub struct Idle;

impl Policy for Idle {
    fn name(&self) -> &'static str {
        "idle"
    }
    fn decide(&self, _: &Turn<'_>, _: &mut Pcg) -> Decision {
        Decision::End
    }
}

// tests: names unique and lowercase; by_name round-trips POLICIES; for 50 seeds every policy's
// decision on the opening turn is in turn.legal; Turn::new is None on a drone or terminal phase.

// file: src/sim/invariant.rs
//! What must hold after every step. Reads only the game's public API: the audit checks the
//! contract any caller can observe, not the implementation.

use crate::game::{ActionError, Game, Kind, Phase, UnitId};
use crate::hex::Hex;

use super::Decision;

#[derive(Clone, Debug, PartialEq)]
pub enum Violation {
    DuplicateId(UnitId),
    Stacked { a: UnitId, b: UnitId, at: Hex },
    OffFloor { unit: UnitId, at: Hex },
    /// hp <= 0 but still in `units` (damage must remove it).
    Lingering { unit: UnitId, hp: i32 },
    OverMax { unit: UnitId, hp: i32 },
    /// Victory iff no drones, Defeat iff no explorers, and a live phase needs both sides.
    WrongPhase { phase: &'static str, explorers: usize, drones: usize },
    /// The active unit is missing, of the wrong kind, or not `round.order[round.index]`.
    WrongActor { unit: UnitId },
    /// A living unit missing from this round's order, a duplicate in it, or index past its end.
    BadRound { round: u32 },
    /// Dice count != DICE_PER_ACTIVATION or a face outside 1..=6.
    BadDice { dice: Vec<u8> },
    /// `selected_die` points past the dice or at a spent die (check), or is Some between
    /// harness steps (Watch).
    BadSelection { index: usize },
    /// Total hp on the board rose. No rule heals.
    HpRose { before: i32, after: i32 },
    /// A step left (terminal, round, index, spent dice) unchanged or lower.
    NoProgress,
    /// The legal list offered it, the game refused it: the queries and the mutators disagree.
    AdvertisedRejected { decision: Decision, error: ActionError },
    /// The game accepted a decision its queries did not offer.
    UnadvertisedAccepted { decision: Decision },
}

// impl Display for Violation: one line, e.g. "units 2 and 5 share (3,-1)".

/// Every single-state invariant, first failure wins, in the declaration order above.
pub fn check(game: &Game) -> Result<(), Violation> {
    // TODO: ids via a BTreeSet; positions via a BTreeMap<Hex, UnitId> plus board.terrain == Open;
    // hp in 1..=stats(kind).max_hp; count kinds and match the phase; for active phases the actor
    // exists, has the phase's kind and equals round.order[round.index]; every living id appears
    // exactly once in round.order; dice/selection per the variants above.
    todo!()
}

/// The runner's per-game auditor: `check` plus the invariants that relate one step to the next.
pub(super) struct Watch {
    total_hp: i32,
    progress: (bool, u32, usize, usize),
}

impl Watch {
    pub(super) fn start(game: &Game) -> Result<Watch, Violation> {
        todo!()
    }

    pub(super) fn after(&mut self, game: &Game) -> Result<(), Violation> {
        // TODO: check(game)?; selection must be None (BadSelection); total hp must not rise
        // (HpRose); progress key must strictly increase (NoProgress); store the new values.
        todo!()
    }
}

// tests: check_catches_each_corruption. Start from Game::new(&mut Pcg::seeded(1)), which must
// pass check, then one corruption per row and the variant it must produce:
//   units[1].pos = units[0].pos        -> Stacked
//   units[3].id = units[0].id          -> DuplicateId
//   units[0].hp = 0 / = 99             -> Lingering / OverMax
//   units.retain(not drone); phase live-> WrongPhase
//   phase = Victory with drones alive  -> WrongPhase
//   remove the active unit             -> WrongActor
//   dice[0].value = 7; dice.pop()      -> BadDice
//   selected_die = Some(9)             -> BadSelection
//   round.order.clear()                -> BadRound
// and Watch rows: hp raised between two `after` calls -> HpRose; same state twice -> NoProgress.

// file: src/sim/report.rs
//! Raw results in, text out. Every number is derived at display time from `games`, which are in
//! seed order, so nothing about how the batch ran can reach the bytes.

use std::fmt;
use std::io;
use std::ops::Range;

use super::{Class, GameResult, Limits};

pub struct Report {
    seeds: Range<u64>,
    limits: Limits,
    runs: Vec<PolicyRun>,
}

/// Every game one policy played, in seed order.
#[derive(Debug, PartialEq)]
pub struct PolicyRun {
    pub policy: &'static str,
    pub games: Vec<GameResult>,
}

/// A rate with its Wilson 95% interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proportion {
    pub hits: usize,
    pub n: usize,
    pub lo: f64,
    pub hi: f64,
}

impl Proportion {
    pub fn wilson(hits: usize, n: usize) -> Option<Proportion> {
        // TODO: None if n == 0. z = 1.959964; p = hits/n; d = 1 + z²/n;
        // centre = (p + z²/2n)/d; half = z*sqrt(p(1-p)/n + z²/4n²)/d; clamp to [0,1].
        todo!()
    }
}

impl Report {
    pub(super) fn new(seeds: Range<u64>, limits: Limits, runs: Vec<PolicyRun>) -> Report {
        todo!()
    }

    pub fn runs(&self) -> &[PolicyRun] {
        &self.runs
    }

    /// Every bug-class game, by policy then seed.
    pub fn failures(&self) -> impl Iterator<Item = (&'static str, &GameResult)> + '_ {
        self.runs.iter().flat_map(|r| r.games.iter().filter(|g| g.outcome.class().is_failure()).map(move |g| (r.policy, g)))
    }

    pub fn has_failures(&self) -> bool {
        self.failures().next().is_some()
    }

    /// One row per game: policy,seed,class,rounds,steps,explorers_left,explorer_hp,fingerprint,detail
    /// (`detail` is the Display of a failure, quoted).
    pub fn write_csv(&self, out: &mut dyn io::Write) -> io::Result<()> {
        todo!()
    }
}

impl PolicyRun {
    pub fn count(&self, class: Class) -> usize {
        self.games.iter().filter(|g| g.outcome.class() == class).count()
    }

    /// Victories over decided games (victory + defeat). Unfinished and failed games say nothing
    /// about difficulty; they get their own rows instead.
    pub fn win_rate(&self) -> Option<Proportion> {
        Proportion::wilson(self.count(Class::Victory), self.count(Class::Victory) + self.count(Class::Defeat))
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: header line (seeds, policy names, limits). Per run:
        //   one row per Class::ALL with count and share (zeros printed, so the shape is fixed);
        //   win rate line; rounds over decided games as nearest-rank min/p10/p50/p90/max + mean;
        //   explorer hp at victory (p10/p50/p90 of total, survivors histogram 1..=4);
        //   findings: bug classes print every game, grouped by the distinct Display of the outcome
        //   (BTreeMap<String, Vec<Seed>>, so group order is lexical, never hash order), each with its
        //   seed and replay_command; RoundCap/Stalled print the first 3 by seed and "... N more".
        // Fixed precision everywhere ({:.1}); no timing, thread count or hash-ordered iteration.
        todo!()
    }
}

// tests: wilson(0, 10) has lo 0; wilson(50, 100) ≈ [0.404, 0.596]; Display of a hand-built
// Report matches a checked-in expected string (the report format is user-facing behavior).

// file: src/bin/sim.rs
//! `cargo run --release --bin sim -- --help`

use std::process::ExitCode;

use hex_crawler::sim::{self, Batch, Limits, Policy, Seed, policy};

/// Parsed command line. `--replay` switches mode; everything else configures a batch.
#[derive(Debug, PartialEq)]
enum Cli {
    Batch { games: u64, start: u64, policies: Vec<&'static str>, limits: Limits, threads: Option<usize>, csv: Option<String> },
    Replay { seed: u64, policy: &'static str, limits: Limits },
}

/// Flags: --games N (1000) --seed START (0) --policy a,b (all) --max-rounds N --stall-rounds N
/// --threads N --csv PATH --replay SEED. Unknown flag, bad number or unknown policy name -> Err
/// with the usage text and the list of policy names from POLICIES.
fn parse(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    todo!()
}

fn main() -> ExitCode {
    // TODO:
    // let cli = match parse(std::env::args().skip(1)) { Ok(c) => c, Err(usage) => { eprintln!("{usage}"); return ExitCode::from(2) } };
    // sim::record_panics();
    // match cli {
    //   Batch { .. } => { let t = Instant::now(); let report = sim::run(&batch); print!("{report}");
    //                     if let Some(p) = csv { report.write_csv(&mut File::create(p)?) }
    //                     eprintln!("{} games in {:.1?} on {threads} threads", ...);
    //                     ExitCode::from(report.has_failures() as u8) }
    //   Replay { .. } => { let r = sim::replay(Seed(seed), policy, limits, &mut stdout().lock());
    //                      ExitCode::from(r.outcome.class().is_failure() as u8) }
    // }
    todo!()
}

// tests: replay_command_round_trips — for a few seeds, policies and limits (default and not),
// parse(shell_split(sim::replay_command(..)) after "--") == Cli::Replay { .. }. Rejects
// "--games x", "--policy nosuch", "--max-rounds 0".

// file: tests/sim_cli.rs
//! The definition of done, run against the real binary.
//
// #[test] fn same_command_twice_prints_identical_bytes()
//     run env!("CARGO_BIN_EXE_sim") --games 200 twice (separate processes, so separate hash keys)
//     and --threads 1 once; all three stdouts byte-equal; exit status 0.
//
// #[test] fn printed_replay_reproduces_its_finding()
//     run --games 300 --policy random --max-rounds 5 (forces RoundCap findings); take the first
//     printed replay line; run it; its last line names the same class and the fingerprint the
//     --csv row recorded for that seed.
