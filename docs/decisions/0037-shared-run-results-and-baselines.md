---
status: accepted
date: 2026-12-05
visibility: public
---

# 0037: Share run results and baseline policy across native checks and extensions

## Context

internal/267 requires a
built-in deterministic check and an offer/catalog worker check to run together.
Their findings must use the same baseline policy. Python and TypeScript rule
callbacks need that policy too, including failure and completion handling.

This supersedes the separate built-in/plugin result and baseline boundaries in
[ADR 0008](0008-worker-plugins.md). Its process isolation and explicit manifest
selection remain. It extends [ADR 0032](0032-machine-readable-output.md) to mixed
runs and replaces its baseline-version-2 fingerprint mapping with version 3.
Source ownership and bounded concurrency from
[ADR 0036](0036-multi-artifact-worker-sources.md) remain unchanged.

## Comparisons and trade-offs

The comparisons below use pinned source revisions.

| Choice                                     | Source precedent                                                                                                                                                                                                                                                                                                                                                                                                           | Decision and cost                                                                                                                                                                                                                                                           |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Apply baseline policy after evaluation     | [Checkov Baseline](https://github.com/bridgecrewio/checkov/blob/375ed1dc5ea2cf679e6fa60fd4777d62d18ca1cf/checkov/common/output/baseline.py) consumes shared reports from runners. [detekt BaselineResultMapping](https://github.com/detekt/detekt/blob/f3dd8e4ae165c47924e4a6f9afce28220f25e405/detekt-core/src/main/kotlin/dev/detekt/core/baseline/BaselineResultMapping.kt) applies baseline policy to analysis issues. | One Rust implementation serves built-ins, workers, and SDK adapters. This requires converting results into a common representation, but prevents matching and failure semantics from drifting between languages.                                                            |
| Preserve accepted findings                 | [ESLint SuppressionsService](https://github.com/eslint/eslint/blob/8f5174c30536b9eef15fad4251d9ed86f6693414/lib/services/suppressions-service.js) copies results and moves matching messages into suppressed messages. Checkov reduces its report collections.                                                                                                                                                             | Retain findings with an acceptance flag, alongside failures and coverage. JSON callers can audit acceptance without rerunning checks. Reports retain more data; human-facing rendering filters accepted findings.                                                           |
| Match evidence and occurrence multiplicity | ESLint uses counts per relative file and rule. Checkov's inspected matcher compares resource and check ID.                                                                                                                                                                                                                                                                                                                 | Qualified rule identity and original evidence distinguish violations; source roles prevent identical catalog/cost bytes from colliding. Each accepted occurrence consumes one entry. This stores more information than counts and requires rules to supply usable evidence. |
| Separate library results from transport    | detekt applies a result mapping after analysis; ESLint's service consumes lint results without executing checks.                                                                                                                                                                                                                                                                                                           | Workers convert their responses once into library-owned results. The reporter consumes those results. A report schema can change independently of worker request envelopes, at the cost of maintaining explicit conversion code.                                            |

Removing accepted findings from the report would prevent callers from auditing
their evidence alongside current violations. ESLint's count-based policy would
allow a different violation to replace an accepted one while preserving the
count. We adopt the postprocessing boundary from these implementations and keep
our evidence and completion rules.

A separate baseline implementation in each SDK would avoid crossing the native
binding for policy operations. It would also require three implementations of
fingerprinting, multiplicity, and incomplete-run handling. The native binding
already exists in both SDKs, so one Rust implementation is the smaller long-term
maintenance obligation. Language wrappers own callback invocation and exception
capture; Rust validates original-source spans and computes the result policy.

## Decision

Library-owned run results retain findings, failures, selected/completed rules,
source dependencies, completion, and gate. Built-in checks and workers feed this
contract. Built-ins share one evaluation pass so suppression consumption remains
consistent. Independent worker failures do not erase completed findings.

The mixed policy uses `builtin/rule-name` for compiled-in rules and
`plugin-id/export-name` for worker rules. `builtin` is reserved. Explicit base
rules are followed by ordered path overrides, then a CLI subset selection.
Capability and option validation happen before execution. Built-in model calls
remain outside mixed execution until internal/270.

Baseline version 3 includes qualified identity and source roles. Original
context and relative offsets preserve matches when lines move. Structured worker
evidence uses its selected scalar excerpts, so unrelated reference edits do not
change acceptance. Full dependency snapshots remain evaluation provenance and
do not automatically participate in a finding fingerprint. A changed supporting
reference excerpt makes the finding unmatched. Identical occurrences consume
separate entries. Severity and confidence remain separate from identity.

Baselines cannot suppress failures or incomplete coverage. Baseline generation
requires a complete evaluation and the CLI writes the result atomically.
Reporting never reexecutes checks. Fix validation may reevaluate changed inputs;
baseline generation then uses complete results on the final source.

Keep worker protocol envelopes at the process boundary. Python and TypeScript
callbacks use native bindings for result capture and baseline policy. Language
wrappers preserve findings yielded before callback failure. Deterministic checks
have absent confidence; missing worker severity resolves to error.

## Boundaries

This adds no run-history database, revision tracking, vintage management,
automatic baseline selection, or historical finding lifecycle. Callers supply a
baseline and can associate CLI output with Git SHAs in an external tool.
Research on tracking across versions remains background only.

The report, baseline file, and worker protocol are distinct contracts that may
need independent versioning after stabilization. The current experimental
implementation replaces old baseline data directly; it adds no compatibility
reader or migration service.

The existing low-level SDK `lint` helpers remain callback conveniences. The SDK
`run` entry points add captured results and shared baseline policy. This does not
require the demonstration CLIs to expose all native CLI options.

## Later changes

A later change removed the SDK `lint` helpers and the core `rules::lint*`
functions. SDK `run` is now the only SDK entry point, and every
core runner returns a `RunReport`, so all callers keep per-rule failures beside
valid findings.
