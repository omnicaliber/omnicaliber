#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=scripts/wasm-c-toolchain.sh disable=SC1091
source scripts/wasm-c-toolchain.sh
cargo build --locked -p omnicaliber-browser --target wasm32-unknown-unknown
node scripts/check-wasm-imports.mjs target/wasm32-unknown-unknown/debug/omnicaliber_browser.wasm
mkdir -p playground/generated
wasm-bindgen target/wasm32-unknown-unknown/debug/omnicaliber_browser.wasm --target web --out-dir playground/generated --out-name engine
npm --prefix playground run bundle
git rev-parse --short HEAD > playground/dist/revision.txt
