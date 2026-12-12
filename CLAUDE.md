# Hex Crawler

This is a hex dungeon crawler game inspired by Warhammer Quest: Blackstone Fortress.

## Agent Dev workflow

Strictly use the poteto mode collection of skills to ensure that this code base evolves in an efficient and verified way.

`head -3 src/*.rs` maps the modules: each file opens with a doc saying what it owns.

To see the game, run the screens workflow in CI; see `.claude/skills/screens/SKILL.md`.

Create worktrees under `./.claude/worktrees/`, and remove each one once its work has merged.
