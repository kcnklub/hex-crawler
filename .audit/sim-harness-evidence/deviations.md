# Deviations from the synthesized design

The implementers reported these. The coordinator reviewed them against the code at af0fc14.

## First build (02266f1..e3f6074)

1. **Step checks moved.** `Step` lives in `sim/invariant.rs`, and the advertised-vs-accepted checks run inside `check_step`. This lets the completeness test cover them with real cases.
2. **`Watch` removed.** `Snapshot` carries what it tracked.
3. **Rejected moves leave no stale selection.** The harness cleared the selection after a rejected move or attack. The reshape later removed the need (item 2 below).
4. **`NoProgress` is skipped on rejected steps for every policy.** A non-fuzz rejection ends the game as `Illegal` anyway.
5. **`BadRound` is checked before `WrongActor`**, so a cleared order reports `BadRound`.
6. **Two stall causes.** `Outcome::Stalled(Stall)` separates a quiet board from a rejection or decision budget, so the two cluster apart.
7. **`GameResult.rejected` count**, also a CSV column.
8. **Fingerprints hash the log lines** each step writes, so drone dice affect them.
9. **`record_panics` forwards panics outside a game** to the previous hook.
10. **`UnexpectedDamage` fires when two units lose hp** in one step.
11. **`Turn::new` returns None if the active unit is missing.**
12. **Report layout.** Labels are 18 characters wide, and findings are listed in class order.
13. **Commit boundaries shifted.** `Decision` arrives with `Violation`.
14. **`rng::doubles::Lcg` kept.** Deleting it would change existing test fixtures.
15. **CLI.**
    - Adds `--help`.
    - `--replay` needs exactly one `--policy`.
    - `--games 0` is rejected.
    - The CLI test plays 50 games.
16. **First-pass comments reviewed by hand.** The coordinator then ran the comment review (7a50491).

## Reshape (4ab7edb..af0fc14)

1. **`Policy` is `Copy`, and callers take `&Policy`.** `Batch.policies` is `&[Policy]`.
2. **Per-die actions on `Game`.** `try_move_with` and `try_attack_with` add `ActionError::{NoSuchDie, DieSpent}`. `try_move` and `try_attack` delegate to them, with the same error order the window sees.
3. **Spending clears the selection only when the spent die was the selected one.** In the window the selected die is always the one spent.
4. **`percentile` became `Sample`.** It is sorted and non-empty by construction.
5. **`CHAOS_REACH = 30` stays a literal.** The widest map measured over 20,000 seeds is |q|,|r| <= 22. `EXPLORERS` and `DRONES` are now `pub`.
6. **`MAX_DECISIONS = 64` per explorer activation.** Legal play needs at most 5. No chaos game reached it in 2000 seeds.
