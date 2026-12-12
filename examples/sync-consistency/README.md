# Block consistency calibration

`labels.json` records the expected outcome of
[`omnicaliber/sync-consistency`](../../docs/requirements/rules.md#model-consistency)
for four linked blocks. Each case directory holds a block and the region it links:

| Case              | Block and target                                       | Expected   |
| ----------------- | ------------------------------------------------------ | ---------- |
| `missing-value`   | Python list with `archived`, Markdown list without it  | finding    |
| `reworded`        | The same three events in another order, as a table     | clean      |
| `changed-value`   | TypeScript enum with 429, documentation that says 503  | finding    |
| `outside-context` | A named retry profile, and a prose policy it may match | incomplete |

A finding has a violation score and an evidence sufficiency of at least 0.90. As
with the `consistent-with-code` comment rule, a violation score between 0.10 and
0.90, or lower sufficiency, leaves the check incomplete for that block.

Run `just sync-consistency-calibrate` with an `OPENROUTER_API_KEY`. The run shares
the $0.02 budget in `budget.json`, prints expected and observed outcomes, and
writes the engine report and accounting to `target/sync-consistency-calibration*`.
The results are informational and aren't part of the required checks.

## Recorded evaluation

On 2026-12-10, Jev 1.14 matched all four labels:

| Case              | Violation | Sufficiency  | Observed   |
| ----------------- | --------- | ------------ | ---------- |
| `missing-value`   | 0.99      | 0.95         | finding    |
| `reworded`        | below 0.1 | at least 0.9 | clean      |
| `changed-value`   | 0.99      | 0.95         | finding    |
| `outside-context` | 0.72      | 0.07         | incomplete |

An earlier sufficiency question asked whether the model could tell from the two
regions alone whether they agree. It scored the self-contained cases between
0.64 and 0.87, so every case was incomplete. The retained question asks whether
both regions spell out the items they describe and answers no only when a region
depends on something defined elsewhere. Violation scores barely changed. Both
runs together cost less than $0.0002.

Four cases show that the thresholds separate these examples. They don't establish
precision or recall on project code. Add a case when a finding, a false positive,
or an unexpected incomplete outcome exposes a gap, then rerun the existing cases.
