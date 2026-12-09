---
status: accepted
date: 2026-11-30
visibility: public
---

# 0002: Anchor findings to immutable source snapshots

## Context

Markdown decoding changes spelling and length. Formatting can split one prose
match across source fragments. Findings must still identify the exact original
input in Rust, Python, JavaScript, and stored baselines.

## Options

Locations could use decoded-text indexes, host-language string indexes, or
original UTF-8 byte spans with explicit mappings from decoded prose.

## Decision

Use immutable source snapshots and half-open UTF-8 byte spans as the common
location model. Keep decoded prose separate and map occurrences back to one or
more original source fragments. Node IDs belong to one snapshot.

This preserves original evidence across decoding and runtime boundaries.
Rust borrows the input; bindings retain owned data for their host lifetimes.

## Consequences

Consumers must distinguish source offsets from prose indexes. Python and
JavaScript require index conversion, and byte columns need conversion for tools
that expect display columns or UTF-16. A diagnostic span alone is insufficient
to define a safe edit. Re-parsing creates a new snapshot with new local IDs.

Evidence: [document model](../../src/lib.rs), [prose mappings](../../src/artifacts/prose.rs),
[Markdown contract](../requirements/markdown.md), and
[prose contract](../requirements/prose.md).
