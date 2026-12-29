#!/usr/bin/env bash
# Runs a built game alone in an empty folder, as a friend who downloads it would, and checks that
# it draws and leaves nothing behind. Needs xvfb-run. Usage: scripts/native-check.sh [EXE]
set -euo pipefail

exe=$(realpath "${1:-target/debug/hex-crawler}")
alone=$(mktemp -d)
trap 'rm -rf "$alone"' EXIT
cp "$exe" "$alone/hex-crawler"
cd "$alone"
# Without this folder the game would find its art and models even if it read them at run time.
moved=$(strings hex-crawler | grep -cE '(/home|/root|/Users)/[^ ]*/assets/' || true)
if ((moved > 0)); then
  echo "the game names $moved asset files by their path on the machine that built it" >&2
  exit 1
fi
HOME="$alone" HEX_CRAWLER_END=victory HEX_CRAWLER_SHOT="$alone/shot.png" \
  timeout 120 xvfb-run -a -s "-screen 0 1280x800x24" ./hex-crawler
[[ -s shot.png ]] || { echo "it drew no screenshot" >&2; exit 1; }
if [[ -e hex-crawler-stats ]]; then
  echo "a made-up encounter saved a stats file" >&2
  exit 1
fi
