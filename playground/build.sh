#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p omnicaliber-browser --target wasm32-unknown-unknown
mkdir -p playground/generated
wasm-bindgen target/wasm32-unknown-unknown/debug/omnicaliber_browser.wasm --target web --out-dir playground/generated --out-name engine
npm --prefix playground run bundle
git rev-parse --short HEAD > playground/dist/revision.txt
