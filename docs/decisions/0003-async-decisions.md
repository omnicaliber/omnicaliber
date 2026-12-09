---
status: accepted
date: 2026-11-30
visibility: public
---

# 0003: Await remote decisions through a shared provider client

## Context

Semantic rules depend on remote judgments that can be slow, rate-limited, or
unsuccessful. Local findings must survive those failures, and concurrent calls
must respect a common provider limit.

## Options

Rules could block synchronously on each request, issue independent requests
with their own limits, or await decisions through a shared async client.
A graph planner could coordinate decisions, but would add planning and execution
state beyond the current runner's needs.

## Decision

The Rust async runner awaits decisions directly through a shared OpenRouter
client. Client clones share concurrency limits and cooldowns. The runner keeps
completed findings and errors separately and sorts findings after completion.
The CLI reuses the client across files.

Direct awaiting supports the current sentence checks without a graph planner.
Shared provider state coordinates traffic across callers and bounds waiting.

## Consequences

Remote checks require an async runtime and explicit provider configuration.
Local runs remain independent of credentials and network access. A failed
remote decision is an error, even if other checks return findings.

The implementation has no persistent cache or restart checkpoint. This record
does not establish async callbacks in the Python or JavaScript SDKs.

Evidence: [runner](../../src/semantic.rs), [provider](../../src/decisions.rs),
and [decision contract](../requirements/decisions.md).

## Relation to established linters

ESLint rules are synchronous by design, and Ruff and Oxc rules are synchronous
CPU-bound visits over an AST; none of them performs I/O during a check. This
record takes the opposite constraint: semantic rules await remote model
judgments, so the runner is async-first. The capability those linters omit on
purpose (their checks never call out to a network) is the one this project
depends on, which is why the async runtime and shared provider client live in
the core rather than in an optional layer. The brief names
ESLint's synchronous constraint as a thing to avoid.
