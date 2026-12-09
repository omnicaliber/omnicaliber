---
status: accepted
date: 2026-12-02
visibility: public
---

# 0009: Author the Plugin Communication Protocol in TypeSpec and generate bindings

## Context

[Issue #87](https://example.org/contribution) requires a
shared, versioned definition of the Plugin Communication Protocol so a rule, adapter, or
reporter imports the contract instead of hand-reconstructing it. Plugin Communication
Protocol version 1
([ADR 0008](0008-worker-plugins.md)) is validated only host-side by serde in
`src/plugins/adapters.rs`; the request envelope is an inline `json!` literal.
The only published schema, `schemas/omnicaliber.schema.json`, describes
configuration, not worker messages. Clean interop across the Rust engine,
Python, and JavaScript is the priority, and the proposed semantic-provider
system will layer versioned, namespaced concept schemas on the same mechanism
(`research/semantic-document-overlays.md`).

## Options

Hand-authored JSON Schema needs no toolchain, but it is verbose, models the
`adapt`/`check` discriminated envelope awkwardly through `oneOf` and `const`,
and forces parallel copied files for each protocol version.

A binary IDL such as protobuf has strong codegen, but it replaces the
inspectable JSON wire with an opaque encoding, requires a protobuf runtime in
every worker language, and ignores unknown fields instead of rejecting them,
inverting the drift detection version 1 relies on. Compactness and throughput
are irrelevant at finding-payload size.

TypeSpec authors the contract in a concise language with first-class
discriminated unions and versioning, and compiles to JSON Schema (and OpenAPI
or protobuf if ever needed) while JSON stays on the wire. It adds a Node build
step and a second language for contributors.

## Decision

Author the version 1 wire contract in TypeSpec: the `adapt` and `check`
request and response envelopes and their finding and span payloads. Compile it
to a versioned JSON Schema, the canonical interop artifact. Generate the host
serde types with `typify`, Python types with `datamodel-code-generator`, and
TypeScript types with `json-schema-to-typescript`.

JSON remains the wire format. A worker may still emit raw JSON; the typed
bindings are an available path, not a requirement. Because the host's serde
types are generated from the schema, their `deny_unknown_fields` now derives
from the schema's `additionalProperties: false`, so the existing serde
deserialization check matches the published contract by construction. A separate
runtime schema validation pass would be redundant and is not added; the existing
`jsonschema` dependency continues to validate configuration.

## Consequences

TypeSpec is the single source of truth. The JSON Schema and every binding are
generated and must not be hand-edited; the build runs codegen and checks the
outputs into the tree so CI can detect drift. A Node toolchain and the emitters
join the build.

Protocol versions use `@typespec/versioning` and emit one schema per version,
independent of engine releases, matching the survey's requirement to version
concept and protocol schemas independently. Concept and provider types are out
of scope for the first cut and reuse this mechanism when added.

The first cut types the response payloads a worker produces; constructing a
request from the bindings is not yet ergonomic. The free-form `options` and
`report` bags generate as empty types, and the host builds requests directly, so
this does not affect the shipped path. Typed request authoring is a later
extension alongside concept types.

Bindings are generated types over the wire format, not a link against host
internals, so the process isolation ADR 0008 relies on is preserved and any
language can still implement a worker. Breaking wire changes still require a new
protocol number per ADR 0008.
