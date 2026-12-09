---
status: accepted
date: 2026-12-01
visibility: public
---

# 0006: Cache exact remote decisions with Moka and SQLite

## Context

Remote rules currently request judgments again when documents are rechecked.
For `unslop-jev`, a sentence edit need not invalidate other sentence judgments.
For `ubiquitous-language-jev`, every request includes the glossary and eligible
document context. Reusing its candidate text alone would return stale answers.

The CLI needs reuse across process restarts. Concurrent sentence checks also
need to share pending requests. This decision places reuse beneath all remote
rules and above budget admission, so each rule retains its existing context.

## Options

| Option                                                   | Benefit                                                                            | Reason for accepting or rejecting                                                                                                                                      |
| -------------------------------------------------------- | ---------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Moka plus SQLite through rusqlite                        | Async request coalescing, persistent small records, transactions, queryable expiry | Chosen. These match our sentence queue, CLI lifetime, and local storage needs.                                                                                         |
| Moka alone                                               | Concurrent memory cache with expiry and capacity limits                            | Loses every answer when a CLI process exits.                                                                                                                           |
| Moka plus cacache                                        | Async disk blobs, content addressing, integrity checks                             | Credible alternative. We prefer SQL for expiry, bounded row retention, and future inspection of small structured records.                                              |
| Foyer                                                    | Integrated memory and disk caching with eviction and observability                 | Worth revisiting for a long-running service. We do not need its broader cache machinery for small local decisions. Its process-sharing contract would need evaluation. |
| Redis                                                    | Shared storage across machines                                                     | Adds service deployment and credentials to a local CLI. Cross-machine reuse is not required.                                                                           |
| Semantic similarity or a model deciding whether to rerun | May reuse answers after text changes                                               | Can miss the exact wording change that a lint rule should detect. Requires independent accuracy evaluation.                                                            |
| Diff-only execution                                      | Can avoid some local work                                                          | A diagnostic span does not describe all dependencies. Whole-document parsing is cheap relative to requests and remains necessary for current locations and aggregates. |

See the competitor and academic analysis
for primary references and the distinction between response and prompt caching.

## Decision

Use Moka's async `try_get_with` to share one successful computation for concurrent
identical requests within a shared cache. Use rusqlite with bundled SQLite and
WAL mode to retain results across runs. Run database operations on Tokio blocking
workers. Never hold a database transaction while awaiting the provider.

Hash canonical JSON containing a schema version, caller namespace, endpoint,
credential digest, and complete request. The request contains the model, state,
and questions. Store validated probabilities and timestamps, without source
locations, request text, credentials, or historical charges.

The CLI enables a project-local cache by default. Rust callers attach a cache
explicitly. A bypass disables both persistent reuse and coalescing. Planning
ignores the cache. Hits precede budget admission and have a separate count.

This supersedes only the statement that there is no persistent cache in
[ADR 0003](0003-async-decisions.md). Its async provider architecture remains.

## Consequences

Sentence moves and markup-only edits can reuse identical requests while findings
use current source locations. Context and instruction changes invalidate requests
automatically. Whole-document terminology context still causes broad invalidation.

Caching preserves a prior model sample. TTL and namespaces allow refresh when a
model alias changes; exact keys cannot detect an unannounced provider change.
API-key rotation also invalidates reuse because credentials partition entries.

SQLite serializes writes and supports multiple local processes. Moka coalesces
only within a shared cache instance. Independent processes may both miss and pay
for the same request. Cross-process claims and distributed caches are deferred.

Storage failures produce explicit errors, rather than silently making a new paid
request. A failed write after a successful response retains its accounting entry
but reports that decision as incomplete. Users can bypass caching or select a
writable directory. The local database is trusted application state, not an
authenticated store. WAL requires local filesystem locking semantics.

Memory retains at most approximately 10,000 entries under Moka's capacity policy;
disk retention is capped at 100,000 rows. These are entry limits, not byte limits.
Deleted rows may leave reusable SQLite pages, so the database need not shrink.

Contracts: [decisions](../requirements/decisions.md),
[accounting](../requirements/accounting.md), [CLI](../requirements/cli.md).
Implementation: [cache](../../src/decision_cache.rs),
[provider](../../src/decisions.rs). Evidence: [tests](../../tests/decisions.rs).
