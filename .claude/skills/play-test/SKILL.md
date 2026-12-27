---
name: play-test
description: "Play the browser build with a script: click, drag, touch and take screenshots. Use when a change touches the browser build, touch input or a phone's layout, or to check a staging or live site."
---

# Play test

`play-test.mjs` builds this checkout for the browser and plays it in headless Chromium. It needs
Node 22 and Chromium, and installs nothing.

```sh
.claude/skills/play-test/play-test.mjs shot:menu click:640,340 wait:2500 shot:play
.claude/skills/play-test/play-test.mjs --size 390x664@2 --touch click:195,285 wait:2500 pinch:195,300,80,200 shot:zoomed
```

1. Run it with `shot:menu` alone to find what to click. Points are page pixels, before `@SCALE`
   enlarges the shot. Run it with no arguments for every option and step.
2. Run it again with the steps that use what changed, and a `shot` after each one. Each run starts
   at the menu, on a new board, because the page cannot read `HEX_CRAWLER_SEED`.
3. Read every shot. Below their paths it prints each console message with its count.

`--url` plays another address, such as a staging site. **Host** and **Join** need one with a relay:
a deployed site, or `npx wrangler@4 dev` in `relay-worker/`.

Done when it exits 0, you have looked at each shot, and you have reported any console errors. It
exits 1 when the game crashes, freezes or a step fails.
