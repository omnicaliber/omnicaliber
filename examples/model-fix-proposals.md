# Generate suggestions for human review

`omnicaliber suggest` generates proposed edits for findings from the normal rule
configuration. It prints original findings, review-only edits, validation
results, and accounting without changing source files. Model calls can take time
and cost money, so ordinary linting does not request them.

## Run the two-rule example

Plan without credentials or paid calls:

```sh
cargo run --locked -p omnicaliber-cli -- suggest examples/model-fix-input.md \
  --config examples/model-fix-rules.json \
  --generation-config examples/model-fix-proposals.json \
  --budget examples/model-fix-budget.json5 --max-candidates 2 --plan
```

Remove `--plan` to generate suggestions. Set `OPENROUTER_API_KEY` in the environment
or `.env`; use `--env-file PATH` for another dotenv file. Add `--output-format json`
for machine-readable findings, suggestions, errors, and accounting.

The example checks prose em dashes and the `documentation` rule's 25-word sentence
limit. Neither has a deterministic rewrite. The command uses the same configured
rules as normal linting, including path overrides, `--rule` selection, and inline
suppressions. Existing deterministic fixes, including safe ones, appear as edit previews with
their safety tier. They are never applied, and avoid model generation for those
findings. The initial command supports named Markdown files
and synchronous checks; unsupported checks and inputs produce errors.

The [generation configuration](model-fix-proposals.json) selects
`google/gemini-3.1-flash-lite`. The
[OpenRouter models API](https://openrouter.ai/api/v1/models) listed it on
2026-12-06 at $0.25 per million input tokens and $1.50 per million output tokens.
These are recorded assumptions, not a live quote.
The [budget](model-fix-budget.json5) reserves the full 1,024-token output cap and
estimates input at one token per serialized byte. All files share the $0.10 limit.
Provider-reported costs replace estimates when returned; unknown costs retain
their reservations. There are no automatic retries.

Use `--model MODEL_ID` or edit the generation configuration to choose another
model. Add its exact ID and pricing to the budget file's `models` map. An absent
budget or an output estimate below the token cap fails before dispatch. The
spending limit is best effort because estimates and supplied prices can differ
from billing. `--max-candidates` limits attempts across the whole run.

## Read the evidence

Each candidate replaces the parsed paragraph or heading containing its finding.
The complete original document provides context. Suggestions are independent
alternatives against that snapshot; do not combine their offsets after editing.

`passed` means the declared checks completed, the edited span has no findings,
and no new findings appeared elsewhere after adjusting source offsets. It does
not prove preservation of meaning. `rejected` retains a candidate that failed
those checks; `incomplete` means validation could not complete, including a change
to Markdown block structure. Generation errors retain original findings and
appear separately. Generation or validation failure exits 2. Success exits 0 and
means the requested generation completed, not that the source was fixed.
Findings beyond the candidate limit remain visible with an omitted count.

The service rejects empty, unchanged, malformed, declined, and truncated output.
Limits are 32 KiB of source, 4 KiB of editable text, 8 KiB of style policy, and
64 KiB per serialized request. Larger inputs fail without silent truncation.

Passing proposals persist in `.omnicaliber-cache/proposals.sqlite3` for fourteen
days. Replacements contain source-derived text, so protect the cache like source.
Identical runs reuse generation and rerun validation. Use `--cache-namespace NAME`
to force fresh generation after a model alias changes, or `--cache PATH` for
another database. Ctrl-C cancels generation; outstanding reservations remain in
the printed account.

`--fix` and `--unsafe-fixes` never apply these display-only suggestions. Review
wording for meaning and accuracy before editing your document.

## Recorded CLI run

On 2026-12-07, the integrated command generated two suggestions with Gemini 3.1
Flash-Lite for the included input. Both passed the selected deterministic checks
and the block-structure guard. The provider reported $0.000458 under the $0.10
budget. An identical second run reused both candidates, reran validation, and
reported no new charge. Source bytes remained unchanged.

The model replaced the em dash with a comma and split the long deployment
sentence into two sentences. These checks establish only the declared lint and
structure properties; the wording still requires human review.

An earlier CLI trial cost $0.0004585 and revealed that omitting the paragraph's
trailing newline could join it to the next paragraph. The editable range now
excludes the separator, with a regression test. Total development inference spend,
including earlier service trials, was $0.00162025. These examples informed the
implementation; they are not an independent accuracy evaluation.
