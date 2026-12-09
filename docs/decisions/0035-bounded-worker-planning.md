---
status: accepted
date: 2026-12-04
visibility: public
---

# 0035: Resolve policy selectors and allow one worker planning round

## Context

[Issue #251](https://example.org/contribution) asks whether
reusable workers need to compute their dependencies. Its prerequisite,
[#250](https://example.org/contribution), needs only policy
selectors: the same date comparison should work on campaign and subscription
records without changing its manifest.

Two consumers need more. A deployment gate selects attestations for each target
environment and checks tested builds and approval expiry. A marketplace margin
check selects prices, fees, and fulfillment costs for each enabled market. Their
dependency counts and names follow domain options. Fixed policy selectors can
retarget a known input set, but cannot derive these variable sets.

## Decision

Supersede the manifest-only selector restriction in
[ADR 0033](0033-worker-fact-capabilities.md) and extend the named input contract in
[ADR 0034](0034-named-worker-inputs.md). Keep their host extraction, snapshot,
qualified evidence, and experimental compatibility decisions.

Fixed exports may allow policy overrides for specific scalar inputs. Defaults
and required aliases remain in the manifest. Policy projections stay separate
from predicate options and retain the exact alias set.

Add `omnicaliber/plan-inputs@1` as an explicit export requirement. Only these
exports receive one planning callback with validated options, capability
availability, a snapshot identity, and host limits. Workers return required named
inputs. The host validates the entire plan before extraction, then evaluates the
worker with the resolved facts. Request and plan digests bind options and the
captured snapshot to evaluation; projection digests continue to identify reusable
facts. The [specification](../requirements/rules.md#bounded-worker-planning)
defines bounds and failure behavior.

Keep derivation and predicates in ordinary worker code. Configuration names
business inputs such as environments and markets. It cannot express arithmetic,
conditionals, joins, or execution workflows. The host supplies extraction and
validated evidence without learning those business rules.

## Alternatives

Retargeting a fixed date comparison needs no callback and uses policy projections.
Requiring policies to enumerate every market's derived fields would duplicate
worker knowledge in configuration. Adding loops or selector templates to policy
would create another programming language. A single ordinary-code planning
function avoids both costs.

Iterative discovery could choose later requests from earlier facts, but would
need budgets, termination, dependency completeness, and consistent snapshots.
No current example requires it. This decision makes no promise of a general
query engine or cross-artifact execution.

## Consequences

Static exports continue to receive their single evaluation callback. Planned
exports incur two worker process launches. Inspection does not run code, so it
cannot claim that dynamic dependencies have been resolved. Planning failure is
an incomplete rule, never an empty successful evaluation. Independent findings
remain reportable.

The examples operate on captured deployment and commerce records. They do not
verify attestation signatures, fetch live approvals, or convert currencies.
Those responsibilities require separate source and trust contracts.
