#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/screens.sh [--seed N] [--focus] [--all-screens] [--headless|--window] [--out DIR] [pose ...]"
seed=1
focus=
all_screens=
display=auto
out=target/screens
poses=()
while (($#)); do
  case $1 in
    --seed) seed=$2; shift 2 ;;
    --focus) focus=1; shift ;;
    --all-screens) all_screens=1; shift ;;
    --headless) display=headless; shift ;;
    --window) display=window; shift ;;
    --out) out=$2; shift 2 ;;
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
cargo build --release --locked
mkdir -p "$out/small"
out=$(realpath "$out")
rm -f "$out"/shot-*.png "$out"/shot-*.log "$out"/small/shot-*.png "$out"/screen-*.png "$out"/screen-*.log \
  "$out"/small/screen-*.png "$out"/poses.txt "$out"/pickcheck.txt

run() {
  if [[ $display == headless ]]; then
    timeout 120 xvfb-run -a -s "-screen 0 1280x800x24" env "$@" target/release/hex-crawler
  else
    timeout 120 env "$@" target/release/hex-crawler
  fi
}
common=(HEX_CRAWLER_SEED="$seed")
[[ -n $focus ]] && common+=(HEX_CRAWLER_FOCUS=1)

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
  for screen in menu select lobby; do
    shoot "screen-$screen" "$screen screen" "${common[@]}" HEX_CRAWLER_SCREEN="$screen"
  done
  shoot screen-menu-hover "menu, Host a table hovered" "${common[@]}" \
    HEX_CRAWLER_SCREEN=menu HEX_CRAWLER_CURSOR=256,331
  shoot screen-play-die "play, die 1 selected" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_DIE=0
  shoot screen-play-log "play after 2 rounds, log scrolled up 4 rows" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_ROUNDS=2 HEX_CRAWLER_LOG_SCROLL=4
  shoot screen-play-aim "play, aiming an attack" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_DIE="${HEX_CRAWLER_AIM_DIE:-0}" HEX_CRAWLER_AIM=1
  shoot screen-play-help "play, controls shown" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_HELP=1
  shoot screen-play-fold "play, log folded" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_LOG_FOLD=1
  shoot screen-play-small "play, 800x500 window" "${common[@]}" \
    HEX_CRAWLER_PROBE="${poses[0]}" HEX_CRAWLER_DIE=0 HEX_CRAWLER_WINDOW=800x500
fi

if ! run "${common[@]}" HEX_CRAWLER_PICKCHECK=1 HEX_CRAWLER_PROBE="${poses[0]}" 2>"$out/pickcheck.txt"; then
  cat "$out/pickcheck.txt" >&2
  echo "pickcheck failed" >&2
  exit 1
fi

printf '%s\n' "${shots[@]}"
