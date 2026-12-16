#!/usr/bin/env bash
# Build the sandboxed Python guest into a WebAssembly component and record its
# content checksum. The component bundles a CPython runtime, so it is large
# (tens of megabytes) and is a build product, never committed; see ADR 0010 for
# why the checksum, not the artifact, is the supply-chain anchor.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
guest_dir="$here/guest"

if ! command -v componentize-py >/dev/null 2>&1; then
  echo "componentize-py not found. Install it with: uv tool install componentize-py" >&2
  exit 1
fi

cd "$guest_dir"
componentize-py -d "$here/wit" -w plugin componentize guest -o guest.wasm

# Record the lowercase hex SHA-256 the host enforces at load time.
if command -v shasum >/dev/null 2>&1; then
  shasum -a 256 guest.wasm | cut -d' ' -f1 > guest.sha256
else
  sha256sum guest.wasm | cut -d' ' -f1 > guest.sha256
fi

echo "Built $guest_dir/guest.wasm ($(wc -c < guest.wasm) bytes)"
echo "Checksum $(cat guest.sha256)"

mkdir -p dist
cp guest.wasm dist/
cat > dist/manifest.json <<JSON
{
  "id": "notes-phrases",
  "version": "1.0.0",
  "world": "omnicaliber:plugin/worker@1.0.0",
  "protocol": 2,
  "sha256": "$(cat guest.sha256)",
  "limits": {"memory_mib": 256, "fuel": 50000000, "deadline_ms": 5000},
  "exports": [
    {"name": "avoid", "role": "prose-rule", "options": {"phrase": "tea", "replacement": "coffee"}},
    {"name": "text", "role": "mapped-prose@1", "extension": "notes"},
    {"name": "glyph", "role": "image-ocr@1"}
  ]
}
JSON
