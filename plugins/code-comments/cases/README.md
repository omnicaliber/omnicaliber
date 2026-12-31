# Project comment calibration

`labels.json` records expected outcomes for both semantic rules. These six Rust
snippets isolate project concerns: counting bytes, inclusive budgets, retry
context, and external wire-format assumptions. The missing-context
file has no following declaration. Fixtures are excluded from project dogfooding.

The runner checks that each file has a verdict for each enabled comment
rule before requesting judgments. To run consistency alone, disable the
writing rule in the policy and remove its labels from the case file in an isolated checkout.

Run `just code-comments-calibrate` with provider credentials. One host run shares
the $0.10 budget in `../budget.json`. The command prints expected and observed
outcomes and writes the complete engine report, comparison, and accounting to
`target/comment-calibration*`. It retains the engine exit status, including 2
for incomplete judgments. These results are informational and are not part of
the required checks or CI.

Only an inconclusive rule outcome matches an `incomplete` label.
A failed evaluation or missing completion evidence counts as `failed`.
The comparison retains any findings alongside the failure.

## Compare two saved runs offline

The project recipe shares cached judgments. A candidate can reuse every
answer and hide a regression. Check each run's `warnings` and
`cached_decisions`. To measure independent judgments with approval and
a budget for each run, use the local policy and a fresh directory each time.

```sh
OMNICALIBER_CACHE_DIR="$(mktemp -d)" uv run --project plugins/code-comments --locked python plugins/code-comments/evaluate.py
```

Archive each run's `comment-calibration-comparison.json` and
`comment-calibration-accounting.json` together with its configuration
as `policy.json`. From the repository root, compare the two folders.

```sh
python3 skills/omnicaliber-calibrate/scripts/compare.py diff plugins/code-comments/cases/labels.json before after --comments development --round 1 --text
```

Omit `--text` to inspect the findings and failures for each judgment.
The consistency rule can defer even at low violation probability.
A missing answer cannot earn credit for that deferral.

## Recorded evaluation

On 2026-12-06, Jev 1.14 produced the following results for the prompt shipped
in `comment-policy` 0.2.0. The writing-style prompt
explicitly distinguishes an explanation's purpose from the ability to verify its
external premises. Without that distinction, it deferred both rationale cases.
The retained prompt classifies their writing purpose correctly.

| Case                         | Restatement expected / observed | Consistency expected / observed |
| ---------------------------- | ------------------------------- | ------------------------------- |
| Restatement                  | finding / finding               | clean / clean                   |
| Contradiction                | clean / clean                   | finding / finding               |
| Clean API documentation      | clean / clean                   | clean / clean                   |
| Inclusive-budget rationale   | clean / clean                   | clean / incomplete              |
| External wire-format premise | clean / clean                   | incomplete / incomplete         |
| Missing code context         | incomplete / incomplete         | incomplete / incomplete         |

Eleven of twelve labels matched. Both positive examples were detected. The
consistency check deferred the inclusive-budget rationale with sufficiency 0.72
and violation probability 0.03. It deferred the external premise at sufficiency
0.39. The retained sufficiency and violation thresholds are 0.90; violation
probabilities between 0.10 and 0.90 remain incomplete. Lowering the sufficiency
threshold just to pass the rationale example would conceal this calibration gap.
The initial and revised prompt runs together cost less than $0.001 under the
recorded provider accounting. Cached consistency judgments were reused during
the prompt comparison.

A project run on `src/plugins/facts.rs` and `src/execution/plugins.rs` produced
no findings and 23 incomplete judgments, costing $0.000656 with no budget-skipped
requests. The incomplete judgments include nonlocal claims and missing syntax
context. This run establishes that uncertainty stays visible on project inputs;
it does not establish that those files contain no comment defects.

These examples measure behavior on a small training set. They do not establish
project-wide precision or recall. The runner preserves valid findings alongside
uncertainty, budget exhaustion, and extraction failures. Mocked transport tests
verify that contract independently of live model quality.

## Incremental refinement

Refine the semantic rules through regular project use and reviewer feedback.
When a useful finding, false positive, missed defect, or unexpected incomplete
judgment exposes a gap, add a focused regression example and adjust the prompt
or context handling. Rerun the existing examples after changes and record the
observed results.

Keep semantic checks informational for now. Decide whether to make a rule
blocking based on experience with its usefulness and noise in this project.
There is no fixed dataset size or formal benchmark prerequisite. Preserve the
spending cap, evidence, and incomplete outcomes throughout refinement.
