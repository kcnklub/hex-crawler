//! Headless playtesting: play many seeded games with a policy in the explorer's seat, audit
//! every step, and report outcomes. The runner is the only code that mutates a `Game` here.

pub mod invariant;
pub mod policy;
mod report;

use std::cell::Cell;
use std::fmt;
use std::io::Write;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::game::{ActionError, Game, Kind, Phase, stats};
use crate::rng::{Pcg, Rng};

use invariant::{Snapshot, Step};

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
        Pcg::seeded(splitmix64(self.0 ^ 0x9E37_79B9_7F4A_7C15))
    }
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// When a game that has not ended stops being played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `RoundCap` once round `max_rounds + 1` begins.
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

/// A fuzz policy that has this many rejected decisions in a row ends the game as stalled.
pub const MAX_REJECTIONS: u32 = 64;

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
        Batch {
            seeds,
            policies: POLICIES,
            limits: Limits::default(),
            threads: thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// How one game ended. `class()` is the report row. The first two are the game's own endings;
/// the next two are the harness giving up; the last three are bugs and carry their evidence.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Victory,
    Defeat,
    RoundCap,
    Stalled(Stall),
    /// `location` is present when the CLI installed `record_panics` (file:line:col).
    Panic { message: String, location: Option<String> },
    Invariant(Violation),
    /// The game rejected a non-fuzz policy's decision and the harness's legal list agreed it was
    /// illegal: a policy bug. Disagreement is a game bug and lands in `Invariant`.
    Illegal { decision: Decision, error: ActionError },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    /// No hp lost on either side for this many rounds.
    Quiet { rounds: u32 },
    /// A fuzz policy passed `MAX_REJECTIONS` rejected decisions in a row.
    Rejections,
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
    /// Report row order.
    pub const ALL: [Class; 7] = [
        Class::Victory,
        Class::Defeat,
        Class::RoundCap,
        Class::Stalled,
        Class::Panic,
        Class::Invariant,
        Class::Illegal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Class::Victory => "victory",
            Class::Defeat => "defeat",
            Class::RoundCap => "round cap",
            Class::Stalled => "stalled",
            Class::Panic => "panic",
            Class::Invariant => "invariant",
            Class::Illegal => "illegal command",
        }
    }

    /// Bugs: fail the CLI's exit status and the volume test.
    pub fn is_failure(self) -> bool {
        matches!(self, Class::Panic | Class::Invariant | Class::Illegal)
    }
}

impl Outcome {
    pub fn class(&self) -> Class {
        match self {
            Outcome::Victory => Class::Victory,
            Outcome::Defeat => Class::Defeat,
            Outcome::RoundCap => Class::RoundCap,
            Outcome::Stalled(_) => Class::Stalled,
            Outcome::Panic { .. } => Class::Panic,
            Outcome::Invariant(_) => Class::Invariant,
            Outcome::Illegal { .. } => Class::Illegal,
        }
    }

    /// What the report clusters by within a class: the violation name, the panic site, or the
    /// decision kind plus the error. Never ids, hexes or seeds, which would split one bug into
    /// many clusters.
    pub fn signature(&self) -> String {
        match self {
            Outcome::Victory | Outcome::Defeat | Outcome::RoundCap => String::new(),
            Outcome::Stalled(Stall::Quiet { .. }) => "no hp lost".into(),
            Outcome::Stalled(Stall::Rejections) => "endless rejections".into(),
            Outcome::Panic { location: Some(at), .. } => at.clone(),
            Outcome::Panic { message, location: None } => message.chars().filter(|c| !c.is_ascii_digit()).collect(),
            Outcome::Invariant(v) => v.name().into(),
            Outcome::Illegal { decision, error } => {
                let kind = match decision {
                    Decision::Move { .. } => "move",
                    Decision::Attack { .. } => "attack",
                    Decision::End => "end",
                };
                format!("{kind} {error:?}")
            }
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Victory => write!(f, "all drones destroyed"),
            Outcome::Defeat => write!(f, "all explorers fell"),
            Outcome::RoundCap => write!(f, "still running past the round cap"),
            Outcome::Stalled(Stall::Quiet { rounds }) => write!(f, "no hp lost for {rounds} rounds"),
            Outcome::Stalled(Stall::Rejections) => write!(f, "more than {MAX_REJECTIONS} rejected decisions in one activation"),
            Outcome::Panic { message, location: Some(at) } => write!(f, "{message} at {at}"),
            Outcome::Panic { message, location: None } => write!(f, "{message}"),
            Outcome::Invariant(v) => write!(f, "{}: {v}", v.name()),
            Outcome::Illegal { decision, error } => write!(f, "{decision} rejected: {error:?}"),
        }
    }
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
    /// Decisions the game rejected. Nonzero only for fuzz policies; for others a rejection ends
    /// the game.
    pub rejected: u32,
    /// FNV-1a over every step taken and the log lines it wrote. Equal fingerprints mean the same
    /// game was played; a changed fingerprint for an unchanged seed and policy across commits
    /// means behavior changed.
    pub fingerprint: u64,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Explorer { unit, decision, result, .. } => {
                write!(f, "{} {unit}  {decision}", stats(Kind::Explorer).name)?;
                match result {
                    Ok(()) => Ok(()),
                    Err(error) => write!(f, "  rejected: {error:?}"),
                }
            }
            Step::Drone { unit } => write!(f, "{} {unit}", stats(Kind::Drone).name),
        }
    }
}

/// What the replay trace sees. Volume runs pass a no-op sink, which monomorphizes away.
enum Event<'a> {
    Start(&'a Game),
    Step { n: u32, step: Step, log: &'a [String] },
}

/// Plays every (policy, seed) pair. Output depends only on `seeds`, `policies` and `limits`.
pub fn run(batch: &Batch) -> Report {
    let n = (batch.seeds.end - batch.seeds.start) as usize;
    let jobs = batch.policies.len() * n;
    let next = AtomicUsize::new(0);
    // Workers share nothing but the job counter, which decides who plays a job, never what the
    // job computes. Results merge in job order below.
    let mut done: Vec<(usize, GameResult)> = thread::scope(|s| {
        let workers: Vec<_> = (0..batch.threads.get())
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let j = next.fetch_add(1, Ordering::Relaxed);
                        if j >= jobs {
                            break mine;
                        }
                        let seed = Seed(batch.seeds.start + (j % n) as u64);
                        mine.push((j, play(seed, batch.policies[j / n], batch.limits, &mut |_| {})));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("a worker panicked outside catch_unwind")).collect()
    });
    done.sort_by_key(|(j, _)| *j);
    let mut games = done.into_iter().map(|(_, g)| g);
    let runs = batch.policies.iter().map(|p| PolicyRun { policy: p.name(), games: games.by_ref().take(n).collect() }).collect();
    Report::new(batch.seeds.clone(), batch.limits, runs)
}

/// Replays one game, writing its full trace to `out`, and returns the same `GameResult` the
/// batch produced for that seed and policy. Events stream as they happen, so on a panic the
/// trace is already written up to the last completed step. Write errors are ignored: a closed
/// stdout must not change the result.
pub fn replay(seed: Seed, policy: &dyn Policy, limits: Limits, out: &mut dyn Write) -> GameResult {
    let _ = writeln!(
        out,
        "replay seed {}  policy {}  max-rounds {}  stall-rounds {}",
        seed.0,
        policy.name(),
        limits.max_rounds,
        limits.stall_rounds
    );
    let _ = writeln!(out, "window: HEX_CRAWLER_SEED={} cargo run --release   (same map and opening roll)", seed.0);
    let result = play(seed, policy, limits, &mut |event| {
        let _ = match event {
            Event::Start(game) => write_start(out, game),
            Event::Step { n, step, log } => write_step(out, n, &step, log),
        };
    });
    let _ = writeln!(out, "outcome {}: {}  fingerprint {:016x}", result.outcome.class().label(), result.outcome, result.fingerprint);
    result
}

/// The exact command line that replays one game. The CLI's parser is tested to round-trip it, so
/// a printed replay command cannot drift from what the parser accepts. Limits appear only when
/// they differ from `Limits::default()`.
pub fn replay_command(seed: Seed, policy: &str, limits: Limits) -> String {
    let mut cmd = format!("cargo run --release --bin sim -- --replay {} --policy {policy}", seed.0);
    let default = Limits::default();
    if limits.max_rounds != default.max_rounds {
        cmd += &format!(" --max-rounds {}", limits.max_rounds);
    }
    if limits.stall_rounds != default.stall_rounds {
        cmd += &format!(" --stall-rounds {}", limits.stall_rounds);
    }
    cmd
}

fn write_start(out: &mut dyn Write, game: &Game) -> std::io::Result<()> {
    let open = game.board.cells().filter(|(_, c)| c.terrain == crate::hex::Terrain::Open).count();
    let side = |kind: Kind| {
        let at: Vec<String> = game.units.iter().filter(|u| u.kind == kind).map(|u| format!("{}@({},{})", u.id, u.pos.q, u.pos.r)).collect();
        at.join(" ")
    };
    writeln!(out, "map {open} open hexes  explorers {}  drones {}", side(Kind::Explorer), side(Kind::Drone))?;
    for line in &game.log {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

fn write_step(out: &mut dyn Write, n: u32, step: &Step, log: &[String]) -> std::io::Result<()> {
    writeln!(out, "  #{n}  {step}")?;
    for line in log {
        writeln!(out, "      {line}")?;
    }
    Ok(())
}

thread_local! {
    static CATCHING: Cell<bool> = const { Cell::new(false) };
    static LAST_PANIC: Cell<Option<String>> = const { Cell::new(None) };
}

/// Installs a process-wide panic hook that records the location of a panic inside a game for the
/// runner, and prints nothing for it. Panics anywhere else still reach the previous hook. Only
/// the `sim` binary calls this: a library must not swap a global hook under `cargo test`, whose
/// tests share the process.
pub fn record_panics() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if CATCHING.get() {
            LAST_PANIC.set(info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())));
        } else {
            previous(info);
        }
    }));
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
    let mut seen = Progress::default();
    let mut policy_rng = seed.policy_rng();
    CATCHING.set(true);
    let caught = panic::catch_unwind(AssertUnwindSafe(|| {
        drive(&mut rng, setup, policy, &mut policy_rng, limits, &mut seen, trace)
    }));
    CATCHING.set(false);
    let outcome = caught.unwrap_or_else(|payload| Outcome::Panic {
        message: payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic".into()),
        location: LAST_PANIC.take(),
    });
    GameResult {
        seed,
        outcome,
        rounds: seen.rounds,
        steps: seen.steps,
        explorers_left: seen.explorers_left,
        explorer_hp: seen.explorer_hp,
        rejected: seen.rejected,
        fingerprint: seen.fingerprint.0,
    }
}

/// Plays one game to its outcome. Termination needs no step cap: an explorer activation takes at
/// most DICE_PER_ACTIVATION accepted spends before End is the only legal decision, a non-fuzz
/// rejection ends the game, and a fuzz policy gets `MAX_REJECTIONS` in a row. So every round is
/// finite and `max_rounds` bounds the game.
fn drive<R: Rng>(
    rng: &mut R,
    setup: impl FnOnce(&mut R) -> Game,
    policy: &dyn Policy,
    policy_rng: &mut Pcg,
    limits: Limits,
    seen: &mut Progress,
    trace: &mut impl FnMut(Event),
) -> Outcome {
    let mut game = setup(rng);
    if let Err(v) = invariant::check(&game) {
        return Outcome::Invariant(v);
    }
    seen.observe(&game);
    trace(Event::Start(&game));
    let mut before = Snapshot::of(&game);
    let mut quiet = Quiet::new(&game);
    let mut rejections = 0;
    loop {
        let log_from = game.log.len();
        let step = match game.phase {
            Phase::Victory => return Outcome::Victory,
            Phase::Defeat => return Outcome::Defeat,
            Phase::EnemyActivation { unit, .. } => {
                game.update(f32::INFINITY, rng);
                Step::Drone { unit }
            }
            Phase::ExplorerActivation { unit, .. } => {
                let (decision, advertised) = {
                    let turn = Turn::new(&game).expect("explorer phase");
                    let decision = policy.decide(&turn, policy_rng);
                    (decision, turn.legal.binary_search(&decision).is_ok())
                };
                let result = apply(&mut game, decision, rng);
                Step::Explorer { unit, decision, advertised, result }
            }
        };
        let log = &game.log[log_from..];
        seen.record(&step, log);
        seen.observe(&game);
        trace(Event::Step { n: seen.steps, step, log });

        let after = Snapshot::of(&game);
        if let Err(v) = invariant::check(&game).and_then(|()| invariant::check_step(&before, &step, &after)) {
            return Outcome::Invariant(v);
        }
        before = after;

        if let Step::Explorer { decision, result: Err(error), .. } = step {
            seen.rejected += 1;
            if !policy.fuzz() {
                return Outcome::Illegal { decision, error };
            }
            rejections += 1;
            if rejections > MAX_REJECTIONS {
                return Outcome::Stalled(Stall::Rejections);
            }
        } else {
            rejections = 0;
        }
        if game.round.number > limits.max_rounds {
            return Outcome::RoundCap;
        }
        let rounds = quiet.rounds_without_damage(&game);
        if rounds >= limits.stall_rounds {
            return Outcome::Stalled(Stall::Quiet { rounds });
        }
    }
}

/// The one translation from a policy's decision to the game's public mutators. Selection is
/// always None between steps (the audit checks it), so a no-op `select_die` on a bad index
/// surfaces as `NoDieSelected`.
fn apply(game: &mut Game, decision: Decision, rng: &mut impl Rng) -> Result<(), ActionError> {
    let result = match decision {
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
    };
    // The game keeps a die selected after a rejected move or attack, as a click would. A rejected
    // decision never happened, so its die must not carry over into the next decision.
    if result.is_err()
        && let Phase::ExplorerActivation { selected_die, .. } = &mut game.phase
    {
        *selected_die = None;
    }
    result
}

/// Where the game had got to as of the last completed step.
#[derive(Default)]
struct Progress {
    rounds: u32,
    steps: u32,
    explorers_left: u8,
    explorer_hp: i32,
    rejected: u32,
    fingerprint: Fnv,
}

impl Progress {
    fn observe(&mut self, game: &Game) {
        let explorers = game.units.iter().filter(|u| u.kind == Kind::Explorer);
        self.rounds = game.round.number;
        self.explorers_left = explorers.clone().count() as u8;
        self.explorer_hp = explorers.map(|u| u.hp).sum();
    }

    fn record(&mut self, step: &Step, log: &[String]) {
        use std::fmt::Write as _;
        self.steps += 1;
        let _ = writeln!(self.fingerprint, "{step}");
        for line in log {
            let _ = writeln!(self.fingerprint, "{line}");
        }
    }
}

struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl fmt::Write for Fnv {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

/// Total hp on the board and the round it last changed in.
struct Quiet {
    hp: i32,
    since: u32,
}

impl Quiet {
    fn new(game: &Game) -> Quiet {
        Quiet { hp: total_hp(game), since: game.round.number }
    }

    fn rounds_without_damage(&mut self, game: &Game) -> u32 {
        let hp = total_hp(game);
        if hp != self.hp {
            (self.hp, self.since) = (hp, game.round.number);
        }
        game.round.number - self.since
    }
}

fn total_hp(game: &Game) -> i32 {
    game.units.iter().map(|u| u.hp).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Unit, UnitId};
    use crate::hex::{Board, Cell, Hex, Terrain};
    use crate::rng::doubles::Script;

    fn corridor(hexes: impl IntoIterator<Item = i32>) -> Board {
        Board::new(hexes.into_iter().map(|q| (Hex::new(q, 0), Cell { terrain: Terrain::Open, piece: 0 })), [])
    }

    fn unit(id: UnitId, kind: Kind, q: i32, hp: i32) -> Unit {
        Unit { hp, ..Unit::new(id, kind, Hex::new(q, 0)) }
    }

    /// Plays a scenario on `board`. `script` feeds the game stream: the opening shuffle first,
    /// then dice and drone rolls.
    fn scenario(board: Board, units: Vec<Unit>, script: Vec<u32>, policy: &dyn Policy, limits: Limits) -> GameResult {
        play_with(Seed(0), Script(script), |rng| Game::with_units(board, units, rng), policy, limits, &mut |_| {})
    }

    struct Boom;

    impl Policy for Boom {
        fn name(&self) -> &'static str {
            "boom"
        }

        fn decide(&self, _: &Turn<'_>, _: &mut Pcg) -> Decision {
            panic!("boom")
        }
    }

    /// Always returns the same decision.
    struct Always(Decision, bool);

    impl Policy for Always {
        fn name(&self) -> &'static str {
            "always"
        }

        fn decide(&self, _: &Turn<'_>, _: &mut Pcg) -> Decision {
            self.0
        }

        fn fuzz(&self) -> bool {
            self.1
        }
    }

    #[test]
    fn every_class_is_reachable_and_gets_its_own_row() {
        let lim = Limits::default();
        let (e, d) = (Kind::Explorer, Kind::Drone);
        let nine = Decision::Move { die: 9, to: Hex::new(1, 0) };
        // Shuffle draw 1 keeps order [1, 2] (explorer first); 0 swaps it (drone first).
        let results = [
            scenario(corridor(0..12), vec![unit(1, e, 0, 4), unit(2, d, 1, 1)], vec![1, 5, 5, 5, 5], &policy::Greedy, lim),
            scenario(corridor(0..12), vec![unit(1, e, 0, 1), unit(2, d, 1, 3)], vec![0, 3], &policy::Idle, lim),
            scenario(corridor(0..40), vec![unit(1, e, 0, 4), unit(2, d, 39, 3)], vec![], &policy::Idle, Limits { max_rounds: 1, stall_rounds: 99 }),
            scenario(corridor((0..4).chain(10..14)), vec![unit(1, e, 0, 4), unit(2, d, 10, 3)], vec![], &policy::Idle, Limits { max_rounds: 99, stall_rounds: 3 }),
            scenario(corridor(0..12), vec![unit(1, e, 0, 4), unit(2, d, 5, 3)], vec![1], &Boom, lim),
            scenario(corridor(0..12), vec![unit(1, e, 0, 4), unit(2, d, 0, 3)], vec![], &policy::Idle, lim),
            scenario(corridor(0..12), vec![unit(1, e, 0, 4), unit(2, d, 5, 3)], vec![1], &Always(nine, false), lim),
        ];
        let outcomes: Vec<Outcome> = results.iter().map(|r| r.outcome.clone()).collect();
        assert_eq!(
            outcomes,
            [
                Outcome::Victory,
                Outcome::Defeat,
                Outcome::RoundCap,
                Outcome::Stalled(Stall::Quiet { rounds: 3 }),
                Outcome::Panic { message: "boom".into(), location: None },
                Outcome::Invariant(Violation::Stacked { a: 1, b: 2, at: Hex::new(0, 0) }),
                Outcome::Illegal { decision: nine, error: ActionError::NoDieSelected },
            ]
        );
        assert_eq!(outcomes.iter().map(Outcome::class).collect::<Vec<_>>(), Class::ALL);

        let endless = scenario(corridor(0..12), vec![unit(1, e, 0, 4), unit(2, d, 5, 3)], vec![1], &Always(nine, true), lim);
        assert_eq!(endless.outcome, Outcome::Stalled(Stall::Rejections));
        assert_eq!(endless.rejected, MAX_REJECTIONS + 1);

        let report = Report::new(0..7, lim, vec![PolicyRun { policy: "mixed", games: results.to_vec() }]);
        for class in Class::ALL {
            assert_eq!(report.runs()[0].count(class), 1, "{class:?}");
        }
    }

    #[test]
    fn a_panic_keeps_the_progress_of_the_last_completed_step() {
        struct LateBoom;
        impl Policy for LateBoom {
            fn name(&self) -> &'static str {
                "lateboom"
            }
            fn decide(&self, turn: &Turn<'_>, _: &mut Pcg) -> Decision {
                assert!(turn.game.round.number < 3, "late boom");
                Decision::End
            }
        }
        let r = scenario(corridor(0..40), vec![unit(1, Kind::Explorer, 0, 4), unit(2, Kind::Drone, 39, 3)], vec![1], &LateBoom, Limits::default());
        assert_eq!(r.outcome.class(), Class::Panic);
        assert_eq!((r.rounds, r.steps, r.explorers_left, r.explorer_hp), (3, 5, 1, 4));
    }

    #[test]
    fn two_hundred_seeds_play_clean_under_every_policy() {
        let report = run(&Batch::new(0..200));
        assert!(!report.has_failures(), "{report}");
    }

    #[test]
    fn a_fuzz_policy_hits_the_rejection_paths_and_never_corrupts_the_game() {
        let report = run(&Batch { policies: &[&policy::Chaos], ..Batch::new(0..40) });
        assert!(!report.has_failures());
        let rejected: u32 = report.runs()[0].games.iter().map(|g| g.rejected).sum();
        assert!(rejected > 100, "the fuzzer should hit the rejection paths, got {rejected}");
    }

    #[test]
    fn report_does_not_depend_on_thread_count() {
        let one = run(&Batch { threads: NonZeroUsize::MIN, ..Batch::new(0..40) });
        let seven = run(&Batch { threads: NonZeroUsize::new(7).unwrap(), ..Batch::new(0..40) });
        assert_eq!(one, seven);
        assert_eq!(one.to_string(), seven.to_string());
    }

    #[test]
    fn replay_reproduces_the_batch_result() {
        let report = run(&Batch::new(0..20));
        for (policy, run) in POLICIES.iter().zip(report.runs()) {
            for game in &run.games {
                let mut trace = Vec::new();
                assert_eq!(&replay(game.seed, *policy, Limits::default(), &mut trace), game);
                let trace = String::from_utf8(trace).unwrap();
                let last = trace.lines().last().unwrap();
                assert!(last.ends_with(&format!("fingerprint {:016x}", game.fingerprint)), "{last}");
                assert_eq!(trace.lines().filter(|l| l.starts_with("  #")).count(), game.steps as usize);
            }
        }
    }
}
