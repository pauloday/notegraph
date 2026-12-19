#!/bin/sh
# Builds the browser version into web/: the app compiled to WebAssembly
# (web/pkg/) and the font it ships (web/fonts/). Then serve web/ with any
# static server, e.g. `python3 -m http.server -d web`.
#
# Needs the wasm32-unknown-unknown target (`rustup target add
# wasm32-unknown-unknown`), wasm-bindgen-cli at the version in
# Cargo.lock, and DejaVu Sans Mono (the fonts-dejavu-core package), or
# FONT_DIR pointing at its .ttf files.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --target wasm32-unknown-unknown -p notegraph-gui
wasm-bindgen --target web --no-typescript --out-dir web/pkg \
    target/wasm32-unknown-unknown/release/notegraph.wasm

FONT_DIR=${FONT_DIR:-/usr/share/fonts/truetype/dejavu}
mkdir -p web/fonts
for face in DejaVuSansMono DejaVuSansMono-Bold DejaVuSansMono-Oblique DejaVuSansMono-BoldOblique; do
    cp "$FONT_DIR/$face.ttf" web/fonts/
done
echo "built web/pkg and web/fonts"
