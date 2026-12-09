# Plugin Communication Protocol

This directory defines version 1 of the
[Plugin Communication Protocol](../../UBIQUITOUS_LANGUAGE.md#extension-vocabulary),
the request/response contract between the host and plugin workers.

TypeSpec is the single source of truth for the protocol (ADR
[0009](../../docs/decisions/0009-worker-protocol-schema.md)). Everything else in
this directory is generated and checked in; a CI job regenerates and fails on
drift.

## Layout

| Path                            | Generated from | Consumed by                                     |
| ------------------------------- | -------------- | ----------------------------------------------- |
| `main.tsp`                      | hand-authored  | the source of truth                             |
| `worker-protocol-v1.json`       | `main.tsp`     | the downstream generators; the published schema |
| `src/plugins/protocol.rs`       | the schema     | the Rust host (serde types, via `typify`)       |
| `python/worker_protocol.py`     | the schema     | Python workers (stdlib dataclasses)             |
| `typescript/worker-protocol.ts` | the schema     | JavaScript/TypeScript workers                   |

Workers may emit raw dictionaries that conform to the schema. The
bindings are typed, optional helpers over that wire format, so process isolation
holds and any language can implement a worker.

## Rust request authoring

The host constructs the eight concrete generated request types and serializes
at dispatch. Use the operation enum and the worker's negotiated protocol value:

```rust,ignore
let request = protocol::AdaptRequest {
    operation: protocol::AdaptRequestOperation::Adapt,
    protocol: worker.manifest.protocol.into(),
    export: local_name(&selection.id)?.into(),
    options: requests::object(&selection.options)?,
    source: source.into(),
    snapshot: (&Snapshot::new(source.as_bytes())).into(),
};
self.call(worker, request, cancellation, None).await?;
```

`requests::object` preserves arbitrary nested JSON in options and report content
and rejects non-object values. Named inputs use `InputCheckRequestInputsValue`
and its generated capability structs. The transport stamps the negotiated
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

## Structural capabilities

Exports requiring `omnicaliber/fact-inputs@1` receive `InputCheckRequest` with
operation `check-inputs@1`. Each named input carries `HeadingFacts` or
`StructuredFields` using host-qualified capability names. `InputsChecked` echoes
every input's identity, capability, and snapshot; each `InputReference` qualifies
its local fact ID with the input name and projection digest. Generated Python
dataclasses and TypeScript interfaces describe shapes without runtime validation.
Prose uses the separate `CheckRequest` and `Checked` models.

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
Their evaluation uses JSON lines over the existing pipes. After the initial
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
