---
status: accepted
date: 2026-12-02
visibility: public
---

# 0015: Negotiate the Plugin Communication Protocol version as a public contract

## Context

[Issue #114](https://example.org/contribution) requires
treating the rule-author and Plugin Communication Protocol signature as a
versioned public contract: a change to the callback shape must be as deliberate as removing a CLI
flag, and a future registry of agent-authored rules multiplies the blast radius.
[ADR 0008](0008-worker-plugins.md) established Plugin Communication Protocol version 1
and stated that hosts reject unsupported versions; [ADR 0009](0009-worker-protocol-schema.md) made the
protocol a TypeSpec source compiled to one schema per version with
`@typespec/versioning`, independent of engine releases.

Neither records the policy for *evolving* that contract: how the host negotiates
versions with a worker, what change obligates a new version, how a superseded
shape is supported across a transition, and what migration tooling an author
gets. The comparison survey found this is
where tools hurt their users. Checkov 3.0 dropped a `scan_resource_conf`
parameter and silently broke every 2.x custom check, with no deprecation window
and a custom-policy API welded to the engine major version.

## Options

Keep the equality check welded to one version (today's `manifest.protocol != 1`).
It is simple, but it is the Checkov posture: no advertised compatibility surface,
and a successor version with no defined negotiation or transition path.

Relax wire strictness globally, ignoring unknown fields so additive changes do
not break old workers. The [Language Server Protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)
is the mature example in exactly this domain: a decade of capability-gated,
tolerant-reader evolution for type checkers and analyzers (rust-analyzer,
pyright, clangd), adding features behind optional capability flags and almost
never bumping a negotiated version. But ADR 0009 deliberately rejected blanket
tolerance: `deny_unknown_fields` derives from `additionalProperties: false` to
detect drift, and for a correctness tool with agent-authored workers the silent
degradation LSP exhibits (a field dropped with no error, so a rule runs wrong and
nothing reports it) is the worst failure mode.

Advertise a supported version range, negotiate against it at load time, classify
what obligates a new version, and commit to a deprecation window and a schema
diff when a successor is authored. This holds more policy, but it is the ESLint
and Semgrep discipline the survey recommends.

Keep a strict core but sanction a scoped additive path, the way LSP confines
non-standard and experimental growth to an open `experimental: LSPAny` bag
(rust-analyzer ships every one of its extensions through it) and grows its
`Diagnostic` payload with optional, capability-gated fields (`tags`,
`relatedInformation`, `codeDescription`, `data`). This keeps drift detection
where correctness lives and makes the common additive case cheap, without the
blanket tolerance ADR 0009 rejected.

## Decision

Adopt the fourth option: explicit negotiation with a strict core and a sanctioned
additive path. The host advertises a supported protocol range
(`SUPPORTED_PROTOCOLS`, a single version today) and negotiates against it when
loading a policy and its manifests. A declared protocol outside the range fails
preflight with an error that names the supported range. The negotiated protocol,
not a literal, is stamped on every request and required on every response.

The rule-author contract spans three layers: the wire envelope, the payload
shape, and the rule callback signature or semantics. A change an existing worker
cannot survive at any of them is a new protocol version. But not every addition
is such a change, and the common case has a cheap path. A new optional field
lands either in a designated open `extensions` bag or as a capability-gated
optional field, LSP's model, and does not bump the protocol; only a change that
breaks an existing worker does. That distinction is load-bearing because strict
parsing governs *added* fields only: a type change to an existing field, a
repurposed or dropped field, a changed callback semantic, or a changed signature
breaks generated bindings regardless of `additionalProperties`. LSP's own history
shows this, where widening `Diagnostic.message` from `string` to a union in 3.18
broke strongly-typed consumers even though every additive field before it did
not. Versioning is unavoidable for those changes and strictness is not what makes
them expensive. A documentation-only change is neither. The protocol version is
the author's contract version and is independent of the engine version; an engine
release never advances it.

When a shape genuinely cannot evolve additively, the host supports the superseded
version alongside the new one across a transition window, emits a suppressible
deprecation warning that names the replacement, and ships the schema diff between
versions as the migration artifact that drives an author's codemod. LSP never
removes deprecated fields because its client ecosystem is open and unbounded;
OmniCaliber's worker set is closed and declared per policy, so a removal window
of one release cycle is feasible, with deprecate-but-keep as the fallback when a
field cannot be retired cleanly. Until the protocol earns a stability commitment,
a version may be marked experimental in the TypeSpec source.

One control owns each concern: a manifest declares the single protocol version it
speaks, and the host owns the range. A policy and its manifests are each
negotiated against the range independently and need not agree: one policy may
host workers on different protocol versions during a transition window, and each
worker's own manifest protocol is authoritative on the wire.

## Consequences

The compatibility surface is explicit and testable. `SUPPORTED_PROTOCOLS` is the
single source of truth; manifest and policy protocols are range-checked, and each
request carries the negotiated version. Widening the range is the only host edit
needed to accept a successor protocol.

The strictness is a bounded cost, not a blanket one. The sanctioned additive
path (an `extensions` bag and capability-gated optional fields) keeps the common
case of growing a payload cheap, so strictness does not force a numbered version
for every new field. What remains a version event is the irreducible set: a type
change to an existing field, a dropped or repurposed field, and a changed
callback signature or semantic. Those break the generated bindings regardless of
`additionalProperties`, as LSP's `Diagnostic.message` widening demonstrates, so
strictness is not what makes them expensive. This is the tradeoff to revisit only
if the irreducible set turns out to dominate, which the LSP precedent suggests it
will not, because analyzer payloads grow mostly by additive optional fields. The
`extensions` bag and capability-gated growth are not yet in the schema; they are
added with their first consumer, not speculatively.

The deprecation-window and schema-diff obligations bind the *next* protocol
version and are not yet implemented, because only version 1 exists. The
[worker plugin policy](../requirements/rules.md#worker-plugin-policy) golden spec
records the shipped negotiation behavior; this record carries the forward
obligations. Issue #114's follow-on encodes the transition mechanism when
protocol 2 is authored.

This record builds on ADR 0008 and ADR 0009 and supersedes neither. Their
ownership boundaries, synchronous contracts, and generated-binding pipeline
remain in force. Breaking wire changes still require a new protocol number per
ADR 0008. Evidence: [host loader and negotiation](../../src/plugins/mod.rs),
[request construction](../../src/plugins/adapters.rs), and
[preflight tests](../../omnicaliber-cli/tests/plugins.rs).
