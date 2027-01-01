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
  cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- check \
    --config examples/adr-numbering.json --no-env-file --format jsonl -

echo "ADR inventory check: ${SECONDS}s" >&2
SECONDS=0

cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- test scripts/project.cases.json
cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- test examples/docs/frontmatter/suite.json

# Check the selection and accounting paths against real prose without sending it.
for rule in glossary unslop; do
  cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- check \
    --config "examples/docs/$rule/policy.json" --budget examples/budget.json5 \
    --no-env-file --plan docs-site/src/content/docs/reference/terms.md docs/requirements/rules.md |
    python3 -c '
import json, sys
plan = json.load(sys.stdin)
scopes = plan["selections"]
selected = sum(s["selected"] for s in scopes)
excluded = sum(s["excluded"] for s in scopes)
if not selected or not excluded or selected != len(plan["entries"]):
    sys.exit("Expected both selected and excluded sentences in the plan")
cost = plan["estimated_usd"]
name = scopes[0]["context"]["rule_id"]
questions = sum(sum(s["question_counts"].values()) for s in scopes)
print(f"{name} plan: {questions} questions, {selected} selected, {excluded} excluded, estimated USD {cost:.6f}")
'
done

python3 scripts/benchmark_site.py --check

# The public mirror omits the two indexes and the publication inventory.
if [[ -f scripts/publication/inventory.json ]]; then
  internal_check() {
    uv run --locked --only-group dev cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- "$@"
  }
  python3 -m unittest discover -s scripts -p calibration_tests.py
  python3 -m unittest discover -s scripts -p "*benchmark_tests.py"
  internal_check check --no-env-file --config scripts/calibration-policy.json \
    --budget plugins/code-comments/budget.json --plan \
    docs-site/src/content/docs/reference/terms.md docs-site/src/content/docs/tutorials/first-check.md |
    python3 -c '
import json, sys
plan = json.load(sys.stdin)
from collections import Counter
questions = Counter()
for scope in plan["selections"]:
    questions.update(scope["question_counts"])
glossary = [s for s in plan["selections"] if "terminology" in s["question_counts"]]
requests = [e for e in plan["entries"] if e["context"]["rule_id"] == "omnicaliber/ubiquitous-language-decision-model"]
if len(glossary) != 2 or not all(s["selected"] for s in glossary):
    sys.exit("Expected glossary coverage on both project pages")
if len(requests) != sum((s["selected"] + 3) // 4 for s in glossary):
    sys.exit("Expected glossary batches of four within each page")
if not all(e["model"] == "typesafe/jev-1.14" for e in requests):
    sys.exit("Expected Jev for the project glossary")
if not all(questions.get(key) for key in ("terminology", "goal_as_object", "puffery")):
    sys.exit("Missing project calibration questions")
print("Project review plan:", questions, "estimated USD", plan["estimated_usd"])
'
  internal_check check --no-env-file --config examples/docs/glossary/section.json \
    --budget examples/budget.json5 --plan docs-site/src/content/docs/tutorials/first-check.md |
    python3 -c '
import json, sys
if not json.load(sys.stdin)["entries"]:
    sys.exit("Expected the Rules and checks section to cover the first-check tutorial")
'
  pages=()
  for page in docs-site/src/content/docs/{how-to,reference,explanation,tutorials}/*.md; do
    [[ "$page" == docs-site/src/content/docs/reference/rules.md ]] || pages+=("$page")
  done
  coverage=()
  for rule in reader-task-alignment information-hierarchy redundant-exposition premature-detail; do
    coverage+=(--min-worker-targets "unslop/$rule=${#pages[@]}")
  done
  internal_check check --no-env-file --config lint-unslop-review.json \
    "${coverage[@]}" "${pages[@]}"
  internal_check test scripts/conventions.cases.json
  internal_check plugin test-suite scripts/unslop.cases.json scripts/agent-instructions.cases.json
  internal_check check --no-env-file --config lint-conventions.json \
    README.md AGENTS.md '.agents/skills/**/SKILL.md' 'skills/**/*.md' 'docs/*.md' \
    docs/requirements docs/decisions 'docs-site/src/content/docs/**/*.md'
fi

# omnicaliber.json5 decides what to leave out.
cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- check \
  --no-env-file --error-on missing-comparison-file "$baseline_option" lint-baseline.json -- .
echo "Project prose, structured-data, and comment analysis: ${SECONDS}s" >&2
