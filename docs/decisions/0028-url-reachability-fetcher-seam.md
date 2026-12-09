---
status: proposed
date: 2026-12-03
visibility: public
---

# 0028: Check URL reachability behind a swappable fetcher seam

## Context

Documents cite public URLs that decay. A reachability check must reach the open
web, which crosses two constraints the core already treats carefully.

First, egress. Fetching a URL is outbound network to an arbitrary host. The core
is hermetic by default: a library embed or a test performs no network access
unless a host supplies the means (the [`OpenRouter`](../../src/decisions.rs)
provider for model-backed rules, ADR 0003). A reachability rule must not be the
one place that reaches the network just because it is enabled.

Second, the retrieval backend is not fixed. The free path is an HTTP request. A
later path is a third-party retrieval service that renders a page, bypasses bot
protection, and judges whether the response is the real content rather than a
challenge page. The two share one question (can a reader reach this URL) and
differ only in how the response is obtained. The design must let a host swap the
backend without touching the rule.

Third, where the URL comes from is artifact-specific, but whether it is reachable
is not. Markdown and HTML carry URLs as link destinations; a screenshot carries
them as text a vision pass would surface. The reachability judgment (fetch,
classify the status, decide pass or fail) is the same regardless of origin.

## Options

- **Rule builds its own client.** A `reqwest` call inside the rule. Simplest, but
  it hard-codes the backend, breaks hermetic-by-default (an enabled rule fetches
  with no host opt-in), and makes tests hit the network.
- **Thread a client argument through the lint path.** Matches how `OpenRouter`
  reaches the async rules. Explicit, but a second provider argument on every
  async signature, and still a concrete type rather than a swappable one.
- **Declare a fetcher trait, install an implementation at the composition root.**
  The registry seam of ADR 0025: the core owns the trait and a process-wide
  install slot; the binary installs the built-in implementation, a different host
  installs its own. A rule with nothing installed contributes no findings.

## Decision

Take the install seam. The core declares `UrlFetcher`, an object-safe,
cancellation-aware async trait, and an install slot mirroring
[`registry`](../../src/registry.rs). The `omnicaliber-cli` binary installs the
built-in `HttpFetcher` (a `reqwest` client: `HEAD` with a `GET` fallback, bounded
redirects, a per-request timeout) at startup. A host that has a retrieval service
installs that instead, behind the same trait. Installing a capability is not using
it: the rule is opt-in and fetches only when a document selects it, and a planning
run drops it, so a plain run stays quiet until the rule is selected. Nothing is
installed by default, so a library embed and the test suite reach no network
unless they opt in: the gated-remote-op contract, held without a second argument
on every signature.

Split the rule into **extraction** and **checking**. Extraction is
artifact-specific: the MVP reads the Markdown link, autolink, and image
destinations and keeps the `http`/`https` ones. Checking is shared: dedupe the
URLs, fetch each once through the installed fetcher, map the status through the
policy, and anchor one finding per occurrence. A future HTML extractor and an
image-OCR extractor (a website shown in a screenshot) feed the same checking
path, so reachability is reused across artifact types rather than reimplemented
per type. The rule is dispatched from the Markdown async entry point, which holds
both the parsed AST extraction reads and the shared suppression state, not from
the artifact-agnostic prose seam, which sees only text.

Classify the response three ways, not two. A configured status (default `404` and
`410`) is a definite failure. Any other status (including the `401`, `403`, `405`,
`429`, `503`, and `999` a bot wall returns) is reachable and clean; the free HTTP
backend cannot tell a wall from a genuine block, and the retrieval backend is the
answer to that, not a guess here. A transport error (DNS, TLS, timeout) establishes
no status at all: it is recorded as an execution error so the run reads incomplete,
never as a false "broken link" and never as clean. This mirrors fact-checking's
retrieval-failure state (ADR 0023) and reference resolution's `Unavailable`.

Cancellation is threaded on the path the rule uses. `UrlFetcher::fetch` takes a
`Cancellation`; the built-in client selects the request against it so a cancel
drops the in-flight future and aborts the request (ADR 0011). The signal is a
first-class parameter on the Markdown async entry points (`lint_document` and
`lint_async`). A host that manages run cancellation (a resident watch loop, the
LSP server) passes a live one; the one-shot CLI, which cancels only OCR today,
passes a signal that is never raised.

## Consequences

- The core gains a `url_fetch` module (trait, install slot, built-in
  `HttpFetcher`) and a `url-reachability` rule (`Prose` analysis, provider-gated,
  `Document` locality, `Warning` severity). The rule is opt-in and contributes no
  findings unless a host installs a fetcher.
- `failed_status_codes` (default `[404, 410]`) is the policy's one knob. Tolerating
  bot-wall statuses is deliberate: a `403` is not reported as broken. Operators who
  want stricter checking widen the set.
- The Markdown async entry points (`lint_document`, `lint_async`) gain a
  `Cancellation` parameter, which ripples to their callers and tests. The shared
  prose seam reused by the structured, image, and SVG paths is left unchanged;
  those paths do not run `url-reachability`. Giving the one-shot CLI a live
  cancellation signal, adding an HTML extractor, and adding the image-OCR
  extractor that motivates the extraction/checking split are follow-up work, not
  part of this record.
- Checking is backend-agnostic, so swapping in the retrieval service is a new
  `UrlFetcher` impl and an install-site change, with no edit to the rule.
- Retrieval is uncached: every run refetches every URL. A fetch cache with a
  configurable freshness window is deferred to a follow-up PR. The likely shape
  combines the response's own `Cache-Control`/`Expires` with a per-rule policy
  knob that bounds or overrides it, so the window is short enough to catch fresh
  breakage and long enough not to hammer a host or refetch an unchanged resource.
  The decision cache (ADR 0006) covers model decisions, not resource retrieval,
  so a fetch cache needs its own keying and invalidation even if it reuses that
  storage substrate.
- Golden specs: [`docs/requirements/url-reachability.md`](../requirements/url-reachability.md).
