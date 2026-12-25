---
name: screens
description: "See the game running: screenshots of the current checkout. Use to check how a change looks, after any rendering or HUD change, or when asked for a screenshot."
---

# Screens

`scripts/screens.sh` builds the checkout in release mode and saves the Play screen, HUD
included, at each camera pose. With `--all-screens` it also saves the menu, the menu with Join
open, the character select screen, the lobby, the Play screen with a die selected, with an
ability card chosen, with the pay banner open, with the log drawer open and with the round
banner, both end banners, and the stats card.

1. Run `scripts/screens.sh [--seed N] [--focus] [--all-screens] [--size WxH] [--touch] [--headless|--window] [--out DIR] [pose ...]`.
   - Each pose is `yaw,pitch,zoom` (yaw and pitch in degrees, zoom a multiplier). The defaults
     are `0,40,1 90,60,1 0,35,1.8`.
   - `--seed` fixes the board and dice (default 1). `--focus` aims every pose at the explorers.
   - `--size` sets the window size (default 1280x800). Run `--size 800x600` to check a small
     window.
   - `--touch` plays as if with a finger, so a phone's size shows the phone HUD. Check
     `--touch --size 390x664` (upright), `--touch --size 844x340` (sideways) and
     `--touch --size 320x568` (the smallest).
   - It runs under `xvfb-run` when installed (Arch package `xorg-server-xvfb`). Otherwise it
     opens a normal window for about a second per shot. `--window` forces that.
   - `--all-screens` adds `screen-menu`, `screen-join`, `screen-select`, `screen-lobby`, `screen-precipice`,
     `screen-play-die` (own die 1 selected, so the ready ability cards are raised),
     `screen-play-card` (card 1 chosen card first, so the board lights its targets),
     `screen-play-pay` (card 1 and its first target chosen, so the pay banner lists the dice),
     `screen-play-hover` and `screen-play-hover-blocked` (cards 1 and 3 hovered with no die
     selected, so one glows playable and the other shows why it is not),
     `screen-play-gear` (an explorer with everything the market sells, on seed 2, where one acts first),
     `screen-play-log` (log drawer open, scrolled up 3 rows), `screen-round` (the banner that
     announces round 2), `screen-victory`, `screen-defeat`,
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
`HEX_CRAWLER_SIZE`, `HEX_CRAWLER_TOUCH`, `HEX_CRAWLER_SCREEN`, `HEX_CRAWLER_STATS` and `HEX_CRAWLER_STATS_DIR`.

- `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
- `HEX_CRAWLER_PROBE=yaw,pitch,zoom` pins the camera to a pose.
- `HEX_CRAWLER_FOCUS` aims the probe pose at the explorers.
- `HEX_CRAWLER_SHOT=<path.png>` saves the Play screen, HUD included, and quits. With
  `HEX_CRAWLER_SCREEN` it saves that screen instead.
- `HEX_CRAWLER_SIZE=<w>x<h>` opens the window at that size.
- `HEX_CRAWLER_TOUCH=1` starts as if a finger had just been used, so a window whose short side
  is under 540 shows the phone HUD. Moving the mouse brings the desktop HUD back.
- `HEX_CRAWLER_SCREEN=menu|join|select|lobby|precipice` opens that screen instead of a solo
  game. `join` is the menu with the address box open. `select` has the first two roster
  explorers picked, the second shown in detail. `lobby` hosts on a free port. `precipice` is a
  solo party home from one win with archeotech to spend, its first explorer wounded, its second
  removed and rolled for.
- `HEX_CRAWLER_DIE=<n>` selects own die n, from 0, once an explorer is active, so the ability
  cards show each one's state.
- `HEX_CRAWLER_CARD=<n>[,target]` chooses ability card n, from 0, card first once an
  explorer is active. With `target` it also chooses the card's first target, so the pay
  banner opens.
- `HEX_CRAWLER_GEAR` gives every explorer everything the market at Precipice sells.
- `HEX_CRAWLER_LOG_OPEN` starts with the log drawer open.
- `HEX_CRAWLER_END=victory|defeat` starts the solo game already over, to see the banner. It
  first records three rounds of made-up attacks, wounds and a heal by the units on the board,
  so the stats card has counts.
- `HEX_CRAWLER_STATS=total|<round>` opens the stats card at the whole game or at that round,
  from 1, on the first frame. Use it with `HEX_CRAWLER_END`.
- `HEX_CRAWLER_LOG_SCROLL=<n>` scrolls the log drawer up n rows after the first frame.
- `HEX_CRAWLER_PICKCHECK` prints what a click on each unit's card hits, and quits.
- `HEX_CRAWLER_HOVER=<n>` treats the n-th initiative card in the top bar, from 0, as hovered,
  so an enemy's card popup shows. On the phone HUD that enemy's card opens over the board.
  Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_CARD_HOVER=<n>` treats ability card n in the hand, from 0, as hovered, so it is
  raised. On the phone HUD its rules open. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
- `HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]` shows a made-up strike in
  the roll banner with its clock stopped `seconds` in, so a shot catches the dice tumbling or
  landed. `hit` is one d6 (the default), `best` is best of two d8, `save` is a d12 hit then a
  d20 wound save, `reroll` is a d8 miss and its re-roll, and `defence` is a d8 crit that the
  explorer's d8 defence of 6 turns into a wound. The first die tumbles from 0.2 to 1.0
  seconds, and each later one starts 1.15 seconds after the one before. The game itself is
  unchanged, so there is no close-up. Export it before `scripts/screens.sh`.
- `HEX_CRAWLER_ROUND=<n>` shows the banner that announces round n at full strength. A
  screenshot never shows the game's own, which would still be fading in. Export it before
  `scripts/screens.sh`.
- `HEX_CRAWLER_ATTACK=<seconds>[,<faces>[,enemy]]` has the active explorer, else the first one,
  strike the closest enemy with its first attack on the first play frame, in reach or not. With
  `enemy` that enemy strikes the explorer instead. An attacker with a melee weapon is first put
  next to its victim, so `enemy` picks an explorer with a free hex beside them. `faces` is what the dice show in the order they are rolled, split by `:`,
  the last one repeating (`6` if left out): `5:1` is an attack roll of 5 and then a defence roll or
  wound save of 1. The clock then stops `seconds` into that strike's roll banner. Unlike
  `HEX_CRAWLER_STRIKE` the strike is real, so with `--seed 2` a shot at 0.6 shows the
  board before the die lands and one at 1.5 shows the wound. Export it before `scripts/screens.sh`.
  The close-up runs on the same clock. The camera is all the way in from 0.65. With one die
  thrown the blow lands at 1.1, its effect is over at 1.75, and the camera goes back from 1.85 to
  2.15; each further throw adds 1.15 to those. Shoot 0.02 to 0.45 after the blow to see an effect.
  With `--seed 1`, these show each result: `1` dodged, `6:6:3` wounded, `6:6:20` saved, `12:12:3`
  destroyed, `5:5,enemy` blocked, `8:1,enemy` a crit. The attacker there is a flamer, or with
  `enemy` a blade. With `--seed 2` the enemy is an Ur-Ghul, so `enemy` shows claws.
- `HEX_CRAWLER_STATS_DIR=<dir>` saves each finished game's stats file in `<dir>` instead of
  `hex-crawler-stats/` beside the executable.
