---
status: accepted
date: 2026-12-04
visibility: public
---

# 0031: Expose ordered headings as a document capability

## Context

[#204](https://example.org/contribution) needs one
heading-increment policy for Markdown and HTML, with a future path for DOCX.
Parser-specific node types and UTF-8 transcripts would prevent that reuse.
The implementation comparison also
shows that partial selection and implicit outline resets can change results.

## Options

A focused capability can expose exactly the ordered facts required by heading
rules. A general semantic overlay could attach headings to snapshot nodes, but
would need the same order, eligibility, scope, and evidence contract anyway.
It would also introduce resolution and overlay-completeness machinery for facts
that the parsers already know deterministically.

The relationship overlay from [ADR 0016](0016-relationship-overlay.md) supports
cross-fragment traversal. This rule needs only the previous heading per scope.
Representing adjacency with edges would require extra identities and validation
for missing edges, cycles, and ordering. A universal syntax tree would force
unrelated document formats to agree on structure that the policy never uses.

## Decision

Follow [ADR 0005](0005-shared-prose-capabilities.md) with a separate
`HeadingArtifact` capability. It returns complete `HeadingFacts` or an explicit
unsupported/incomplete error. It has no `TextSource` or prose supertrait.
Native format APIs remain available independently.

Facts carry the original snapshot digest and an ordered vector of headings.
Each heading has an opaque snapshot-local ID, positive rank, scope ID, and an
original location. Scope IDs identify independent outlines. Returning to an
existing scope resumes its state; a reset uses a new ID. The vector supplies
order, so providers do not maintain a second ordinal field.

Original heading locations are typed as source envelopes or package-part
selectors. The latter require neither a synthetic text buffer nor a byte span
into ZIP bytes. This focused contract complements the mapped-text evidence
contract in [ADR 0007](0007-original-evidence.md); it does not change existing
`Finding` coordinates. Native policy returns both heading witnesses. Markdown
and HTML runners translate their original text envelopes into ordinary findings.
A future binary runner must report the original package locations explicitly.

Require complete extraction before evaluating adjacency. Partial data can create
false positive jumps as well as miss violations. An error carries no partial
sequence. Adapter completeness is relative to its documented eligibility rules,
not a claim about a rendered accessibility tree.

## Consequences

The same policy runs across adapters without inspecting format or evidence type.
Extraction tests own parser eligibility and mapping; policy tests use a custom
binary artifact. Heading rank permits values beyond six so DOCX or future ARIA
support does not require widening an HTML-specific type.

First-version behavior lives in the [rules specification](../requirements/rules.md#heading-increment).
Both current adapters use one document scope. HTML sectioning, ARIA roles, CSS,
and scripts do not compute additional outlines. Future eligibility changes can
change findings and need a documented migration, even if the Rust types remain
compatible. We introduce no relationship kinds and no Plugin Communication Protocol
fields.
Issue #205 can serialize this contract separately after settling negotiation.

DOCX extraction remains future work. Resolve paragraph outline properties and
inherited styles before producing ranks. Keep evidence in the original package
part and use independent scopes where story ordering is undefined. Missing or
cyclic styles, ambiguous precedence, and unsupported stories must produce an
incomplete result when they prevent the promised extraction. The research lists
the remaining extraction questions; supporting package coordinates alone does
not advertise DOCX support.
