---
status: accepted
date: 2026-12-29
visibility: public
---

# 0088: Count inventory peers separately from directive targets

## Context

A TypeScript registry can list jobs from 48 workflow files. Raising the
glob limit alone leaves the reader unable to open the last 16 files.
[ADR 0052](0052-linked-source-stage.md) gives linked rules a shared
allowance of 32 peers for each checked file.

## Options

Raising the shared allowance lets a comment in a checkout name more
targets whenever a project needs a larger inventory. Giving every
comparison its own allowance lets repeated comparisons multiply reads.

## Decision

This supersedes the shared count in ADR 0052 for inventory comparisons.
The rule definition supplies a validated limit. The source stage counts
distinct comparison paths across all comparisons for one checked file
and enforces its own ceiling. Other rules keep sharing their original
allowance. Both readers enforce the same checkout and byte restrictions.

## Consequences

A mixed check can read more files even at default settings. A path used
in both roles counts once in each allowance. Rule order cannot give a
directive access to spare comparison capacity. See the
[comparison limits](../requirements/rules.md#comparison-file-limits)
and the [source stage](../../src/execution/linked_source.rs).
