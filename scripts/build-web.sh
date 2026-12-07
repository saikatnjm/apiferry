#!/usr/bin/env bash
# Build the web UI (Rust → WebAssembly) into crates/server/web-dist, which the server embeds.
#   scripts/build-web.sh           # optimised release build
#   scripts/build-web.sh --dev     # faster debug build
# Needs: rustup target add wasm32-unknown-unknown; cargo install wasm-bindgen-cli --version <same as Cargo.lock>
# Optional: wasm-opt (binaryen) shrinks the bundle further.
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE=wasm-release
DIR=wasm-release
if [[ "${1:-}" == "--dev" ]]; then PROFILE=dev; DIR=debug; fi

# Gentle on the machine: low priority, limited parallel jobs (see .cargo/config.toml).
nice -n 19 cargo build -p apiferry-web --target wasm32-unknown-unknown --profile "$PROFILE"

OUT=crates/server/web-dist
TMP=$(mktemp -d)
wasm-bindgen --target web --no-typescript --out-dir "$TMP" --out-name app \
  "target/wasm32-unknown-unknown/$DIR/apiferry_web.wasm"

if command -v wasm-opt >/dev/null && [[ "$PROFILE" != dev ]]; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int -o "$TMP/app_bg.wasm" "$TMP/app_bg.wasm"
fi

# content-hashed names so browsers can cache them forever
hash() { sha256sum "$1" | cut -c1-10; }
H_JS=$(hash "$TMP/app.js"); H_WASM=$(hash "$TMP/app_bg.wasm"); H_CSS=$(hash crates/web/assets/style.css)
find "$OUT" -mindepth 1 ! -name .gitkeep -delete
cp "$TMP/app.js" "$OUT/app-$H_JS.js"
cp "$TMP/app_bg.wasm" "$OUT/app-$H_WASM.wasm"
cp crates/web/assets/style.css "$OUT/style-$H_CSS.css"
sed -e "s#/__JS__#/app-$H_JS.js#; s#/__WASM__#/app-$H_WASM.wasm#g; s#/__CSS__#/style-$H_CSS.css#" \
  crates/web/assets/index.html > "$OUT/index.html"
rm -rf "$TMP"

echo "Web UI built into $OUT:"
ls -la "$OUT" | grep -v gitkeep
if command -v gzip >/dev/null; then
  echo "wasm gzipped: $(gzip -9c "$OUT"/app-*.wasm | wc -c) bytes"
fi
