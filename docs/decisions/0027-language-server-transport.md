---
status: accepted
date: 2026-12-03
visibility: public
---

# 0027: Language-server transport, protocol floor, and one-layer position encoding

## Context

The CLI runs once per invocation, with a debounced `--watch`
([cli.md](../requirements/cli.md)) as the only resident trigger. The
language-server study
settled the editor path's open questions against the protocol specifications and
the issue trackers of shipping servers, but left three choices that cross
component boundaries and so need a durable record rather than a code comment:
which transport the server is built on, which protocol version it targets, and
where position-encoding conversion lives. Each is expensive to reverse once a
server speaks to real editors, and each has a wrong answer that shipped as a bug
in a comparable server.

The machinery the server runs over already exists and was scoped for it.
[ADR 0011](0011-resident-core-cancellation.md) promoted a shared `Cancellation`
signal through the extraction and decision paths precisely so "a future resident
core or LSP server would reuse" it. Findings carry the
[source snapshot](0002-source-snapshots.md) they were computed against. Decisions
are [async and cancellable](0003-async-decisions.md). An editor server is mostly
a new change feed and transport over built analysis, not new analysis.

## Options

**Transport.** Three Rust crates are viable.
`tower-lsp` is the most convenient (a high-level async trait) but is unmaintained
and runs notification handlers asynchronously, which reorders `didChange` against
the requests that read the changed buffer. That is the transport-level form of
the stale-input hazard [ADR 0002](0002-source-snapshots.md) guards against.
`async-lsp` fixes the ordering bug and keeps a `tower` stack. `lsp-server` (the
rust-analyzer team's crate) is a minimal synchronous event loop that leaves
ordering and cancellation to an explicit loop.

**Protocol version.** Push diagnostics (`publishDiagnostics`, 3.0) can publish a
result against a document the editor has already edited past. Pull diagnostics
(`textDocument/diagnostic`, 3.17) tie the result to a requested version. Position
encoding was UTF-16-only until 3.17 added negotiation. Stale-request handling was
specified in 3.17.

**Encoding placement.** LSP columns are UTF-16 code units by default. Byte
columns (what our findings carry) can be converted at each rule, at each
reporter, or at one layer in the server.

## Decision

**Build on `lsp-server` + `lsp-types`.** Our workload is paid and
cancellation-sensitive, so the explicit loop's full control over request
ordering and cancellation is worth more than a high-level trait's convenience.
It is the stack rust-analyzer itself runs, and it answers the build-vs-reuse
question without hand-rolling JSON-RPC: reuse the protocol types and the loop,
reject the unmaintained framework. `async-lsp` stays the fallback if a
`tower`-style stack is ever wanted; `tower-lsp` is rejected outright.

**Target protocol 3.17 as the floor, and serve pull diagnostics only.** Pull
diagnostics, position-encoding negotiation, and stale-request semantics are the
three fixes a diagnostics server most needs, and all three landed in 3.17.
Serving pull only (no `publishDiagnostics`) makes staleness the client's problem
to reconcile against a version, rather than ours to chase with retractions.

**Convert position encoding at exactly one layer.** The server negotiates
`positionEncoding` on `initialize`: it advertises `utf-8` when the client lists
it (no conversion) and otherwise uses `utf-16` (which every client supports). A
single line-index layer in the server turns a finding's UTF-8 byte span into a
`Position` in the negotiated encoding. No rule and no reporter emits a wire
column. This is the defining correctness task for a prose and multilingual
linter and the most common LSP bug in the wild, so it is centralized where it
cannot be retrofitted rule by rule.

The first server (`omnicaliber server`) runs deterministic rules only; the
paid decision path stays behind the measurement gate the
watch-and-daemon study set. Wiring
paid, cancellation-on-edit work through ADR 0011's signal is a later extension
this record leaves room for, not part of the first cut.

## Consequences

The server is a new host alongside the CLI and watch loop, not new analysis. It
reuses config resolution, rule selection, the severity and confidence
[policy](../requirements/rules.md#finding-severity-and-confidence), the parse and
eligibility pipeline fed an in-memory buffer (the same seam stdin uses), and the
[fix engine](0019-fix-application-and-validation.md), whose `Edit` spans are
already source bytes and so map onto `TextEdit` through the same one layer. It
lives in the CLI crate (`omnicaliber server`) rather than a separate binary,
following Ruff's lesson that an in-binary server avoids version skew and a second
install, and avoids per-client toggle flags that later need their own removal
window.

Obligations this fixes in place: the server treats the config file, selected
rule set, and model/provider settings as part of its identity and must reload on
change rather than serve what it read at startup (the `eslint_d` stale-config
trap). Because `lsp-server` is synchronous, the event loop runs off the CLI's
async runtime on a dedicated thread with its own runtime for the deterministic
lint call; request ordering is the loop's responsibility, as intended. Full
document sync (whole buffer per change) is the first cut's sync model; the
incremental change feed and the warm cross-document
[decision cache](0006-persistent-decisions.md) are deferred with the paid path.

This record pins the three cross-component choices. It does not reopen the
watch study's sequencing (measure edit-time latency before taking the paid
server on), and it supersedes no earlier decision.

Evidence: [LSP requirements](../requirements/lsp.md),
[server host](../../omnicaliber-cli/src/lsp.rs),
[buffer lint entry](../../omnicaliber-cli/src/main.rs), and the
language-server study.
