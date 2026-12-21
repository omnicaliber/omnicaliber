---
visibility: public
---

# URL reachability

The `omnicaliber/url-reachability` rule reports URLs in a Markdown document's link
destinations that a reader cannot reach. It fetches through a host-owned
retrieval service ([ADR 0048](../decisions/0048-host-owned-url-retrieval.md));
the core supplies none, so a library embed and the test suite reach no network
unless a host opts in.

## Extraction

- The rule extracts the destinations of Markdown links, autolinks, and images
  whose scheme is `http` or `https`. Comparison is case-insensitive on the
  scheme.
- Other schemes (`mailto:`, `ftp:`, relative paths, fragments) are out of scope
  and never fetched; local reference existence is a separate rule.
- Identical URLs are fetched once; the resulting verdict anchors one finding to
  each occurrence's source span.
- A footnote that holds only an `http` or `https` URL counts as a link to it, and
  a finding shall anchor to the URL in the footnote.
- Bare URLs sitting in prose text (not written as a link) are not extracted:
  the CommonMark parser runs with autolinking disabled. Surfacing URLs from
  other artifact types (for example a website shown in an image) is future work
  that reuses the same checking path.

## Checking

- A response whose status is in `failed_status_codes` (default `[404, 410]`) is
  reported as unreachable.
- Any other status is treated as reachable and produces no finding. This
  deliberately tolerates the `401`, `403`, `405`, `429`, `503`, and `999` a bot
  wall returns: the built-in HTTP backend cannot distinguish a wall from a
  genuine block. A stricter check widens `failed_status_codes`.
- A transport failure (DNS, TLS, connection, or timeout) establishes no status.
  By default, the rule skips that URL without a finding or execution failure.
  This does not establish that the URL is reachable. With `strict: true`, it
  records an execution failure and the run fails as incomplete. Cancellation and
  a missing fetcher remain execution failures in either mode.
- A finding is suppressed by a `omnicaliber-disable` directive naming
  `omnicaliber/url-reachability`, like any other rule.

## Configuration

```json
{
  "rules": {
    "omnicaliber/url-reachability": { "options": { "url_reachability": {
        "failed_status_codes": [404, 410],
        "cache_ttl_seconds": 300,
        "retry_count": 1,
        "timeout_seconds": 10,
        "strict": false,
        "ignore_patterns": ["^https://github\\.com/owner/private-repo(?:[/?#]|$)"]
      } } }
  }
}
```

- `failed_status_codes`: HTTP status codes (each in `100..=599`) that count as a
  failure. An empty list reports nothing. The option is rejected on any rule
  other than `omnicaliber/url-reachability`.

- `cache_ttl_seconds`: maximum observation age in whole seconds, from `0` to
  `31536000`. Defaults to `300`. Zero bypasses cache reads and writes.

- `retry_count`: additional attempts after transport failures, from `0` to `10`.
  Defaults to `1` (at most two attempts); zero disables retries. Each attempt
  uses `timeout_seconds`. HTTP responses, including failing status
  codes, are not retried. Cancellation stops retries.

- `timeout_seconds`: maximum duration of each retrieval attempt, in whole
  seconds from `1` to `3600`. Defaults to `10`. It covers the whole attempt,
  including redirects and any HEAD-to-GET fallback. It applies to every backend;
  a host-provided backend may impose a shorter limit. Cache reads and waiting
  for another caller's retrieval are outside this timeout.

- `strict`: whether transport failures become execution failures. Defaults to
  `false`. It does not change `failed_status_codes`, retries, or cache storage.

- `ignore_patterns`: regular expressions matched against the entire extracted
  URL string using Rust's `regex` syntax. Defaults to an empty list. A match
  anywhere skips that URL; use `^` and `$` to anchor a pattern. Invalid patterns
  are configuration errors even when the rule is disabled.

Ignored URLs produce no findings or execution failures and never reach either
cache or the fetcher. A document with no remaining URLs needs no retrieval
service. The repository enables this rule at `error` severity for Markdown and
ignores URLs under its private GitHub repository, which return unauthenticated
404 responses. See the comparison of per-rule URL ignores
for the choice of matching syntax.

## Retrieval cache

Each retrieval service owns an in-memory cache with a capacity of 10,000 URL entries.
It stores HTTP statuses, including failing and rate-limited responses, and
transport failures for reuse across documents and runs. Cached transport failures
produce execution failures only in strict mode. Errors and broken-link findings from either
cache explicitly include `cached URL observation` in their messages. Cancelled
retrievals never populate the cache. Only the final outcome after retries enters
the cache. A fresh cached failure is reused without retrying, even if the retry
count or timeout changes. Cache bypass still honors the configured retry count.

The CLI persists observations in the `url_fetches_v1` table of
`<cache-dir>/decisions.sqlite3`, alongside the model decision tables. The default
directory is `.omnicaliber-cache` in the working directory. `--no-cache`
bypasses both caches. The CLI's `--cache-ttl-seconds` and `--cache-namespace`
apply only to model decisions; URL freshness comes from the rule configuration.
The database stores a hashed URL key, status code or transport-failure reason,
and completion timestamp. It stores no response bodies or headers.

Persistence is best-effort. Missing, corrupt, or unreadable entries cause a fresh
fetch; a failed write leaves the retrieval result usable. Writes prune entries
older than the maximum supported TTL and limit the table to 100,000 entries.
Reads reject timestamps in the future. Library hosts construct `url_fetch::UrlRetrieval` with a backend and an explicit
`CacheStorage` policy: `Memory`, `Database`, or `Disabled`.
Hosts using different retrieval backends must use separate database paths.

Freshness starts when retrieval completes. Each check applies its configured TTL
to the stored observation; reading an entry does not extend its freshness. A
shorter TTL can therefore force a refresh of an entry created by another rule
configuration. HTTP cache headers do not override the rule TTL.

Entries use the exact extracted URL as their key. Status policy is applied after
retrieval, so changing `failed_status_codes` immediately reinterprets cached
responses. Changing `strict` immediately reinterprets cached transport failures.
Concurrent requests through the same service share a fetch; a cancelled waiter
leaves the active request running. If the active caller cancels, a waiter retries.
[Worktree sharing](cli.md#trusted-git-worktrees) also coordinates disk
lookups across processes. Capacity eviction can cause a fetch before
the TTL expires.

## Progress counts

Each document contributes one check per distinct URL left after exclusions and
suppressions. Two documents that link to the same URL contribute two checks.
The evaluator registers the whole batch before it starts fetching, so pending
includes URLs waiting for a concurrency slot. Later documents can add work.
The counts cover only documents that have reached this rule.

A cache hit or a shared response completes each waiting check once. Redirects,
method fallback and retries leave the check pending until the final outcome.
A transport failure counts as completed even when strict mode fails the run.
Dropping a batch removes its outstanding checks without crediting them as
completed. The [CLI progress display](cli.md#url-check-progress) reports these
counts separately from findings.

### Comparison with other tools and research

[Azure AzCopy](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azcopy-configure)
distinguishes transient errors during retries from final transfer failures.
We use the same distinction so a retry cannot inflate the completed count.
[Bazel's cache summary](https://docs.bazel.build/versions/3.0.0/remote-execution-caching-debug.html)
separates remote cache hits from executed actions. That split helps diagnose
cache performance. Here a cached answer resolves the same question as a fresh
one, so both advance a single count.

[Harrison and colleagues](https://doi.org/10.1145/1294211.1294231)
studied how a progress bar's movement affects perceived duration. Their
experiment concerned graphical displays. It gives no update interval for CI
logs. We repeat unchanged counts while a request stalls and omit estimates.
One remaining URL can take several timeouts, and later files can add more URLs.

## Execution contract

- The rule requires an async runner and a host-provided retrieval service; it does not
  require the `OpenRouter` decision model, so selecting it alone does not demand
  an `OPENROUTER_API_KEY`.
- With URLs left to check and no retrieval service, the rule records an execution
  failure rather than certifying the links clean.
- A planning run does not fetch. A planning run previews model spend, which this
  rule has none of, so the CLI drops it under `--plan` rather than reaching the
  network; with a planning provider attached it is skipped at dispatch instead.
- The built-in CLI backend sends `HEAD`, falling back to `GET` only when a server
  rejects the method (`405`/`501`), follows a bounded number of redirects, and
  lets the rule enforce its per-attempt timeout. A cancelled run drops in-flight fetches.

## Host composition

`execution::Services` carries the optional model provider and URL retrieval
service through Markdown and comment evaluation. `plugins::Host` accepts an
`Arc<UrlRetrieval>` through `with_url_retrieval`. A new host has no retrieval
service. Constructing or configuring another host never changes an existing
host's backend or memory cache. Passing the same `Arc` deliberately shares the
service and its cache; separate services using the same database path share
persistent observations.

`UrlRetrieval::new` always retains the supplied backend and cache policy. It
performs no I/O; database failures follow the best-effort persistence contract
above. `HttpFetcher::new` returns client-construction errors, which the CLI
propagates as startup failures. No process-global installer remains.

The CLI shares one service across files, watch generations, and calls within
an MCP session. Library examples supply services explicitly. Behavioral coverage
includes independent hosts in [`tests/url_reachability.rs`](../../tests/url_reachability.rs)
and missing services in [`tests/url_reachability_no_fetcher.rs`](../../tests/url_reachability_no_fetcher.rs).
