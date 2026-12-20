#!/usr/bin/env bash
# Run from the repository root. Only the first and last checks can submit text.
set -euo pipefail
sample=examples/docs/pangram
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
python3 - "$sample/budget.json" "$work" <<'PY'
import json
import pathlib
import sys

rates = json.loads(pathlib.Path(sys.argv[1]).read_text())
for name, limit in [("live", 0.05), ("reuse", 0)]:
    rates["budget_usd"] = limit
    (pathlib.Path(sys.argv[2]) / f"{name}.json").write_text(json.dumps(rates))
PY

check_article() {
    echo "$1"
    local status=0
    omnicaliber check --config "$sample/policy.json" --rule omnicaliber/ai-generated-prose \
        --verbose --cache-dir "$work/cache" --budget "$work/$2.json" \
        --accounting-report "$work/report.json" "$work/post.md" || status=$?
    if ((status > 1)); then exit "$status"; fi
    python3 - "$work/report.json" "$2" <<'PY'
import json
import pathlib
import sys

report = json.loads(pathlib.Path(sys.argv[1]).read_text())
calls = len(report["entries"])
savings = report["cache_savings"]
print(f'Calls {calls}, estimated cost ${report["accounted_usd"] or 0:.2f}, '
      f'hits {savings["hits"]}, saved ${savings["estimated_savings_usd"] or 0:.2f}')
if (calls, savings["hits"]) != ((1, 0) if sys.argv[2] == "live" else (0, 1)):
    sys.exit("Unexpected provider reuse")
PY
}

cp "$sample/article.md" "$work/post.md"
check_article "Initial file" live
check_article "Same file" reuse
{ printf '\n\n'; sed '1s/^On/**On**/' "$sample/article.md"; } > "$work/post.md"
check_article "New markup" reuse
printf '\nWe walked home.\n' >> "$work/post.md"
check_article "New prose" live
