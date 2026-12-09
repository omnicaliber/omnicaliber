---
status: accepted
date: 2026-12-04
visibility: public
---

# 0033: Gate structural worker requests on versioned capabilities

## Context

[Issue #205](https://example.org/contribution) extends worker
rules beyond prose. Heading increments and structured date intervals need
original evidence, complete inputs, and typed values. The
comparison research finds common
transport and evidence requirements but different selection and ordering semantics.

## Decision

Add a `check-facts` operation to protocol 1, sent only to exports that declare
`headings@1` or `structured-fields@1`. Each export requires exactly one capability.
Existing prose exports retain the `check` callback and its unchanged payload.
This applies the compatibility test in [ADR 0015](0015-protocol-version-negotiation.md):
existing workers receive no new operation or field. No accepted ADR is superseded.

Keep separate TypeSpec payload models for the two fact vocabularies. Each carries
its capability version, original snapshot, and explicit completeness. Rules return
snapshot-qualified fact references; the host resolves their original evidence.
Structural results cannot supply arbitrary spans or fixes. A digest of the
complete supplied payload identifies the projection, including scalar selectors
and aliases. Results must echo that identity as well as the original snapshot.

Execution extracts only selected requirements and reuses identical capability
and projection requests within one captured source evaluation, including failures.
The cache expires before another source or fix pass. Scalar projections belong to
manifest declarations; predicate options do not change the supplied projection.
Extraction remains host-owned and reuses native artifact contracts. Rule-specific
comparisons stay in worker code.

## Alternatives

Adding structural fields to every prose request would break strict existing
workers. Serializing structure inside prose would erase type and evidence
contracts. A universal AST or graph would require broader identity, traversal,
and compatibility choices before these consumers need them.

A new top-level protocol version could also isolate the new callback. Capability
gating avoids migrating unchanged prose workers while making unsupported facts
an explicit error. A future incompatible change to an existing callback still
requires the protocol transition that ADR 0015 describes.

## Consequences

Capability versions include eligibility and value semantics, not only JSON shape.
Changes that alter those guarantees need a new capability version. Unknown
versions fail preflight, with no fallback to prose. The wire schema and generated
bindings remain governed by [ADR 0009](0009-worker-protocol-schema.md).

The initial scalar scope is a single JSON/YAML root record with named scalar
selectors. Heading locations are original UTF-8 envelopes under
[ADR 0031](0031-shared-heading-facts.md). Package-part locations, stream populations,
provider dependencies, persistent caches, and user-defined concept schemas need
separate contracts. These limits are explicit in the
[worker specification](../requirements/rules.md#structural-worker-capabilities).
