// =====================================================================================
// candidate-2: playtest harness for hex-crawler        (compiles; bodies marked todo!())
//
// This file is a concatenation of `// file: <path>` sections. New files are given in full;
// edits to existing files are shown as unified diffs (also in existing-files.diff).
// The sketch was type-checked and partly run in a scratch copy of the worktree: `cargo test`
// passes (81 lib tests + 1 integration test; 3 ignored pending the todo!() bodies), `cargo clippy --all-targets` shows
// only dead-code warnings for the not-yet-wired CLI. The three todo!() bodies are
// `Trace::render`, `Report::to_text/to_json`, `parse_args`/`main`, and the Heartbeat watchdog.
// =====================================================================================
//
// ---- USAGE (caller's view) ------------------------------------------------------------
//
//   $ cargo run --release --bin sim -- --games 10000
//   sim: 10000 games x 3 policies (random, greedy, idle), base seed 0, limits rounds<=100 stall<=25
//
//   policy greedy (10000 games)
//     Victory            9890   98.90%  95% CI [98.68, 99.09]
//     Defeat                0
//     RoundCap              0
//     Stall               110    1.10%
//     ActivationOverrun     0
//     IllegalCommand        0
//     Invariant             0
//     Panic                 0
//     rounds (finished games): min 2  p50 3  p90 5  p99 8  max 14  mean 3.41
//     explorer hp left (victories): mean 12.8 of 16; survivors 1: 0%  2: 2%  3: 21%  4: 77%
//     failures: 1 cluster
//       Stall x110  no damage for 25 rounds (round 26)
//         replay: cargo run --release --bin sim -- --replay 8123461 --policy greedy --max-rounds 100 --stall-rounds 25 --max-commands 64
//         also:   --replay 5521107   --replay 902331
//   policy idle ...      (same shape; a Panic or Invariant cluster would list its own seeds)
//   policy random ...
//   (numbers above are illustrative; the prototype's own are in rationale.md)
//
//   $ cargo run --release --bin sim -- --games 10000 --policy greedy --format json > run.json
//   $ cargo run --release --bin sim -- --replay 8123461 --policy greedy --max-rounds 100 --stall-rounds 25 --max-commands 64
//   seed 8123461  policy greedy
//   <ascii map + units>
//   r01 #0001 explorer 2   SelectDie(1)
//         Explorer 2 rolls 2 2 4 6 ...
//   r01 #0002 explorer 2   Move(Hex { q: -3, r: 4 })
//   ...
//   OUTCOME Invariant(DuplicatePosition { a: 3, b: 6, at: Hex { q: 1, r: 2 } }) after round 7
//   <ascii map of the wreckage>
//   (exit status 1: the game did not finish normally)
//
//   $ HEX_CRAWLER_SEED=8123461 cargo run          # the window: same map, same opening dice
//
// ---- CALL SITES IN CODE ---------------------------------------------------------------
//
//   // 1. a cargo test that runs 500 seeds (src/sim/campaign.rs tests; scaled to 100 in debug)
//   let report = run_campaign(&Campaign { games: 500, ..Campaign::default() });
//   assert_eq!(report.bug_count(), 0, "{}", report.to_text());
//
//   // 2. adding a policy: one struct, one impl, one line in REGISTRY (src/sim/policy.rs)
//   pub struct Flanker;
//   impl Policy for Flanker {
//       fn name(&self) -> &'static str { "flanker" }
//       fn choose(&self, view: &View<'_>, rng: &mut PolicyRng) -> Command {
//           view.legal().iter().copied().find(|c| matches!(c, Command::Attack(_))).unwrap_or(Command::EndActivation)
//       }
//   }
//   pub static REGISTRY: &[&dyn Policy] = &[&Random, &Greedy, &Idle, &Chaos, &Flanker];
//
//   // 3. reproducing one failure from a report, in a test (tests/sim_replay.rs)
//   let r = replay(GameSpec { seed: 8123461, policy: &Greedy }, &Limits::default());
//   print!("{}", r.trace.render());          // or: assert_eq!(r.record.outcome.class(), Class::Invariant);
//
// ---- MODULE MAP -----------------------------------------------------------------------
//
//   Cargo.toml          default-run = "hex-crawler"; [[bin]] sim            (no new dependencies)
//   src/lib.rs          NEW  the crate's modules; main.rs and bin/sim.rs both `use hex_crawler::..`
//   src/main.rs         the window only; imports via the lib; QuadRng replaces MacroRng
//   src/bin/sim.rs      NEW  3 lines: sim::cli_main()
//   src/rng.rs          + QuadRng: macroquad's PCG, per instance (the one production RNG)
//   src/game.rs         + Command, Game::apply, select_die -> Result, pub DICE_PER_ACTIVATION
//   src/hud.rs          Command moves to game.rs; hud keeps only click -> Command
//   src/invariants.rs   NEW  Violation, check_state, check_step, Snapshot   (rules knowledge)
//   src/sim/            NEW  the harness
//     mod.rs              the public surface (the only `pub use` list)
//     types.rs            GameSpec, Limits, Outcome, Failure, Class, GameRecord, seeds, replay_command
//     policy.rs           Policy, View, PolicyRng, Contract, Random/Greedy/Idle/Chaos, REGISTRY
//     play.rs             play_game: the step loop, Guard (cap/stall/budget), panic capture
//     trace.rs            Trace (Off | On), Event, ascii_map
//     tally.rs            Tally: mergeable integer totals, failure clusters, Wilson interval
//     campaign.rs         run_campaign: threads, chunked task counter, Heartbeat watchdog
//     report.rs           Report: to_text / to_json
//     cli.rs              parse_args, main
//   tests/sim_replay.rs NEW  a failure's seed replays to the same failure (public API only)

// =====================================================================================
// file: existing files (unified diff): Cargo.toml, src/game.rs, src/hud.rs, src/main.rs, src/rng.rs
// =====================================================================================
// --- a/Cargo.toml	2026-11-21 21:15:58.749087591 -0600
// +++ b/Cargo.toml	2026-11-21 21:17:55.866492958 -0600
// @@ -2,6 +2,15 @@
//  name = "hex-crawler"
//  version = "0.1.0"
//  edition = "2024"
// +default-run = "hex-crawler"
//  
//  [dependencies]
//  macroquad = "0.4"
// +
// +[[bin]]
// +name = "hex-crawler"
// +path = "src/main.rs"
// +
// +[[bin]]
// +name = "sim"
// +path = "src/bin/sim.rs"
// --- a/src/game.rs	2026-11-21 21:15:58.748965513 -0600
// +++ b/src/game.rs	2026-11-21 21:20:47.437218418 -0600
// @@ -35,7 +35,7 @@
//  
//  const EXPLORERS: usize = 4;
//  const DRONES: usize = 4;
// -const DICE_PER_ACTIVATION: usize = 4;
// +pub const DICE_PER_ACTIVATION: usize = 4;
//  const DRONE_TO_HIT: u8 = 4;
//  const ENEMY_DELAY: f32 = 0.7;
//  
// @@ -84,13 +84,24 @@
//      }
//  }
//  
// -#[derive(Debug, PartialEq, Eq)]
// +#[derive(Clone, Copy, Debug, PartialEq, Eq)]
//  pub enum ActionError {
//      NotExplorerTurn,
//      NoDieSelected,
//      DieCannotPay,
//      OutOfReach,
//      NotAnAdjacentEnemy,
// +    NoSuchDie,
// +    DieAlreadySpent,
// +}
// +
// +/// Everything a player can ask of the game. The UI and the playtest harness both speak this.
// +#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// +pub enum Command {
// +    SelectDie(usize),
// +    EndActivation,
// +    Move(Hex),
// +    Attack(UnitId),
//  }
//  
//  #[derive(Clone, Debug, PartialEq)]
// @@ -247,13 +258,33 @@
//          self.begin_current(rng);
//      }
//  
// -    pub fn select_die(&mut self, index: usize) {
// -        if let Phase::ExplorerActivation {
// -            dice, selected_die, ..
// -        } = &mut self.phase
// -            && dice.get(index).is_some_and(|d| !d.spent)
// -        {
// -            *selected_die = Some(index);
// +    pub fn select_die(&mut self, index: usize) -> Result<(), ActionError> {
// +        let Phase::ExplorerActivation { dice, selected_die, .. } = &mut self.phase else {
// +            return Err(ActionError::NotExplorerTurn);
// +        };
// +        match dice.get(index) {
// +            None => Err(ActionError::NoSuchDie),
// +            Some(d) if d.spent => Err(ActionError::DieAlreadySpent),
// +            Some(_) => {
// +                *selected_die = Some(index);
// +                Ok(())
// +            }
// +        }
// +    }
// +
// +    /// The one dispatch from a `Command` to the mutators. A rejected command changes nothing.
// +    pub fn apply(&mut self, cmd: Command, rng: &mut impl Rng) -> Result<(), ActionError> {
// +        match cmd {
// +            Command::SelectDie(i) => self.select_die(i),
// +            Command::EndActivation => {
// +                if !matches!(self.phase, Phase::ExplorerActivation { .. }) {
// +                    return Err(ActionError::NotExplorerTurn);
// +                }
// +                self.end_activation(rng);
// +                Ok(())
// +            }
// +            Command::Move(h) => self.try_move(h),
// +            Command::Attack(id) => self.try_attack(id),
//          }
//      }
//  
// @@ -494,7 +525,7 @@
//              ],
//              [1, 2, 3, 4],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          assert_eq!(game.try_move(h(3)), Ok(()));
//          assert_eq!(game.unit(1).unwrap().pos, h(3));
//          assert_eq!(spent_count(&game), 1);
// @@ -509,7 +540,7 @@
//              ],
//              [1, 2, 3, 4],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          assert_eq!(game.try_move(h(4)), Err(ActionError::OutOfReach));
//          assert_eq!(game.unit(1).unwrap().pos, h(0));
//          assert_eq!(spent_count(&game), 0);
// @@ -524,9 +555,9 @@
//              ],
//              [1, 2, 3, 4],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          game.try_move(h(1)).unwrap();
// -        game.select_die(0);
// +        assert_eq!(game.select_die(0), Err(ActionError::DieAlreadySpent));
//          assert_eq!(game.try_move(h(2)), Err(ActionError::NoDieSelected));
//      }
//  
// @@ -539,7 +570,7 @@
//              ],
//              [2, 3, 4, 5],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          assert_eq!(game.try_attack(2), Err(ActionError::DieCannotPay));
//          assert_eq!(game.unit(2).unwrap().hp, 3);
//      }
// @@ -553,7 +584,7 @@
//              ],
//              [3, 3, 4, 5],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          assert_eq!(game.try_attack(2), Err(ActionError::NotAnAdjacentEnemy));
//          assert_eq!(game.unit(2).unwrap().hp, 3);
//      }
// @@ -567,10 +598,10 @@
//              ],
//              [3, 6, 1, 1],
//          );
// -        game.select_die(0);
// +        game.select_die(0).unwrap();
//          game.try_attack(2).unwrap();
//          assert_eq!(game.unit(2).unwrap().hp, 2);
// -        game.select_die(1);
// +        game.select_die(1).unwrap();
//          game.try_attack(2).unwrap();
//          assert!(game.unit(2).is_none(), "drone destroyed");
//          assert_eq!(game.phase, Phase::Victory);
// --- a/src/hud.rs	2026-11-21 21:15:58.749001752 -0600
// +++ b/src/hud.rs	2026-11-21 21:20:07.860399814 -0600
// @@ -2,9 +2,7 @@
//  
//  use macroquad::math::{Rect, Vec2, vec2};
//  
// -use crate::game::{Game, Phase, UnitId};
// -use crate::hex::Hex;
// -use crate::rng::Rng;
// +use crate::game::{Command, Game, Phase};
//  use crate::view::{Canvas, Pick, View};
//  
//  /// Everything the HUD occupies, derived from the live window size. Drawing and hit-testing
// @@ -79,26 +77,6 @@
//      }
//  }
//  
// -#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// -pub enum Command {
// -    SelectDie(usize),
// -    EndActivation,
// -    Move(Hex),
// -    Attack(UnitId),
// -}
// -
// -impl Command {
// -    pub fn apply(self, game: &mut Game, rng: &mut impl Rng) {
// -        // Invalid commands are ignored; the highlights already show what is legal.
// -        match self {
// -            Command::SelectDie(i) => game.select_die(i),
// -            Command::EndActivation => game.end_activation(rng),
// -            Command::Move(h) => drop(game.try_move(h)),
// -            Command::Attack(id) => drop(game.try_attack(id)),
// -        }
// -    }
// -}
// -
//  /// What the cursor means this frame. Resolved once, used for both hover feedback and clicks.
//  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//  pub enum Aim {
// @@ -136,7 +114,7 @@
//      use super::*;
//      use crate::game::{Die, Kind, Unit, stats};
//      use macroquad::math::vec3;
// -    use crate::hex::Board;
// +    use crate::hex::{Board, Hex};
//      use crate::rng::doubles::Zero;
//      use crate::view::{CameraInput, Framing, OrbitCamera, unit_sphere, world_of};
//  
// @@ -225,7 +203,7 @@
//                  let click = |game: &mut Game, p: Vec2| {
//                      let cmd = Aim::resolve(p, &hud, &view, game).click();
//                      if let Some(c) = cmd {
// -                        c.apply(game, &mut Zero);
// +                        let _ = game.apply(c, &mut Zero);
//                      }
//                      cmd
//                  };
// @@ -259,7 +237,7 @@
//  
//          for p in [hud.dice[0].center(), view.project(unit_sphere(target).0 + vec3(0.0, 0.5, 0.0)).unwrap()] {
//              if let Some(cmd) = Aim::resolve(p, &hud, &view, &game).click() {
// -                cmd.apply(&mut game, &mut Zero);
// +                let _ = game.apply(cmd, &mut Zero);
//              }
//          }
//          assert!(game.unit(1).is_none_or(|u| u.hp < stats(Kind::Drone).max_hp), "drone took the hit");
// --- a/src/main.rs	2026-11-21 21:15:58.749013657 -0600
// +++ b/src/main.rs	2026-11-21 21:15:58.763722352 -0600
// @@ -1,25 +1,9 @@
// -mod game;
// -mod hex;
// -mod hud;
// -mod map;
// -mod render;
// -mod rng;
// -mod view;
// -
// -use game::{Game, Phase};
// -use hud::{Aim, Command, HudLayout};
// +use hex_crawler::game::{Command, Game, Phase};
// +use hex_crawler::hud::{Aim, HudLayout};
// +use hex_crawler::render::{SKY, SphereMesh, draw_hud, draw_nameplates, draw_world};
// +use hex_crawler::rng::QuadRng;
// +use hex_crawler::view::{CameraInput, Framing, OrbitCamera};
//  use macroquad::prelude::*;
// -use render::{SKY, SphereMesh, draw_hud, draw_nameplates, draw_world};
// -use rng::Rng;
// -use view::{CameraInput, Framing, OrbitCamera};
// -
// -struct MacroRng;
// -
// -impl Rng for MacroRng {
// -    fn below(&mut self, n: u32) -> u32 {
// -        macroquad::rand::gen_range(0, n)
// -    }
// -}
//  
//  fn window_conf() -> Conf {
//      Conf {
// @@ -82,8 +66,7 @@
//      };
//      let seed = std::env::var("HEX_CRAWLER_SEED").ok().map(|s| parse_seed(&s).expect("HEX_CRAWLER_SEED=<u64>")).unwrap_or_else(clock);
//      eprintln!("seed {seed}");
// -    macroquad::rand::srand(seed);
// -    let mut rng = MacroRng;
// +    let mut rng = QuadRng::seeded(seed);
//      let mut game = Game::new(&mut rng);
//      let spheres = SphereMesh::new(12, 20);
//      let probe = std::env::var("HEX_CRAWLER_PROBE").ok().map(|s| parse_probe(&s).expect("HEX_CRAWLER_PROBE=yaw,pitch,zoom"));
// @@ -115,7 +98,8 @@
//              let command = read_keyboard_command(&game)
//                  .or_else(|| is_mouse_button_pressed(MouseButton::Left).then(|| aim.click()).flatten());
//              if let Some(c) = command {
// -                c.apply(&mut game, &mut rng);
// +                // Invalid commands are ignored; the highlights already show what is legal.
// +                let _ = game.apply(c, &mut rng);
//              }
//          }
//          game.update(get_frame_time(), &mut rng);
// --- a/src/rng.rs	2026-11-21 21:15:58.749052688 -0600
// +++ b/src/rng.rs	2026-11-21 21:15:58.763671854 -0600
// @@ -22,6 +22,26 @@
//      }
//  }
//  
// +/// The generator behind both the window and the playtest harness: macroquad's PCG, one instance
// +/// per game instead of the process-global state. `QuadRng::seeded(s)` draws exactly what
// +/// `macroquad::rand::srand(s)` followed by `gen_range(0, n)` draws, so a harness seed and
// +/// `HEX_CRAWLER_SEED` produce the same map and opening.
// +pub struct QuadRng(macroquad::rand::RandGenerator);
// +
// +impl QuadRng {
// +    pub fn seeded(seed: u64) -> QuadRng {
// +        let g = macroquad::rand::RandGenerator::new();
// +        g.srand(seed);
// +        QuadRng(g)
// +    }
// +}
// +
// +impl Rng for QuadRng {
// +    fn below(&mut self, n: u32) -> u32 {
// +        self.0.gen_range(0, n)
// +    }
// +}
// +
//  #[cfg(test)]
//  pub mod doubles {
//      use super::Rng;
// @@ -74,6 +94,17 @@
//      }
//  
//      #[test]
// +    fn quad_rng_replays_the_global_macroquad_stream() {
// +        for seed in [0, 1, 42, u64::MAX] {
// +            macroquad::rand::srand(seed);
// +            let mut mine = super::QuadRng::seeded(seed);
// +            for n in [6, 6, 2, 100, 7] {
// +                assert_eq!(mine.below(n), macroquad::rand::gen_range(0, n), "seed {seed}");
// +            }
// +        }
// +    }
// +
// +    #[test]
//      fn choose_returns_none_on_empty_and_an_element_otherwise() {
//          assert_eq!(Script(vec![]).choose::<u8>(&[]), None);
//          assert_eq!(Script(vec![4]).choose(&[10, 20, 30]), Some(&20));

// =====================================================================================
// file: src/lib.rs
// =====================================================================================
pub mod game;
pub mod hex;
pub mod hud;
pub mod invariants;
pub mod map;
pub mod render;
pub mod rng;
pub mod sim;
pub mod view;

// =====================================================================================
// file: src/bin/sim.rs
// =====================================================================================
fn main() -> std::process::ExitCode {
    hex_crawler::sim::cli_main()
}

// =====================================================================================
// file: src/invariants.rs
// =====================================================================================
// What must hold of a `Game` after every step (`check_state`) and across every step
// (`check_step`). Pure reads of the public game; no harness types. The playtest harness is the
// main caller, but scenario tests and a debug-build window may call it too.
// 
// Each violation is its own variant so a report can say *which* rule broke. The enum is declared
// through `violations!` so the variant list, `name()` and `ALL_NAMES` cannot drift apart.

use std::collections::{HashMap, HashSet};

use crate::game::{ActionError, Command, DICE_PER_ACTIVATION, Game, Kind, Phase, UnitId, stats};
use crate::hex::{Hex, Terrain};

macro_rules! violations {
    ($($(#[$doc:meta])* $name:ident $({ $($f:ident : $t:ty),* $(,)? })?),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum Violation { $($(#[$doc])* $name $({ $($f: $t),* })?),* }
        impl Violation {
            /// Stable identifier used to cluster failures in reports.
            pub fn name(&self) -> &'static str {
                match self { $(Violation::$name { .. } => stringify!($name)),* }
            }
            pub const ALL_NAMES: &'static [&'static str] = &[$(stringify!($name)),*];
        }
    };
}

violations! {
    // ---- state: true of any game at rest -------------------------------------------------
    DuplicateUnitId { id: UnitId },
    DuplicatePosition { a: UnitId, b: UnitId, at: Hex },
    OffBoard { unit: UnitId, at: Hex },
    OnBlockedHex { unit: UnitId, at: Hex },
    HpNotPositive { unit: UnitId, hp: i32 },
    HpAboveMax { unit: UnitId, hp: i32, max: i32 },
    ActiveUnitMissing { unit: UnitId },
    ActiveUnitWrongKind { unit: UnitId, found: Kind },
    WrongDiceCount { found: usize },
    SelectedDieInvalid { index: usize },
    InitiativeCorrupt { detail: &'static str },
    TerminalMismatch { explorers: usize, drones: usize },
    // ---- step: true of a (before, step, after) triple -------------------------------------
    RoundWentBackwards { before: u32, after: u32 },
    UnitAppeared { id: UnitId },
    HpIncreased { unit: UnitId, before: i32, after: i32 },
    RejectedCommandChangedState,
    WrongUnitMoved { unit: UnitId },
    MovedTooFar { unit: UnitId, steps: u32, allowed: u32 },
    UnexpectedDamage { unit: UnitId, amount: i32 },
}

/// One thing that happened between two snapshots.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    /// The active explorer's policy issued `cmd`; the game answered `result`.
    Command { actor: UnitId, cmd: Command, result: Result<(), ActionError> },
    /// The active drone acted (one `Game::update` with an elapsed timer).
    Enemy { actor: UnitId },
}

#[derive(Clone, Debug, PartialEq)]
struct SnapUnit {
    id: UnitId,
    kind: Kind,
    pos: Hex,
    hp: i32,
}

/// Everything `check_step` compares. Cheap: eight units and the phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    units: Vec<SnapUnit>,
    round: u32,
    index: usize,
    phase: Phase,
}

impl Snapshot {
    pub fn of(game: &Game) -> Snapshot {
        Snapshot {
            units: game.units.iter().map(|u| SnapUnit { id: u.id, kind: u.kind, pos: u.pos, hp: u.hp }).collect(),
            round: game.round.number,
            index: game.round.index,
            phase: game.phase.clone(),
        }
    }

    fn unit(&self, id: UnitId) -> Option<&SnapUnit> {
        self.units.iter().find(|u| u.id == id)
    }
}

pub fn check_state(game: &Game) -> Result<(), Violation> {
    let mut ids = HashSet::new();
    let mut spots: HashMap<Hex, UnitId> = HashMap::new();
    for u in &game.units {
        if !ids.insert(u.id) {
            return Err(Violation::DuplicateUnitId { id: u.id });
        }
        match game.board.terrain(u.pos) {
            None => return Err(Violation::OffBoard { unit: u.id, at: u.pos }),
            Some(Terrain::Blocked) => return Err(Violation::OnBlockedHex { unit: u.id, at: u.pos }),
            Some(Terrain::Open) => {}
        }
        if let Some(&other) = spots.get(&u.pos) {
            return Err(Violation::DuplicatePosition { a: other, b: u.id, at: u.pos });
        }
        spots.insert(u.pos, u.id);
        let max = stats(u.kind).max_hp;
        if u.hp <= 0 {
            return Err(Violation::HpNotPositive { unit: u.id, hp: u.hp });
        }
        if u.hp > max {
            return Err(Violation::HpAboveMax { unit: u.id, hp: u.hp, max });
        }
    }
    let count = |k: Kind| game.units.iter().filter(|u| u.kind == k).count();
    let (explorers, drones) = (count(Kind::Explorer), count(Kind::Drone));
    let mismatch = Violation::TerminalMismatch { explorers, drones };
    match &game.phase {
        Phase::Victory if drones != 0 => Err(mismatch),
        Phase::Defeat if explorers != 0 => Err(mismatch),
        Phase::Victory | Phase::Defeat => Ok(()),
        Phase::ExplorerActivation { unit, dice, selected_die } => {
            if explorers == 0 || drones == 0 {
                return Err(mismatch);
            }
            check_active(game, *unit, Kind::Explorer)?;
            if dice.len() != DICE_PER_ACTIVATION {
                return Err(Violation::WrongDiceCount { found: dice.len() });
            }
            match selected_die {
                Some(i) if dice.get(*i).is_none_or(|d| d.spent) => Err(Violation::SelectedDieInvalid { index: *i }),
                _ => Ok(()),
            }
        }
        Phase::EnemyActivation { unit, .. } => {
            if explorers == 0 || drones == 0 {
                return Err(mismatch);
            }
            check_active(game, *unit, Kind::Drone)
        }
    }
}

/// The active unit is alive, of the right kind, and is the unit the initiative order points at.
fn check_active(game: &Game, unit: UnitId, want: Kind) -> Result<(), Violation> {
    let u = game.unit(unit).ok_or(Violation::ActiveUnitMissing { unit })?;
    if u.kind != want {
        return Err(Violation::ActiveUnitWrongKind { unit, found: u.kind });
    }
    let order = &game.round.order;
    if order.iter().collect::<HashSet<_>>().len() != order.len() {
        return Err(Violation::InitiativeCorrupt { detail: "duplicate id in order" });
    }
    if order.get(game.round.index) != Some(&unit) {
        return Err(Violation::InitiativeCorrupt { detail: "index does not point at the active unit" });
    }
    Ok(())
}

pub fn check_step(before: &Snapshot, step: &Step, after: &Snapshot) -> Result<(), Violation> {
    if after.round < before.round {
        return Err(Violation::RoundWentBackwards { before: before.round, after: after.round });
    }
    if matches!(step, Step::Command { result: Err(_), .. }) {
        return if before == after { Ok(()) } else { Err(Violation::RejectedCommandChangedState) };
    }
    for u in &after.units {
        let was = before.unit(u.id).ok_or(Violation::UnitAppeared { id: u.id })?;
        if u.hp > was.hp {
            return Err(Violation::HpIncreased { unit: u.id, before: was.hp, after: u.hp });
        }
    }
    // Hp lost this step; a unit that vanished lost everything it had.
    let lost = |was: &SnapUnit| was.hp - after.unit(was.id).map_or(0, |u| u.hp);
    let may_lose = |was: &SnapUnit, n: i32| {
        n == 0
            || match step {
                Step::Command { cmd: Command::Attack(target), .. } => was.id == *target && (1..=2).contains(&n),
                Step::Enemy { .. } => was.kind == Kind::Explorer && n == 1,
                Step::Command { .. } => false,
            }
    };
    let mover = match step {
        Step::Command { cmd: Command::Move(_), actor, .. } | Step::Enemy { actor } => Some(*actor),
        Step::Command { .. } => None,
    };
    for was in &before.units {
        let amount = lost(was);
        if !may_lose(was, amount) {
            return Err(Violation::UnexpectedDamage { unit: was.id, amount });
        }
        let moved = after.unit(was.id).is_some_and(|a| a.pos != was.pos);
        if moved && mover != Some(was.id) {
            return Err(Violation::WrongUnitMoved { unit: was.id });
        }
        if let (true, Some(a)) = (mover == Some(was.id), after.unit(was.id)) {
            let (steps, allowed) = (was.pos.distance(a.pos), stats(was.kind).move_hexes);
            if steps > allowed {
                return Err(Violation::MovedTooFar { unit: was.id, steps, allowed });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::doubles::Lcg;

    fn fresh() -> Game {
        Game::new(&mut Lcg(5))
    }

    fn active_dice(g: &mut Game) -> &mut Vec<crate::game::Die> {
        match &mut g.phase {
            Phase::ExplorerActivation { dice, .. } => dice,
            other => panic!("fresh game should open on an explorer, got {other:?}"),
        }
    }

    /// Every state violation, each produced by one deliberate corruption of a healthy game.
    type Corruption = (&'static str, fn(&mut Game));
    const CORRUPTIONS: &[Corruption] = &[
        ("DuplicateUnitId", |g| g.units[1].id = g.units[0].id),
        ("DuplicatePosition", |g| g.units[1].pos = g.units[0].pos),
        ("OffBoard", |g| g.units[0].pos = Hex::new(9_999, 9_999)),
        ("OnBlockedHex", |g| {
            let wall = g.board.cells().find(|(_, c)| c.terrain == Terrain::Blocked).expect("maps have walls").0;
            g.units[0].pos = wall;
        }),
        ("HpNotPositive", |g| g.units[0].hp = 0),
        ("HpAboveMax", |g| g.units[0].hp = 99),
        ("ActiveUnitMissing", |g| {
            let id = g.active_unit().unwrap();
            g.units.retain(|u| u.id != id);
        }),
        ("ActiveUnitWrongKind", |g| {
            let id = g.active_unit().unwrap();
            let u = g.units.iter_mut().find(|u| u.id == id).unwrap();
            (u.kind, u.hp) = (Kind::Drone, 3); // a drone's hp, so only the kind is wrong
        }),
        ("WrongDiceCount", |g| {
            active_dice(g).pop();
        }),
        ("SelectedDieInvalid", |g| {
            if let Phase::ExplorerActivation { selected_die, .. } = &mut g.phase {
                *selected_die = Some(9);
            }
        }),
        ("InitiativeCorrupt", |g| g.round.index = 99),
        ("TerminalMismatch", |g| g.phase = Phase::Victory),
    ];

    #[test]
    fn the_checker_catches_each_deliberate_corruption_under_its_own_name() {
        assert!(check_state(&fresh()).is_ok());
        for (name, corrupt) in CORRUPTIONS {
            let mut g = fresh();
            corrupt(&mut g);
            let err = check_state(&g).expect_err(name);
            assert_eq!(err.name(), *name, "{err:?}");
        }
    }

    #[test]
    fn every_state_violation_has_a_corruption_and_every_step_violation_a_case_below() {
        const STEP_NAMES: &[&str] = &[
            "RoundWentBackwards", "UnitAppeared", "HpIncreased", "RejectedCommandChangedState",
            "WrongUnitMoved", "MovedTooFar", "UnexpectedDamage",
        ];
        let mut covered: Vec<&str> = CORRUPTIONS.iter().map(|(n, _)| *n).chain(STEP_NAMES.iter().copied()).collect();
        covered.sort();
        let mut all = Violation::ALL_NAMES.to_vec();
        all.sort();
        assert_eq!(covered, all, "a violation was added without a corruption or a step case");
    }

    #[test]
    fn the_checker_catches_each_step_violation() {
        let g = fresh();
        let before = Snapshot::of(&g);
        let id = g.active_unit().unwrap();
        let mover = Step::Command { actor: id, cmd: Command::Move(Hex::new(0, 0)), result: Ok(()) };
        let rejected = Step::Command { actor: id, cmd: Command::SelectDie(0), result: Err(ActionError::NoSuchDie) };
        let check = |tweak: &dyn Fn(&mut Snapshot), step: &Step| {
            let mut after = before.clone();
            tweak(&mut after);
            check_step(&before, step, &after).expect_err("tweaked").name()
        };
        assert_eq!(check(&|s| s.round = 0, &mover), "RoundWentBackwards"); // fresh game is in round 1
        assert_eq!(check(&|s| s.units[0].hp += 1, &mover), "HpIncreased");
        assert_eq!(check(&|s| s.units.push(SnapUnit { id: 99, kind: Kind::Drone, pos: Hex::new(0, 0), hp: 1 }), &mover), "UnitAppeared");
        assert_eq!(check(&|s| s.index += 1, &rejected), "RejectedCommandChangedState");
        assert_eq!(check(&|s| s.units[1].pos = Hex::new(500, 500), &mover), "WrongUnitMoved");
        assert_eq!(check(&|s| s.units.iter_mut().find(|u| u.id == id).unwrap().pos = Hex::new(500, 500), &mover), "MovedTooFar");
        assert_eq!(check(&|s| s.units[2].hp -= 1, &mover), "UnexpectedDamage");
    }
}

// =====================================================================================
// file: src/sim/mod.rs
// =====================================================================================
// Headless playtest harness: plays whole games with a `Policy` in the explorer seat, checks
// `invariants` after every step, and reports what happened over thousands of seeds.
// 
// Callers need three things: `run_campaign` (many games -> `Report`), `play_game`/`replay` (one
// game, optionally traced), and the `Policy` trait (to add an AI). Everything else is private.

mod campaign;
mod cli;
mod play;
mod policy;
mod report;
mod tally;
mod trace;
mod types;

pub use campaign::{Campaign, run_campaign};
pub use cli::main as cli_main;
pub use play::{Replay, play_game, replay};
pub use policy::{Contract, Policy, PolicyRng, REGISTRY, View};
pub use report::Report;
pub use tally::Tally;
pub use trace::{Event, Trace};
pub use types::{Class, Failure, GameRecord, GameSpec, Limits, Outcome, game_seed};

// =====================================================================================
// file: src/sim/types.rs
// =====================================================================================
use std::fmt;

use super::policy::Policy;
use crate::game::{ActionError, Command, UnitId};
use crate::invariants::Violation;

/// One game to play: the seed fixes the map, the opening dice and every later world draw; the
/// policy supplies the explorer's choices. `(seed, policy, limits)` determines the whole game.
#[derive(Clone, Copy)]
pub struct GameSpec<'p> {
    pub seed: u64,
    pub policy: &'p dyn Policy,
}

/// Budgets that turn "never ends" into a classified failure instead of a hang.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The game is still running when this round ends -> `Failure::RoundCap`.
    pub max_rounds: u32,
    /// This many consecutive rounds with no hp lost and no unit removed -> `Failure::Stall`.
    pub stall_rounds: u32,
    /// Commands one explorer may issue in one activation (legal play needs at most 9).
    pub max_commands: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { max_rounds: 100, stall_rounds: 25, max_commands: 64 }
    }
}

impl fmt::Display for Limits {
    /// The flags that reproduce these limits, as they appear in a replay command.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "--max-rounds {} --stall-rounds {} --max-commands {}", self.max_rounds, self.stall_rounds, self.max_commands)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Victory,
    Defeat,
    Failed(Failure),
}

/// Everything that is not a legitimate end of a game. Each variant is its own report class.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// Balance signal: the game outlived `Limits::max_rounds`.
    RoundCap { round: u32 },
    /// Balance signal: nobody was hurt for `quiet_rounds` rounds (kiting, body-blocking).
    Stall { round: u32, quiet_rounds: u32 },
    /// The policy never ended an activation within `Limits::max_commands`.
    ActivationOverrun { unit: UnitId, commands: u32 },
    /// A `Contract::Legal` policy issued a command the game rejected: a bug in the policy, or in
    /// the game's own idea of what is legal (`View::legal` is built from the game's queries).
    IllegalCommand { cmd: Command, error: ActionError },
    /// A rule of the game broke; see `invariants::Violation`.
    Invariant(Violation),
    /// The game or the policy panicked. `location` is `file:line` when the harness hook saw it.
    Panic { message: String, location: Option<String> },
}

/// Fieldless twin of `Outcome`/`Failure`, for counting and column order. `ALL` is the single list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Victory,
    Defeat,
    RoundCap,
    Stall,
    ActivationOverrun,
    IllegalCommand,
    Invariant,
    Panic,
}

impl Class {
    pub const ALL: [Class; 8] = [
        Class::Victory,
        Class::Defeat,
        Class::RoundCap,
        Class::Stall,
        Class::ActivationOverrun,
        Class::IllegalCommand,
        Class::Invariant,
        Class::Panic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Class::Victory => "Victory",
            Class::Defeat => "Defeat",
            Class::RoundCap => "RoundCap",
            Class::Stall => "Stall",
            Class::ActivationOverrun => "ActivationOverrun",
            Class::IllegalCommand => "IllegalCommand",
            Class::Invariant => "Invariant",
            Class::Panic => "Panic",
        }
    }

    /// A game ended by the rules.
    pub fn is_finished(self) -> bool {
        matches!(self, Class::Victory | Class::Defeat)
    }

    /// Something in the code is wrong. `cargo test` and the CLI exit code gate on these.
    pub fn is_bug(self) -> bool {
        matches!(self, Class::ActivationOverrun | Class::IllegalCommand | Class::Invariant | Class::Panic)
    }
}

impl Outcome {
    pub fn class(&self) -> Class {
        match self {
            Outcome::Victory => Class::Victory,
            Outcome::Defeat => Class::Defeat,
            Outcome::Failed(f) => f.class(),
        }
    }
}

impl Failure {
    pub fn class(&self) -> Class {
        match self {
            Failure::RoundCap { .. } => Class::RoundCap,
            Failure::Stall { .. } => Class::Stall,
            Failure::ActivationOverrun { .. } => Class::ActivationOverrun,
            Failure::IllegalCommand { .. } => Class::IllegalCommand,
            Failure::Invariant(_) => Class::Invariant,
            Failure::Panic { .. } => Class::Panic,
        }
    }

    /// What distinct failures of one class are clustered by in a report: the same rule, the same
    /// panic site, the same rejected-command shape. Never contains seeds, hexes or round numbers.
    pub fn signature(&self) -> String {
        match self {
            Failure::RoundCap { .. } | Failure::Stall { .. } | Failure::ActivationOverrun { .. } => String::new(),
            Failure::IllegalCommand { cmd, error } => format!("{} -> {error:?}", command_name(cmd)),
            Failure::Invariant(v) => v.name().to_string(),
            Failure::Panic { message, location } => location.clone().unwrap_or_else(|| message.chars().filter(|c| !c.is_ascii_digit()).collect()),
        }
    }
}

fn command_name(cmd: &Command) -> &'static str {
    match cmd {
        Command::SelectDie(_) => "SelectDie",
        Command::EndActivation => "EndActivation",
        Command::Move(_) => "Move",
        Command::Attack(_) => "Attack",
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::RoundCap { round } => write!(f, "still running after round {round}"),
            Failure::Stall { round, quiet_rounds } => write!(f, "no damage for {quiet_rounds} rounds (round {round})"),
            Failure::ActivationOverrun { unit, commands } => write!(f, "unit {unit} issued {commands} commands without ending its activation"),
            Failure::IllegalCommand { cmd, error } => write!(f, "{cmd:?} rejected: {error:?}"),
            Failure::Invariant(v) => write!(f, "{v:?}"),
            Failure::Panic { message, location } => write!(f, "panic at {}: {message}", location.as_deref().unwrap_or("?")),
        }
    }
}

/// What one game left behind. Small enough to fold into a `Tally` and drop.
#[derive(Clone, Debug, PartialEq)]
pub struct GameRecord {
    pub seed: u64,
    pub outcome: Outcome,
    /// Round number when the game stopped.
    pub rounds: u32,
    /// Explorer commands plus drone activations applied.
    pub steps: u32,
    pub explorers_left: u8,
    pub explorer_hp_left: i32,
    /// Commands the game rejected (nonzero only for `Contract::Fuzz` policies, else it is a failure).
    pub rejected: u32,
}

/// Game `index` of a campaign with base seed `base`. Hashed, so neighbouring indices are not
/// neighbouring PCG states. The result is a plain `HEX_CRAWLER_SEED` value: the window shows the
/// same map and opening dice for it.
pub fn game_seed(base: u64, index: u64) -> u64 {
    splitmix64(base.wrapping_add(index.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
}

/// The seed of the policy's private stream. Different from the world stream so a policy that
/// draws more or fewer numbers cannot shift the dice.
pub(super) fn policy_stream(game_seed: u64) -> u64 {
    splitmix64(game_seed ^ 0xD1B5_4A32_D192_ED03)
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The one-line command that replays a game and prints its trace.
pub fn replay_command(policy: &str, seed: u64, limits: &Limits) -> String {
    format!("cargo run --release --bin sim -- --replay {seed} --policy {policy} {limits}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_all_lists_every_class_in_declaration_order() {
        // `Tally::by_class[class as usize]` relies on this; a new variant must be added to ALL.
        for (i, c) in Class::ALL.iter().enumerate() {
            assert_eq!(*c as usize, i, "{c:?}");
        }
        assert_eq!(Class::Panic as usize + 1, Class::ALL.len());
    }

    #[test]
    fn game_seeds_are_distinct_and_replayable_as_window_seeds() {
        let seeds: std::collections::HashSet<u64> = (0..10_000).map(|i| game_seed(0, i)).collect();
        assert_eq!(seeds.len(), 10_000);
        assert_eq!(game_seed(7, 3), game_seed(7, 3));
        assert_ne!(game_seed(7, 3), game_seed(8, 3));
    }
}

// =====================================================================================
// file: src/sim/policy.rs
// =====================================================================================
// The explorer-side AI interface and the policies that ship.

use super::types::policy_stream;
use crate::game::{Command, Die, Game, Phase, Unit, UnitId};
use crate::hex::{Board, Hex};
use crate::rng::{QuadRng, Rng};

/// How the harness treats a command the game rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    /// The policy only issues commands from `View::legal`. A rejection is `Failure::IllegalCommand`.
    Legal,
    /// The policy may issue anything (a fuzzer). Rejections are counted, and the harness checks
    /// that each one left the game untouched.
    Fuzz,
}

/// An explorer-side AI. Stateless by construction: `&self`, no memory between calls, `Sync`. A
/// game's result is therefore a pure function of `(seed, policy, limits)`: no scheduling order,
/// thread count or earlier game can change it. If a policy needs memory, it derives it from the
/// `View` (the game is the memory) or from its own `PolicyRng` draws.
///
/// Called once per command while an explorer is active; the activation ends when it returns
/// `Command::EndActivation`.
pub trait Policy: Sync {
    fn name(&self) -> &'static str;

    fn contract(&self) -> Contract {
        Contract::Legal
    }

    fn choose(&self, view: &View<'_>, rng: &mut PolicyRng) -> Command;
}

/// The policy's private random stream. A distinct type from the world's `QuadRng`, seeded from a
/// derived seed, so a policy cannot read or disturb the dice.
pub struct PolicyRng(QuadRng);

impl PolicyRng {
    pub(super) fn for_game(game_seed: u64) -> PolicyRng {
        PolicyRng(QuadRng::seeded(policy_stream(game_seed)))
    }
}

impl Rng for PolicyRng {
    fn below(&mut self, n: u32) -> u32 {
        self.0.below(n)
    }
}

/// What the human at the screen sees, and nothing more: the board, every unit, the active
/// explorer's dice, the round. It borrows the game immutably and hands out no `Game`, no world
/// rng and no hash-ordered collection, so a policy can neither mutate, cheat, nor pick up
/// per-process iteration order. Only the harness can construct one.
pub struct View<'g> {
    game: &'g Game,
    me: UnitId,
    legal: Vec<Command>,
}

impl<'g> View<'g> {
    /// Panics unless an explorer is active (the harness only asks then).
    pub(super) fn new(game: &'g Game) -> View<'g> {
        let Phase::ExplorerActivation { unit, .. } = game.phase else { panic!("View::new outside an explorer activation") };
        View { game, me: unit, legal: legal_commands(game) }
    }

    /// The active explorer.
    pub fn me(&self) -> &Unit {
        self.game.unit(self.me).expect("active unit is alive (invariant)")
    }

    pub fn board(&self) -> &Board {
        &self.game.board
    }

    /// Every living unit, in the game's own (id-ascending-by-construction) order.
    pub fn units(&self) -> &[Unit] {
        &self.game.units
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.game.unit(id)
    }

    pub fn drones(&self) -> impl Iterator<Item = &Unit> {
        self.game.units.iter().filter(|u| u.kind == crate::game::Kind::Drone)
    }

    pub fn dice(&self) -> &[Die] {
        match &self.game.phase {
            Phase::ExplorerActivation { dice, .. } => dice,
            _ => unreachable!("constructed during an explorer activation"),
        }
    }

    pub fn selected_die(&self) -> Option<usize> {
        match &self.game.phase {
            Phase::ExplorerActivation { selected_die, .. } => *selected_die,
            _ => unreachable!("constructed during an explorer activation"),
        }
    }

    pub fn round(&self) -> u32 {
        self.game.round.number
    }

    /// Every command the game will accept right now, in a deterministic order: `SelectDie` by
    /// index, `Attack` by unit id, `Move` by hex, then `EndActivation` (always last, always legal).
    pub fn legal(&self) -> &[Command] {
        &self.legal
    }
}

/// Legality comes from the game's own queries (`move_targets`, `attack_targets`), not from a
/// second copy of the rules, and is sorted here once so no policy ever sees `HashSet` order.
fn legal_commands(game: &Game) -> Vec<Command> {
    let Phase::ExplorerActivation { dice, selected_die, .. } = &game.phase else { return Vec::new() };
    let mut out: Vec<Command> = dice
        .iter()
        .enumerate()
        .filter(|(i, d)| !d.spent && Some(*i) != *selected_die)
        .map(|(i, _)| Command::SelectDie(i))
        .collect();
    let mut attacks = game.attack_targets();
    attacks.sort();
    out.extend(attacks.into_iter().map(Command::Attack));
    let mut moves: Vec<Hex> = game.move_targets().into_iter().collect();
    moves.sort();
    out.extend(moves.into_iter().map(Command::Move));
    out.push(Command::EndActivation);
    out
}

// ---- shipped policies ------------------------------------------------------------------------

/// Uniform random play: pick a kind of action that is available (select / attack / move), then
/// one of its commands, and end the activation only when nothing else is legal or one time in
/// eight. The floor: if `random` wins often the game is too easy; if it trips an invariant, a
/// human could too.
pub struct Random;

impl Policy for Random {
    fn name(&self) -> &'static str {
        "random"
    }

    fn choose(&self, view: &View<'_>, rng: &mut PolicyRng) -> Command {
        let acts: Vec<Command> = view.legal().iter().copied().filter(|c| *c != Command::EndActivation).collect();
        if acts.is_empty() || rng.below(8) == 0 {
            return Command::EndActivation;
        }
        let kind = |c: &Command| std::mem::discriminant(c);
        let mut kinds: Vec<_> = acts.iter().map(kind).collect();
        kinds.dedup(); // `legal()` is grouped by kind, so adjacent duplicates are the only ones
        let k = *rng.choose(&kinds).expect("acts is nonempty");
        let of_kind: Vec<Command> = acts.into_iter().filter(|c| kind(c) == k).collect();
        *rng.choose(&of_kind).expect("kind came from acts")
    }
}

/// Close in and kill: attack whenever a die can (weakest drone first), otherwise spend the
/// smallest die to step toward the nearest drone and keep big dice for the strike. Never retreats.
/// Straight-line distance, like the drones' own target choice; it can wedge on walls, which the
/// `Stall` class will show.
pub struct Greedy;

impl Policy for Greedy {
    fn name(&self) -> &'static str {
        "greedy"
    }

    fn choose(&self, view: &View<'_>, _rng: &mut PolicyRng) -> Command {
        let legal = view.legal();
        let gap = |h: Hex| view.drones().map(|d| d.pos.distance(h)).min();

        // 1. A strike is available: weakest drone, then lowest id.
        let strike = legal
            .iter()
            .filter_map(|c| match c {
                Command::Attack(id) => Some((view.unit(*id)?.hp, *id, *c)),
                _ => None,
            })
            .min_by_key(|&(hp, id, _)| (hp, id));
        if let Some((_, _, cmd)) = strike {
            return cmd;
        }

        // 2. Not next to a drone, with a die in hand: step to the legal hex nearest a drone, or
        //    give up the activation if no hex is nearer (re-selecting dice here would loop).
        let adjacent = gap(view.me().pos) == Some(1);
        if view.selected_die().is_some() && !adjacent {
            let best = legal.iter().filter_map(|c| if let Command::Move(h) = c { Some(*h) } else { None }).min_by_key(|&h| (gap(h), h));
            return match best.filter(|&h| gap(h) < gap(view.me().pos)) {
                Some(h) => Command::Move(h),
                None => Command::EndActivation,
            };
        }

        // 3. Pick the next die. Next to a drone: the biggest die that can strike (>= 3).
        //    Otherwise: the smallest die, to move with.
        let dice = view.dice();
        let pickable = legal.iter().filter_map(|c| if let Command::SelectDie(i) = c { Some((*i, dice[*i].value)) } else { None });
        let pick = if adjacent {
            pickable.filter(|&(_, v)| v >= 3).max_by_key(|&(i, v)| (v, std::cmp::Reverse(i)))
        } else {
            pickable.min_by_key(|&(i, v)| (v, i))
        };
        pick.map_or(Command::EndActivation, |(i, _)| Command::SelectDie(i))
    }
}

/// Never does anything. The difficulty floor, and the cheapest proof that `Defeat` is reachable.
pub struct Idle;

impl Policy for Idle {
    fn name(&self) -> &'static str {
        "idle"
    }

    fn choose(&self, _: &View<'_>, _: &mut PolicyRng) -> Command {
        Command::EndActivation
    }
}

/// Issues arbitrary commands, mostly illegal, to probe the game's rejection paths: out-of-range
/// dice, off-board hexes, dead ids, commands in the wrong phase. A third of its commands end the
/// activation, so activations stay short.
pub struct Chaos;

impl Policy for Chaos {
    fn name(&self) -> &'static str {
        "chaos"
    }

    fn contract(&self) -> Contract {
        Contract::Fuzz
    }

    fn choose(&self, view: &View<'_>, rng: &mut PolicyRng) -> Command {
        match rng.below(6) {
            0 | 1 => Command::EndActivation,
            2 => Command::SelectDie(rng.below(8) as usize),
            3 => Command::Move(Hex::new(rng.below(60) as i32 - 30, rng.below(60) as i32 - 30)),
            4 => Command::Attack(rng.below(12)),
            _ => *rng.choose(view.legal()).expect("EndActivation is always legal"),
        }
    }
}

// ---- registry: the one list ------------------------------------------------------------------

/// Every policy the CLI knows. Adding a policy is one `impl Policy` and one entry here; the CLI's
/// `--policy` names, `--policy all` and the default set all derive from this list.
pub static REGISTRY: &[&dyn Policy] = &[&Random, &Greedy, &Idle, &Chaos];

pub(super) fn lookup(name: &str) -> Option<&'static dyn Policy> {
    REGISTRY.iter().copied().find(|p| p.name() == name)
}

/// What a bare `sim --games N` plays: every policy that keeps to the legal commands.
pub(super) fn defaults() -> Vec<&'static dyn Policy> {
    REGISTRY.iter().copied().filter(|p| p.contract() == Contract::Legal).collect()
}

// =====================================================================================
// file: src/sim/play.rs
// =====================================================================================
// One game, end to end: the step loop. The only place that owns a `Game` during play.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::policy::{Contract, PolicyRng, View};
use super::trace::{Event, Trace, ascii_map};
use super::types::{Failure, GameRecord, GameSpec, Limits, Outcome};
use crate::game::{Game, Kind, Phase};
use crate::invariants::{self, Snapshot, Step};
use crate::rng::QuadRng;

/// `Game::update` with an infinite elapsed time: the drone's 0.7 s delay has run out.
const HEADLESS_DT: f32 = f32::INFINITY;

/// Plays one game to a terminal phase or a classified failure. Never panics, never hangs on a
/// policy that will not end its turn; a panic inside the game or policy becomes `Failure::Panic`.
pub fn play_game(spec: GameSpec<'_>, limits: &Limits, trace: &mut Trace) -> GameRecord {
    play_tampered(spec, limits, trace, &mut |_, _| {})
}

pub struct Replay {
    pub record: GameRecord,
    pub trace: Trace,
}

/// `play_game` with the trace switched on: what `--replay` prints.
pub fn replay(spec: GameSpec<'_>, limits: &Limits) -> Replay {
    let mut trace = Trace::On(Vec::new());
    let record = play_game(spec, limits, &mut trace);
    Replay { record, trace }
}

/// Fault-injection seam: `tamper(game, step_no)` runs before each step. Production passes a no-op;
/// tests pass closures that corrupt the game or panic, to prove each failure class is detected
/// and reported as itself.
pub(super) fn play_tampered(
    spec: GameSpec<'_>,
    limits: &Limits,
    trace: &mut Trace,
    tamper: &mut dyn FnMut(&mut Game, u32),
) -> GameRecord {
    let mut run = Run::default(); // lives outside the unwind boundary, so a panic still has a state to describe
    let caught = catch_unwind(AssertUnwindSafe(|| drive(spec, limits, trace, tamper, &mut run)));
    let outcome = match caught {
        Ok(Ok(terminal)) => terminal,
        Ok(Err(failure)) => Outcome::Failed(failure),
        Err(payload) => Outcome::Failed(Failure::Panic { message: panic_message(payload.as_ref()), location: LAST_PANIC_SITE.with(|s| s.borrow_mut().take()) }),
    };
    let game = run.game.as_ref();
    trace.push(|| Event::End { outcome: outcome.clone(), rounds: game.map_or(0, |g| g.round.number), map: game.map(ascii_map) });
    GameRecord {
        seed: spec.seed,
        rounds: game.map_or(0, |g| g.round.number),
        steps: run.steps,
        explorers_left: game.map_or(0, |g| g.units.iter().filter(|u| u.kind == Kind::Explorer).count() as u8),
        explorer_hp_left: game.map_or(0, |g| g.units.iter().filter(|u| u.kind == Kind::Explorer).map(|u| u.hp).sum()),
        rejected: run.rejected,
        outcome,
    }
}

#[derive(Default)]
struct Run {
    game: Option<Game>,
    steps: u32,
    rejected: u32,
}

fn drive(
    spec: GameSpec<'_>,
    limits: &Limits,
    trace: &mut Trace,
    tamper: &mut dyn FnMut(&mut Game, u32),
    run: &mut Run,
) -> Result<Outcome, Failure> {
    let mut world = QuadRng::seeded(spec.seed); // map, dice, drone rolls: exactly the window's stream
    let mut mind = PolicyRng::for_game(spec.seed); // the policy's own stream
    let game = run.game.insert(Game::new(&mut world));
    trace.push(|| Event::Start { seed: spec.seed, policy: spec.policy.name(), map: ascii_map(game) });

    invariants::check_state(game).map_err(Failure::Invariant)?;
    let mut guard = Guard::new(limits, game);
    let mut before = Snapshot::of(game);
    let mut logged = game.log.len();

    loop {
        match game.phase {
            Phase::Victory => return Ok(Outcome::Victory),
            Phase::Defeat => return Ok(Outcome::Defeat),
            _ => {}
        }
        tamper(game, run.steps);

        // ---- one step -------------------------------------------------------------------
        let step = match game.phase {
            Phase::ExplorerActivation { unit: actor, .. } => {
                let cmd = spec.policy.choose(&View::new(game), &mut mind);
                trace.push(|| Event::Command { round: game.round.number, actor, cmd });
                let result = game.apply(cmd, &mut world);
                Step::Command { actor, cmd, result }
            }
            Phase::EnemyActivation { unit: actor, .. } => {
                trace.push(|| Event::Enemy { round: game.round.number, actor });
                game.update(HEADLESS_DT, &mut world);
                Step::Enemy { actor }
            }
            Phase::Victory | Phase::Defeat => unreachable!("returned above"),
        };
        run.steps += 1;
        for line in &game.log[logged..] {
            trace.push(|| Event::Log(line.clone()));
        }
        logged = game.log.len();

        // ---- checks: rules first (most severe), then policy conduct, then budgets ----------
        let after = Snapshot::of(game);
        invariants::check_state(game).map_err(Failure::Invariant)?;
        invariants::check_step(&before, &step, &after).map_err(Failure::Invariant)?;
        if let Step::Command { cmd, result: Err(error), .. } = step {
            trace.push(|| Event::Rejected(error));
            run.rejected += 1;
            if spec.policy.contract() == Contract::Legal {
                return Err(Failure::IllegalCommand { cmd, error });
            }
        }
        guard.observe(game, &step)?;
        before = after;
    }
}

/// Round cap, stall detection and the per-activation command budget. Pure bookkeeping over
/// what it is shown; owns no game state.
struct Guard {
    limits: Limits,
    round: u32,
    marker: (usize, i32),
    quiet_rounds: u32,
    activation: (u32, usize),
    commands: u32,
}

impl Guard {
    fn new(limits: &Limits, game: &Game) -> Guard {
        Guard { limits: *limits, round: game.round.number, marker: Guard::marker(game), quiet_rounds: 0, activation: (game.round.number, game.round.index), commands: 0 }
    }

    /// Progress is anything that costs hp: (units alive, total hp).
    fn marker(game: &Game) -> (usize, i32) {
        (game.units.len(), game.units.iter().map(|u| u.hp).sum())
    }

    fn observe(&mut self, game: &Game, step: &Step) -> Result<(), Failure> {
        if matches!(game.phase, Phase::Victory | Phase::Defeat) {
            return Ok(());
        }
        // Budget: commands within the current activation.
        let key = (game.round.number, game.round.index);
        if let Step::Command { actor, .. } = step {
            self.commands += 1;
            if self.commands > self.limits.max_commands {
                return Err(Failure::ActivationOverrun { unit: *actor, commands: self.commands });
            }
        }
        if key != self.activation {
            self.activation = key;
            self.commands = 0;
        }
        // Round boundary: stall first (it fires earlier than the cap), then cap.
        if game.round.number != self.round {
            self.round = game.round.number;
            let now = Guard::marker(game);
            self.quiet_rounds = if now == self.marker { self.quiet_rounds + 1 } else { 0 };
            self.marker = now;
            if self.quiet_rounds >= self.limits.stall_rounds {
                return Err(Failure::Stall { round: self.round, quiet_rounds: self.quiet_rounds });
            }
            if self.round > self.limits.max_rounds {
                return Err(Failure::RoundCap { round: self.limits.max_rounds });
            }
        }
        Ok(())
    }
}

// ---- panic capture ---------------------------------------------------------------------------

thread_local! {
    /// `file:line` of the most recent panic on this thread, left by `install_panic_capture`.
    static LAST_PANIC_SITE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Called once by the CLI: records each panic's site in a thread-local for `Failure::Panic` and
/// stops the default hook from printing ten thousand backtraces. Library callers that skip it
/// still get `Failure::Panic`, just without `location`.
pub(super) fn install_panic_capture() {
    std::panic::set_hook(Box::new(|info| {
        let site = info.location().map(|l| format!("{}:{}", l.file(), l.line()));
        LAST_PANIC_SITE.with(|s| *s.borrow_mut() = site);
    }));
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Command;
    use crate::hex::Hex;
    use crate::sim::policy::{Chaos, Greedy, Idle, Policy, REGISTRY, Random};
    use crate::sim::types::Class;

    /// Test policies show how little a new one costs: a struct, two methods.
    struct Bad; // issues a command the game must reject, while promising to be legal
    impl Policy for Bad {
        fn name(&self) -> &'static str {
            "bad"
        }
        fn choose(&self, _: &View<'_>, _: &mut PolicyRng) -> Command {
            Command::Move(Hex::new(999, 999))
        }
    }

    struct Fidget; // legal forever, never ends its activation
    impl Policy for Fidget {
        fn name(&self) -> &'static str {
            "fidget"
        }
        fn choose(&self, view: &View<'_>, _: &mut PolicyRng) -> Command {
            view.legal()[0]
        }
    }

    fn run(policy: &dyn Policy, seed: u64, limits: Limits, tamper: &mut dyn FnMut(&mut Game, u32)) -> GameRecord {
        play_tampered(GameSpec { seed, policy }, &limits, &mut Trace::Off, tamper)
    }

    fn untampered(policy: &dyn Policy, seed: u64, limits: Limits) -> GameRecord {
        run(policy, seed, limits, &mut |_, _| {})
    }

    #[test]
    fn each_failure_class_is_detected_and_reported_as_itself() {
        let lim = Limits::default();
        let class = |r: GameRecord| r.outcome.class();

        assert_eq!(class(run(&Greedy, 1, lim, &mut |_, n| assert_ne!(n, 3, "injected"))), Class::Panic);
        let dup = &mut |g: &mut Game, n: u32| if n == 2 { g.units[1].pos = g.units[0].pos };
        let r = run(&Greedy, 1, lim, dup);
        assert_eq!(r.outcome.class(), Class::Invariant);
        assert!(matches!(r.outcome, Outcome::Failed(Failure::Invariant(ref v)) if v.name() == "DuplicatePosition"), "{:?}", r.outcome);
        assert_eq!(class(untampered(&Bad, 1, lim)), Class::IllegalCommand);
        assert_eq!(class(untampered(&Fidget, 1, lim)), Class::ActivationOverrun);
        assert_eq!(class(untampered(&Idle, 1, Limits { max_rounds: 1, stall_rounds: 99, ..lim })), Class::RoundCap);
        assert_eq!(class(untampered(&Idle, 1, Limits { stall_rounds: 1, ..lim })), Class::Stall);
        assert_eq!(class(untampered(&Idle, 1, lim)), Class::Defeat);
    }

    #[test]
    fn a_fuzzing_policy_is_rejected_often_and_never_corrupts_the_game() {
        let rejected: u32 = (0..40).map(|s| untampered(&Chaos, s, Limits::default())).inspect(|r| assert!(!r.outcome.class().is_bug(), "{r:?}")).map(|r| r.rejected).sum();
        assert!(rejected > 100, "the fuzzer should hit the rejection paths, got {rejected}");
    }

    #[test]
    fn a_game_is_a_pure_function_of_seed_policy_and_limits() {
        for p in REGISTRY {
            for seed in 0..20 {
                assert_eq!(untampered(*p, seed, Limits::default()), untampered(*p, seed, Limits::default()), "{} seed {seed}", p.name());
            }
        }
    }

    #[test]
    fn shipped_legal_policies_finish_games_without_bugs() {
        for p in [&Random as &dyn Policy, &Greedy, &Idle] {
            for seed in 0..50 {
                let r = untampered(p, seed, Limits::default());
                assert!(!r.outcome.class().is_bug(), "{} seed {seed}: {:?}", p.name(), r.outcome);
            }
        }
    }

}

// =====================================================================================
// file: src/sim/trace.rs
// =====================================================================================
// The record of one game, for humans. Off in campaigns (no allocation, no formatting); on in
// replay. The trace is also a script: the `Command` lines, fed to a window started with
// `HEX_CRAWLER_SEED=<seed>`, replay the same game by hand.

use std::collections::BTreeMap;

use super::types::Outcome;
use crate::game::{ActionError, Command, Game, UnitId};
use crate::hex::{Hex, Terrain};

#[derive(Clone, Debug)]
pub enum Event {
    Start { seed: u64, policy: &'static str, map: String },
    /// Recorded *before* the command is applied, so a panic leaves the guilty command last.
    Command { round: u32, actor: UnitId, cmd: Command },
    Rejected(ActionError),
    /// Recorded before the drone acts.
    Enemy { round: u32, actor: UnitId },
    /// A line the game itself logged ("Explorer 2 strikes with a 6 for 2").
    Log(String),
    End { outcome: Outcome, rounds: u32, map: Option<String> },
}

pub enum Trace {
    Off,
    On(Vec<Event>),
}

impl Trace {
    /// `f` runs only when tracing, so campaigns pay nothing for events they never read.
    pub fn push(&mut self, f: impl FnOnce() -> Event) {
        if let Trace::On(events) = self {
            events.push(f());
        }
    }

    pub fn render(&self) -> String {
        // TODO: one line per event, numbered by step:
        //   `Start`   -> header (seed, policy) + the ascii map + the unit table
        //   `Command` -> "r03 #0142 explorer 2  SelectDie(1)"   (round, step, actor, command)
        //   `Rejected`-> "      rejected: OutOfReach"
        //   `Enemy`   -> "r03 #0143 drone 6     acts"
        //   `Log`     -> indented under the step that produced it
        //   `End`     -> "OUTCOME Invariant(DuplicatePosition { .. }) after round 7" + final map
        todo!()
    }
}

/// Board and units as text, for the start and end of a trace. Total: it must not panic on a
/// corrupt game (units off the board, duplicates), because it is called on the wreckage.
///
/// Pointy-top axial: one row per `r`, each row shifted half a cell right of the one above.
/// `#` blocked, `.` open, explorers `1`-`9` by id, drones `a`.. by `id - 1`, `*` two units on one hex.
pub fn ascii_map(game: &Game) -> String {
    let glyph = |u: &crate::game::Unit| match u.kind {
        crate::game::Kind::Explorer => char::from_digit(u.id % 10, 10).unwrap_or('?'),
        crate::game::Kind::Drone => char::from(b'a' + ((u.id.max(1) - 1) % 26) as u8),
    };
    let mut cells: BTreeMap<Hex, char> = game.board.cells().map(|(h, c)| (h, if c.terrain == Terrain::Open { '.' } else { '#' })).collect();
    for u in &game.units {
        let g = if cells.get(&u.pos).is_some_and(|c| c.is_alphanumeric() || *c == '*') { '*' } else { glyph(u) };
        cells.insert(u.pos, g);
    }
    let Some((r0, r1)) = cells.keys().map(|h| h.r).minmax() else { return String::new() };
    let q_of = |h: &Hex| h.q + h.r.div_euclid(2);
    let q0 = cells.keys().map(q_of).min().unwrap_or(0);
    let mut out = String::new();
    for r in r0..=r1 {
        out.push_str(&" ".repeat(r.rem_euclid(2) as usize));
        let row: BTreeMap<i32, char> = cells.iter().filter(|(h, _)| h.r == r).map(|(h, c)| (q_of(h), *c)).collect();
        let end = row.keys().max().copied().unwrap_or(q0);
        for q in q0..=end {
            out.push(*row.get(&q).unwrap_or(&' '));
            out.push(' ');
        }
        out.push('\n');
    }
    for u in &game.units {
        out.push_str(&format!("{} {} hp {} at ({}, {})\n", glyph(u), u.label(), u.hp, u.pos.q, u.pos.r));
    }
    out
}

/// `(min, max)` of an iterator in one pass; `None` when empty.
trait MinMax: Iterator<Item = i32> + Sized {
    fn minmax(self) -> Option<(i32, i32)> {
        self.fold(None, |acc, x| Some(acc.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x)))))
    }
}
impl<I: Iterator<Item = i32>> MinMax for I {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::doubles::Lcg;

    #[test]
    fn ascii_map_survives_a_corrupt_game() {
        let mut g = Game::new(&mut Lcg(2));
        g.units[1].pos = g.units[0].pos;
        g.units[2].pos = Hex::new(9_999, 9_999);
        let art = ascii_map(&g);
        assert!(art.contains('*') && art.lines().count() > 8);
        if std::env::var("SHOW_MAP").is_ok() {
            eprintln!("{}", ascii_map(&Game::new(&mut Lcg(2))));
        }
    }
}

// =====================================================================================
// file: src/sim/tally.rs
// =====================================================================================
// Running totals for one policy. Integer-only and order-independent: `merge` is commutative and
// associative, so any split of games across threads folds to the same `Tally`, and every float
// in the report is computed once, at the end, from these integers.

use std::collections::BTreeMap;

use super::types::{Class, GameRecord, Outcome};

/// Failure seeds kept per cluster.
const EXAMPLES: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub games: u64,
    pub by_class: [u64; Class::ALL.len()],
    /// Round at which finished games ended -> count. Exact, so quantiles are exact.
    pub rounds: BTreeMap<u32, u64>,
    /// Victories only: total explorer hp left -> count; survivors -> count.
    pub victory_hp: BTreeMap<i32, u64>,
    pub victory_survivors: BTreeMap<u8, u64>,
    pub steps: u64,
    pub rejected: u64,
    /// Failures grouped by (class, `Failure::signature`).
    pub clusters: BTreeMap<(Class, String), Cluster>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub count: u64,
    /// One-line description of the lowest-index member.
    pub detail: String,
    /// Up to `EXAMPLES` members, lowest campaign index first: (index, game seed).
    pub examples: Vec<(u64, u64)>,
}

impl Tally {
    pub fn add(&mut self, index: u64, rec: &GameRecord) {
        let class = rec.outcome.class();
        self.games += 1;
        self.by_class[class as usize] += 1;
        self.steps += u64::from(rec.steps);
        self.rejected += u64::from(rec.rejected);
        if class.is_finished() {
            *self.rounds.entry(rec.rounds).or_default() += 1;
        }
        match &rec.outcome {
            Outcome::Victory => {
                *self.victory_hp.entry(rec.explorer_hp_left).or_default() += 1;
                *self.victory_survivors.entry(rec.explorers_left).or_default() += 1;
            }
            Outcome::Defeat => {}
            Outcome::Failed(f) => {
                let cluster = self.clusters.entry((class, f.signature())).or_insert_with(|| Cluster { count: 0, detail: String::new(), examples: Vec::new() });
                cluster.absorb(1, f.to_string(), &[(index, rec.seed)]);
            }
        }
    }

    pub fn merge(&mut self, other: Tally) {
        self.games += other.games;
        for (a, b) in self.by_class.iter_mut().zip(other.by_class) {
            *a += b;
        }
        for (k, v) in other.rounds { *self.rounds.entry(k).or_default() += v; }
        for (k, v) in other.victory_hp { *self.victory_hp.entry(k).or_default() += v; }
        for (k, v) in other.victory_survivors { *self.victory_survivors.entry(k).or_default() += v; }
        self.steps += other.steps;
        self.rejected += other.rejected;
        for (key, c) in other.clusters {
            self.clusters.entry(key).or_insert_with(|| Cluster { count: 0, detail: String::new(), examples: Vec::new() }).absorb(c.count, c.detail, &c.examples);
        }
    }

    pub fn count(&self, class: Class) -> u64 {
        self.by_class[class as usize]
    }

    /// `q` in 0..=1 over finished games, nearest-rank. None if no game finished.
    pub fn rounds_quantile(&self, q: f64) -> Option<u32> {
        let total: u64 = self.rounds.values().sum();
        if total == 0 {
            return None;
        }
        let rank = ((q * total as f64).ceil() as u64).clamp(1, total);
        let mut seen = 0;
        self.rounds.iter().find_map(|(&r, &n)| {
            seen += n;
            (seen >= rank).then_some(r)
        })
    }

    /// Win rate over *all* games (a failure is not a win) with a 95% Wilson score interval.
    pub fn win_rate(&self) -> (f64, f64, f64) {
        wilson95(self.count(Class::Victory), self.games)
    }
}

impl Cluster {
    /// Keeps the lowest-index examples and the detail that belongs to the lowest index.
    fn absorb(&mut self, count: u64, detail: String, examples: &[(u64, u64)]) {
        let lowest_before = self.examples.first().map(|e| e.0);
        self.count += count;
        self.examples.extend_from_slice(examples);
        self.examples.sort();
        self.examples.dedup();
        self.examples.truncate(EXAMPLES);
        if lowest_before.is_none_or(|old| self.examples.first().is_some_and(|e| e.0 < old)) {
            self.detail = detail;
        }
    }
}

/// (rate, lo, hi). Wilson is honest at the extremes (0 of 1000) where the normal interval is not.
pub fn wilson95(wins: u64, n: u64) -> (f64, f64, f64) {
    if n == 0 {
        return (0.0, 0.0, 1.0);
    }
    let (z, n, p) = (1.959_964, n as f64, wins as f64 / n as f64);
    let denom = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / denom;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / denom;
    // Exact at the ends: 0 wins has lower bound 0, all wins has upper bound 1.
    let lo = if wins == 0 { 0.0 } else { (centre - half).max(0.0) };
    let hi = if wins as f64 == n { 1.0 } else { (centre + half).min(1.0) };
    (p, lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::ActionError;
    use crate::game::Command;
    use crate::sim::types::Failure;

    fn rec(seed: u64, outcome: Outcome, rounds: u32) -> GameRecord {
        GameRecord { seed, outcome, rounds, steps: 10, explorers_left: 2, explorer_hp_left: 5, rejected: 0 }
    }

    fn sample() -> Vec<(u64, GameRecord)> {
        let bad = Failure::IllegalCommand { cmd: Command::SelectDie(9), error: ActionError::NoSuchDie };
        vec![
            (0, rec(100, Outcome::Victory, 7)),
            (1, rec(101, Outcome::Defeat, 12)),
            (2, rec(102, Outcome::Failed(bad.clone()), 3)),
            (3, rec(103, Outcome::Victory, 9)),
            (4, rec(104, Outcome::Failed(bad), 4)),
        ]
    }

    #[test]
    fn merge_is_order_and_split_independent() {
        let all = sample();
        let fold = |rows: &[(u64, GameRecord)]| {
            let mut t = Tally::default();
            rows.iter().for_each(|(i, r)| t.add(*i, r));
            t
        };
        let whole = fold(&all);
        for cut in 0..=all.len() {
            let (mut a, b) = (fold(&all[..cut]), fold(&all[cut..]));
            let mut ba = b.clone();
            a.merge(b);
            ba.merge(fold(&all[..cut]));
            assert_eq!(a, whole, "cut {cut}");
            assert_eq!(ba, whole, "cut {cut}, reversed");
        }
        let cluster = &whole.clusters[&(Class::IllegalCommand, "SelectDie -> NoSuchDie".to_string())];
        assert_eq!((cluster.count, cluster.examples.clone()), (2, vec![(2, 102), (4, 104)]));
    }

    #[test]
    fn wilson_interval_is_sane_at_the_extremes() {
        let (p, lo, hi) = wilson95(0, 1000);
        assert_eq!((p, lo), (0.0, 0.0));
        assert!(hi > 0.003 && hi < 0.005, "{hi}");
        let (p, lo, hi) = wilson95(500, 1000);
        assert!((p - 0.5).abs() < 1e-12 && lo < 0.47 && hi > 0.53);
    }
}

// =====================================================================================
// file: src/sim/campaign.rs
// =====================================================================================
// Many games, in parallel, folded into one `Report` that does not depend on how they were split.

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use super::play::play_game;
use super::policy::{self, Policy};
use super::report::{Header, PolicyReport, Report};
use super::tally::Tally;
use super::trace::Trace;
use super::types::{GameSpec, Limits, game_seed};

/// Games are claimed in chunks so workers do not fight over the counter.
const CHUNK: u64 = 16;

pub struct Campaign {
    pub games: u64,
    pub base_seed: u64,
    /// Every game index is played once per policy, with the same game seed: policies are
    /// compared on identical maps and opening dice.
    pub policies: Vec<&'static dyn Policy>,
    pub limits: Limits,
    /// 0 means one per core. Never affects the report.
    pub threads: usize,
}

impl Default for Campaign {
    fn default() -> Campaign {
        Campaign { games: 1000, base_seed: 0, policies: policy::defaults(), limits: Limits::default(), threads: 0 }
    }
}

/// Plays `games x policies` games. Task `t` is (game `t / P`, policy `t % P`); the seed and policy
/// of a task are fixed by `t` alone, and results are folded with `Tally::merge`, so the report is
/// identical for any thread count and any interleaving.
pub fn run_campaign(c: &Campaign) -> Report {
    let p = c.policies.len() as u64;
    let tasks = c.games * p;
    let threads = match c.threads {
        0 => thread::available_parallelism().map_or(1, |n| n.get()),
        n => n,
    }
    .clamp(1, tasks.max(1) as usize);

    let next = AtomicU64::new(0);
    let heartbeat = Heartbeat::new(threads);
    let per_worker: Vec<Vec<Tally>> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|w| {
                let (next, heartbeat) = (&next, &heartbeat);
                scope.spawn(move || {
                    let mut tallies = vec![Tally::default(); c.policies.len()];
                    loop {
                        let start = next.fetch_add(CHUNK, Ordering::Relaxed);
                        if start >= tasks {
                            return tallies;
                        }
                        for t in start..(start + CHUNK).min(tasks) {
                            let (index, which) = (t / p, (t % p) as usize);
                            let spec = GameSpec { seed: game_seed(c.base_seed, index), policy: c.policies[which] };
                            heartbeat.begin(w, spec.seed, spec.policy.name());
                            let record = play_game(spec, &c.limits, &mut Trace::Off);
                            tallies[which].add(index, &record);
                        }
                    }
                })
            })
            .collect();
        workers.into_iter().map(|h| h.join().expect("play_game catches panics; a worker panic is a harness bug")).collect()
    });

    let policies = c
        .policies
        .iter()
        .enumerate()
        .map(|(i, pol)| {
            let mut tally = Tally::default();
            per_worker.iter().for_each(|w| tally.merge(w[i].clone()));
            PolicyReport { policy: pol.name(), contract: pol.contract(), tally }
        })
        .collect();
    Report { header: Header { games: c.games, base_seed: c.base_seed, limits: c.limits }, policies }
}

/// What each worker is playing right now, for the hang watchdog. A hang inside `Game` (an
/// unbounded loop the round cap cannot see) would otherwise freeze the run with no seed to blame.
pub(super) struct Heartbeat {
    // TODO: per worker, an AtomicU64 game seed + an AtomicU64 "games finished" counter + the
    //   policy name (a `&'static str` packed as an index into REGISTRY).
}

impl Heartbeat {
    fn new(workers: usize) -> Heartbeat {
        // TODO: allocate the slots; if the CLI armed a watchdog (`--hang-secs N`, default 20,
        //   0 = off), spawn a thread that every second compares each worker's finished counter
        //   with the last one it saw. A worker unchanged for N seconds: print to *stderr*
        //       HANG: seed 123 policy greedy; replay: <replay_command(...)>
        //   and `std::process::exit(3)`. Wall-clock reads live only here, never in the report.
        let _ = workers;
        Heartbeat {}
    }

    fn begin(&self, worker: usize, seed: u64, policy: &'static str) {
        // TODO: store seed/policy for `worker`, bump its counter. Relaxed atomics; ~2 ns.
        let _ = (worker, seed, policy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn campaign(games: u64, threads: usize) -> Campaign {
        Campaign { games, threads, ..Campaign::default() }
    }

    #[test]
    fn the_report_does_not_depend_on_thread_count() {
        let one = run_campaign(&campaign(48, 1));
        for threads in [2, 5, 16] {
            assert_eq!(run_campaign(&campaign(48, threads)), one, "{threads} threads");
        }
    }

    #[test]
    fn five_hundred_seeds_hit_no_bug_class() {
        // Debug builds map-generate ~10x slower; scale the volume, keep the assertion.
        let games = if cfg!(debug_assertions) { 100 } else { 500 };
        let report = run_campaign(&campaign(games, 0));
        assert_eq!(report.bug_count(), 0, "{report:#?}");
    }

}

// =====================================================================================
// file: src/sim/report.rs
// =====================================================================================
// A finished campaign, rendered. stdout carries the `Report` and nothing time- or
// machine-dependent; wall time, thread count and hang warnings go to stderr.

use super::policy::Contract;
use super::tally::Tally;
use super::types::{Class, Limits};

#[derive(Debug, PartialEq)]
pub struct Header {
    pub games: u64,
    pub base_seed: u64,
    pub limits: Limits,
}

#[derive(Debug, PartialEq)]
pub struct PolicyReport {
    pub policy: &'static str,
    pub contract: Contract,
    pub tally: Tally,
}

#[derive(Debug, PartialEq)]
pub struct Report {
    pub header: Header,
    pub policies: Vec<PolicyReport>,
}

impl Report {
    /// Games that ended in a bug class (`Class::is_bug`), over every policy.
    pub fn bug_count(&self) -> u64 {
        self.count_where(Class::is_bug)
    }

    /// Games that ended in any class that is not Victory or Defeat.
    pub fn anomaly_count(&self) -> u64 {
        self.count_where(|c| !c.is_finished())
    }

    fn count_where(&self, keep: impl Fn(Class) -> bool) -> u64 {
        self.policies.iter().flat_map(|p| Class::ALL.iter().map(move |&c| (p, c))).filter(|&(_, c)| keep(c)).map(|(p, c)| p.tally.count(c)).sum()
    }

    /// The human report. Layout per policy (all numbers from `Tally` integers; floats `{:.2}`):
    ///
    /// ```text
    /// sim: 10000 games x 3 policies, base seed 0, limits rounds<=100 stall<=25
    ///
    /// policy greedy (10000 games)
    ///   Victory            6123   61.23%  95% CI [60.28, 62.17]
    ///   Defeat             3871   38.71%
    ///   RoundCap              0
    ///   Stall                 6    0.06%
    ///   ActivationOverrun     0
    ///   IllegalCommand        0
    ///   Invariant             0
    ///   Panic                 0
    ///   rounds (finished games): min 4  p50 11  p90 19  p99 27  max 41  mean 12.31
    ///     1-5   ####
    ///     6-10  ##########
    ///   explorer hp left (victories): mean 7.42 of 16; survivors 1: 12%  2: 31%  3: 38%  4: 19%
    ///   failures: 1 cluster
    ///     Stall: no damage for 25 rounds (round 31)   x6
    ///       replay: cargo run --release --bin sim -- --replay 8123461 --policy greedy ...
    ///       also:   --replay 5521107 ...
    /// ```
    pub fn to_text(&self) -> String {
        // TODO: header line; per policy the block above (rows in `Class::ALL` order, zero rows
        //   kept so diffs between runs line up); the rounds histogram in 5 equal-width buckets
        //   scaled to 40 '#'; clusters in (class, signature) order, each with `replay_command`
        //   for its first example and bare `--replay SEED` for the others. A policy with
        //   `Contract::Fuzz` also prints "rejected commands: N" (expected, not a failure).
        todo!()
    }

    /// The same numbers for scripts: one JSON object, keys in fixed order, no spaces after
    /// separators changing between runs. Hand-written (a ~40-line writer, strings escaped), so
    /// the crate takes no serde dependency for one flat document.
    pub fn to_json(&self) -> String {
        // TODO: {"games":..,"base_seed":..,"limits":{..},"policies":[{"policy":"greedy",
        //   "counts":{"Victory":..,...},"win_rate":{"p":..,"lo":..,"hi":..},"rounds":{"5":12,...},
        //   "victory_hp":{..},"clusters":[{"class":"Stall","signature":"","count":6,
        //   "detail":"..","examples":[{"seed":..,"replay":".."}]}]}]}
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use crate::sim::{Campaign, run_campaign};

    #[test]
    #[ignore = "pending to_text"]
    fn the_same_campaign_renders_the_same_bytes_twice() {
        let c = Campaign { games: 40, ..Campaign::default() };
        assert_eq!(run_campaign(&c).to_text(), run_campaign(&Campaign { threads: 3, ..c }).to_text());
    }
}

// =====================================================================================
// file: src/sim/cli.rs
// =====================================================================================
// `sim` argument parsing and the two modes. No dependencies; the grammar is flags only.
// 
// ```text
// sim [--games N] [--seed S] [--policy NAME[,NAME..]|all] [--threads T] [--format text|json]
//     [--max-rounds N] [--stall-rounds N] [--max-commands N] [--hang-secs N]
// sim --replay SEED --policy NAME [limit flags]     # one game, full trace
// ```
// Exit status: 0 clean, 1 if any game ended in a bug class (or, with `--strict`, any non-finish),
// 2 on a usage error, 3 on a watchdog hang. Replay exits 1 if its game did not finish normally.

use std::process::ExitCode;

use super::campaign::Campaign;
use super::types::Limits;

#[derive(Debug, PartialEq)]
pub enum Mode {
    Run { campaign_games: u64, base_seed: u64, policies: Vec<String>, format: Format, strict: bool },
    Replay { seed: u64, policy: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

#[derive(Debug, PartialEq)]
pub struct Args {
    pub mode: Mode,
    pub limits: Limits,
    pub threads: usize,
    pub hang_secs: u64,
}

/// Pure, so the grammar is unit-tested without a process. `Err` is the usage message.
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    // TODO: walk `--flag value` pairs into locals; unknown flag, missing value, non-u64 number,
    //   or `--replay` without exactly one `--policy` -> Err(usage). Defaults: games 1000, seed 0,
    //   threads 0 (per core), policies = `policy::defaults()`, format text, `Limits::default()`.
    //   `--policy all` = every REGISTRY entry (chaos included); names resolve via `policy::lookup`
    //   so `Err(format!("unknown policy {n}; known: {}", REGISTRY names))` is derived, not typed.
    let _ = args;
    todo!()
}

pub fn main() -> ExitCode {
    // TODO:
    //   let args = parse_args(std::env::args().skip(1)) or print usage, ExitCode::from(2)
    //   play::install_panic_capture()
    //   match mode:
    //     Run  -> let t = Instant::now(); let report = run_campaign(&Campaign {..});
    //             print!("{}", text or json); eprintln!("{} games in {:.2?} on {} threads", ..);
    //             exit 1 if report.bug_count() > 0 (anomaly_count with --strict) else 0
    //     Replay -> let r = replay(GameSpec { seed, policy }, &limits); print!("{}", r.trace.render());
    //             println!("{}", r.record.outcome summary); exit 1 unless Victory | Defeat
    let _ = Campaign::default;
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args, String> {
        parse_args(line.split_whitespace().map(String::from))
    }

    #[test]
    #[ignore = "pending parse_args"]
    fn flags_parse_and_defaults_apply() {
        let a = parse("--games 5000 --seed 7 --policy greedy,random --max-rounds 50").unwrap();
        assert_eq!(a.limits, Limits { max_rounds: 50, ..Limits::default() });
        assert!(matches!(a.mode, Mode::Run { campaign_games: 5000, base_seed: 7, format: Format::Text, .. }));
        assert_eq!(parse("--replay 99 --policy greedy").unwrap().mode, Mode::Replay { seed: 99, policy: "greedy".into() });
    }

    #[test]
    #[ignore = "pending parse_args"]
    fn bad_invocations_are_usage_errors() {
        for bad in ["--games", "--games x", "--bogus 1", "--policy nope", "--replay 3", "--replay 3 --policy random,greedy"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}

// =====================================================================================
// file: tests/sim_replay.rs
// =====================================================================================
// The contract that makes a failure in a 10,000-game run actionable: the seed it prints,
// replayed alone, hits the same failure. Uses only the public `sim` API, as an outside caller would.

use hex_crawler::game::Command;
use hex_crawler::hex::Hex;
use hex_crawler::sim::{Campaign, Class, GameSpec, Limits, Policy, PolicyRng, View, play_game, replay, run_campaign};

/// A policy with a bug: it tries to walk before choosing a die.
struct Sleepwalker;

impl Policy for Sleepwalker {
    fn name(&self) -> &'static str {
        "sleepwalker"
    }

    fn choose(&self, view: &View<'_>, _: &mut PolicyRng) -> Command {
        Command::Move(Hex::new(view.me().pos.q + 1, view.me().pos.r))
    }
}

static SLEEPWALKER: Sleepwalker = Sleepwalker;

#[test]
fn every_reported_failure_replays_to_the_same_failure() {
    let campaign = Campaign { games: 30, policies: vec![&SLEEPWALKER], ..Campaign::default() };
    let report = run_campaign(&campaign);
    let tally = &report.policies[0].tally;
    assert_eq!(tally.count(Class::IllegalCommand), 30);

    let examples: Vec<_> = tally.clusters.values().flat_map(|c| c.examples.iter().copied()).collect();
    assert!(!examples.is_empty());
    for (_index, seed) in examples {
        let spec = GameSpec { seed, policy: &SLEEPWALKER };
        let again = replay(spec, &campaign.limits);
        assert_eq!(again.record.outcome.class(), Class::IllegalCommand, "seed {seed}");
        assert_eq!(again.record, play_game(spec, &campaign.limits, &mut hex_crawler::sim::Trace::Off));
    }
    let _ = Limits::default();
}
