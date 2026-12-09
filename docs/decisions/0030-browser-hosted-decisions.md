---
status: accepted
date: 2026-12-04
visibility: public
---

# 0030: Run shared Rust checks in a browser Worker

## Context

[Issue #199](https://example.org/contribution) needs a static
playground with local checks and optional OpenRouter decisions. The N-API binding
requires Node. Native process adapters and SQLite cannot supply browser services.

## Decision

A dedicated `omnicaliber-browser` crate composes the shared Rust engine and
`rules-unslop` into WebAssembly. A module Worker runs the engine. The page owns
editing, local file reads, source navigation, and exports. Rust owns parsing,
configuration validation, suppressions, candidate selection, policy evaluation,
answer validation, accounting, and evidence mapping.

The page uses Preact components and TypeScript. Vite bundles the page, Worker,
and Wasm assets with relative paths for static hosting. `serde-wasm-bindgen`
passes structured values across the JavaScript/Rust boundary; Rust validates
configuration and budget inputs.

`DecisionTransport` accepts a serialized request and returns an HTTP response.
The native transport owns its authenticated reqwest client. The browser host owns
fetch, its AbortController, and the session credential. Rust retains the shared
retry, deadline, concurrency, cancellation, and budget behavior. Browser timers
use the browser executor; native timers continue to use Tokio.

This supersedes the concrete HTTP-client ownership in [ADR 0003](0003-async-decisions.md).
The existing OpenRouter facade remains the entry point for native callers.
Persistent caching from [ADR 0006](0006-persistent-decisions.md) remains native-only.
The browser does not expose arbitrary URLs, plugins, visual checks, or grounded
providers. Unsupported checks fail explicitly.

The default browser provider is Jev through OpenRouter. A future local provider
can implement the transport contract and return the same typed answer schema.
It must be selected explicitly and satisfy the rule's capabilities. Availability
detection and threshold evaluation for a local model are separate work.

## Alternatives

A JavaScript port would duplicate rule semantics and source mapping. A proxy
would introduce a backend and receive user credentials. A separate browser rule
engine would require maintaining parity by convention. Sharing the Rust pipeline
keeps those responsibilities in one implementation.

## Consequences

The browser exposes a bounded text-rule subset. Browser/native fixtures compare
results from independently compiled targets. The browser build cannot use the
native decision cache or URL cache, and process adapters return unavailable.
The page keeps API keys in memory and requires an explicit remote action.
Cancellation retains charges reserved for attempts that may have reached the
provider. Estimates remain assumptions, not exact charges.

Evidence: [transport](../../src/decisions/transport.rs),
[binding](../../bindings/browser/src/lib.rs),
[Worker](../../playground/src/worker.ts), and
[browser tests](../../playground/tests/demo.spec.js).
