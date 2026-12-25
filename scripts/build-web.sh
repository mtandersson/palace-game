#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release --no-default-features --features web --target wasm32-unknown-unknown --bin palace
mq=$(cargo metadata --locked --format-version 1 --no-default-features --features web --filter-platform wasm32-unknown-unknown | python3 -c 'import json,sys,os
print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"]=="miniquad"))')
out=target/web
mkdir -p "$out"
cp web/index.html "$mq/js/gl.js" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/palace.wasm" "$out/"
cp LICENSE "$out/"
cp "$mq/LICENSE-MIT" "$out/miniquad-license.txt"
cp assets/deck/LICENSE "$out/deck-license.txt"
cp assets/fonts/LICENSE.txt "$out/font-license.txt"
cp assets/icon/icon-64.png "$out/icon.png"
cp web/{tables.json,tables.js,table-worker.js} "$out/"
cp web/manifest.webmanifest assets/icon/{icon-192,icon-512,icon-maskable-512,apple-touch-icon}.png "$out/"
python3 scripts/build-worker.py
