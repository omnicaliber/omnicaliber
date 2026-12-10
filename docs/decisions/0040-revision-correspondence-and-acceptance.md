---
status: accepted
date: 2026-12-06
visibility: public
---

# 0040: Separate snapshot locations from revision correspondence and acceptance

## Context

A paragraph insertion changes DOCX text offsets and Xberg node IDs. A new PDF
page changes page coordinates; markup edits move source ranges. None of these
coordinates identifies a finding across revisions. A baseline must also distinguish
accepting one occurrence from accepting every occurrence with the same words.
The research, merged in internal/290, identifies
that distinction as a condition for safe acceptance transfer.

This decision supersedes the version-3 multiset matching portion of
[ADR 0037](0037-shared-run-results-and-baselines.md). Shared Rust ownership of
results, policy, and SDK behavior remains in force. It extends
[ADR 0007](0007-original-evidence.md): a useful derived location need not be an
exact original byte range, and a snapshot identity is not document lineage.

## Options

| Approach                                           | Benefit                                                       | Reason for accepting or rejecting it                                                                                                                                         |
| -------------------------------------------------- | ------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Absolute offsets, node IDs, or occurrence ordinals | Cheap snapshot navigation                                     | Rejected for continuity: insertion changes positions, and ordinal matching can accept a different duplicate. Xberg IDs contain position.                                     |
| Line or paragraph hashes with multiset consumption | Simple; handles distant edits and repeated findings by count  | Rejected as the acceptance contract: counts cannot identify which duplicate survived. Whole-paragraph evidence also invalidates a sentence after an unrelated sentence edit. |
| Unique exact required evidence in both revisions   | Explainable, conservative, and independent of display context | Selected for automatic transfer, with document, evaluation, extraction, and scope guards. It deliberately misses some real matches.                                          |
| Native Word IDs or bookmarks                       | Could distinguish equal text when maintained by the editor    | Deferred. The current provider does not supply a verified persistence contract. Copied or regenerated IDs cannot authorize acceptance.                                       |
| Sequence or tree alignment                         | Can recover moves and use surrounding structure               | Deferred as candidate generation. Repeated blocks admit equally valid alignments; deterministic tie-breaking does not establish lineage.                                     |
| Fuzzy quotes or semantic similarity                | Can relocate edited passages                                  | Rejected for automatic acceptance. Similarity can attach an exception to another occurrence. No fuzzy match state is emitted by this implementation.                         |
| CRDT or editor-maintained anchors                  | Preserve edit identity, including identical text              | Deferred to an editor adapter. Independently imported DOCX files do not contain the required editing history.                                                                |

## Decision

The capability belongs to shared execution and finding management, independent of
file format. Adapters emit text and its segment map together. Semantic overlays
and rules supply named ranges in decoded prose. `revision_capture::capture` maps
those operands through `ProseArtifact` and `TextSource::resolve_evidence`, validates
original identity, counts overlapping input-wide evidence, and returns grounded
diagnostics plus a revision contract. Invalid operands remain failures alongside
valid findings. Callers supply completeness and absence coverage explicitly.

Each stored location retains its role, representation range, excerpt, precision,
and native typed locations: source ranges, PDF rectangles, DOCX nodes, OCR pixels,
or audio cues. DOCX mappings additionally retain node context and provider references. Synthetic separators have explicit segments
without original locations. A rule crossing nodes retains every mapped fragment.
No first-match search recovers provenance from flattened text.

The DOCX adapter builds this representation from Xberg's ordered nodes. Paragraphs,
headings, list items, code text, and table cells retain their provider pointers.
Unsupported node types remain explicit omissions. Locations are derived node
references; page numbers are approximate provider hints. They are not XML byte
ranges, original package selectors, or edit permissions.

A caller supplies a namespaced logical document ID separately from original and
analysis digests. Default source hosts use normalized paths. Renames preserve
acceptance only when the caller supplies the same logical ID; copies need new IDs.
Matching uses one explicit predecessor and never unions branch acceptances.

Version-4 baselines store that predecessor, its complete finding census, and the
IDs explicitly accepted. Each occurrence records its rule/check semantics,
extraction settings, dependency scope, and every required operand. Operand counts
refer to the evaluated input, including occurrences that did not produce findings.
Messages, heading labels, table ordinals, and surrounding display text do not
participate in derived-evidence matching.

Across changed snapshots, acceptance transfers only when all required operands
remain exact and unique in both scopes and one prior finding corresponds to one
current finding. Within the same immutable snapshot, exact operand addresses can
distinguish duplicates. Competing findings at the same addresses remain ambiguous.
Baseline application preserves current findings and reports exact, ambiguous,
unmatched, or unassessed decisions with candidates and reasons.

Evaluation completion and coverage for absence claims are separate. A positive
rule over emitted DOCX records can complete while original-story coverage remains
unverified. Such a run can retain a supported positive match but cannot establish
that a missing original finding was resolved. Failures and omissions prevent
transfer and resolution. Changed rule semantics or extraction settings are
incompatible by default.

Native source rules continue to use normalized line context as required evidence;
the new correspondence policy governs that evidence too. Hosts supply a semantic
revision, including effective rule configuration. Custom SDK callers must change
`semantics` when callback behavior changes. Derived-input callers may provide an
explicit revision contract through the SDK run boundary.

Inline suppression directives retain their source scope. Revision matching never
creates or moves a directive. Exact cache keys retain input and dependency
digests; acceptance identity is not a cache key. SARIF fingerprints remain
candidate-evidence digests and do not encode permission to transfer acceptance.

## Consequences

Baselines are larger because they retain inspectable evidence and unaccepted
occurrences. Matching requires the stored predecessor record but does not require
the full previous artifact. The matcher bounds each revision to 100,000
findings and a comparison to 1,000,000 candidate edges; exceeding a bound returns
an error. It does not silently drop candidates.

There is no format migration. Version-3 baselines are rejected, shared run reports
use version 2, and correspondence output has its own version 1. The current worker
finding protocol still sends representation-relative spans; mapping and revision
policy belong to the host. No second worker protocol is introduced.

Unique exact evidence is an explicit continuity policy. It cannot prove whether a
writer deleted a sentence and independently recreated it between captures.
Applications requiring that distinction need editor history. Conservative
abstention also means a harmless edit can make a duplicate visible again.

The [format examples](../../examples/extraction-revisions/README.md) and
[DOCX example](../../examples/docx-revisions/README.md) use the same capture API,
typed semantic overlay, two-passage rule, and baseline matcher. PDF page insertion
retains current word geometry; markup formats retain original source mappings.
OCR and audio contract tests preserve pixel and timeline evidence. The current
CLI format restrictions are separate from this reusable library capability.
The [finding-management spec](../requirements/finding-management.md) owns the
matching contract; [DOCX extraction](../requirements/docx.md) owns mapping limits.
