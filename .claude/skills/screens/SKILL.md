---
name: screens
description: "See the game running: screenshots of a branch from CI. Use to check how a change looks, after any rendering or HUD change, or when asked for a screenshot."
---

# Screens

The Screens workflow builds a branch, shoots each camera pose under xvfb, and uploads the
images. Push the branch first. `workflow_dispatch` works only once screens.yml is on main.

1. Start a run. Each pose is `yaw,pitch,zoom` (yaw and pitch in degrees, zoom a multiplier); add
   `-f focus=true` to aim every pose at the explorers.
   `gh workflow run screens.yml --ref <branch> -f seed=1 -f poses="0,40,1 90,60,1 0,35,1.8"`
2. Find it: `gh run list --workflow screens.yml --branch <branch> -L1`.
3. Wait: `gh run watch <id>`. On failure, `gh run view <id> --log-failed`.
4. Download: `gh run download <id> -n screens -D <scratchpad dir>/screens-<id>`.
5. Read every image in `small/` (at most 1024 px wide). Open a full-size `shot-<n>.png` only
   when a detail matters. `poses.txt` maps shot numbers to poses, `pickcheck.txt` holds what
   a click on each unit's card hits, and `shot-<n>.log` holds the game's stderr.

Done when you have looked at each small shot and can say what it shows.

## Hooks in main.rs

Each skips the menu into a solo game, except `HEX_CRAWLER_SEED` and `HEX_CRAWLER_FOCUS`.

- `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
- `HEX_CRAWLER_PROBE=yaw,pitch,zoom` pins the camera to a pose.
- `HEX_CRAWLER_FOCUS` aims the probe pose at the explorers.
- `HEX_CRAWLER_SHOT=<path.png>` saves the Play screen, HUD included, and quits.
- `HEX_CRAWLER_PICKCHECK` prints what a click on each unit's card hits, and quits.
- `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
