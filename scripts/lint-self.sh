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

# Include untracked project inputs; exclude fixtures with intentional violations.
files=()
while IFS= read -r -d '' path; do
  [[ -f "$path" ]] && files+=("$path")
done < <(git ls-files --cached --others --exclude-standard --deduplicate -z -- \
  '*.md' ':(glob)schemas/**/*.json' ':(glob).github/workflows/*.yml' ':(glob).github/workflows/*.yaml' \
  '.pre-commit-config.yaml' 'examples/ubiquitous-language-cases.jsonl' \
  ':!:vendor/**' ':!:examples/*.md' ':!:tests/**' \
  ':!:python/tests/**' ':!:javascript/tests/**')

if (( ${#files[@]} == 0 )); then
  echo "No project inputs found for self-lint." >&2
  exit 2
fi

echo "Self-lint: ${#files[@]} project inputs" >&2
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
cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- \
  --config omnicaliber.json --no-env-file \
  "$baseline_option" lint-baseline.json -- "${files[@]}"
echo "Project prose and structured-data analysis: ${SECONDS}s" >&2
