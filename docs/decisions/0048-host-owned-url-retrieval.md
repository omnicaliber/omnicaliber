---
status: accepted
date: 2026-12-08
visibility: public
---

# 0048: Give each host its own URL retrieval service

Supersedes the process-global installation decision in
[ADR 0028](0028-url-reachability-fetcher-seam.md).

## Context

The process-global URL fetcher silently kept the first installed backend and
cache policy. Two library hosts could not choose independent retrieval behavior,
and tests had to isolate missing-service cases in separate processes.

## Decision

A `UrlRetrieval` instance owns one `UrlFetcher` and its managed cache.
Composition roots construct the service and pass it through `execution::Services`
to Markdown and comment checks. `plugins::Host` retains an optional shared
instance. Nothing is supplied by default; selected URLs without a service still
produce an incomplete check.

Keep timeout, retry, cancellation, cache freshness, and request coalescing inside
the service. Separate instances have independent memory caches. Hosts may share
an instance explicitly, or share persistent observations by choosing the same
database path. Different backend configurations require distinct database paths.

Construction always uses the supplied backend and cache policy. HTTP client
construction remains fallible; the CLI propagates failures. Database persistence
remains lazy and best-effort, as specified in the
[URL reachability contract](../requirements/url-reachability.md).

## Alternatives

A fallible global installer would expose conflicting installations but still
prevent independent hosts. A task-local installer would make service selection
depend on task context and complicate nested execution. Explicit arguments make
ownership visible across both execution paths.

## Consequences

The global installation API is removed. Markdown evaluation callbacks and callers
accept explicit services, including hosts that supply no network capabilities.
This is a breaking Rust API change under the project's experimental contract.
Future stable versions must treat service and callback signatures as public API.

The backend trait, HTTP behavior, and status policy remain as described in
ADR 0028. This decision changes service ownership and composition.
