---
status: accepted
date: 2026-12-04
visibility: public
---

# 0034: Compose named projections with input-qualified evidence

## Context

[Issue #249](https://example.org/contribution) needs rules
that compare several projections from one captured source. A product price check
needs regular and sale prices without confusing their local field identities.
[ADR 0033](0033-worker-fact-capabilities.md) limits each export to one capability.

## Decision

Supersede ADR 0033's single-input contract with named inputs for all structural
exports. They declare `omnicaliber/fact-inputs@1`. Remove the old callback and
unqualified structural capability names. The `check-inputs@1` callback carries a map of named typed projections. Each
has its own capability version, snapshot, completeness, and digest. Results echo
all supplied input identities. Evidence references name the input, projection
digest, and local fact ID.

Reserve `omnicaliber/` for host-owned concepts. All structural inputs use
qualified capabilities. Local
input names need no global registry. Third-party concept registration remains
unsupported, so unknown namespaces and versions fail loading.

Preflight every dependency. Extract in lexical input-name order, caching by
resolved capability and selectors for one captured-source evaluation. Input names
and predicate options do not prevent reuse. Cache failures as failures and stop
the dependent rule before calling its worker. Independent rules still run.

Keep comparisons and combinators in ordinary code. Manifests bind inputs to
host extractors; they cannot express predicates, conditionals, joins, or provider
graphs. This boundary follows the code-written authoring direction in
BRIEF.md.

## Alternatives

Expanding `requires` to a list cannot distinguish two projections of the same
capability or identify their evidence. Concatenating input and fact names into a
single string would require escaping rules. Separate reference fields avoid that
ambiguity. Maintaining the previous callback alongside the new one would add
code and tests solely for compatibility. The project is experimental, so all
structural examples and tests move to the current contract together.

This also supersedes the mandatory migration and deprecation policy in
[ADR 0015](0015-protocol-version-negotiation.md) during the experimental phase.
Versioning remains a future design concern, not a reason to maintain old
interfaces now. The project's agent instructions record that policy.

## Consequences

Schema generation covers the new callback and strict result models. Adapter
support still limits combinations. Headings and structured fields cannot be
combined because no current adapter supplies both. Image-caption relevance will
need a defined image payload and evidence contract before it can use this path.
Cross-artifact joins, provider dependencies, and iterative discovery remain
outside this increment.
