---
name: omnicaliber-calibrate
description: Tune an existing OmniCaliber rule for a project. Compare saved trials target by target, thresholds, glossary batch sizes, misses, false alarms, review effort and cost on labeled documents and edits. Use when deciding which settings earn a place in review or CI.
---

# Calibrate a project rule

Start with the rule, current configuration and a decision the maintainer
needs to make. Record the minimum recall, maximum false alarms and
unresolved targets, review time and spending limits before comparing costs.
If the project has no criteria, state provisional ones and keep the result
exploratory. Leave project settings unchanged unless asked to apply a choice.

## Build a small replay

Start with the sanitized fixture from `omnicaliber-regression`. Keep its
target ID, policy clause and evidence with each revision. Verify paths,
unique excerpts and byte ranges mechanically. For questions of meaning,
give fresh agents only the policy and authorized evidence through that
revision. Hide expected answers, model output and later edits. Require a
verdict and a supporting passage or missing premise, even on clean cases.
Freeze their judgments before comparing them with the regression record.
Keep disagreements open with both reasons and report them separately.
If isolation fails, use the cases for development only.

Use human feedback only from dogfooding reports as they arrive. Turn a
report into a regression case after checking its evidence. Report those
cases separately. People choose which mistakes to report, so their reports
cannot estimate production accuracy.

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

## Check which edit matters

Use the supplied example for practice. Its answers are public, so reserve
different documents for a new evaluation. Follow `scanner/definition` in
`sample.txt` across the `external` and `internal` cases. The final sentence
says "Each rule is one execution of the scanner." Find it by its text and
check the UTF-8 slice in `runs/heldout/labels.json` against each suite.

- In `external`, the opening attributes the vocabulary to another tool.
  The glossary allows it. Replace "a timestamp" with "a date" in a copy
  and prepare it in a new directory. The target moves and stays clean.
- Starting again from `external`, change only the opening to the one in
  `internal`. Our glossary calls one execution a check. Expect a finding on
  the unchanged last sentence.
- Suppose the excerpt lost its opening and either attribution is possible.
  Record an inconclusive reference judgment with the missing premise.
  Keep it outside the helper's boolean labels. The glossary rule can
  answer negatively on ambiguous prose. Silence cannot recover the source.

A provider timeout instead means the evaluation failed. In saved trials,
inspect the error and outcome. An `abstained` round can also mean no
decision was observed. Neither outcome establishes a clean target.

## Test sensitivity offline

Use the public example in a new directory. Keep these practice cases out
of any new evaluation. Add a copy with the date edit and mark the opening
as necessary evidence for the final sentence in each version.

```sh
python3 - "$skill/example.json" <<'PY'
import copy, json, sys
data = json.load(open(sys.argv[1]))
date = copy.deepcopy(data["heldout"]["external"])
date[2][0] = date[2][0].replace("a timestamp", "a date")
data["heldout"]["date"] = date
json.dump(data, open("practice.json", "w"))
PY
python3 "$skill/scripts/compare.py" prepare practice.json practice 4 0.45
python3 - <<'PY'
import json
path = "practice/heldout/plan.json"
plan = json.load(open(path))
targets = plan["targets"]
for i in (6, 10, 14):
    targets[i]["evidence"] = [[0, targets[i - 3]["end"]]]
json.dump(plan, open(path, "w"))
PY
cat > study.json <<'JSON'
{
  "model": "offline-example", "rounds": 2, "retries": 1,
  "attempt_micros": 20, "radius": 0, "contains": "library",
  "prompts": {"terminology": "Does this candidate misuse a glossary term?"},
  "edits": [[6, 14], [6, 10]]
}
JSON
probe="$skill/scripts/sensitivity.py"
python3 "$probe" practice/heldout study.json > preview.json
```

The [helper](scripts/sensitivity.py) reads the plan and the single-request
suite. Indices start at zero. The date edit should keep target 6 clean at
14\. Changing the opening should turn 6 into a finding at 10. The window
keeps the candidate plus up to `radius` UTF-8 bytes on either side.
Check `outside` for required ranges that no longer fit. The separate
case-sensitive substring filter skips 10 and changes the neighbors of
the surviving positive. Even perfect answers on the remaining requests
give filter recall of one half.

Compare `four` against `single`, then each rotation against `four`.
A short final batch can repeat an order. For a rule with multiple
questions, repeat a target at the same range with a different question,
label and cutoff as appropriate. Supply each prompt. The `questions`
variant groups those questions on one target. Use a null expected value
for unscored observations. Compare raw threshold decisions here. Apply
document frequency limits separately.

Both commands work offline. For live collection, replace the example
model, prompt and per-attempt price bound before freezing the preview.
Check `max_micros` in millionths of a dollar against the approved allowance
for all rounds and retries. Enforce it in the runner. Send only each
`payload` through an authorized runner, preserving task order. This tests
a controlled prompt. The CLI builds its own prompts and cannot rotate
questions independently of source order. Record any differences.

Save a JSON array in `answers.json`. Each record needs the preview request
key as `id`, a unique observation ID as `sample`, `cached` (boolean),
`attempts` (one charge in micros per attempt, null if unknown) and
`answers`. Each answer carries its zero-based `slot`, original byte
`start` and exclusive `end`, `question` and numeric `score` from zero to
one or `"defer"`. Verify the assignments against the response. A score
silently swapped under a valid ID needs manual review. Keep failed
requests with empty answers. Never relabel saved observations with new
IDs. Disable answer caches and record possible provider reuse.

```sh
python3 "$probe" practice/heldout study.json --answers answers.json > report.json
```

Check `errors` even on partial output (exit 2). Compare each round with
the first unchanged run and its same-round control. Inspect `varying`
(target questions that changed verdict across rounds) alongside
`different` (paired outcomes that differ across settings). Check
`membership_changed` before blaming the filter. Missing and excluded
positives stay in recall. A stable difference merits more trials.
Even when `insufficient` is false, these pairs alone cannot establish cause.

Read `score_shifts` even when the verdict stays the same. Each delta
subtracts the control score from the variant score in the same round.
The helper sets `beyond_spread` when all deltas point in one direction
and each magnitude exceeds the larger of the two observed score ranges.
A missing score, deferral or single round leaves the comparison null.
Use this flag to choose what to repeat. Two rounds can underestimate
variation, and a score shift can occur entirely below the cutoff.

## Measure fresh judgments

Reuse saved trials when the inputs, requests and model match. Rescore
cutoffs offline. A new prompt or batch size needs new answers.
Before any live run, get approval for calls and a total allowance. Verify the endpoint,
model, prices and enabled rules. Each command starts a new budget. Divide
the allowance across sizes, splits, retries and cache checks. Set
`budget_usd` in each budget file so their sum stays within the allowance.
Without approval, stop at offline preparation or analyze existing reports.

For each size, set `dir` to its directory and `budget` to its budget file.
Use a new output directory for each experiment. Record wall time and exit
status. Keep stderr even when assertions fail.

```sh
time omnicaliber test "$dir/suite.json" --budget "$budget" \
  --fresh-trials 3 --trial-json --ledger-json > "$dir/trials.json" 2> "$dir/ledger.log"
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
incomplete. Freeze the model, prompt, filters, context, batch size and
cutoff before running the held-out suites. Repeat the commands with
`heldout` and compare the frozen choice with the original.
Reject a choice that misses the limits. If you tune again, reserve new
documents. Report the CLI assertions at their configured cutoff separately.

## Compare saved decisions

For independent judgments, use fresh trials or a separate empty cache per
run. Check each run's `warnings` and `accounting.cached_decisions` before
interpreting a tie. If the candidate reused every baseline answer, the
comparison tells you nothing about how it would answer on its own.
Keep that run as evidence of reuse. Get approval before spending on a
fresh comparison.

Run this offline before accepting similar totals. Both runs might catch
the same number of violations and miss different ones.

```sh
base=runs/development
python3 "$skill/scripts/compare.py" diff "$base/plan.json" "$base/1" "$base/4" --rounds 3 --text
python3 "$skill/scripts/compare.py" diff "$base/plan.json" "$base/1" "$base/4" --rounds 3 > pairs.json
```

`prepare` writes a plan per split. Freeze it before scoring. Give `policy`
and `labels` the clause and label source with their revisions. Record the
author and evidence for disputed judgments. Keep related edits in one
split. For a rule where a score at or above a cutoff means a finding,
adapt this example to the suite. Use a separate plan for each split.

```json
{
  "split": "development",
  "policy": "Vocabulary guide v2, rule names",
  "labels": "Agent A, review 7",
  "targets": [
    {
      "case": "scanner",
      "revision": "shorter",
      "trial": "scanner-shorter",
      "target": "definition",
      "artifact": "sample.txt",
      "start": 7,
      "end": 12,
      "candidate": { "start": 5, "end": 10 },
      "rule": "omnicaliber/ubiquitous-language-decision-model",
      "question": "terminology",
      "cutoff": 0.8,
      "expected": "finding"
    }
  ]
}
```

Use the suite case name as `trial` (defaults to `case`). Give each revision
a distinct trial name. Carry the same `case` and `target` through edits.
Replace generated sentence numbers with stable names before reordering.
Override `trial`, `artifact`, `start` or `end` under `baseline` or `candidate`
when the mapping moves. Omit both offsets for artifact judgments.
Check the source slices yourself. The helper never guesses from proximity.

Each run folder holds `trials.json` and optionally a sanitized `policy.json`.
Keep prompt version, context and tool version with the configuration.
A plain trial array leaves accounting unknown. The combined ledger records
models, cache reuse and attempts. Look up each request ID within its run.
Keep these reports private when policy or trial data contains project text.

Check `pairs` for changes against `finding`, `clean` or `incomplete`.
Only explicit deferrals can satisfy the last label. For categorical comment
reports use `diff labels.json before after --comments` with the saved
`comment-calibration-comparison.json` and `comment-calibration-accounting.json`
in each folder. This scores one judgment per file and rule. A trial score
alone cannot establish a deferral or a document-level finding.

A gain corrects an answer and a regression loses a correct answer.
Inspect `counts` for all repetitions and `unique` for distinct targets per
case, rule and question across revisions. Exit 2 keeps partial output.
Check run errors and pair reasons for extra, missing, ambiguous or duplicate
answers. A complete comparison can still show regressions.

## Explain a miss and choose a cutoff

Use `tune` for one rule and question at a time. Record the inputs when
collecting trials. For example, save this as `identity.json` beside
`trials.json` for the development batch of four.

```json
{
  "model": "typesafe/jev-1.14",
  "prompt": "glossary v2",
  "grouping": 4,
  "evidence": "guide development v3, full context, no filter"
}
```

Set the plan's `identity` to the inputs you want to evaluate. Compare
them with the saved record. Include deployment, prompt and question
versions, document revisions, selection, context and batch order in
these identifiers. The helper trusts your records. A change requires
fresh judgments. Use the held-out documents' own evidence ID in both
their plan and run. Keep case names, trial names and evidence IDs
distinct across splits. Freeze the saved policy and all other identity
fields, including deployment. Record detector thresholds explicitly in
the saved policy when you use Unslop defaults.

Before scoring, save the following as `search.json`. Try the current
setting first. Accept the first cutoff that catches every positive
without raising a false alarm or leaving an unexpected deferral.

```json
{
  "cutoffs": [0.8, 0.45],
  "limits": { "min_recall": 1, "max_false_alarms": 0, "max_unresolved": 0 }
}
```

```sh
python3 "$skill/scripts/compare.py" tune runs/development/plan.json runs/development/4 \
  --rounds 3 --search search.json > choice.json
python3 "$skill/scripts/compare.py" tune runs/heldout/plan.json runs/heldout/4 \
  --rounds 3 --verify choice.json > verification.json
```

Run verification only after a successful search. It tests the frozen
choice once. For example, a violation scored 0.6 and a clean sentence
scored 0.3 qualify at 0.45. A held-out clean sentence scored 0.5 would
reject that choice. Exit 1 means no cutoff qualified. Keep the current
setting and inspect `failed`. Exit 2 means invalid or unsupported input.
Check any partial output for surviving answers.

Review `configured.targets` first. A positive score below the cutoff
can cross a lower threshold. A zero score cannot. For an explicit
uncertainty band, set `clean_max` on each target. Scores above that
boundary and below the violation cutoff defer. For example, use 0.1
and 0.9 for comment consistency and set `sufficiency` to 0.9. Supply
the raw `sufficient` and `violation` answers together. Categorical
comment reports lack those scores. For a frequency rule, supply
`max_per_1000_words` and one decision target per document with `words`.
A match exactly at the document limit produces no finding.

Add evidence of a failure to a target by round, for example
`"trace": {"1": {"selection": "candidate filter excluded this sentence"}}`.
Use the earliest supported stage among `discovery`, `extraction`,
`selection`, `context`, `budget` and `provider`. A failed batch alone
cannot establish which request failed. Missing evidence leaves the
stage unknown. Missing targets count against coverage at every cutoff.
Check the original run's charges once. The cost of a future fallback
remains unknown.

## Check the next edit

Only with approval and budget left, use a separate empty cache per size and a fixed file path. Write the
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
