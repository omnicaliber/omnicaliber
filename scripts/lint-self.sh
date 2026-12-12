#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

baseline_option=--baseline
case "${1:-}" in
  "") ;;
  --write-baseline) baseline_option=--write-baseline ;;
  *) echo "Usage: $0 [--write-baseline]" >&2; exit 2 ;;
esac
if (( $# > 1 )); then
  echo "Usage: $0 [--write-baseline]" >&2
  exit 2
fi

SECONDS=0
cargo build --locked --package omnicaliber-cli --bin omnicaliber
echo "Self-lint checker build: ${SECONDS}s" >&2
SECONDS=0

# ADR numbers live in filenames. Check one generated snapshot without saving it
# or baselining collisions; pipefail preserves inventory-generation failures.
uv run --locked --only-group dev python scripts/adr_inventory.py | \
  cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- \
    --config examples/adr-numbering.json --no-env-file --format jsonl -

echo "ADR inventory check: ${SECONDS}s" >&2
SECONDS=0

# Discovery finds prose and data files. Name the Rust files whose comments hold
# project prose, which leaves out tests, examples, bindings, and vendored code.
rust=()
while IFS= read -r -d '' path; do
  [[ -f "$path" ]] && rust+=("$path")
done < <(git ls-files --cached --others --exclude-standard --deduplicate -z -- \
  'src/*.rs' 'src/**/*.rs' 'rules-unslop/src/*.rs' 'syntax/src/*.rs' 'rules-standard/src/*.rs' 'tools/rule-codegen/src/*.rs' 'omnicaliber-cli/src/*.rs')
if (( ${#rust[@]} == 0 )); then
  echo "No project Rust sources found for comment checks." >&2
  exit 2
fi

# omnicaliber.json5 decides what to leave out. Discovery skips hidden paths, so
# name the ones that hold project prose.
cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- \
  --no-env-file "$baseline_option" lint-baseline.json -- \
  . .agents .github .pre-commit-config.yaml "${rust[@]}"
echo "Project prose, structured-data, and comment analysis: ${SECONDS}s" >&2
