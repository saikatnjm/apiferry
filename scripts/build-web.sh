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
# erase_components: Leptos type-erases its views, so far less generic code is generated:
# about 13% smaller (gzipped) and a faster build. Same UI. Only for the optimised build.
# remap-path-prefix: panic messages carry source paths. Short, fixed ones instead of this PC's
# home folder and checkout path: nothing personal in the shipped file, and it is smaller.
# (Passed as CARGO_ENCODED_RUSTFLAGS so a checkout path with spaces still works.)
if [[ "$PROFILE" != dev ]]; then
  FLAGS=(--cfg erase_components "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src=/deps" "--remap-path-prefix=$PWD=/apiferry")
  if [[ -n "${RUSTFLAGS:-}" ]]; then read -ra EXTRA <<< "$RUSTFLAGS"; FLAGS=("${EXTRA[@]}" "${FLAGS[@]}"); fi
  export CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${FLAGS[*]}")"
  unset RUSTFLAGS
fi
nice -n 19 cargo build -p apiferry-web --target wasm32-unknown-unknown --profile "$PROFILE"

OUT=crates/server/web-dist
TMP=$(mktemp -d)
wasm-bindgen --target web --no-typescript --out-dir "$TMP" --out-name app \
  "target/wasm32-unknown-unknown/$DIR/apiferry_web.wasm"

# wasm-opt (binaryen): 15% smaller and ~60% fewer functions. The WebView keeps bookkeeping per
# function, so that is about 12 MB less memory in the desktop app, not just a smaller download.
# The --enable flags only name features current Rust already emits. One core by default.
if [[ "$PROFILE" != dev ]]; then
  if command -v wasm-opt >/dev/null; then
    # -Oz, then GUFA (whole-program type flow: finds more dead code and constants), then -Oz
    # again to clean up after it: about 2 KB smaller (Brotli) than -Oz alone.
    BINARYEN_CORES="${BINARYEN_CORES:-1}" wasm-opt -Oz --gufa -Oz --converge \
      --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
      --enable-mutable-globals --enable-reference-types --enable-multivalue \
      -o "$TMP/app_bg.wasm" "$TMP/app_bg.wasm"
  elif [[ -n "${REQUIRE_WASM_OPT:-}" ]]; then
    echo "error: wasm-opt not found (install binaryen), and REQUIRE_WASM_OPT is set" >&2; exit 1
  else
    echo "note: wasm-opt not found, so the bundle is larger and uses more memory (install binaryen)" >&2
  fi
fi

# content-hashed names so browsers can cache them forever
hash() { sha256sum "$1" | cut -c1-10; }
H_JS=$(hash "$TMP/app.js"); H_WASM=$(hash "$TMP/app_bg.wasm"); H_CSS=$(hash crates/web/assets/style.css)
find "$OUT" -mindepth 1 ! -name .gitkeep -delete
cp "$TMP/app.js" "$OUT/app-$H_JS.js"
cp "$TMP/app_bg.wasm" "$OUT/app-$H_WASM.wasm"
cp crates/web/assets/style.css "$OUT/style-$H_CSS.css"
sed -e "s#/__JS__#/app-$H_JS.js#; s#/__WASM__#/app-$H_WASM.wasm#g; s#/__CSS__#/style-$H_CSS.css#" \
  crates/web/assets/index.html | awk -v f=crates/web/assets/sandbox.js '
    /@@SANDBOX@@/ { while ((getline line < f) > 0) print line; next } { print }' > "$OUT/index.html"
grep -q "@@SANDBOX@@" "$OUT/index.html" && { echo "error: sandbox.js was not put into index.html" >&2; exit 1; }
rm -rf "$TMP"

echo "Web UI built into $OUT:"
ls -la "$OUT" | grep -v gitkeep
if command -v gzip >/dev/null; then
  echo "wasm gzipped: $(gzip -9c "$OUT"/app-*.wasm | wc -c) bytes"
fi
