#!/usr/bin/env bash
# Runs relay/tests/protocol.rs against the Worker in relay-worker/ under `wrangler dev`. Needs
# worker-build (`cargo install worker-build`) and Node, for `npx wrangler@4`.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
port=$((18787 + RANDOM % 1000))
assets=$(mktemp -d)
log=$(mktemp)
echo '<!DOCTYPE html><title>relay test</title>' >"$assets/index.html"
(cd relay-worker && exec setsid npx --yes wrangler@4 dev --port "$port" --ip 127.0.0.1 \
  --assets "$assets") >"$log" 2>&1 &
wrangler=$!
trap 'kill -- -$wrangler 2>/dev/null; rm -rf "$assets" "$log"' EXIT

for _ in $(seq 600); do
  curl -sf -o /dev/null "http://127.0.0.1:$port/" && break
  if ! kill -0 "$wrangler" 2>/dev/null; then
    cat "$log" >&2
    echo "wrangler dev stopped before it served the page" >&2
    exit 1
  fi
  sleep 0.5
done
if ! curl -sf -o /dev/null "http://127.0.0.1:$port/"; then
  cat "$log" >&2
  echo "wrangler dev did not serve the page within 5 minutes" >&2
  exit 1
fi
HEX_CRAWLER_RELAY="ws://127.0.0.1:$port" cargo test --locked -p hex-crawler-relay --test protocol
