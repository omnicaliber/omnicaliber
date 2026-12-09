#!/usr/bin/env bash
# Regenerate the worker-protocol schema and all language bindings from main.tsp.
# The schema and bindings are checked in; CI runs this and fails on any diff.
#
# Requires: npm deps installed here (npm ci), uv, and cargo-typify on PATH.
set -euo pipefail
cd "$(dirname "$0")"

echo "==> compiling TypeSpec -> JSON Schema bundle"
npx tsp compile .

echo "==> normalizing bundle -> worker-protocol-v1.json"
node scripts/normalize.mjs tsp-output/worker-protocol-v1.json worker-protocol-v1.json

node scripts/gen-limits.mjs

echo "==> generating TypeScript binding"
mkdir -p typescript
node scripts/gen-ts.mjs worker-protocol-v1.json typescript/worker-protocol.ts

echo "==> generating Python binding (stdlib dataclasses)"
# Workers run as a bare `python3 script.py` with no third-party packages, so the
# binding must be import-safe with only the standard library -> dataclasses.
mkdir -p python
uvx --from "datamodel-code-generator==0.*" datamodel-codegen \
  --input worker-protocol-v1.json \
  --input-file-type jsonschema \
  --output-model-type dataclasses.dataclass \
  --disable-timestamp \
  --output python/worker_protocol.py
node scripts/strip-py-root.mjs python/worker_protocol.py
# Let the repo's ruff prune now-unused imports and format to match CI.
(cd ../.. && uv run --locked --only-group dev ruff check --fix --quiet schemas/worker-protocol/python/worker_protocol.py || true)
(cd ../.. && uv run --locked --only-group dev ruff format schemas/worker-protocol/python/worker_protocol.py)

echo "==> generating Rust binding (serde via typify)"
cargo typify --no-builder --additional-derive PartialEq \
  worker-protocol-v1.json --output ../../src/plugins/protocol.rs
# Format to match the repo's `cargo fmt --check` gate, so the fmt and drift
# checks stay in agreement even if a typify bump changes its raw output.
rustfmt --edition 2024 ../../src/plugins/protocol.rs

echo "==> done"
