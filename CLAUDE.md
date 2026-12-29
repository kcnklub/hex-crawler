# Hex Crawler

This is a hex dungeon crawler game inspired by Warhammer Quest: Blackstone Fortress.

## Agent Dev workflow

`head -3 src/*.rs` maps the modules: each file opens with a doc saying what it owns.

To see the game, run `scripts/screens.sh`; see `.claude/skills/screens/SKILL.md`.

Create worktrees under `./.claude/worktrees/`, and remove each one once its work has merged.

Follow `docs/agents/coding-standards.md`. It holds the owner's standing rules. Don't keep rules in machine-local agent memory. When the owner settles a new durable rule, add it to that file.

## Agent skills

### Issue tracker

Issues are tracked in Linear, in the Hex Crawler project of the DEV team, using the Linear connector. Pull requests stay on GitHub. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels are used as-is, grouped under a single-select `Triage` label group in DEV. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
