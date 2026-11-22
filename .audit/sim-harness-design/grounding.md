# Phase A grounding: the game loop (from the `how` explainer)

Code: /home/kyle/projects/hex-crawler/.claude/worktrees/sim-harness (branch feat/sim-harness, on top of feat/edge-cover). Read src/game.rs, src/hex.rs, src/map.rs, src/rng.rs, src/hud.rs, src/main.rs there.

## Shape
- Pure rules: `src/game.rs`, `src/hex.rs`, `src/map.rs`, `src/rng.rs`. No macroquad. `game` depends only on `hex`, `map`, `rng`. `hud.rs`/`view.rs` use `macroquad::math` but run windowless. `render.rs` and `main.rs` need a window.
- The crate is binary-only. All modules are declared in `main.rs:1-7`. No `lib.rs`.
- `Game { board, units: Vec<Unit>, round: Round, phase: Phase, log: Vec<String> }`, all fields `pub`.
- `Phase::{ExplorerActivation { unit, dice: Vec<Die>, selected_die }, EnemyActivation { unit, timer: f32 }, Victory, Defeat}`.
- Public mutators: `select_die(i)` (silent no-op if invalid), `try_move(hex) -> Result<(), ActionError>`, `try_attack(id) -> Result<..>`, `end_activation(rng)`, `update(dt, rng)`. Queries: `move_targets() -> HashSet<Hex>`, `attack_targets() -> Vec<UnitId>`, `active_unit()`, `unit(id)`, `unit_at(hex)`.
- `hud::Command::{SelectDie, EndActivation, Move, Attack}` with `apply` dropping errors. The UI path.
- `Game::new(rng)` generates the map, deploys 4 explorers (ids 1-4) and 4 drones (ids 5-8), starts round 1, so a new Game is always mid-activation. `Game::with_units(board, units, rng)` builds scenarios and validates nothing.

## Flow
- Round: shuffle living ids, walk them. Explorer activation rolls 4d6. Any die pays a move of up to 3 hexes (BFS over unoccupied Open hexes; units block, cover does not). A die of 3+ pays an attack on an adjacent drone. Attacks always hit: 2 dmg on a 6, else 1. Spending all dice does NOT end the activation; `end_activation` must be called. Victory is checked inside `try_attack` and in `advance`.
- Drone activation: `update(dt)` ticks a 0.7s timer; at <= 0, `drone_act` steps up to 2 hexes toward the hex-distance-nearest explorer (pathing by walk distance), then if adjacent rolls d6, 4+ deals 1 dmg to the lowest-id adjacent explorer. One drone per `update` call. Headless: `update(f32::INFINITY, rng)`. NaN/0/negative dt hangs.
- Victory = no drones; Defeat = no explorers. Terminal phases are inert.
- Stats: explorer 4hp move 3; drone 3hp move 2. Constants in game.rs are private.

## Randomness
- `Rng` trait: `below(n)`, provided `d6`, `shuffle`, `choose`. All draws go through a passed-in `&mut impl Rng`.
- Production `MacroRng` wraps macroquad's process-global quad_rand state: not thread-safe, not per-game. `macroquad::rand::RandGenerator` is a per-instance version of the same algorithm; seeding one with `HEX_CRAWLER_SEED`'s value should reproduce the window's map and opening.
- Seedable doubles `Zero`, `Script`, `Lcg` are `#[cfg(test)]` only.
- Draw count depends on explorer choices (dice per activation, drone zaps only when adjacent).
- Game state is deterministic for a given stream. The trap: `move_targets()` returns a std `HashSet` with per-process random hashing; iterating it in a policy is nondeterministic. Sort it.

## Unchecked invariants (candidates for runtime checks)
- Unit positions unique, on the board, on Open hexes. Ids unique.
- Active unit is alive; `selected_die` is a valid index (`selected()` indexes unchecked; `phase` is pub).
- hp can go below zero before removal; no max clamp (no healing exists).
- Round order fixed at round start; dead ids skipped.
- Empty `units` in `with_units` overflows the stack (`start_round` <-> `begin_current` recursion).
- Phase consistency: ExplorerActivation.unit is an explorer, EnemyActivation.unit is a drone, Victory iff no drones, Defeat iff no explorers.
- Errors are silent through `Command::apply`.

## Length and stalls
- No round cap. `round.number` and `log` grow without bound.
- An AI that never ends activation hangs. Kiting (12 hexes/activation vs drone's 2) or body-blocking a chokepoint can make games infinite.
- Unknown today: game length, win rate, stall frequency. Nothing has been measured.

## Quirks
- Drone targets by straight-line distance but paths by walk distance.
- Cover is drawn but no rule reads it.
- UI clicks on any unit map to Attack.
- Window restart (R) continues the RNG stream, so the second game in a session is not reproducible from the seed alone.
