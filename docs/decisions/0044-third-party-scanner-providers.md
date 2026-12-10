---
status: accepted
date: 2026-12-07
visibility: public
---

# 0044: Third-party scanners use shared rule policies and capability-specific hosts

## Context

internal/354 adds accessibility checks to a live website capture. Axe needs the
rendered browser document: saved HTML cannot reproduce layout, accessibility
semantics, or the state observed by the screenshot. Other linters can consume
files or projected facts through existing workers. Both need the same rule
selection, version pins, options, and failure reporting.

The first implementation gave axe dedicated command flags and a direct browser
host dependency. Semantic image-alt comparison also had a dedicated command.
That design made each new scanner a new CLI feature and separated its rules
from ordinary configuration.

## Options

- Bundle each scanner in core and add dedicated commands. This is easy for one
  engine, but couples host releases and installation size to every scanner.
- Reimplement third-party checks in Rust. This duplicates maintained browser
  semantics and creates a separate validation burden.
- Run axe in a new worker-owned browser for each rule. This fits the existing
  process interface, but observes a different session from the saved evidence.
- Send a live browser object through the JSON worker protocol. An object with
  browser handles cannot be serialized as source facts. A remote browser-control
  service would add a new lifecycle and permission contract.
- Share policy resolution while choosing execution by required capabilities.
  File/fact workers keep their process boundary; live-page modules execute in
  the browser host that owns the page.

## Decision

Use the last option. Extend the existing manifest with `browser_module`, mutually
exclusive with `command`. Browser rule exports require `omnicaliber/live-page@1`.
They use the same plugin identity, exact version pin, rule option schema, ordered
policy overrides, and `--rule plugin/export` selection as worker rules. A browser
module exports `createProvider({rules})`; its instance has an optional `prepare`
hook, required `analyze` hook, and required `finish` hook. The host passes the
existing Playwright page, captured observations, and a namespaced artifact writer.

Core resolves policies through `Host::browser_plan`; the CLI exposes that plan
without executing plugins. The browser host imports only selected modules.
Native rules execute through their ordinary runner after the host captures their
required inputs. Semantic alt comparison is `builtin/image-alt-jev`, backed by
Rust's `image-alt` analysis. It has no dedicated checking command.

Axe is an optional package, pinned to the actual maintained axe-core engine.
Its exports return shared RunReport v2 findings, failures, and inconclusive
outcomes, with exact retained analyzer JSON as evidence. Its dependency belongs
to that package; the repository also installs it for browser tests. Neither the
Rust core nor the browser host's runtime dependencies include axe.

This supersedes [ADR 0008](0008-worker-plugins.md) only where it requires all
plugin execution to occur in separate processes. File and fact workers retain
the existing protocol and lifecycle. We are not adding a second policy format
or changing the JSON worker wire protocol.

## Consequences

Live-page modules are trusted code with the browser host's permissions. They
have no worker-process isolation. Exceptions are retained as provider failures;
other providers and completed findings remain reportable. Asynchronous hooks
have deadlines, and expired hooks lose artifact-write access. Raw artifacts and
host reports use separate namespaces within each provider directory. A module that blocks
the Node event loop cannot be interrupted by the browser timeout. Processes
remain the preferred host for scanners that can consume retained files or facts.

Unknown rules, invalid options, and version mismatches fail before navigation.
Runtime failures and incomplete judgments cannot become clean results. Page
observations remain sequential: same-session execution does not freeze dynamic
content. Reports retain scope limits, engine versions, rule options, and hashes.
Browser-provider reports do not yet support baselines, fixes, or SARIF rendering.

The capability name is versioned so a future stable release can distinguish
incompatible host contracts. The experimental implementation has no compatibility
aliases for scanner-specific flags. See the [website specification](../requirements/websites.md),
[rule/plugin specification](../requirements/rules.md), and
product comparisons for behavior,
source products, and rejected alternatives.
