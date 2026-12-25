#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/screens.sh [--seed N] [--focus] [--all-screens] [--size WxH] [--touch] [--headless|--window] [--out DIR] [pose ...]"
seed=1
focus=
all_screens=
touch=
display=auto
out=target/screens
size=1280x800
poses=()
while (($#)); do
  case $1 in
    --seed) seed=$2; shift 2 ;;
    --focus) focus=1; shift ;;
    --all-screens) all_screens=1; shift ;;
    --headless) display=headless; shift ;;
    --window) display=window; shift ;;
    --out) out=$2; shift 2 ;;
    --size) size=$2; shift 2 ;;
    --touch) touch=1; shift ;;
    -h|--help) echo "$usage"; exit 0 ;;
    -*) echo "$usage" >&2; exit 2 ;;
    *) poses+=("$1"); shift ;;
  esac
done
((${#poses[@]})) || poses=(0,40,1 90,60,1 0,35,1.8)

if [[ $display == auto ]]; then
  if command -v xvfb-run >/dev/null; then display=headless; else display=window; fi
fi
if [[ $display == headless ]] && ! command -v xvfb-run >/dev/null; then
  echo "--headless needs xvfb-run (Arch package xorg-server-xvfb)" >&2
  exit 1
fi

cd "$(git rev-parse --show-toplevel)"
cargo build --release --locked --bins
cargo build --release --locked -p hex-crawler-relay --bin local-relay
mkdir -p "$out/small"
out=$(realpath "$out")
rm -f "$out"/shot-*.png "$out"/shot-*.log "$out"/small/shot-*.png "$out"/screen-*.png "$out"/screen-*.log \
  "$out"/small/screen-*.png "$out"/poses.txt "$out"/pickcheck.txt "$out"/relay.txt

run() {
  if [[ $display == headless ]]; then
    timeout 120 xvfb-run -a -s "-screen 0 ${size}x24" env "$@" target/release/hex-crawler
  else
    timeout 120 env "$@" target/release/hex-crawler
  fi
}
common=(HEX_CRAWLER_SEED="$seed" HEX_CRAWLER_SIZE="$size")
[[ -n $focus ]] && common+=(HEX_CRAWLER_FOCUS=1)
[[ -n $touch ]] && common+=(HEX_CRAWLER_TOUCH=1)

# shoot NAME WHAT ENV...: save NAME.png and its small copy, or stop with its log.
shoot() {
  local name=$1 what=$2
  shift 2
  if ! run "$@" HEX_CRAWLER_SHOT="$out/$name.png" 2>"$out/$name.log"; then
    cat "$out/$name.log" >&2
    echo "$name ($what) failed; log in $out/$name.log" >&2
    exit 1
  fi
  if [[ ! -s $out/$name.png ]]; then
    echo "$name ($what) wrote no $out/$name.png; log in $out/$name.log" >&2
    exit 1
  fi
  magick "$out/$name.png" -resize '1024x>' "$out/small/$name.png"
  shots+=("$out/small/$name.png")
}

shots=()
n=0
for pose in "${poses[@]}"; do
  n=$((n + 1))
  echo "shot-$n: pose $pose" >>"$out/poses.txt"
  shoot "shot-$n" "pose $pose" "${common[@]}" HEX_CRAWLER_PROBE="$pose"
done

if [[ -n $all_screens ]]; then
  # The lobby shows the room code the relay hands out, so it hosts on a local stand-in.
  target/release/local-relay >"$out/relay.txt" &
  relay_pid=$!
  trap 'kill $relay_pid 2>/dev/null' EXIT
  until [[ -s $out/relay.txt ]]; do sleep 0.1; done
  for screen in menu join select lobby precipice; do
    shoot "screen-$screen" "$screen screen" "${common[@]}" HEX_CRAWLER_SCREEN="$screen" \
      HEX_CRAWLER_RELAY="$(cat "$out/relay.txt")"
  done
  shoot screen-play-die "play, die 1 selected" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_DIE=0
  shoot screen-play-card "play, card 1 chosen" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_CARD=0
  shoot screen-play-pay "play, card 1 and a target chosen" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_CARD=0,target
  shoot screen-play-hover "play, card 1 hovered with no die selected" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_CARD_HOVER=0
  shoot screen-play-hover-blocked "play, card 3 hovered with no die selected" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_CARD_HOVER=2
  shoot screen-play-gear "play, an explorer with gear" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_GEAR=1 HEX_CRAWLER_DIE=0 \
    HEX_CRAWLER_SEED=2
  shoot screen-play-log "play, log drawer open and scrolled up 3 rows" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_LOG_OPEN=1 HEX_CRAWLER_LOG_SCROLL=3
  shoot screen-round "play, the banner that announces round 2" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_ROUND=2
  for end in victory defeat; do
    shoot "screen-$end" "$end banner" "${common[@]}" HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_END="$end"
  done
  shoot screen-stats "stats, whole game" "${common[@]}" HEX_CRAWLER_PROBE="${poses[0]}" \
    HEX_CRAWLER_END=victory HEX_CRAWLER_STATS=total
  shoot screen-stats-round "stats, round 2" "${common[@]}" HEX_CRAWLER_PROBE="${poses[0]}" \
    HEX_CRAWLER_END=defeat HEX_CRAWLER_STATS=2
fi

if ! run "${common[@]}" HEX_CRAWLER_PICKCHECK=1 HEX_CRAWLER_PROBE="${poses[0]}" 2>"$out/pickcheck.txt"; then
  cat "$out/pickcheck.txt" >&2
  echo "pickcheck failed" >&2
  exit 1
fi

printf '%s\n' "${shots[@]}"
