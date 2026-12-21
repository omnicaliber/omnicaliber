---
status: accepted
date: 2026-12-21
visibility: public
---

# 0077: Coordinate cache misses across trusted Git worktrees

## Context

Two agents can check the same passage in different worktrees. If one
finishes first, the next can reuse its decision from SQLite. If both
read an empty cache, each can pay for the same request. Moka coordinates
callers within one process.

## Options

A local server could coordinate requests, but agents would have to start
it and recover from service failures. A single database write lock held
during a provider call would delay unrelated writes. A file lock per
request would leave a file behind for every key, even after eviction.

## Decision

This supersedes only the deferral of cross-process claims in
[ADR 0006](0006-persistent-decisions.md). When a project opts into
[repository sharing](../requirements/cli.md#trusted-git-worktrees),
use the common Git directory for storage. Keep the existing decision
keys, Moka cache and SQLite transactions.

On a memory miss, hash the key into one of 4,096 local lock slots.
Acquire the slot before reading SQLite. A waiter checks the full key
and freshness before spending any budget. Hold the file lock through
publication and leave database transactions closed during network calls.
URL and issue lookups use the same [lock implementation](../../src/cache_directory.rs).

## Consequences

Unrelated keys can land in the same slot. After five seconds of contention
or a lock error, a caller may proceed independently and pay for a duplicate
request. [Decision cache failures](../requirements/decisions.md#persistent-decision-cache)
still surface to the caller. Share the directory only among trusted
worktrees with equivalent access. Distributed caching remains deferred.
