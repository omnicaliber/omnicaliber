#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/../.."
case "${1-}" in
  "")
    if [[ $# -ne 0 ]]; then
      echo "usage: bash tools/rule-codegen/generate.sh [--check]" >&2
      exit 2
    fi
    ;;
  --check)
    if [[ $# -ne 1 ]]; then
      echo "usage: bash tools/rule-codegen/generate.sh [--check]" >&2
      exit 2
    fi
    ;;
  *)
    echo "usage: bash tools/rule-codegen/generate.sh [--check]" >&2
    exit 2
    ;;
esac
cargo run --locked --package rule-codegen -- "$@"
cargo run --locked --package omnicaliber-cli --bin export-rules -- "$@"
