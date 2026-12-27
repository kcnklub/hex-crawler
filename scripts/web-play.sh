#!/usr/bin/env bash
# Plays the browser build in headless Chromium: web-play/ builds this checkout, or opens the page
# --url names, then takes the steps given, saves the screenshots and prints what the page logged.
# Run it with no arguments to list the options and steps. Needs Chromium or Chrome.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
exec cargo run --quiet --locked -p web-play -- "$@"
