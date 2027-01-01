# Plugin Communication Protocol

This directory defines version 2 of the
[Plugin Communication Protocol](../../UBIQUITOUS_LANGUAGE.md#extension-vocabulary),
the request/response contract between the host and plugin workers.

TypeSpec is the single source of truth for the protocol (ADR
[0009](../../docs/decisions/0009-worker-protocol-schema.md)). Everything else in
this directory is generated and checked in; a CI job regenerates and fails on
drift.

The schema describes the values in a message. They travel as lines of JSON, or as
MessagePack when the plugin's manifest selects it
([encodings](../../docs/requirements/rules.md#message-encodings)).

For direct retrieval, a command worker handles `FetchRequest` and sends
`FetchResponse` or an error. The host provides the URL and assigns filenames
to the returned representations. See the [ticket example](../../examples/source-worker/README.md)
and [result constraints](../../docs/requirements/rules.md#source-workers).

Fetchers listed in `enumerators` also accept `EnumerateRequest`. Return
`EnumerateResponse` with one bounded inventory. Supply `evidence` on each
`ListedResource` that already has its inputs. See the
[collection contract](../../docs/requirements/rules.md#optional-collection-discovery).

## Layout

| Path                            | Generated from | Consumed by                                     |
| ------------------------------- | -------------- | ----------------------------------------------- |
| `main.tsp`                      | hand-authored  | the source of truth                             |
| `worker-protocol-v2.json`       | `main.tsp`     | the downstream generators; the published schema |
| `src/plugins/protocol.rs`       | the schema     | the Rust host (serde types, via `typify`)       |
| `python/worker_protocol.py`     | the schema     | Python workers (stdlib dataclasses)             |
| `typescript/worker-protocol.ts` | the schema     | JavaScript/TypeScript workers                   |

Workers may emit raw dictionaries that conform to the schema. The
bindings are typed, optional helpers over that wire format, so process isolation
holds and any language can implement a worker.

## Rust request authoring

The host constructs the concrete generated request types and serializes
at dispatch. Use the operation enum and the worker's negotiated protocol value:

```rust,ignore
let request = protocol::AdaptRequest {
    operation: protocol::AdaptRequestOperation::Adapt,
    protocol: worker.manifest.protocol.into(),
    request: UNNUMBERED,
    export: local_name(&selection.id)?.into(),
    options: requests::object(&selection.options)?,
    source: source.into(),
    snapshot: (&Snapshot::new(source.as_bytes())).into(),
};
self.call(worker, request, cancellation, None).await?;
```

`requests::object` preserves arbitrary nested JSON in options and report content
and rejects non-object values. Named inputs use `InputCheckRequestInputsValue`
and its generated capability structs. The process that takes the request assigns its number. The transport stamps the negotiated
protocol again and rejects unsupported versions before sending. The generated
operation enums enforce tags, but integer and string fields do not enforce all
schema constants or bounds. Debug builds retain schema validation for those
constraints. Edit the TypeSpec source and regenerate when a wire field changes;
do not add a parallel Rust model or edit generated bindings.

## Regenerate

```sh
npm ci                       # one-time, installs the TypeSpec toolchain
bash generate.sh             # needs uv and cargo-typify on PATH
```

`generate.sh` runs the full pipeline: compile TypeSpec to a JSON Schema bundle,
normalize it into a single-file `$defs` schema (`scripts/normalize.mjs`), then
generate the Rust, Python, and TypeScript bindings.

## Change the protocol

Edit `main.tsp`, run `generate.sh`, and commit the regenerated outputs. The
project is experimental; update workers and fixtures together when the contract
changes. Version labels do not imply backward-compatibility guarantees. Consider
future versioning without retaining parallel implementations now.

## Messages

Each message is one line of JSON. The host writes a request to the worker's
standard input, and the worker writes its response to standard output. The worker
then waits for the next request, and ends when its standard input closes.

A `check` request has one document and the rules to check it with:

```json
{"protocol": 2, "request": 7, "operation": "check", "root": "/project",
 "path": "skills/review/SKILL.md",
 "snapshot": {"digest": "3f0c...", "byte_length": 0}, "source": "",
 "checks": [{"export": "not-empty", "options": {}}]}
```

The worker writes one response for each entry of `checks`, in order:

```json
{"protocol": 2, "request": 7, "export": "not-empty", "id": "project",
 "version": "1.0.0",
 "result": {"findings": [{"location": {"kind": "file"}, "message": "Empty file."}]}}
```

A response has `result` or `error`. The examples wrap lines to fit this page. The
[rules spec](../../docs/requirements/rules.md#document-rules) defines each field, the
other finding locations, and what happens when a worker fails.

A `check`, `check-inputs@1` or `compare` result can include `targets_examined`.
Count each subject tested once per call, regardless of how many findings it produced.
Use zero for no targets and omit the field for an unknown count.
For the limits and the Python API, see [how workers count targets](../../docs/requirements/rules.md#how-workers-count-targets).

To support `run-diff`, return a [dependency declaration](../../docs/requirements/rules.md#declaring-worker-dependencies)
on each document check and prose adapter result. Use
`"dependencies": {"values": {}}` for a document-only check.
Omitting the field leaves the scope unknown.

## File-set coverage

When a comparison checks a target, include the paths of the members it examined in `examined_files`.
A target can span several files. Keep the target count separate.
A test that expects no findings on one member needs evidence that the worker checked that member.
In Rust, add `examined_files: Default::default()` to `Compared` and `FileSetRecord` literals that lack this evidence.

## Markdown nodes

Workers requesting `markdown_tree@1` with `source` receive
[link and image destinations](../../docs/requirements/rules.md#where-does-a-markdown-link-point)
in both check and collect requests. Regenerate strict validators. Rust
`MarkdownNode` literals need `destination`, `link_kind` and `definition_span`.
Set them to `None` for other kinds. In `[page][]` followed by a blank line
and `[page]: a`, verify that the use now includes the trailing `[]` and
the destination is `a`. Recheck stored spans and fixes that used to add
two bytes to the parser range.

## Structural capabilities

Exports requiring `omnicaliber/fact-inputs@1` receive `InputCheckRequest` with
operation `check-inputs@1`. Each named input carries `HeadingFacts`,
`StructuredFields` or `SourceText` using host-qualified capability names. `InputsChecked` echoes
every input's identity, capability, and snapshot; each `InputReference` qualifies
its local fact ID with the input name and projection digest. Generated Python
dataclasses and TypeScript interfaces describe shapes without runtime validation.
Prose uses the separate `CheckRequest` and `Checked` models.

For whole files, request `omnicaliber/source-text@1`.
In Rust, handle `InputCheckRequestInputsValue::SourceText` and `InputIdentityCapability::OmnicaliberSourceText1` in exhaustive matches.
Run `cargo check` to find missing arms and fields.

See [ADR 0034](../../docs/decisions/0034-named-worker-inputs.md) and the
[sale-price example](../../examples/plugins/README.md#sale-price-comparison).

Exports requiring `omnicaliber/plan-inputs@1` first receive `InputPlanRequest`.
`InputsPlanned` echoes the request digest and supplies a bounded list of named
requests. Only planned evaluations carry `plan` in `InputCheckRequest` and
`InputsChecked`; fixed exports omit it. Capability descriptions include per-source
adapter support. See [ADR 0035](../../docs/decisions/0035-bounded-worker-planning.md)
and the [domain examples](../../examples/plugins/README.md#planning-contract).

## Host decision callbacks

Named-input exports may declare `services: ["omnicaliber/decisions@1"]`.
Their evaluation uses the same pipes. After the initial
`InputCheckRequest`, a worker sends a `DecisionCall` and reads a `DecisionReply`
for each judgment, then writes its final `InputCheckResponse`. Input planning
has no callbacks. Requests contain text and named yes/no questions; replies
contain validated probabilities and model identity or an error.

The host supplies attribution and shares its metered provider with built-ins.
See [ADR 0038](../../docs/decisions/0038-host-managed-worker-decisions.md) for
limits, cancellation, and retained costs. Generated models describe wire shapes;
the host additionally enforces question and callback limits.

The pipeline also generates standalone SDK record limits from
`StructuredRecords.records.maxItems`. Python packages its generated constant in
`python/omnicaliber_worker/_limits.py`; TypeScript imports `typescript/limits.ts`.
Both files participate in the codegen drift check.

## Finding codes

In protocol 2, `Finding`, `SetFinding` and `InputFinding` may carry a string
`code` alongside the required `message`. Omit it when the validator has no
stable identifier. The host requires an ASCII letter followed by zero or
more ASCII letters, digits, hyphens or underscores. A null, empty or invalid
code fails only that finding. Both encodings use the same field.

Keep a code stable across wording changes. Each qualified rule owns its
codes, so two rules can both report `duplicate-handle`. Never reuse a code
for a different failure within one rule. Changing it affects suites and
baseline identity. The host stores it as `finding_code`.

For example, a file-level diagnostic can distinguish a duplicate handle
from other validation failures in the same file.

```json
{"location":{"kind":"file"},"code":"duplicate-handle","message":"Handle already used"}
```

Python finding helpers accept `code=`, as in
`document.file_finding("Handle already used", code="duplicate-handle")`.
In JavaScript, use `document.fileFinding('Handle already used').withCode('duplicate-handle')`.
The same options work on findings from collected files, facts and named inputs.

### Comparison with other protocols

[ESLint message IDs](https://eslint.org/docs/latest/extend/custom-rules#messageids)
and the [Checker Framework's message keys](https://checkerframework.org/manual/manual.html)
let tests select a diagnostic independently of the prose. We send both values
together. The host needs no message catalog or special test mode. Some
[Visual Studio rules](https://learn.microsoft.com/en-us/visualstudio/code-quality/in-source-suppression-overview)
use an additional identifier for an individual symbol. A symbol can trigger
several warnings, so our code identifies the kind of warning. See the
[comparison of test selectors](../../docs/requirements/rules.md#comparison-of-diagnostic-selectors)
for the tradeoffs when a validator returns only text.
