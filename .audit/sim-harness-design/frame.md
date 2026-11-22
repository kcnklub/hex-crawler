# Frame: AI playtest harness

## User goal
"Add the ability to run thousands of tests of an AI playing as the player. This way we can test difficulty, test for bugs, and just different error states that need to be tested in volume rather than just test cases. Design and create a system for this." The user reviews the PR the next morning.

## Definition of done (falsifiable)
1. One command (for example `cargo run --release --bin sim -- --games 10000`) plays N full games headless, with no window, and prints a report. The report has:
   - outcome counts (Victory, Defeat, round cap hit, panic, invariant violation, illegal command), with a 95% interval on win rate;
   - round-count distribution and explorer hp remaining;
   - results for each AI policy.
2. Running the same command twice gives a byte-identical report.
3. Every failure prints its seed and a one-line replay command. The replay prints that game's full trace and hits the same failure.
4. Invariants are checked after every game step. A unit test proves the checker catches a deliberately corrupted state, and that each failure class gets reported as its own class.
5. At least 1000 games finish in under ~10 s on the release build. This is a guess at the bar; measure it.
6. `cargo test` and `cargo clippy --all-targets` are clean. The window game still builds and behaves the same.

## Scope
- lib/bin split, so `game`, `hex`, `map`, `rng` and a new sim module are importable.
- A seedable production Rng.
- Policies (at least random and greedy).
- Runner with panic capture and a round cap.
- Invariant checker, report, CLI.
- Estimate: 600 to 1000 lines.

## Rigor: medium-high
Gates:
- architect plus arena on the harness shape;
- a baseline run captured before any balance tweak (none planned);
- a mutation test on the checker;
- a determinism check by diffing two runs;
- a cross-model review of the trail.

None of this is a one-way door. Rigor stays high because the user trusts it overnight.

## Arena rubric (picker only)
1. **Determinism and replay.** Seed plus policy gives an identical game. A failure reproduces with one command, and the GUI seed relationship is clear.
2. **Bug finding with teeth.** Invariants are checked each step, and illegal commands and stalls are surfaced. The failure classes are distinct and typed.
3. **Policy interface depth.** A new AI is one small impl. A policy cannot mutate the game or cheat. Policies are deterministic, with no HashSet iteration.
4. **Difficulty signal.** The report answers "how hard is this" with intervals, length, and a spread across policies.
5. **Throughput.** Games run in parallel across cores with no shared mutable state, and no new heavy dependency is required.
6. **Minimal disturbance.** game.rs changes are small and justified. The window path is unchanged in behaviour.
