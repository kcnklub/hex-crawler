#!/usr/bin/env bash
# Plays the browser build as a phone and as a desktop, and checks what has broken in browsers
# before. Needs Node 22 and Chromium, like the play-test skill. Screenshots go in target/web-check.
set -euo pipefail

# The middle of Play Solo at each size. A test in src/menu.rs fails if the button moves.
phone_play_solo=195,282
desktop_play_solo=640,317
# The browser downloads this before it shows anything, so models and art stay out of it.
max_wasm_bytes=5500000

cd "$(git rev-parse --show-toplevel)"
scripts/web.sh
wasm_bytes=$(stat -c %s target/web/hex-crawler.wasm)
if ((wasm_bytes > max_wasm_bytes)); then
  echo "hex-crawler.wasm is $wasm_bytes bytes, over $max_wasm_bytes: is a model or picture inside it?" >&2
  exit 1
fi

port=$((20000 + RANDOM % 10000))
python3 -m http.server --bind 127.0.0.1 --directory target/web "$port" >/dev/null 2>&1 &
trap 'kill %1' EXIT
play=(.claude/skills/play-test/play-test.mjs --url "http://127.0.0.1:$port/")

sharp='expect:glcanvas.width === Math.round(innerWidth * devicePixelRatio)'
in_menu='expect:!document.getElementById("name-box").hidden'
in_play='expect:document.getElementById("name-box").hidden'
no_page_gestures='expect:["touchAction", "userSelect"].every((p) => getComputedStyle(glcanvas)[p] === "none")'
no_context_menu='expect:!glcanvas.dispatchEvent(new MouseEvent("contextmenu", { cancelable: true, bubbles: true }))'
typing='expect:document.activeElement.id === "name-box"'
open_keyboard='expect:Object.defineProperty(visualViewport, "height", { value: 300, configurable: true })'
above_keyboard='expect:document.activeElement.getBoundingClientRect().bottom <= 300'
close_keyboard='expect:delete visualViewport.height'
page_back='expect:!document.body.style.transform'

"${play[@]}" --out target/web-check/phone --size 390x664@2 --touch \
  "$in_menu" "$sharp" "$no_page_gestures" \
  "click:#name-box" "$typing" "$open_keyboard" "$above_keyboard" shot:keyboard "$close_keyboard" "$page_back" \
  "pan:$phone_play_solo,195,600" wait:500 "$in_menu" \
  "click:$phone_play_solo" "$in_play" wait:3000 "$in_play" shot:play &
phone=$!
"${play[@]}" --out target/web-check/desktop --size 1280x800 \
  "$sharp" "$no_context_menu" "click:$desktop_play_solo" "$in_play" wait:8000 turn:640,300,760,340 shot:play &
desktop=$!
failed=0
wait "$phone" || { echo "the phone check failed" >&2; failed=1; }
wait "$desktop" || { echo "the desktop check failed" >&2; failed=1; }
exit "$failed"
