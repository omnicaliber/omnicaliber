---
status: accepted
date: 2026-12-31
visibility: public
---

# 0089: Reuse a complete semantic collection across checks

## Context

Under [ADR 0083](0083-semantic-views.md), two rules can share a scan of
a package manifest. A second check repeats the scan even if the manifest
and parser are unchanged.

## Options

A worker cache would make each provider track edits to its own code and
helpers. Saving the comparison would also require tracking membership
and each consumer's policy. The host already captures individual inputs
and validates the provider's evidence.

## Decision

Supersede the collection lifetime in ADR 0083 for native file-set checks.
Let the host keep complete, independent member responses in the local
[view cache](../requirements/prose.md#plugin-collections). Revalidate each
response before sharing it. Keep discovery and comparison per run.

## Consequences

A new member costs one collection when the other members still qualify.
The host must still read their sources. Providers that rely on outside
state pay for a fresh call until the host can verify that state independently.
The lifetime of [native text references](0086-native-reference-views.md)
stays the same.
