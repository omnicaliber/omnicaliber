# Logical-fallacy rule example

[`logical-fallacies.rs`](logical-fallacies.rs) is a standalone Markdown review
example. It asks six yes/no questions through the shared OpenRouter decision
client, with one request per fallacy and the complete eligible prose as context.
It does not register a built-in CLI rule.

With `OPENROUTER_API_KEY` set, run from the repository root:

```sh
cargo run --locked --example logical-fallacies -- argument.md
```

The example reuses exact decisions for 30 days in
`.omnicaliber-cache/example-decisions.sqlite3` under the working directory.
Each miss sends the eligible prose to OpenRouter and can incur a charge.
Use a separate working directory for an independent evaluation.
Front matter, inline code, and code blocks are excluded by the Markdown prose
adapter. Quotations remain available as context; the prompt asks the model to
exclude arguments that the author merely quotes or explains.

Each score at or above 0.9 produces a document-level review finding. This
threshold is provisional; the synthetic evaluation below does not establish
accuracy on real documents. The source anchor marks the first prose fragment,
not a model-identified faulty sentence.
A finding asks the reader to inspect the inference. It does not show that the
conclusion is false or that the writer intended to mislead.

Exit status is 0 for no findings, 1 for findings, and 2 for incomplete evaluation
or other errors. Independent requests allow completed findings to remain visible
when another check fails. Empty eligible prose produces an explicit message and
makes no requests. This example does not implement suppression, baselines,
budget configuration, or automatic fixes. Long documents repeat their full
context across six requests and may exceed provider limits.

## Cases to evaluate

These synthetic cases describe the intended judgments. The
[JSONL corpus](logical-fallacies-cases.jsonl) includes these cases and additional
examples. Use each text as a separate input document. They are development
examples; measured results follow below. Evaluate false positives and missed
violations before using this rule as a gate.

| Check                  | Intended violation                                                                                                           | Acceptable near miss                                                                                                |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `ad_hominem`           | Pat's calculation must be wrong because Pat wears ugly shoes.                                                                | Pat has a financial interest in this result, so we should seek independent verification.                            |
| `straw_man`            | Lee proposes reducing parking fees by ten percent. That plan abolishes all parking fees, so we must reject it.               | Lee proposes reducing parking fees by ten percent. I oppose the reduction because it would cut maintenance funding. |
| `false_dilemma`        | We can repair, replace, or rent the equipment. We must replace it because our only choices are replacement or shutting down. | For this binary switch, the only states are on and off.                                                             |
| `hasty_generalization` | I asked two friends who drive to work. Both dislike buses, so nobody in the city wants public transit.                       | Both friends I asked dislike buses. This tells us little about the city's preferences.                              |
| `false_cause`          | Sales rose after we changed the logo. That sequence alone proves the logo caused the increase.                               | Sales rose after we changed the logo. The change might have helped, but seasonality could explain the increase.     |
| `circular_reasoning`   | This policy is fair because it is just. We know it is just because it is fair.                                               | We define a fair allocation here as an equal share for every participant.                                           |

A textbook quotation that explains why an argument fails should pass. A bare
opinion such as "I dislike this policy" should also pass. An alleged straw man
without the original position cannot be established by this example. Missing
context should not become evidence of a fallacy.

## Live evaluation

On 2026-12-05, two live runs with `typesafe/jev-1.14` at threshold 0.9 detected
11 and 10 of 12 intended violations respectively. Both accepted all 16 clean
cases, with no extra detector labels or execution errors. One clean case
contains only code and makes no requests. Each run made 162 requests for the
other 27 documents. Neither run used a decision cache.

An initial prompt detected only three of six development violations. Clarifying
that short arguments count, and that the model must not invent supporting
evidence, raised that result to six of six. We then added twelve cases and ran
the complete corpus. The additional straw-man case about leashed dogs went
undetected. The repeat run also missed the parking-fee straw man. We retained
both cases and the 0.9 threshold. A clean result does not establish sound
reasoning. These small synthetic
samples informed prompt development and do not provide an independent accuracy
estimate.

With `OPENROUTER_API_KEY` set, reproduce the evaluation from the repository root:

```sh
cargo build --locked --example logical-fallacies
python3 examples/evaluate-logical-fallacies.py
```

The evaluator prints every model score and compares detector labels with the
corpus. When a request fails, completed findings still count; only completed
judgments can count as missed labels. Failed judgments remain unknown. It exits
1 for false positives, missed labels, or execution failures. The
recorded runs therefore exit 1 for the known misses. Use `--scores` with the Rust
example to inspect an individual document's scores.
