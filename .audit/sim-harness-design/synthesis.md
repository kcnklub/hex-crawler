# Synthesized design: AI playtest harness

Base is candidate 1 (`candidate-1/sketch.rs`, `candidate-1/rationale.md`). Read both in full. That sketch is the contract, with exactly the changes below. Candidate 2 (`candidate-2/sketch.rs`) is the source of the grafts. Read the named sections there when you implement a graft.

## Why candidate 1
- **Game-level `Decision { Move{die,to}, Attack{die,target}, End }`.** Die selection stays UI state. This bounds an activation by construction (at most 4 spends, then End is the only legal decision), so no command budget is needed.
- **Fix the HashSet problem at its source.** `move_targets` and `reachable` return `BTreeSet`, so every caller is deterministic, not only the policies.
- **Fewer game.rs changes.** No signature change to `select_die`, `Command` stays in hud.rs, and there is no test seam in production code.
- **Fingerprints.** Each game carries a fingerprint of its steps, and the report derives all of its numbers from raw results.

## Grafts from candidate 2
1. **Step checks**, an independent check that compares each pair of states. This replaces Watch's `HpRose`. Keep `NoProgress` and `BadSelection` between steps. Add these `Violation` variants, checked by comparing a snapshot before and after each step (candidate-2 `check_step`, `Snapshot`):
   - `UnitAppeared`
   - `HpRose` (per unit)
   - `WrongUnitMoved` (only the actor of a Move decision or a drone step may change position)
   - `MovedTooFar` (hex distance at most `stats(kind).move_hexes` per step)
   - `UnexpectedDamage` (an explorer Attack may cost only its target 1 or 2 hp; a drone step may cost only explorers, exactly 1; a move or End costs nobody)
   - `RejectedChangedState` (a rejected decision must leave the snapshot identical)

   These live in `sim/invariant.rs`, next to `check`.
2. **A fuzz policy, `chaos`.**
   - **Trait.** `Policy` gains `fn fuzz(&self) -> bool { false }`.
   - **What chaos emits.** About a third `End`, otherwise `Move { die: 0..8, to: random hex in -30..30 }`, `Attack { die: 0..8, target: 0..12 }`, or a legal decision.
   - **Rejections.** For a fuzz policy a rejected decision is not `Illegal`. It must leave the state untouched (`RejectedChangedState`), and it is exempt from `NoProgress`. `UnadvertisedAccepted` still applies to fuzz policies: the game accepting something its queries never offered is a game bug, and that is exactly what fuzzing is for.
   - **Endless rejections.** More than 64 consecutive rejected decisions in one activation ends the game as `Stalled`.
   - **Defaults.** Chaos is in `POLICIES` and in the default batch.
3. **Cluster failures by signature.** The signature is the violation name, the panic `file:line`, or the decision kind plus `ActionError`. It is never the full Display, which carries ids and hexes and so splits one bug into many clusters. Each cluster prints its count, its first 3 seeds by seed order, and each of those seeds' replay commands. `RoundCap` and `Stalled` print in the same clustered form. The CSV has every game.
4. **Violation completeness.** Use candidate 2's `violations!` macro to generate `Violation`, `name()` and `ALL_NAMES`. A test fails when a variant has neither a corruption case nor a step case.
5. **Win rate over all games of a policy.** A failure or an unfinished game is not a win, so this is the honest difficulty number. Keep the Wilson 95% interval. Also print the decided-only rate in one extra line, labelled as such.

## Rejected from candidate 2
- Moving `Command` into game.rs, and `select_die -> Result`. `Decision` makes these unnecessary.
- The `tamper` seam in production code. Tests corrupt `pub` state directly instead.
- `ActivationOverrun`, since activations are bounded by construction. The hang watchdog, since no unbounded loop exists besides the empty-units recursion, which `Game::new` cannot reach.
- JSON output. CSV covers machine reads.
- Splitmix game seeds. In candidate 1, seed i is `HEX_CRAWLER_SEED=i`, which is simpler and gives the same window relationship.

## Fixed decisions
- **Defaults.** `Limits { max_rounds: 200, stall_rounds: 30 }`. The replay command includes the limits only when they differ from the defaults.
- **Seeds and parallelism.** Default seeds are 0..1000. Default threads equal `available_parallelism`.
- **The in-crate volume test.** It plays 200 seeds across every policy (a debug build costs about 23 ms per game). The CLI does the real volume.
- **Exit status.** 0 when clean, 1 on any panic, invariant violation or illegal command, 2 on bad arguments. Stalled and round cap do not fail the exit status. They are balance signals.
- **No new dependencies.** Hand-written argument parsing.

## Commit sequence (each commit green: `cargo test`, `cargo clippy --all-targets -- -D warnings`)
1. Split the crate into lib and bins and replace `MacroRng` with `rng::Pcg`. The `pcg_replays_macroquads_generator` test proves the window is unchanged.
2. The deterministic queries:
   - `BTreeSet` from `reachable` and `move_targets`;
   - `move_targets_with` and `attack_targets_with`;
   - `pub DICE_PER_ACTIVATION`;
   - `ActionError: Clone + Copy`;
   - `selected()` via `get`.
3. `sim::invariant`, covering state checks, step checks, the corruption table and the completeness test.
4. The `sim` runner and the policies (random, greedy, idle, chaos), with `every_class_is_reachable_and_gets_its_own_row`, `report_does_not_depend_on_thread_count` and `replay_reproduces_the_batch_result`.
5. The report, the `sim` binary (CLI, replay, CSV) and `tests/sim_cli.rs`: two processes give the same bytes, and a printed replay reproduces its finding.

## Cross-judge
Skipped. The configured pool (opus high, sonnet high) is all Claude. The default pool's other-family entry, grok-4.7-xhigh-fast, maps in Claude Code to "omit model", which runs on the parent Claude model. No other family can run here, so the coordinator picked the base alone against the rubric in frame.md.
