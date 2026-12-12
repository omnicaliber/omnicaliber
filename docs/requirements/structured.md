---
visibility: public
---

# Structured records and selected prose

This contract extends [standalone schema validation](rules.md#standalone-schema-validation)
for JSON, JSONL, YAML, and CSV. Rust and the CLI expose these capabilities; the
Python and JavaScript Markdown entry points do not.

## Inputs and records

`artifacts::structured::Input` shall retain the original source and wrap a
single JSON/YAML document or a stream of JSONL records. JSONL shall accept one
JSON value per physical line, including scalar and null values. It shall
support CRLF and an optional final newline. Empty input has no records. Blank
lines, byte order marks, malformed values, and multiple values on a line shall
be errors. A final newline shall not create an extra record.

JSONL parsing shall retain later valid lines after a malformed line. Any parse
error shall make the run incomplete and the CLI exit 2, even when valid records
produce findings. Spans shall use absolute offsets in the original file.
The implementation retains the file and parsed records in memory; this is not
a bounded-memory streaming API. Single-document YAML restrictions remain in
force, including its existing alias and duplicate-key behavior.

## CSV tables

`Input::parse_csv` shall use the Rust `csv` crate with its default comma
separator, double-quote escaping, optional UTF-8 BOM, and blank-line handling.
Quoted commas and multiline cells shall decode through that library. Input
shall be UTF-8. This adapter shall accept the library's permissive quote handling;
it does not promise strict RFC 4180 syntax validation or infer a dialect.

The first record shall supply column names. Missing, whitespace-only, or
exactly duplicate names shall be errors that prevent row checks. Names shall
otherwise retain whitespace and case. Each later record shall become a JSON
object of string cells, including empty strings. Numbers, booleans, dates, and
null spellings shall not undergo type conversion. Empty input shall fail for
lack of headers; header-only input shall contain no data records.

Rows with unequal field counts shall produce run errors and shall not enter
selection. Later valid rows shall remain available for checks. Any parse error
shall make the CLI exit 2. The adapter retains the source and decoded rows in
memory. Excel input, dialect inference, headerless tables, and automatic repair
are outside this implementation.

The existing selection, schema, ID, and prose contracts shall apply per row.
The default record selector `$` shall select each row object. A field such as
`$.description` selects the named column. `record_line` shall identify the
one-based physical starting line, including after multiline records and skipped
blank lines. JSON Pointers shall escape header names normally.

CSV schema and prose findings shall use the original row as their source
envelope, including consumed terminator bytes, and set `coarse` to true. Metadata
shall still identify the selected column. These spans shall not imply safe
cell edits. CSV cells shall not supply suppression directives.

## Configuration and selection

The optional `structured` object shall accept:

| Option          | Default | Meaning                                                                                     |
| --------------- | ------- | ------------------------------------------------------------------------------------------- |
| `records`       | `$`     | JSONPath selecting records within the JSON/YAML document, each JSONL line, or each CSV row. |
| `fields`        | `[]`    | JSONPath expressions selecting strings within each record.                                  |
| `record_id`     | absent  | JSONPath selecting exactly one nonempty string ID per record.                               |
| `require_match` | `false` | Fail if a record selector or any field selector within a record has no matches.             |

Selectors shall use `serde_json_path` 0.7 syntax, including quoted names,
indices, wildcards, descendants, unions, and filters. This does not promise
Spectral's JSONPath extensions. Configuration compilation shall validate every
selector, including disabled or unmatched override entries. An override's
`structured` object replaces the entire base selection; omitted or null values
inherit. Rule option patches retain their existing behavior.

Record selection shall deduplicate nodes. Field selection shall deduplicate
nodes across expressions within a record. Evaluation and diagnostics shall
follow source order. A selected non-string field shall be an error, including
null, numbers, arrays, and objects. Empty strings are valid selections. Missing
fields produce no matches unless `require_match` is true; schema constraints
remain available for required fields and nonempty strings.

IDs shall be unique among all selected records within the input file. A
configured ID selector that matches zero or multiple distinct nodes, an empty
string, or a non-string shall fail. Duplicate IDs shall fail. Without an ID
selector, identity shall remain positional. Selection and ID errors shall
prevent checks on that input before remote requests begin. Errors shall identify
the record pointer and JSONL line, with the configured ID when available.

## Checks and evidence

`omnicaliber/json-schema` shall validate each selected record. Its instance pointers are
relative to that record, and missing fields shall anchor to their located
parent. No selection settings means the existing whole-document schema behavior
for JSON/YAML and one schema application per valid JSONL line.

Prose rules shall require explicit field selectors. A host
[skips them](rules.md#rules-that-cant-check-a-file) for a file that has none. Each selected string shall
have an independent prose view and measurement denominator. The supported rules
are `omnicaliber/no-em-dash`, `omnicaliber/em-dash-frequency`, `omnicaliber/repeated-sentence`, `omnicaliber/preferred-terms`,
`omnicaliber/unslop-jev`, and `omnicaliber/ubiquitous-language-jev`. Preferred-term findings on structured
fields do not offer edits. The record checks below are also supported. Runners
shall reject other rules and reference checks.
The strings are decoded plain text; embedded Markdown/HTML is not parsed.
Strings and YAML comments shall not supply suppression directives.

JSON strings shall map literal UTF-8 text to exact source bytes and each escape
to its complete original spelling, including paired surrogate escapes. YAML
scalars that equal their raw source shall have exact mappings. Transformed YAML
scalars and aliases shall retain their full source envelope and mark findings
as coarse. No coarse span implies a safe automatic edit. Existing em-dash
numeric-range exclusions use original source context.

Remote rules shall use the existing provider, cache, and budget controls, with
each field as independent context. Fields within one invocation shall share the
host artifact label, or one opaque label when none is supplied. Local failures
shall carry the original snapshot identity, analysis stage, and affected rule
IDs in `ExecutionError.local`. They shall have no remote request attribution.
Remote failures shall retain their caller and origin request identities.
Planning shall return a `RunReport` with `planned()` set to true.
It shall not certify evaluated clean lint. Completed findings shall survive
remote failures in other fields; any failure makes the run incomplete.

## Code-written record checks

The structured runner shall expose borrowed `Record` values with their original-file
coordinates to code-written checks. A compiled `FieldSelector` shall select zero or one distinct scalar
within a record. Zero matches returns absence; explicit null returns a cell.
Multiple distinct matches or a selected collection shall fail. A `Cell` shall
retain the unchanged adapter value, its source envelope, and its field address.
Selectors use the adapter's decoded values; numeric filters in JSONPath are not
promised exact-decimal semantics.

`Cell::decimal` shall consume original numeric spelling, or decoded strings only
when explicitly requested. Accepted syntax is JSON decimal syntax, with at most
4096 input bytes and an explicitly written exponent between -10000 and 10000.
Comparison shall retain every digit without floating-point rounding or expansion
proportional to the exponent. Equivalent decimal spellings and signed zero shall
compare equal. Existing JSON/YAML parser limits still apply before conversion.
YAML numeric anchors, aliases, tags, and spellings outside this grammar shall fail
conversion explicitly; rounded decoded numbers shall never be a fallback.
CSV values shall remain strings.

`Cell::date` shall accept only strings containing valid Gregorian `YYYY-MM-DD`
dates in years 0001 through 9999. Conversion shall not trim whitespace, infer a
locale, accept a timestamp, or mutate the artifact. Booleans, nulls, empty
strings, invalid syntax, range violations, and impossible dates shall fail.

`RecordCheck` shall allow trusted Rust code to evaluate a record and return
a `CheckResult` containing findings and execution failures together.
`execution::lint_structured_with` shall accept these checks
alongside built-in rules. It shall parse/select once, finish shared selection
validation first, attribute failures to the affected rule, and preserve findings
from the same invocation as well as other records and checks. Errors shall make
evaluation incomplete, including after grounding and gate evaluation. The
`record::finding` helper shall preserve primary and related cells separately.
No expression language, runtime registration, or worker-protocol extension is
required for this native API.

### Independent work and failed prerequisites

Both native check interfaces shall return `CheckResult`. Its `evaluate` helper
shall run one author-chosen boundary and append an error naming the rule and
target when the callback fails. Findings already added to the report shall
survive that failure. The structured runner shall add snapshot and rule
attribution to each error, plus record identity for record checks.

Authors shall choose independent boundaries with ordinary Rust loops and control
flow. `?` shall stop the callback on a failed prerequisite. The helper shall not
retry, infer dependencies, or schedule later work. Authors shall report required
work left unvisited by an early return as an execution failure; an empty successful
report shall mean the required work completed without a finding. Deliberate
exclusions shall follow the rule's documented skip policy.

For example, one product record can contain prices for north, south, and west.
North's price is below cost, south's fee is invalid, and west's price is below
cost. Evaluating each market in a separate boundary shall retain two findings
and an error naming south. If north's fee is also invalid, its already-proven
price finding shall survive. A fee comparison shall run only after fee conversion
succeeds; missing or invalid fees cannot support a conclusion about that fee.

The [record example](../../examples/record-rule.rs) exercises these cases,
including clean, findings-only, errors-only, and mixed reports. The
[collection example](../../examples/collection-rule.rs) uses the same helper
for contact flags. Two known primary contacts prove a conflict even when a third
flag is invalid. In contrast, a check requiring exactly one primary could not
conclude that none exists while any required flag remains unknown.

### Built-in bounds rules

`omnicaliber/numeric-bound` and `omnicaliber/date-interval` shall compare `lower <= upper` in Rust code.
Their required `bounds` object shall contain `lower` and `upper` JSONPath
selectors. `allow_equal: false` shall instead require `lower < upper`.
`numeric_strings: true` shall opt omnicaliber/numeric-bound into string conversion; true
shall be invalid for omnicaliber/date-interval. Defaults are inclusive bounds and no numeric
string conversion.

`missing` and `null` shall independently accept `error` (default) or `skip`.
Skip excludes the record only after both selections and all present non-null
operands validate; it shall not hide an invalid other operand. An evaluated
reversed or excluded equal interval shall produce one finding identifying both
operands. Selection/conversion failures shall produce execution failures, never
ordinary findings. CLI exits shall be 0 for clean evaluation, 1 for blocking
findings, and 2 for incomplete evaluation or invalid configuration.

Every configured selector shall compile, including disabled rules and unmatched
overrides. A bounds override replaces the entire bounds object; omitted/null
inherits. Effective-rule descriptions shall expose the resolved bounds options.
Both rules shall require structured input, without requiring prose fields.
Their default severity shall be error. Findings shall use canonical ordering.

Evidence: [scalar API](../../src/artifacts/structured/scalar.rs),
[record rules](../../src/rules/record.rs),
[behavior tests](../../tests/record_checks.rs), and
[examples](../../examples/structured/README.md#numeric-bounds-and-date-intervals).

## Collection checks

`CollectionCheck` shall receive all selected records from one input snapshot.
`execution::lint_structured_with_collection` shall run these checks alongside
built-in and code-written record checks. Shared selection and identity validation
shall finish first. Collection results may contain both findings and errors;
the runner shall attribute errors to the check and original snapshot. Parse
errors shall remain in the report even if a check finds no violations among
retained records. A shared selection failure shall prevent all checks.

`omnicaliber/unique-values` shall require a `unique` object with a `key` JSONPath. Each
record shall contribute at most one distinct scalar selected by `FieldSelector`.
Multiple matches, arrays, objects, and unsupported numeric spellings shall cause
execution failures. Other valid records shall still contribute proven duplicates.
`missing` and `null` shall independently accept `error` (default) or `skip`.
Skip excludes that record. Empty strings shall be ordinary keys, including CSV
empty cells. No implicit trimming, case folding, Unicode normalization, or
string-to-number conversion shall occur. Normalization options are not supported.

Equality shall distinguish booleans, strings, and numbers. Numbers shall use the
exact decimal contract above: 1, 1.0, and 1e0 are equal, as are signed zeros.
Strings shall compare decoded Unicode spelling, so JSON escapes do not create
distinct keys but composed and decomposed Unicode remain distinct. CSV cells
remain strings. Equivalent typed populations across JSON, YAML, JSONL, and CSV
shall produce equivalent duplicate groups within these adapter contracts.

Each duplicate group shall produce one finding. The first selected occurrence
in source order shall be primary evidence; all later occurrences shall be related
evidence in source order, with their own record identities, field addresses, and
precision. CSV evidence shall remain row-coarse. Groups shall use canonical
finding order. Repeat runs on the same snapshot shall give the same results.
Reordering records shall preserve group membership and violations, while primary
selection, physical coordinates, and positional identities may change.
`record_id` remains independent of the checked business value; it must still be
unique when configured.

An empty selected population shall produce no uniqueness findings. This shall
not hide parse errors or `require_match` failures. The entire population shall
be a dependency, with `Document` locality. Every structured invocation shall
recompute collection results; there is no per-record reuse. Editing, adding, or
removing a record may create or remove findings attached to unchanged records.
The Markdown incremental runner shall reject this rule.

Every key selector shall compile, including disabled rules and unmatched
overrides. An override replaces the entire `unique` object; omitted/null inherits.
Effective descriptions shall expose the resolved policy. The default severity
shall be error. CLI exits remain 0 for clean evaluation, 1 for blocking findings,
and 2 for incomplete evaluation or invalid configuration.

Cross-file populations, success fractions, compound keys, metrics, SQL backends,
and streaming execution are outside this contract. Rules may use standard Rust
collections; this API does not prescribe a public hashing or grouping abstraction.

Evidence: [collection checks](../../src/rules/collection.rs),
[runner](../../src/execution/structured.rs),
[behavior tests](../../tests/collection_checks.rs),
[example](../../examples/structured/README.md#unique-business-keys), and
implementation research.

## Locations

`Finding::structured` shall carry optional `RecordLocation` metadata:

- `record_id`: the configured string ID, or null.
- `record_line`: the one-based JSONL/CSV starting physical line, or null for JSON/YAML.
- `record_pointer`: JSON Pointer to the record within the document, JSONL line, or CSV row.
- `field_pointer`: JSON Pointer within that record.
- `coarse`: whether evidence uses a whole CSV row or transformed YAML envelope.

Pointers shall escape `/` and `~` per JSON Pointer and use `""` for the root.
Schema checks on `Document` directly shall also expose their field pointer.
Their spans remain schema value envelopes; `coarse` distinguishes transformed
prose evidence and is false for JSON/YAML schema diagnostics.

By default, text output shall name the record ID and field pointer and mark a
coarse location as approximate. `--verbose` shall print the full address on a
`structured:` line instead. See the
[text layout](cli.md#original-evidence-reporting). Record IDs and field pointers
survive changes in record order. Physical lines and array indices describe the
current snapshot, and nested arrays remain positional. Version-2 baselines
continue matching source evidence; record metadata does not make them stable
across reformatting or other evidence changes.

Related structured operands shall each carry their own `RecordLocation` and
source envelope through grounding and reporting. Text output shall
give each operand its own line, as `related structured:` metadata under `--verbose`. CSV operands may share one
row span while retaining distinct column pointers. Grounding shall use each
operand's own precision, independently of the primary operand.

Execution shall own the structured runner through `execution::lint_structured`.
The CLI and Rust callers shall call this runner. Selection and identity
validation shall finish before
any remote work. A failed shared selection shall identify all affected rules
in one local error.

Evidence: [structured runner](../../src/execution/structured.rs),
[input adapter](../../src/artifacts/structured/input.rs),
[CSV adapter](../../src/artifacts/structured/csv.rs),
[selection](../../src/artifacts/structured/selection.rs),
[string mappings](../../src/artifacts/structured/strings.rs),
[structured tests](../../tests/structured.rs), and
[CLI tests](../../omnicaliber-cli/tests/cli.rs). Runnable configurations adapted from Spectral
and Vale are documented in [the examples](../../examples/structured/README.md).

## Grounded evidence

Grounding shall preserve original source coordinates and structured record
addresses. A coarse structured address shall mark captured evidence as coarse.
Primary, related, and aggregate occurrences retain separate mappings. See
[evidence provenance](evidence.md).

## Worker projections

The `omnicaliber/structured-fields@1` capability exposes named scalar selections from one
JSON/YAML root record to custom workers. It preserves the scalar conversion and
original-address contracts above. Its scope, missing-value state, and error
behavior are specified in [structural worker capabilities](rules.md#structural-worker-capabilities).
The [omnicaliber/date-interval worker](../../examples/plugins/facts.py) compares supplied
values without parsing the artifact.

Fixed exports may allow [selector projections](rules.md#selector-projections) to
replace their selectors while preserving required aliases. Exports with variable
dependencies may opt into [bounded planning](rules.md#bounded-worker-planning).
The host validates and extracts the resolved selections in both cases. Predicate
options remain separate from policy selector overrides.

The worker projection is narrower than the native record API: it does not expose
CSV/JSONL populations or the date rule's skip
policies. Missing fields have no diagnostic anchor. These are current limitations, not claims that those
features are unsupported by native structured checks. See
[known worker limitations](rules.md#known-limitations) and
[potential extensions](rules.md#structural-worker-extensions) for the boundaries
and the contracts that future work would need.

### Bounded record projections

The `omnicaliber/structured-records@1` capability shall enumerate records selected
by a `records` JSONPath from one captured JSON/YAML source. Its named `fields`
selectors shall be relative to each selected record. Rust callers may use
`artifacts::structured::projection::project`; Python and JS/TS workers may request
the same projection through `Scalars` with a record selector.

The projection shall retain each record's JSON Pointer, field aliases, scalar
states, original field locations, and extraction errors. A field selecting a
collection or multiple values shall remain missing with an explicit error; valid
sibling fields and records shall remain available. Non-object records shall
carry an error. `complete: true` shall mean enumeration finished, not that every
record is valid. The host shall retain projection errors even if a worker omits
them from its result. Worker SDKs shall also expose these errors.

Each input shall be limited to 256 records, 4096 cells, 1 MiB of selected source
bytes, and 1 MiB of serialized projection data. Existing aggregate input, field
selector, and selector-byte bounds shall apply to requests, including the record
selectors. No selected records, malformed documents, invalid selectors, and
exceeded limits shall fail preparation without truncation. Each present field
shall retain its original source evidence; missing fields shall not anchor
findings. Projection and dependency identities shall include the full source
snapshot and selection, so changing array membership or order shall invalidate
the managed input.

Evidence: [projection API](../../src/artifacts/structured/projection.rs),
[projection tests](../../tests/record_projection.rs), and
[worker integration tests](../../tests/worker_models.rs).

## Native managed selections

`Host::prepare_structured_check` shall prepare named root scalar and bounded
record requests using the same capture, projection, dependency, and evidence
services as worker inputs. Each request shall bind a source role, field aliases,
and an optional record selector. JSON/YAML and the existing JSON-LD alias are
supported. CSV/JSONL, mixed prose and structured requests, and adaptive requests
are outside this entry point.

The public typed result shall retain original snapshot identity, projection
identity, enumeration completeness, field addresses, and scalar states.
`ScalarValue` shall preserve exact numeric spelling and expose the shared
decimal and date conversions. Missing and malformed fields shall have no
evidence handle or fabricated address. Malformed record fields shall additionally
retain extraction errors; usable sibling fields and records shall remain
available. Root scalar extraction failures shall fail that input.

Request validation shall reject invalid rule/input/field names, source roles,
selectors, empty field selections, and request limits before capture. Requests
shall allow 1 to 32 inputs, 128 fields in aggregate, 16,384 selector bytes, and
64-byte input/role/alias names. Record requests shall use the bounded projection
limits above. Root scalar inputs shall allow 1 MiB of selected source bytes.
Repeated bindings shall count toward the shared 8 MiB aggregate input limit.
The existing 16 MiB fact-cache limit and policy source-memory allowance apply.

Preparation failures shall remain in the check alongside successful independent
inputs. Extraction errors shall remain in the final report even when rule code
ignores them. `NativeCheck::finish` shall preserve findings alongside failures,
apply cancellation, and compute the shared completion and gate. Positive findings
may use valid evidence from partial inputs. Absence shall require a registered
target and complete declared dependencies without extraction or execution failures.

Evidence handles shall belong to one invocation. Foreign or stale handles shall
become report failures without discarding valid findings. Grounding shall retain
each operand's original snapshot, logical field address, and precision. Every
invocation shall recapture sources and recompute checks, including after primary,
referenced-source, or selector changes. No persistent verdict reuse is provided.

Evidence: [typed inputs](../../src/execution/native/structured.rs),
[shared lifecycle](../../src/execution/native.rs),
[native/worker parity tests](../../tests/native_structured.rs), and
[runnable comparison](../../examples/native-compare-records.rs).
