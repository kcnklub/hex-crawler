# Coding standards

These are the owner's standing rules for any agent working on Hex Crawler, on any machine. They replace machine-local agent memory. When the owner settles a new durable rule, add it here in the same change, not to a memory store.

## Languages

- Hex Crawler is a Rust project. Write new code in Rust, including servers, tools and tests.
- Code in any other language needs the owner's approval before it is written. Name the language in the plan, and say why Rust can't do the job. This covers JavaScript and TypeScript too, even when a platform's examples use them.
- The glue a platform requires is the only exception, such as the loader script a browser needs to start the WebAssembly build. Keep that glue as small as possible and say in the PR that it exists.

## Game rules and numbers

- Game rules and numbers belong to the owner, such as die costs, ranges, heal amounts and which units get an ability. Never invent one and build it.
- Before a gameplay change, list each rule or number it needs and where it came from. Ask about anything that comes from neither the owner nor existing code. How the code is structured is still the agent's call.

## Names

- Name types, fields and constants with plain words that say exactly what the value holds. Don't coin a term that only makes sense after reading the code.
- Put `min_` or `max_` on a threshold.
- Name the quantity (`distance`), not its unit (`steps`).
- Use the general role (`enemy`), not the only kind there is today (`drone`), when more kinds may come.
- If a doc comment has to define the word, pick another word.

## Comments

- A doc comment says what the thing does for the game, in plain words. It does not walk through the algorithm.
- Read each comment as someone who hasn't seen the code. If it reads like a puzzle or repeats what the code shows, rewrite it as one plain sentence or delete it.

## How input should feel

- Two ways to act both keep working. Die first: click a die, the board lights everything that die can do, then click a target. Card first: click an ability card, click a target, then a banner lists the dice that can pay and the player picks one.
- Never make a pre-selection step mandatory, such as picking a Move or Attack mode before clicking. Ask the player to choose only when a click is ambiguous, and ask at the target.
- Judge an input change by how many clicks it takes and what lights up after each one.

## Multiplayer

- The host's game is the only one that runs the rules and rolls the dice. Joiners send commands and draw the table the host sends.
- Explorers are dealt to players in join order. Only an explorer's owner acts on its turn.
- Releases are for Windows and Linux, not macOS.
- Playing with friends must cost nothing. Use free tiers only, with no paid servers.

## Builds and screenshots

- Build, test and take screenshots on the local machine by default, with cargo and `scripts/screens.sh`. Prefer a headless run under xvfb when it's available.
- Move builds to GitHub CI only when the owner says they're using the machine, for example while gaming. Say so when you switch.

## Pull requests

- Never merge a PR, and never turn on auto-merge. The owner merges. "Get them merged", "land-ready" and "ship-ready" mean make the PR mergeable: rebase it, fix conflicts, get CI green and answer review. Only an explicit "merge PR N now" from the owner, in that same message, allows a merge.
- Pushing to a PR branch is fine, including `--force-with-lease` after a rebase.
- In a stack of PRs, point every PR at main before the owner merges the one below it, or tell them the order and retarget each PR as the one below lands. A PR left on a feature branch merges into a dead branch.
- Keep decision trails, audit logs and evidence screenshots out of git, for example a `.audit/` folder. Describe the evidence in the PR body instead. This repo lands PRs with merge commits, so anything committed on the branch ends up in main's history.

## Worktrees

- Before removing a worktree, look for `target/*/hex-crawler-stats/*.json` in it. Copy every file into the main checkout's matching `target/<profile>/hex-crawler-stats/` folder. These are real games' stats, which the owner keeps for balancing. The game saves them beside the executable, and `target/` is not tracked, so removing the worktree deletes them.
