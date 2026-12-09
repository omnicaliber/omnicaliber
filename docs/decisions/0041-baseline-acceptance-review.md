---
status: accepted
date: 2026-12-06
visibility: public
---

# 0041: Separate baseline acceptance review from analysis lifecycle

## Context

A regenerated baseline can accept new debt while removing earlier acceptances.
Reviewers need to see those changes without reading the unchanged snapshot data.
The operation crosses the baseline library, revision matcher, and CLI reporters.
They must agree on what counts as the same accepted occurrence and what a removal
means. A separate matching algorithm in a reporter could disagree with the policy
that actually transfers acceptance.

[Issue #303](https://example.org/contribution) requests this
review workflow. The comparison research
examines tool implementations, release histories, and academic evidence. This
record extends [ADR 0040](0040-revision-correspondence-and-acceptance.md) and the
reporting separation in [ADR 0032](0032-machine-readable-output.md). It does not
supersede their identity or analysis-report contracts.

## Options

| Approach                                                   | Benefit                                                      | Reason for choosing or rejecting it                                                                          |
| ---------------------------------------------------------- | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------ |
| Compare raw baseline JSON                                  | Simple and complete byte-level review.                       | Reject as the primary report: unchanged evidence and metadata obscure changes to acceptance.                 |
| Build a new comparator using hashes, counts, or similarity | Smaller reports and fewer apparent changes after edits.      | Reject: it could classify a finding as unchanged when the acceptance matcher would abstain.                  |
| Reuse revision correspondence, then compare accepted sets  | Review uses the same evidence policy as acceptance transfer. | Choose: the full census preserves ambiguity, while the selected IDs distinguish findings from accepted debt. |
| Represent the result as an analysis-run lifecycle report   | Reuses familiar new/updated/absent states and SARIF viewers. | Reject for this operation: two acceptance files do not establish whether an underlying defect was fixed.     |

### Approaches followed, rejected, and deferred

| Comparison                                                                                                                          | What we follow                                                                                           | What we do not follow, and why                                                                                                                                                                                                |
| ----------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [detect-secrets v1.5.0 baseline comparison](https://github.com/Yelp/detect-secrets/blob/v1.5.0/detect_secrets/audit/compare.py)     | Focus review on added and removed entries with summary counts.                                           | Reject its same-code-snapshot assumption, source-file snippet lookup, and automatic baseline upgrades. Our inputs may span edits, their original files may be missing, and unsupported schemas must remain explicit errors.   |
| [Qodana baseline workflow, 2026.3 documentation](https://www.jetbrains.com/help/qodana/baseline.html)                               | Keep accepted baseline problems distinct from current problems.                                          | Do not adopt analysis-run lifecycle states for acceptance edits. A removed acceptance does not establish an absent or resolved defect. Defer a SARIF diff adapter until that semantic distinction can be represented clearly. |
| [SonarQube Server 10.8 issue management](https://docs.sonarsource.com/sonarqube-server/10.8/user-guide/issues/solution-overview)    | Make accepted debt visible and account for rule and scope changes.                                       | Do not infer renames or adopt a first-line hash as acceptance authority. Preserve caller-owned logical identity and all required operands under ADR 0040.                                                                     |
| [Cargo Insta CLI](https://insta.rs/docs/cli/)                                                                                       | Show changed evidence while suppressing unchanged payloads; keep review distinguishable from acceptance. | Defer interactive accept/reject and snapshot rewriting. This command must be read-only, including when comparison fails.                                                                                                      |
| [ESLint v9.24.0 suppressions](https://github.com/eslint/eslint/blob/v9.24.0/lib/services/suppressions-service.js)                   | Group results by rule and file; expose counts for review.                                                | Reject count-only identity and automatic pruning here. Equal counts can hide replacement of one violation by another; deleting an acceptance requires a separate mutation.                                                    |
| [Spacco, Hovemeyer, and Pugh, MSR 2006](https://static.aminer.org/pdf/PDF/000/508/970/tracking_defect_warnings_across_versions.pdf) | Treat duplicate warning signatures as a correspondence problem and retain competing candidates.          | Do not transfer acceptance using occurrence order or Java-specific structural heuristics. Snapshot-local uniqueness does not prove continuity after a duplicate disappears.                                                   |
| [Johnson et al., ICSE 2013](https://people.cs.gmu.edu/~johnsonb/docs/icse2013.pdf)                                                  | Provide context and focus the report on reviewable changes.                                              | Do not treat adoption interviews as evidence for a particular matcher or JSON schema; those are design choices governed by our contracts.                                                                                     |

## Decision

The library compares the full finding census with the existing revision matcher,
then reports changes to selected acceptance sets. Only exact correspondence
accepted on both sides counts as unchanged. Changed or ambiguous evidence remains
visible as additions and removals with reasons and candidate IDs. A removal is a
change to recorded acceptance, never a claim that analysis proved a fix.

Validate both complete baseline values before indexing documents or comparing
records. Invalid inputs and unsupported versions must not become empty reports,
including for library callers who construct values through direct deserialization.
Preserve evaluation scope changes independently of accepted counts.

Reporters consume one library-owned comparison result. Text shows changed groups
and evidence; JSON exposes a separately versioned review schema. Neither renderer
runs rules, loads original sources, or writes baselines. A completed review exits
0, including differences and explicitly reported uncertainty; execution or input
errors exit 2. Consumers that gate on newly accepted debt must inspect the report.

## Consequences

This preserves one acceptance policy across storage, matching, and review.
It also accepts visible churn when correspondence is uncertain. An ambiguous
finding can appear on both sides; the report will not hide that uncertainty by
pairing duplicates or guessing that changed evidence belongs to the same issue.
Default path identities make file moves appear as removals and additions.
Explicit caller-owned document IDs can preserve correspondence across a rename.

The report schema can evolve independently of baseline storage and SARIF analysis
output. Any later acceptance UI must perform mutation separately and preserve
these comparison semantics. Interactive review, fuzzy correspondence, and
automatic migration remain outside this decision's implementation.

The [finding-management requirements](../requirements/finding-management.md#reviewing-stored-baselines)
define the observable contract. The
[library comparator](../../src/finding_management/baseline/diff.rs),
[CLI renderer](../../omnicaliber-cli/src/baseline_diff.rs), and
[regression tests](../../tests/baseline_diff.rs) implement and check it.
