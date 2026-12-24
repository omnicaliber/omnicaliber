---
status: accepted
date: 2026-12-24
visibility: public
---

# 0083: Share semantic views among file-set workers

## Context

A pin check needs the constraint a manifest declares. A consistency check
needs the same declaration and the release family the project assigns to
it. Importing one parser still leaves each rule to choose files and run
the parser. An import also ties the consumers to one language.

## Options

A combined rule can collect once but couples the policies and their
failures. A persistent index could save work across edits, at the cost
of tracking every input a worker reads. Within a run the host already
captures each member and knows who needs it.

## Decision

Extend [file-set collection](0064-worker-rules-over-file-sets.md) with
one explicitly bound provider per requested view. Match a versioned
capability and an exact occurrence schema. The provider owns the input
requirements and collection. The project chooses its options and
inventory. The host checks each occurrence against the captured member,
shares the result, then runs each consumer's comparison independently.

Keep [format routing](0055-core-owned-format-views.md) in core. A view
interprets an existing input and cannot introduce a new artifact or
change which rules run on a file.

## Consequences

Consumers can run in separate processes and keep separate suppression
policies. They share collection errors and the cost of one extraction.
Each comparison still receives its own copy of the facts. Every run
rediscovers members and collects again.

See the [worker contract](../requirements/rules.md#semantic-views),
[binding checks](../../src/plugins/semantic_views.rs) and
[cross-process tests](../../omnicaliber-cli/tests/file_sets.rs).
