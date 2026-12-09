---
status: proposed
date: 2026-12-04
visibility: public
---

# 0029: Make URL transport failures a per-rule policy

## Context

[ADR 0028](0028-url-reachability-fetcher-seam.md) requires every URL transport
failure to produce an execution error. Enabling the rule for this repository
exposed intermittent timeouts at different public hosts across CI runs. Even with
one retry, different hosts timed out across runs. An inconclusive URL needs a
policy for whether it should block the run.

## Options

- Always fail on transport errors. This preserves the original completeness
  contract but makes repository checks depend on every cited host responding.
- Ignore all transport errors. This avoids those failures but removes the option
  to require complete retrieval.
- Let each rule configuration decide. This retains strict checking for callers
  that need it and permits routine checks to report only observed HTTP failures.

## Decision

Add `strict`, defaulting to `false`, to the URL rule. Transport failures produce
no finding or execution error by default. Strict mode records them as execution
errors. Neither mode treats a transport failure as evidence of a broken link.
HTTP status policy remains independent. Missing fetcher configuration and run
cancellation still produce execution errors.

Apply this policy after retrieval and caching. The cache stores observations,
not verdicts, so a caller changing strictness immediately reinterprets a cached
failure. Strict diagnostics identify cached observations as before.

The rule owns `retry_count` and `timeout_seconds` for fresh retrievals. It applies
a timeout to each backend attempt, including redirects and method fallback, and
retries transport failures before caching the final outcome. The CLI installs an
HTTP client without a fixed timeout so each rule can choose its limit. Host
backends may impose additional limits.

## Consequences

A passing default check means no configured failing HTTP status was observed;
it does not certify reachability for URLs whose retrieval failed. Callers that
require complete retrieval must opt into strict mode. This decision supersedes
ADR 0028's mandatory transport-error reporting and fixed CLI timeout, while
retaining its fetcher seam and cancellation contract.

See the [URL reachability specification](../requirements/url-reachability.md)
for defaults, bounds, and cache behavior.
