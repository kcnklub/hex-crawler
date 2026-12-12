#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/screens.sh [--seed N] [--focus] [--headless|--window] [--out DIR] [pose ...]"
seed=1
focus=
display=auto
out=target/screens
poses=()
while (($#)); do
  case $1 in
    --seed) seed=$2; shift 2 ;;
    --focus) focus=1; shift ;;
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
rm -f "$out"/shot-*.png "$out"/shot-*.log "$out"/small/shot-*.png "$out"/poses.txt "$out"/pickcheck.txt

run() {
  if [[ $display == headless ]]; then
    timeout 120 xvfb-run -a -s "-screen 0 1280x800x24" env "$@" target/release/hex-crawler
  else
    timeout 120 env "$@" target/release/hex-crawler
  fi
}
common=(HEX_CRAWLER_SEED="$seed")
[[ -n $focus ]] && common+=(HEX_CRAWLER_FOCUS=1)

n=0
for pose in "${poses[@]}"; do
  n=$((n + 1))
  echo "shot-$n: pose $pose" >>"$out/poses.txt"
  if ! run "${common[@]}" HEX_CRAWLER_PROBE="$pose" HEX_CRAWLER_SHOT="$out/shot-$n.png" 2>"$out/shot-$n.log"; then
    cat "$out/shot-$n.log" >&2
    echo "shot-$n (pose $pose) failed; log in $out/shot-$n.log" >&2
    exit 1
  fi
  if [[ ! -s $out/shot-$n.png ]]; then
    echo "shot-$n (pose $pose) wrote no $out/shot-$n.png; log in $out/shot-$n.log" >&2
    exit 1
  fi
  magick "$out/shot-$n.png" -resize '1024x>' "$out/small/shot-$n.png"
done

if ! run "${common[@]}" HEX_CRAWLER_PICKCHECK=1 HEX_CRAWLER_PROBE="${poses[0]}" 2>"$out/pickcheck.txt"; then
  cat "$out/pickcheck.txt" >&2
  echo "pickcheck failed" >&2
  exit 1
fi

for ((i = 1; i <= n; i++)); do
  echo "$out/small/shot-$i.png"
done
