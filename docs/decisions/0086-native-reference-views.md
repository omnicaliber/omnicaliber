---
status: accepted
date: 2026-12-29
visibility: public
---

# 0086: Bind project references before native document checks

## Context

A terminology finding belongs to a sentence in the reviewed file. The definitions
can live in a separate manual or a table with project-specific conventions.
[ADR 0083](0083-semantic-views.md) lets file-set workers share interpretations.
A native prose rule also needs the interpretation, with the same evidence during
planning and execution.

## Options

Reading files in the evaluator would be simple for a plain glossary. Each rule
would have to handle snapshots, errors and provider trust. Requiring a worker
for every lookup would add an executable dependency even for a single text file.
A dictionary of preferred names would lose scoped exceptions.

## Decision

The host binds a versioned text capability before the native evaluator runs.
It can read a named source, select a Markdown section using heading facts or
collect source-backed strings from a bound semantic view. The consumer defines
what the strings mean. The project chooses how to interpret a custom layout.
The host retains evidence and gives the evaluator either complete text or a
failure. The evaluator still reports against the reviewed document.

## Consequences

A reference makes the check project-local. Consumers share collection within a
run. Each run collects afresh, even when a decision cache can reuse an answer.
This costs a read or worker invocation and avoids trusting an old interpretation.
The first contract covers one required file. Cross-file precedence and structured
queries need a separate contract. See the [binding rules](../requirements/rules.md#native-text-references).
