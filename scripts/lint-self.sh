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

# The public mirror omits the two indexes and the publication inventory.
if [[ -f scripts/publication/inventory.json ]]; then
  internal_check() {
    uv run --locked --only-group dev cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- "$@"
  }
  internal_check plugins test scripts/unslop.cases.json scripts/agent-instructions.cases.json
  internal_check --no-env-file --config lint-unslop.json --rule unslop/deterministic \
    README.md AGENTS.md '.agents/skills/**/SKILL.md' 'skills/**/*.md' 'docs-site/src/content/docs/**/*.md'
  internal_check --no-env-file --config lint-conventions.json --rule conventions/doc-snapshots \
    README.md AGENTS.md '.agents/skills/**/SKILL.md' 'skills/**/*.md' 'docs/*.md' 'docs/requirements/*.md' \
    'docs-site/src/content/docs/**/*.md'
  internal_check --no-env-file --config lint-conventions.json --rule conventions/commands AGENTS.md
  internal_check --no-env-file --config lint-conventions.json --rule conventions/commands --rule conventions/skill-name \
    '.agents/skills/**/SKILL.md' 'skills/**/SKILL.md'
  internal_check --no-env-file --config lint-conventions.json --rule conventions/specs --rule conventions/decisions \
    docs/requirements docs/decisions
fi

# omnicaliber.json5 decides what to leave out.
cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- \
  --no-env-file "$baseline_option" lint-baseline.json -- .
echo "Project prose, structured-data, and comment analysis: ${SECONDS}s" >&2
