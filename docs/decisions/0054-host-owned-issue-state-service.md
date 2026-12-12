---
status: accepted
date: 2026-12-10
visibility: public
---

# 0054: Give each host its own issue-state service

## Context

internal/488
adds TODO rules that warn when a referenced GitHub issue closes. Each check
needs the issue's current state from the GitHub REST API. That access needs
credentials, caching, and rate-limit handling, and the browser playground must
supply it through `fetch`, not `reqwest`.

Comparable tools show how this goes wrong. todo-or-die treats a network failure
as success, so an unreachable API certifies every TODO. Unbatched lookups
exhaust GitHub's unauthenticated limit of 60 requests an hour. Treating every
closed issue as done ignores `state_reason`, so an issue closed as not planned
reads as resolved.

[ADR 0048](0048-host-owned-url-retrieval.md) settled the same ownership
question for URL retrieval: an explicit, host-constructed service passed through
`execution::Services`, with nothing supplied by default.

## Options

- **Extend `UrlRetrieval`.** It reports only a status code. Issue lookups need
  response bodies, `ETag` revalidation, and rate-limit headers, and URL retrieval
  is native-only.
- **Let each rule call GitHub.** Rules would duplicate credentials and caching,
  and separate rules could not share a rate-limit budget.
- **A separate host-owned service.** Rules ask for a classified state; the host
  supplies the transport.

## Decision

`issue_state::IssueStates` owns a host-supplied `IssueTransport`, an observation
cache, and the request policy. Composition roots construct it and pass it
through `execution::Services::issues`. A host that supplies none gets lookups
that are not checked.

The transport sends one `GET` and returns the status, the relevant headers, and
the body. It never follows redirects and sends credentials only to
`https://api.github.com`. The native `GitHubTransport` reads `GITHUB_TOKEN`. A
browser host can implement the same trait over `fetch`.

The service owns everything else:

- Lookups of one reference share a request, and the service sends requests to
  GitHub one at a time.
- Observations stay fresh for 24 hours. A stale observation with an `ETag` is
  revalidated with `If-None-Match`, and a 304 response resets its observation time.
- A rate-limit response, or any response that used the last request, blocks
  further requests until `Retry-After` or `X-RateLimit-Reset`, for at most an
  hour. Blocked lookups are not checked; the service does not wait for the
  reset.
- A 301 for a transferred issue or renamed repository is followed once, within
  the API origin, to report the new reference and the issue's state there.
- Every lookup reports when GitHub last confirmed its outcome, so findings can
  state their observation time.

Only outcomes GitHub determined are reused for the lifetime: issue states,
moves, 404, and 410. Rate limits, transport failures, timeouts, unexpected
statuses, and malformed bodies answer lookups of the same reference for one
minute, in memory, and are then retried. A 404 never passes a check, because
GitHub returns it for both deleted and private issues. For the same reason,
authenticated and anonymous observations are cached under separate keys.

The clock is injectable, so tests and replays are reproducible.

## Consequences

Rules depend on a classified outcome and never parse GitHub responses. Hosts
choose credentials, storage, and sharing. The CLI and other native hosts can
persist observations in the `issue_states_v1` table of the decision database.
The browser keeps them in memory for the session.

Serial requests make a cold run with many distinct references slower than
parallel lookups would. Reuse within the 24-hour lifetime and deduplication
across a run keep cold runs rare.

Only GitHub is supported. GitLab, Jira, and other trackers would each need a
reference syntax and a transport; the outcome type would need to grow with them.
`Services` gains a field, a breaking Rust API change under the project's
experimental contract.

The contract is in the [issue-state service](../requirements/todo-conditions.md)
specification.
