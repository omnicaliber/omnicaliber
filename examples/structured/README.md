# Selected fields in JSON, JSONL, and YAML

Run these from the repository root. Both fixtures intentionally produce
findings. The API example exits 1 because of its schema errors. The dataset
example exits 0 because its findings are only warnings and notes.

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/structured-api.json examples/structured/api.yaml
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/structured-dataset.json examples/structured/conversations.jsonl
```

The API example selects operations as records, uses `operationId` as their ID,
checks each operation against a schema, and applies prose rules to its summary
and description. The same configuration works on JSON encoding of the API.
It reports an em dash, too many tags, and an empty description.

## Policies adapted from other products

| Source                                                                                                                                        | Adaptation here                                                             | Difference                                                                                                              |
| --------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| [Spectral operation-description](https://github.com/stoplightio/spectral/blob/develop/docs/reference/openapi-rules.md#operation-description)  | Require a nonempty description with JSON Schema `required` and `minLength`. | Does not resolve external references or load Spectral rulesets.                                                         |
| [Spectral operation-tags and operation-singular-tag](https://github.com/stoplightio/spectral/blob/develop/packages/rulesets/src/oas/index.ts) | Require one tag with `minItems: 1` and `maxItems: 1`.                       | Combines a recommended rule and an optional rule into this example's policy.                                            |
| [Vale OpenAPI views](https://vale.sh/blog/openapi)                                                                                            | Select summaries/descriptions before applying writing checks.               | Uses JSONPath and the existing OmniCaliber prose rules. Fields are plain decoded text; embedded Markdown is not parsed. |

These are independently written configurations illustrating the policies.
They are not imports or complete implementations of either product's rulesets.
The 80-character summary limit and identifier naming pattern are example house
policies. Record-ID validation also catches duplicate operation IDs among the
selected operations.

The dataset example borrows the selected-field approach for conversations.
Only assistant content is prose-checked; the user message's punctuation is
ignored. The second record's escaped em dash produces punctuation and frequency
findings with the exact `\u2014` source bytes.

## Numeric bounds and date intervals

Run both deterministic checks with:

```sh
cargo run -p omnicaliber-cli -- check --config examples/structured-bounds.json examples/structured/bounds.jsonl
```

The first record passes; the second reports both reversed intervals and exits 1.
`numeric_strings: true` explicitly permits numeric text, including CSV cells.
Omit it to require numeric adapter values. `allow_equal` defaults to true; set
it to false for a strictly increasing interval. `missing` and `null` independently
accept `error` (default, exit 2) or `skip`. Invalid present operands remain errors
even when the other operand is skipped.

Numbers use JSON decimal syntax, with at most 4096 bytes and exponent magnitude
at most 10000. Comparisons preserve all digits in the original numeric spelling.
Dates require valid Gregorian `YYYY-MM-DD` strings in years 0001 through 9999.
There is no trimming, locale inference, timestamp parsing, or implicit conversion.
YAML numeric anchors, aliases, tags, and non-JSON spellings fail explicitly when their
exact spelling cannot be consumed; quote such values and enable numeric strings
when appropriate. Existing adapter parsing limits still apply.

For a different relationship, write Rust code using `RecordCheck`, compiled
`FieldSelector`s, and `Cell` conversions. The [runnable Rust example](../record-rule.rs)
implements inequality with ordinary `==`, without configuration expressions:

```sh
cargo run --example record-rule
```

## Selection and locations

`structured.records` defaults to `$`, the root of each JSON/YAML document or
JSONL line. An empty list passes, but if the path isn't in the file, the run exits 2
and names the part that's missing. `fields` contains JSONPath expressions relative to each record.
`record_id` must select one nonempty string, unique among records in that file.
Each `fields` selector must match in at least one of a file's records. If it
matches nothing, the run exits 2 and names the selector, so a typo doesn't look
like a clean result. If only some files have a field, use an override to limit
`fields` to those files. `require_match` is stricter: every selector must match
in every record, and the file must have a record. It does not require nonempty
strings. Use schema constraints for that.

Diagnostics include the original file line/byte column and an excerpt, plus the
record ID and field pointer. Record ID and field pointer remain useful after records
move. `record_line` and array indices describe the current snapshot. Nested
array elements remain positional even when their enclosing record has an ID.

JSON strings have exact escape mappings. Transformed YAML scalars and aliases
report a whole source envelope, marked `(approximate location)` in text and
`coarse: true` in JSON; that envelope is not a safe
automatic-edit range. Baseline version 2 still uses source evidence and does not
promise stability after reformatting.

To check a JSON array of conversations, set `records` to `$[*]`. To add opt-in
terminology judgments, configure `omnicaliber/ubiquitous-language-decision-model` with a glossary in
`language`, as in [the terminology example](../ubiquitous-language.json).
Semantic checks receive each selected field independently and use the existing
budget and cache settings.

## Unique business keys

Check SKU values across a JSONL file:

```sh
cargo run -p omnicaliber-cli -- check --config examples/structured-unique.json examples/structured/products.jsonl
```

This exits 1 with one duplicate group: the first SKU-A is primary evidence and
its later occurrence is related evidence. The configuration does not set
`record_id`; duplicate business values are findings, not identity errors.
For a JSON/YAML array, also set `structured.records` to `$[*]`. CSV uses `$`
by default and compares cells as strings.

`unique.key` must select one scalar per record. Missing and null keys make the
run incomplete unless `missing: "skip"` or `null: "skip"` explicitly excludes
them. Strings retain case, whitespace, and Unicode spelling; empty strings are
ordinary keys. Numbers compare exactly, so 1 and 1.0 are equal, but the string
"1" is distinct. See the [collection contract](../../docs/requirements/structured.md#collection-checks).

## Code-written collection rules

The [native collection example](../collection-rule.rs) implements
`CollectionCheck` to enforce at most one primary contact among the selected
records. It selects boolean flags with `FieldSelector`, collects primary contacts
in a standard Rust `Vec`, and uses `record::finding` to attach every conflicting
contact as primary or related evidence. Invalid flags remain execution failures,
while conflicts among valid flags still produce a finding.

```sh
cargo run --example collection-rule
cargo test --example collection-rule
```

The example passes its rule directly to `lint_structured_with_collection`, with
no built-in rules or registry changes. Alice and Carol are both primary in the
sample; their separate record IDs survive in the finding's evidence. The example
prints the conflict and exits successfully; the host decides how to gate findings.

## Repository ADR numbering

Self-lint checks ADR numbers using a generated inventory:

```bash
set -o pipefail
uv run --locked --only-group dev python scripts/adr_inventory.py | cargo run -p omnicaliber-cli -- check --config examples/adr-numbering.json --no-env-file --format jsonl -
```

The generator reads numbered Markdown filenames from `docs/decisions`, including
untracked files, and emits `{path, number}` records in filename order. Numbers are
integers, so leading zeros do not distinguish ADR numbers. README and template
files are excluded. A missing, unreadable, or empty ADR directory fails the check.
The inventory exists only in the pipe; no inventory file is written or committed.

Paths supply record identity, while `omnicaliber/unique-values` checks the number. A collision
reports both filenames in primary and related record metadata. Evidence locations
refer to the generated inventory, not to Markdown file contents. This check runs
before the normal self-lint baseline pass, including when regenerating that
baseline, so duplicate numbers cannot be accepted into the baseline.
