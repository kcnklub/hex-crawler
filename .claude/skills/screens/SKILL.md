---
name: screens
description: "See the game running: screenshots of the current checkout, on desktop or in the browser. Use to check how a change looks, after any rendering or HUD change, when asked for a screenshot, or to click or touch through the browser build."
---

# Screens

`scripts/screens.sh` builds the checkout in release mode and saves the Play screen, HUD
included, at each camera pose. With `--all-screens` it also saves the menu, the menu with Join
open, the character select screen, the lobby, the Play screen with a die selected, with an
ability card chosen, with the pay banner open and with the log drawer open, both end banners,
and the stats card.

1. Run `scripts/screens.sh [--seed N] [--focus] [--all-screens] [--size WxH] [--headless|--window] [--out DIR] [pose ...]`.
   - Each pose is `yaw,pitch,zoom` (yaw and pitch in degrees, zoom a multiplier). The defaults
     are `0,40,1 90,60,1 0,35,1.8`.
   - `--seed` fixes the board and dice (default 1). `--focus` aims every pose at the explorers.
   - `--size` sets the window size (default 1280x800). Run `--size 800x600` to check a small
     window.
   - It runs under `xvfb-run` when installed (Arch package `xorg-server-xvfb`). Otherwise it
     opens a normal window for about a second per shot. `--window` forces that.
   - `--all-screens` adds `screen-menu`, `screen-join`, `screen-select`, `screen-lobby`,
     `screen-play-die` (own die 1 selected, so the ready ability cards are raised),
     `screen-play-card` (card 1 chosen card first, so the board lights its targets),
     `screen-play-pay` (card 1 and its first target chosen, so the pay banner lists the dice),
     `screen-play-hover` and `screen-play-hover-blocked` (cards 1 and 3 hovered with no die
     selected, so one glows playable and the other shows why it is not),
     `screen-play-log` (log drawer open, scrolled up 3 rows), `screen-victory`, `screen-defeat`,
     `screen-stats` (a victory's stats, whole game) and `screen-stats-round` (a defeat's stats,
     round 2) after the pose shots.
   - Output goes to `target/screens` by default, cleared each run. It prints the small shots'
     paths at the end.
2. Read every image in `small/` (at most 1024 px wide). Open a full-size `shot-<n>.png` only
   when a detail matters.
3. If something looks wrong, check the other files. `poses.txt` maps shot numbers to poses,
   `pickcheck.txt` holds what a click on each unit's card hits (every line should name its own
   unit), and `shot-<n>.log` and `screen-<name>.log` hold the game's stderr.

Done when you have looked at each small shot and can say what it shows.

## Hooks in hooks.rs

Each skips the menu into a solo game, except `HEX_CRAWLER_SEED`, `HEX_CRAWLER_FOCUS`,
`HEX_CRAWLER_SIZE`, `HEX_CRAWLER_SCREEN`, `HEX_CRAWLER_STATS` and `HEX_CRAWLER_STATS_DIR`.

- `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
- `HEX_CRAWLER_PROBE=yaw,pitch,zoom` pins the camera to a pose.
- `HEX_CRAWLER_FOCUS` aims the probe pose at the explorers.
- `HEX_CRAWLER_SHOT=<path.png>` saves the Play screen, HUD included, and quits. With
  `HEX_CRAWLER_SCREEN` it saves that screen instead.
- `HEX_CRAWLER_SIZE=<w>x<h>` opens the window at that size.
- `HEX_CRAWLER_SCREEN=menu|join|select|lobby` opens that screen instead of a solo game. `join`
  is the menu with the address box open. `select`
  has the first two roster explorers picked, the second shown in detail. `lobby` hosts on a
  free port.
- `HEX_CRAWLER_DIE=<n>` selects own die n, from 0, once an explorer is active, so the ability
  cards show each one's state.
- `HEX_CRAWLER_CARD=<n>[,target]` chooses ability card n, from 0, card first once an
  explorer is active. With `target` it also chooses the card's first target, so the pay
  banner opens.
- `HEX_CRAWLER_LOG_OPEN` starts with the log drawer open.
- `HEX_CRAWLER_END=victory|defeat` starts the solo game already over, to see the banner. It
  first records three rounds of made-up attacks, wounds and a heal by the units on the board,
  so the stats card has counts.
- `HEX_CRAWLER_STATS=total|<round>` opens the stats card at the whole game or at that round,
  from 1, on the first frame. Use it with `HEX_CRAWLER_END`.
- `HEX_CRAWLER_LOG_SCROLL=<n>` scrolls the log drawer up n rows after the first frame.
- `HEX_CRAWLER_PICKCHECK` prints what a click on each unit's card hits, and quits.
- `HEX_CRAWLER_HOVER=<n>` treats the n-th initiative card in the top bar, from 0, as hovered,
  so an enemy's card popup shows. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_CARD_HOVER=<n>` treats ability card n in the hand, from 0, as hovered, so it is
  raised. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
- `HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]` shows a made-up strike in
  the roll banner with its clock stopped `seconds` in, so a shot catches the dice tumbling or
  landed. `hit` is one d6 (the default), `best` is best of two d8, `save` is a d12 hit then a
  d20 wound save, `reroll` is a d8 miss and its re-roll, and `defence` is a d8 crit that the
  explorer's d8 defence of 6 turns into a wound. The first die tumbles from 0.2 to 1.0
  seconds, and each later one starts 1.15 seconds after the one before. The game itself is
  unchanged. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_ATTACK=<seconds>[,<face>]` has the active explorer, else the first one, strike
  the closest enemy with its first attack on the first play frame, in reach or not, every die
  showing `face` (6 if left out). The clock then stops `seconds` into that strike's roll
  banner. Unlike `HEX_CRAWLER_STRIKE` the strike is real, so a shot at 0.6 shows the board
  before the die lands and one at 1.5 shows the wound. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_STATS_DIR=<dir>` saves each finished game's stats file in `<dir>` instead of
  `hex-crawler-stats/` beside the executable.

## In the browser

`scripts/web-play.sh` builds this checkout for the browser and plays it in headless Chromium. Use it
when a change touches the browser build, touch input or a phone's layout.

```sh
scripts/web-play.sh shot:menu click:640,340 wait:1500 shot:play
scripts/web-play.sh --size 390x664@2 --touch click:195,285 wait:2000 pinch:195,300,80,200 shot:zoomed
```

- Take a `shot` first to find what to click. Points are page pixels, before `@SCALE` enlarges the shot.
- `--url` plays another address, such as a staging site. **Host** and **Join** need one with a
  relay: a deployed site, or `npx wrangler@4 dev` in `relay-worker/`.
- Each game has a new board, because the page cannot read `HEX_CRAWLER_SEED`.
- Run it with no arguments for every option and step.

It prints each screenshot's path, then every console message with its count. It exits 1 when the
game crashes, freezes or a step fails.

Done when it exits 0, you have looked at each shot, and you have reported any console errors.
