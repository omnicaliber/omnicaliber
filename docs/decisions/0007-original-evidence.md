---
status: accepted
date: 2026-12-01
visibility: public
---

# 0007: Separate original evidence from analysis coordinates

## Context

Audio, OCR, and PDF expose generated text through `TextSource`. A transcript
byte offset cannot identify a position in the original binary artifact.
ADR [0002](0002-source-snapshots.md) requires immutable snapshots but defines
UTF-8 spans as the common location model. This record supersedes that choice
for binary artifacts while retaining its source-fragment model for text.

## Decision

Artifact analysis owns original content identity and typed mappings. Original
identity uses SHA-256 and byte length. Each derived representation identifies
its own text and extraction provider. Coordinates retain the provider's actual
precision. Disjoint intervals and fragments remain separate.

Execution captures mappings in immutable `GroundedFinding` values before
composition. Primary, related, and aggregate evidence retain their roles.
`LintReport::ground` turns mapping failures into execution errors while preserving
other completed findings. Reporting can serialize grounded evidence without
reading files or running extraction again. Validation against a document checks
both identities and the mapped locations.

Introduce this as an additive Rust API. Legacy `Finding` struct literals and SDK
schemas remain supported; their offsets are representation-relative. Legacy
constructors that lack original binary bytes produce unbound representations.
Grounding such values fails explicitly. Built-in audio and OCR hosts bind the
original inputs; PDF parsing binds the bytes it inspects. Custom text adapters
must implement `TextSource::resolve_evidence`; its default is unsupported.

## Alternatives

Attaching a path or transcript hash would not distinguish different recordings
with the same recognized speech. Recovering locations by substring search loses
repeated words and overlapping speakers. Replacing every public finding field
at once would force Rust and SDK consumers to migrate in one release.

## Consequences

Hosts must retain unchanged inputs during extraction. The command audio adapter
checks bytes before and after invocation; this detects persistent changes but
cannot prove that an external process did not temporarily modify and restore a
file. This preserves the existing host immutability precondition.

Localization does not establish extraction accuracy or edit safety. OCR scores
remain separate from diagnostic confidence. PDF evidence exposes content-free
observations. This contract does not enable binary baselines, a universal syntax
tree, or a runtime plugin ABI.

The [evidence specification](../requirements/evidence.md) gives worked examples
and primary-source comparisons with ESLint processors, Deepgram utterances, and
W3C PROV-DM. Those comparisons motivate adapter-owned remapping, cue precision,
and separate identities; they are not claims about competitor defects.
