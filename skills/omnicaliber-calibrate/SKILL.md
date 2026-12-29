---
name: omnicaliber-calibrate
description: Tune an existing OmniCaliber rule for a project. Compare thresholds, glossary batch sizes, misses, false alarms, review effort and cost on labeled documents and edits. Use when deciding which settings earn a place in review or CI.
---

# Calibrate a project rule

Start with the rule, current configuration and a decision the maintainer
needs to make. Record the minimum recall, maximum false alarms and
unresolved targets, review time and spending limits before comparing costs.
If the project has no criteria, state provisional ones and keep the result
exploratory. Leave project settings unchanged unless asked to apply a choice.

## Build a small replay

Read the policy and recent review corrections. Collect real mistakes, valid
exceptions and plausible near misses. Label each target from the policy
before inspecting scores. Set disputed cases aside for review and list them.
Keep each document, its revisions and close copies in one split. Reserve
whole documents for a final check. Keep sensitive material local unless
the user authorizes sending it to the provider.

For a deterministic rule, replay the same labeled suites with each setting
using `omnicaliber test`. For a scored rule, compare cutoffs on saved fresh
scores. Verify how the rule maps answers to findings before rescoring.
The helper below handles the glossary rule with full context and no filter.

## Prepare a glossary comparison offline

Use Python 3.10 or newer and a CLI that supports glossary batching and
`test --trial-json`. Set `skill` to this skill's directory. In a fresh
working directory, copy [example.json](example.json) and substitute project
data. Each pair holds one sentence and a boolean that marks a violation.
Add a top-level `model` string to pin the provider model.

```sh
cp "$skill/example.json" cases.json
python3 "$skill/scripts/compare.py" prepare cases.json runs 4 0.8
omnicaliber test runs/development/1/suite.json --list
omnicaliber test runs/development/4/suite.json --list
```

The [helper](scripts/compare.py) pairs size 1 with the chosen size (2 to 8).
The last argument sets the rule threshold. It joins each document's sentences
with one space in plain text. Use this for prose samples. For markup or
path-specific behavior, keep original fixtures and label extracted prose
ranges separately. Listing cases checks structure only.

## Measure fresh judgments

Get approval for provider calls and a total allowance. Verify the endpoint,
model, prices and enabled rules. Each command starts a new budget. Divide
the allowance across sizes, splits, retries and cache checks. Set
`budget_usd` in each budget file so their sum stays within the allowance.
Without approval, stop at offline preparation or analyze existing reports.

For each size, set `dir` to its directory and `budget` to its budget file.
Use a new output directory for each experiment. Record wall time and exit
status. Keep stderr even when assertions fail.

```sh
time omnicaliber test "$dir/suite.json" --budget "$budget" \
  --fresh-trials 3 --trial-json > "$dir/trials.json" 2> "$dir/ledger.log"
```

Host caching is off. Providers may reuse answers. Check failures and the
ledger before interpreting the JSON. A line assertion can pass when the
wrong sentence triggered a finding on the same line.

```sh
python3 "$skill/scripts/compare.py" score runs/development 3 0.45 0.8 > dev.json
```

Supply the planned round count, even after interruptions. A missing, empty
or malformed trial file produces an `input_errors` entry and a nonzero exit.
The report keeps the other size's results and marks the affected targets
unresolved. Check the ledger for charges before retrying.

Each target row
gives case, round, UTF-8 byte start and exclusive end, label, score and result.
Inspect unmatched ranges for segmentation errors. Missing answers count as
unresolved. Recall includes all planned positives. Check case outcomes for
failures, abstentions and budget skips even when sibling scores survived.

Choose a cutoff on development data. For example, if every violation must
trigger and no false alarms are acceptable, try the lowest positive score
across both sizes. Reject it if any clean score reaches it or evidence is
incomplete. Freeze the choice before running the held-out suites. Repeat
the commands with `heldout` and compare the frozen cutoff with the original.
Report the CLI assertions at their configured cutoff separately.

## Check the next edit

For each size, use a separate empty cache and a fixed file path. Write the
joined text of the example's `external` case to `sample.txt`. Run the command
below cold, unchanged and after replacing the text with `internal`. Only
the opening definition changes. Check whether the last judgment changes.
Use a fresh report name and budget allocation for each command.

```sh
omnicaliber check --config "$dir/policy.json" --cache-dir "$dir/cache" \
  --budget "$budget" --accounting-report "$report" sample.txt
```

Repeat with a typical project edit. Keep cache hits separate from fresh
quality trials. Compare actual requests, reported charges, estimates and
elapsed time by rule and revision. A miss alone proves no charge. Time the
review of flags and unresolved targets. Mark unmeasured costs unknown.

Return a table with sample sizes, paired misses, false alarms, unresolved
targets, review minutes and provider costs. Recommend the cheapest setting
that meets the criteria or explain why review still needs an agent. Save
the labels, configuration, CLI and model versions, commands and evidence
in a project-approved location for the next policy or model change.
