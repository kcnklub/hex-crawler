#!/usr/bin/env bash
# Builds the browser version into target/web: the files in web/, miniquad's gl.js
# loader at the version Cargo.lock pins, the wasm, and the models and unit art it downloads once
# the menu is up. With --serve, also serves that folder at http://127.0.0.1:8000 (Host and Join
# need the relay, which serves it in production).
set -euo pipefail

usage="usage: scripts/web.sh [--serve]"
serve=
case ${1:-} in
  --serve) serve=1 ;;
  "") ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

cd "$(git rev-parse --show-toplevel)"
cargo build --release --locked --target wasm32-unknown-unknown
miniquad=$(cargo metadata --locked --format-version 1 |
  grep -o '"manifest_path":"[^"]*/miniquad-[0-9][^"/]*/Cargo.toml"' | head -1 |
  sed 's/^"manifest_path":"//; s/Cargo.toml"$//')
if [[ ! -f $miniquad/js/gl.js ]]; then
  echo "could not find miniquad's js/gl.js (looked in '$miniquad')" >&2
  exit 1
fi
rm -rf target/web
mkdir -p target/web
cp web/index.html web/net.js web/text_box.js "$miniquad/js/gl.js" target/web/
cp target/wasm32-unknown-unknown/release/hex-crawler.wasm target/web/
cp --parents assets/*/*.glb assets/{explorers,enemies}/*.png target/web/
echo "target/web"
if [[ -n $serve ]]; then
  python3 -m http.server --bind 127.0.0.1 --directory target/web 8000
fi
