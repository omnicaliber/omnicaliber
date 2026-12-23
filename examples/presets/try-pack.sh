#!/usr/bin/env bash
# Run with omnicaliber and jq on PATH. All writes stay in a temporary directory.
set -euo pipefail

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p docs/decisions
record=docs/decisions/0001-storage.md
printf '# Storage\n\n## Context\n\n## Decision\n' > "$record"

omnicaliber pack inspect adr@1 | jq -e '.layers' > omnicaliber.pack.json
omnicaliber pack inspect omnicaliber.pack.json > inspection.json
# Review the policy before approving it. This example uses our own export.
jq '.config, .files, .source' inspection.json
digest=$(jq -er '.source.sha256' inspection.json)
pack=(omnicaliber.pack.json --approve "$digest")

status=0
omnicaliber pack try "${pack[@]}" > preview.json || status=$?
if [[ $status != 1 ]]; then
  echo "Expected a missing heading, got exit $status" >&2
  exit 1
fi
jq -er '.artifacts[].findings[] | select(.rule_id == "omnicaliber/required-sections") | .message' preview.json

omnicaliber pack init "${pack[@]}"
rm omnicaliber.pack.json
printf '\n## Consequences\n' >> "$record"
omnicaliber check '**/*.md' 'docs/decisions/[0-9][0-9][0-9][0-9]-*.md'
echo "The saved policy passed after the repair."
