---
name: screens
description: "See the game running: screenshots of the current checkout. Use to check how a change looks, after any rendering or HUD change, or when asked for a screenshot."
---

# Screens

`scripts/screens.sh` builds the checkout in release mode and saves the Play screen, HUD
included, at each camera pose.

1. Run `scripts/screens.sh [--seed N] [--focus] [--headless|--window] [--out DIR] [pose ...]`.
   - Each pose is `yaw,pitch,zoom` (yaw and pitch in degrees, zoom a multiplier). The defaults
     are `0,40,1 90,60,1 0,35,1.8`.
   - `--seed` fixes the board and dice (default 1). `--focus` aims every pose at the explorers.
   - It runs under `xvfb-run` when installed (Arch package `xorg-server-xvfb`). Otherwise it
     opens a normal window for about a second per shot. `--window` forces that.
   - Output goes to `target/screens` by default, cleared each run. It prints the small shots'
     paths at the end.
2. Read every image in `small/` (at most 1024 px wide). Open a full-size `shot-<n>.png` only
   when a detail matters.
3. If something looks wrong, check the other files. `poses.txt` maps shot numbers to poses,
   `pickcheck.txt` holds what a click on each unit's card hits (every line should name its own
   unit), and `shot-<n>.log` holds the game's stderr.

Done when you have looked at each small shot and can say what it shows.

## Hooks in main.rs

Each skips the menu into a solo game, except `HEX_CRAWLER_SEED` and `HEX_CRAWLER_FOCUS`.

- `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
- `HEX_CRAWLER_PROBE=yaw,pitch,zoom` pins the camera to a pose.
- `HEX_CRAWLER_FOCUS` aims the probe pose at the explorers.
- `HEX_CRAWLER_SHOT=<path.png>` saves the Play screen, HUD included, and quits.
- `HEX_CRAWLER_PICKCHECK` prints what a click on each unit's card hits, and quits.
- `HEX_CRAWLER_HOVER=<n>` treats the n-th initiative card in the top bar, from 0, as hovered,
  so an enemy's card popup shows. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
