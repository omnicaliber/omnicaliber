---
status: accepted
date: 2026-12-08
visibility: public
---

# 0045: Remove compatibility imports for experimental Rust APIs

## Context

[ADR 0004](0004-domain-extension-boundaries.md) preserved public imports during
module extraction. The project now requires callers to adopt API changes while
it remains experimental. internal/391 identifies redundant structured execution,
schema, and reference policy entry points.

## Options

Retain the old imports, or update callers to the APIs owned by each subsystem.
Retaining imports adds maintenance obligations for names with no distinct role.

## Decision

Supersede ADR 0004's requirement to preserve public imports during extraction.
Keep its domain ownership boundaries. Experimental API changes shall update
callers and specifications together without compatibility aliases or wrappers.

Structured execution uses `execution::lint_structured`. Reference policy uses
`rules::references::check_references`. Both schema rule variants carry
`rules::JsonSchema`; `Rule::FrontMatterSchema` retains its distinct rule identity.

## Consequences

Rust callers using removed imports must update. The index's configured
extraction and checking methods retain their composition role. Public execution
runners use the shared `ArtifactAccumulator` and `RunReport` contract from
[ADR 0037](0037-shared-run-results-and-baselines.md). This extends that
contract to built-in format runners and removes their separate public result
envelopes. Small check functions retain intermediate results. The
[execution spec](../requirements/rules.md#comparisons-and-rejected-alternatives)
records comparisons with Clippy, Oxlint, Ruff, and ESLint. Stable API versioning
remains a future decision.
