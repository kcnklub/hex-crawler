---
name: screens
description: "See the game running: screenshots of the current checkout. Use to check how a change looks, after any rendering or HUD change, or when asked for a screenshot."
---

# Screens

`scripts/screens.sh` builds the checkout in release mode and saves the Play screen, HUD
included, at each camera pose. With `--all-screens` it also saves the menu, the character select
screen, the lobby, and the Play screen with a die selected and with the log scrolled up.

1. Run `scripts/screens.sh [--seed N] [--focus] [--all-screens] [--headless|--window] [--out DIR] [pose ...]`.
   - Each pose is `yaw,pitch,zoom` (yaw and pitch in degrees, zoom a multiplier). The defaults
     are `0,40,1 90,60,1 0,35,1.8`.
   - `--seed` fixes the board and dice (default 1). `--focus` aims every pose at the explorers.
   - It runs under `xvfb-run` when installed (Arch package `xorg-server-xvfb`). Otherwise it
     opens a normal window for about a second per shot. `--window` forces that.
   - `--all-screens` adds, after the pose shots: `screen-menu`, `screen-menu-hover` (Host a
     table hovered), `screen-select`, `screen-lobby`, `screen-play-die` (own die 1 selected,
     so the sheet shows which abilities are ready), `screen-play-log` (two rounds played, log
     scrolled up 4 rows), `screen-play-aim` (an enemy moved in range and aimed at, so its
     ability row and band light and the cursor label shows), `screen-play-help` (controls
     shown), `screen-play-fold` (log folded) and `screen-play-small` (an 800x500 window).
   - Output goes to `target/screens` by default, cleared each run. It prints the small shots'
     paths at the end.
2. Read every image in `small/` (at most 1024 px wide). Open a full-size `shot-<n>.png` only
   when a detail matters.
3. If something looks wrong, check the other files. `poses.txt` maps shot numbers to poses,
   `pickcheck.txt` holds what a click on each unit's card hits (every line should name its own
   unit), and `shot-<n>.log` and `screen-<name>.log` hold the game's stderr.

Done when you have looked at each small shot and can say what it shows.

## Hooks in main.rs

Each skips the menu into a solo game, except `HEX_CRAWLER_SEED`, `HEX_CRAWLER_FOCUS` and
`HEX_CRAWLER_SCREEN`.

- `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
- `HEX_CRAWLER_PROBE=yaw,pitch,zoom` pins the camera to a pose.
- `HEX_CRAWLER_FOCUS` aims the probe pose at the explorers.
- `HEX_CRAWLER_SHOT=<path.png>` saves the Play screen, HUD included, and quits. With
  `HEX_CRAWLER_SCREEN` it saves that screen instead.
- `HEX_CRAWLER_WINDOW=<w>x<h>` opens the window at that size.
- `HEX_CRAWLER_CURSOR=x,y` puts the cursor there on every screen, so a hover shows.
- `HEX_CRAWLER_SCREEN=menu|select|lobby` opens that screen instead of a solo game. `select`
  has the first two roster explorers picked, the second shown in detail. `lobby` hosts on a
  free port.
- `HEX_CRAWLER_DIE=<n>` selects own die n, from 0, once an explorer is active, so the sheet
  shows each ability's state.
- `HEX_CRAWLER_LOG_SCROLL=<n>` scrolls the log up n rows after the first frame.
- `HEX_CRAWLER_LOG_FOLD` starts with the log folded.
- `HEX_CRAWLER_HELP` shows the controls as if the help key were held.
- `HEX_CRAWLER_ROUNDS=<n>` ends every explorer activation at once until round n + 1, so the
  log fills.
- `HEX_CRAWLER_AIM` moves the first enemy two hexes from the active explorer and aims the
  cursor at the first unit the selected die can attack. Use it with `HEX_CRAWLER_DIE`.
- `HEX_CRAWLER_PICKCHECK` prints what a click on each unit's card hits, and quits.
- `HEX_CRAWLER_HOVER=<n>` treats the n-th initiative card in the top bar, from 0, as hovered,
  so an enemy's card popup shows. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
