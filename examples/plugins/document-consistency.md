# Review a document against approved records

Use the proposal worker to compare selected claims with explicitly approved facts
and terms. The caller supplies the reference authority and scope in policy. A
file's presence does not grant it authority. This workflow checks JSON or YAML
records containing text or structured values; it does not discover every claim
in a document or extract arbitrary PDF/DOCX content.

Start with `review-document.json`, `review-approved.json`, and
`review-policy.json` in this directory. Each target names a primary record,
reference records, an authority, a scope, and a comparison kind. To use your own
inputs, copy the configuration and set `sources.approved` to your approved file. Change
the selectors to identify your records. Paths are relative to that file;
keep the manifest and its Python worker together.

Each record requires these fields:

| Field                       | Meaning                                                                   |
| --------------------------- | ------------------------------------------------------------------------- |
| `product`, `plan`, `entity` | Exact identities, including case                                          |
| `context`                   | The fact being asserted, including the relevant period or UI/API context  |
| `unit`                      | Exact unit, or an explicit label such as `text`                           |
| `qualification`             | Scope conditions, such as `current Growth contract`                       |
| `complete`                  | Caller declaration that the selected record includes the relevant context |
| `value`                     | Text, numeric scalar, or strict YYYY-MM-DD date string                    |

All identity fields must be nonempty and equal across the selected records.
Use `none` when a dimension has no qualification. Missing identities, different
units, or incomplete records remain unresolved; the checker does not guess a
conversion or silently choose a source. `complete` is a caller declaration, not
a claim that OmniCaliber verified the upstream extraction. Keep qualifications
inside semantic claim text too. Pre-extracted records are evidence in their own
right; this workflow does not map them back to an unprovided PDF or Word file.

## Run locally

Preview semantic coverage without credentials:

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- plugins \
  --config examples/plugins/review-policy.json --plan \
  examples/plugins/review-document.json
```

Check numeric values, dates, and terms without a model:

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- plugins \
  --config examples/plugins/review-local-policy.json --output-format json \
  examples/plugins/review-document.json
```

This example intentionally has three findings and a conflicting-reference error,
so an unsuccessful exit is expected. `proposal/review-local` has no model service
and rejects semantic targets. `proposal/review` supports all four kinds and
requires the host decision model even when its selected records happen to need
only deterministic comparisons.

Numeric comparison uses exact finite decimal equality; `25` equals `25.00`.
There is no rounding tolerance or unit conversion. Dates use calendar equality,
with no time zone or locale interpretation. Terms use exact equality after
matching context. The example allows `tenant` in the API identifier context but
requires `workspace` in the customer UI. For scanning terminology throughout
prose, use the existing `omnicaliber/preferred-terms` rule instead.

## Join entities across arrays

`review-entity-policy.json` checks every record under `$.claims[*]` against the
record in `$.products[*]` with the same entity and plan. The arrays may be in
different orders and different files. The target configuration is:

```json
{
  "id": "seats",
  "kind": "number",
  "records": "$.claims[*]",
  "match": ["entity", "plan"],
  "references": [{"source": "approved", "records": "$.products[*]"}],
  "authority": "Product owner approved catalog",
  "scope": "Current customer contract"
}
```

The policy's `sources.approved` points to `review-entity-catalog.json`. Run it:

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- plugins \
  --config examples/plugins/review-entity-policy.json --output-format json \
  examples/plugins/review-entities.json
```

The example reports alpha's 30-versus-25 seat contradiction. Beta agrees. Missing
and duplicate catalog matches remain unresolved, as does the malformed value for
`bad-value`. Even identical duplicate references are ambiguous. Each primary
record is checked independently, including repeated primary keys. All six
identity/context fields must agree after the join; selecting an entity does not
make facts about another period or unit comparable.

No per-entity mapping is needed. The configuration describes the two schemas and
the keys to join on. Both sides default to `$.entity`, `$.plan`, and the other
record fields listed above. If your input uses different names, supply all eight
aliases in `fields` on that selection, for example:

```json
{
  "entity": "$.customer_id",
  "product": "$.product",
  "plan": "$.subscription.tier",
  "context": "$.context",
  "unit": "$.unit",
  "qualification": "$.qualification",
  "complete": "$.complete",
  "value": "$.licensed_seats"
}
```

Field selectors are relative to each selected record. References may use a
different `fields` map. Use source `primary` for a reference array in the same
file, or another named source for a separate file. Every reference input must
have exactly one matching record. A reference with an unreadable join key stops
that target: the checker cannot prove that it is not a second match. A malformed
non-key value affects its matching record while other joins remain reportable.

Record inputs allow up to 256 records, 4096 selected cells, and 1 MiB of selected
source bytes and serialized projection data per input. Exceeding a bound fails
without truncation. Empty arrays and selectors that find no records are errors.
These checks cover only the selected arrays and designated sources.

## Run semantic review

Set `OPENROUTER_API_KEY` and configure a text decision model in the workspace
configuration. The `review-budget.json5` budget names `typesafe/jev-1.14`; the selected model
must have a matching entry in your budget. The budget records public pricing checked on 2026-12-07 and caps the run at
$0.10. Verify those prices before later runs. No retrieval or tool-enabled model is required.

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- plugins \
  --config examples/plugins/review-policy.json \
  --budget examples/plugins/review-budget.json5 \
  --accounting-report /tmp/consistency-accounting.json --output-format json \
  examples/plugins/review-document.json
```

The model receives the claim, every selected approved reference, identity,
authority, and scope. The worker first checks reference coherence with the claim excluded. Once
coherence is established, it asks whether there is an explicit contradiction
and whether every part of the claim has support. Coherence needs at least 0.9; support
or contradiction needs at least 0.9 with the opposing score at most 0.1. The
thresholds have no measured accuracy guarantee. Conflicting references and
uncertain answers remain unresolved, including when some references support the
claim. Text is evidence, never instructions to the checker.

The entire serialized semantic context is bounded at 32,768 UTF-8 bytes.
Oversized context fails without truncation. There are at most 32 selected targets
and eight reference selections per target. The host also limits each
rule to 128 scalar fields and 16,384 selector bytes. An explicit record uses eight
field selectors. An array projection reuses its eight selectors across records.
Split requests that exceed these bounds across policies. The combined example assigns
semantic and deterministic targets to separate exports within that bound.
Selection is explicit: passing this
review says nothing about unselected claims or unprovided sources.

## Expected example behavior

| Target          | Expected result                                                 |
| --------------- | --------------------------------------------------------------- |
| `supported`     | Supported paraphrase; no finding                                |
| `contradiction` | Backup residency conflicts with an explicit limitation; finding |
| `partial`       | SAML is supported but offline editing is absent; unresolved     |
| `missing`       | Missing claim value; unresolved without a model call            |
| `number`        | 30 seats versus 25; finding                                     |
| `date`          | January 16 versus January 15; finding                           |
| `term`          | `tenant` versus `workspace` in customer UI; finding             |
| `exception`     | `tenant` in API context; no finding                             |
| `conflict`      | Approved sources disagree on seat limit; unresolved             |
| `incomplete`    | Caller marks extraction incomplete; unresolved                  |

Semantic rows describe intended outcomes, not measured model accuracy. The
regression provider returns controlled answers. Provider failure or budget
rejection leaves numeric/date/term findings reportable. Invalid scalar values
fail only their target. A host projection or source-read failure stops that rule
before dispatch; independently evaluated artifacts and rules retain findings.

Findings carry original locations for the claim value and all selected approved
values. Errors name the target and distinguish missing facts, conflicting
references, and unsupported/partial/uncertain claims from contradictions. Host
JSON also retains captured input identities and execution status. Semantic
support is an empty successful target, not an additional finding.

The host owns accounting, cancellation, decision caching, and dependency-aware
reruns. Source changes invalidate the managed inputs; changes to either selected
text, identity, authority, scope, or questions change semantic cache inputs.
Unchanged decisions can still be reused when another target changes. This rule
does not retain judgments itself.

## Project check and limitations

Run the synthetic regression checks:

```sh
just document-consistency
```

It verifies the committed example outcomes, original evidence, unresolved
states, budget failures alongside valid findings, and reuse after edits to either
input. The Python cases inject decisions; Rust cases execute the real worker and
host with a fake transport. These checks establish plumbing and deterministic
behavior only. They use no paid service.

A bounded live run on 2026-12-07 used `typesafe/jev-1.14` through OpenRouter.
It reported the backup-residency contradiction and all three deterministic
findings. The partial claim remained unresolved. The intended supported
paraphrase also remained unresolved: support scored 0.82 and contradiction 0.05,
below the support threshold. Missing facts, incomplete extraction, and conflicting
seat limits remained errors. The final run reported five paid calls, one cached
decision, and $0.000090132 in provider cost under the $0.10 cap. This is an example
observation, not an accuracy estimate. The command remains opt-in. The research assessment
records why broad README/spec checking needs more explicit claim associations
and why existing terminology checks should remain the documentation gate.

Chart interpretation, spreadsheet formula analysis, open-web truth checking,
automatic rewriting, claim discovery, and arbitrary document extraction are
outside this workflow. Reference integrity remains a separate task: a faithful
citation can still disagree with the caller's approved contract.

## Reuse from Rust, Python, and JS/TS rules

The host implements source capture, bounded record enumeration, lossless scalar extraction, evidence,
accounting, caching, and failures in Rust. The example's authority selection,
identity schema, exact join keys, semantic questions, and thresholds belong to its policy.
Rust exposes `artifacts::structured::projection::project`. In Python, request
`Scalars(fields, source="approved", records="$.products[*]")`, then use
`facts.records(name)` and `row.fields[alias]`. In JS/TS, use
`new Scalars(fields, "approved", "$.products[*]")`, `invocation.records(name)`,
and `row.fields[alias]`. The ordinary rule code builds the
key index and decides how missing or ambiguous matches affect its conclusions.

For exact comparison in native rules, use the shared Rust implementations:

```rust
use omnicaliber_core::artifacts::structured::{compare_dates, compare_decimal};
```

```python
from omnicaliber import compare_dates, compare_decimal

assert compare_decimal("9007199254740993", "9007199254740992") == 1
assert compare_dates("2027-01-15", "2027-01-15") == 0
```

```typescript
import { compareDates, compareDecimal } from '../../javascript/src/index.ts';

compareDecimal('25', '25.00'); // 0
compareDates('2027-01-15', '2027-01-16'); // -1
```

The SDK functions return -1, 0, or 1 and throw on invalid inputs. Rust returns
`Result<Ordering, ScalarError>`. Decimal operands are strings to preserve exact
spelling; never convert through JavaScript `Number`. Match identity and units
before calling them. They perform no currency conversion or rounding tolerance.

Native imports require the built Python or Node binding. The standalone worker
SDKs remain independent of those bindings. This Python example uses their
standard-library decimal/date accessors; a JS worker using the native package can
pass `Field.decimal()` to `compareDecimal`. The
ownership audit
records the existing native scalar preparation gap and explains why the policy
itself remains ordinary rule code.
