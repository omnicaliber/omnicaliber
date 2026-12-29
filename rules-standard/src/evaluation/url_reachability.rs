//! Check that URLs in Markdown link destinations are reachable (ADR 0028).
//!
//! Two stages. **Extraction** is artifact-specific: read the Markdown link,
//! autolink, and image destinations and keep the ones with an `http`/`https`
//! scheme a backend can fetch. **Checking** is shared and backend-agnostic:
//! fetch each distinct URL once through the host-provided
//! [`UrlFetcher`](omnicaliber_core::url_fetch::UrlFetcher), map the
//! status through the policy, and anchor one finding per occurrence. A future
//! image-OCR extractor feeds the same checking path, so reachability is reused
//! across artifact types rather than reimplemented per type.
//!
//! A configured status (default `404` and `410`) is a definite failure. Any other
//! status is reachable and clean, including the bot-wall codes the free HTTP
//! backend cannot distinguish from a genuine block. A transport error establishes
//! no status. Strict mode records it as an execution failure; the default policy
//! skips inconclusive URLs without failing the run.
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::ops::Range;

#[cfg(not(target_arch = "wasm32"))]
use futures_util::{StreamExt, stream};
use serde::Deserialize;

use omnicaliber_core::artifacts::markdown::Document;
#[cfg(not(target_arch = "wasm32"))]
use omnicaliber_core::artifacts::markdown::NodeKind;
use omnicaliber_core::cancellation::Cancellation;
#[cfg(not(target_arch = "wasm32"))]
use omnicaliber_core::execution::Finding;
use omnicaliber_core::finding_management::suppressions::Suppressions;
use omnicaliber_core::rules::CheckResult;
#[cfg(not(target_arch = "wasm32"))]
use omnicaliber_core::url_fetch::FetchOutcome;

#[cfg(not(target_arch = "wasm32"))]
const ID: &str = "omnicaliber/url-reachability";

/// Reachability status policy and cache freshness.
#[derive(Clone, Debug, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UrlReachabilityPolicy {
    /// Status codes that count as a failure. Default `[404, 410]`. Any other
    /// status (including the `401`, `403`, `405`, `429`, `503`, and `999` a bot
    /// wall returns) is treated as reachable, since the free HTTP backend cannot
    /// tell a wall from a genuine block (ADR 0028). Widen the set for stricter
    /// checking; an empty set reports nothing.
    pub failed_status_codes: Vec<u16>,
    /// Maximum cached observation age in seconds. Default 300; zero bypasses caching.
    #[schemars(range(min = 0, max = 31_536_000))]
    pub cache_ttl_seconds: u64,
    /// Additional attempts after transport failures. Default 1; zero disables retries.
    #[schemars(range(min = 0, max = 10))]
    pub retry_count: u32,
    /// Maximum duration of each retrieval attempt in seconds. Default 10.
    #[schemars(range(min = 1, max = 3600))]
    pub timeout_seconds: u64,
    /// Report transport failures as execution failures. Default false.
    pub strict: bool,
    /// Regular expressions matching URLs to skip before retrieval. Default empty.
    pub ignore_patterns: Vec<String>,
}

impl Default for UrlReachabilityPolicy {
    fn default() -> Self {
        Self {
            failed_status_codes: vec![404, 410],
            cache_ttl_seconds: 300,
            retry_count: 1,
            timeout_seconds: 10,
            strict: false,
            ignore_patterns: Vec::new(),
        }
    }
}

impl UrlReachabilityPolicy {
    /// Validate the policy even when its rule is disabled.
    ///
    /// # Errors
    /// Rejects invalid HTTP status codes, TTLs, retry counts, timeouts, or ignore-pattern regular expressions.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.compile().map(|_| ())
    }

    /// Validate and compile immutable URL exclusion patterns before evaluation.
    ///
    /// # Errors
    /// Rejects invalid retrieval settings or regular expressions.
    pub fn compile(&self) -> Result<regex::RegexSet, &'static str> {
        if self
            .failed_status_codes
            .iter()
            .any(|&code| !(100..=599).contains(&code))
        {
            return Err("failed_status_codes must be valid HTTP status codes in 100..=599");
        }
        if self.cache_ttl_seconds > 31_536_000 {
            return Err("cache_ttl_seconds must be in 0..=31536000");
        }
        if self.retry_count > 10 {
            return Err("retry_count must be in 0..=10");
        }
        if !(1..=3600).contains(&self.timeout_seconds) {
            return Err("timeout_seconds must be in 1..=3600");
        }
        regex::RegexSet::new(&self.ignore_patterns)
            .map_err(|_| "ignore_patterns must contain valid regular expressions")
    }
}

/// Fetch each distinct extracted URL once and report the ones whose status the
/// policy marks as a failure. Successful findings survive failures on other URLs.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn lint(
    document: &Document<'_>,
    policy: &UrlReachabilityPolicy,
    ignored: &regex::RegexSet,
    services: omnicaliber_core::execution::Services<'_>,
    cancel: &Cancellation,
    suppressions: &Suppressions,
) -> CheckResult {
    let mut report = CheckResult::default();

    // Group occurrences by URL so each distinct URL is fetched once; the finding
    // still anchors to every occurrence span.
    let mut by_url: BTreeMap<String, Vec<Range<usize>>> = BTreeMap::new();
    for (url, span) in extract(document) {
        if !ignored.is_match(&url) && !suppressions.suppressed(document, ID, span.start) {
            by_url.entry(url).or_default().push(span);
        }
    }

    if by_url.is_empty() {
        return report;
    }
    let Some(retrieval) = services.urls else {
        report.errors.push(
            format!("{ID} requires a URL retrieval service; no reachability check ran").into(),
        );
        return report;
    };

    let mut batch = retrieval.begin_batch(by_url.len());
    let mut pending = stream::iter(by_url.into_iter().map(|(url, spans)| async move {
        let outcome = retrieval
            .fetch_cached(
                &url,
                std::time::Duration::from_secs(policy.cache_ttl_seconds),
                policy.retry_count,
                std::time::Duration::from_secs(policy.timeout_seconds),
                cancel,
            )
            .await;
        (url, spans, outcome)
    }))
    .buffer_unordered(16);

    while let Some((url, spans, outcome)) = pending.next().await {
        if !cancel.cancelled() {
            batch.complete_one();
        }
        let cached = outcome.cached;
        match outcome.outcome {
            FetchOutcome::Status(code) if policy.failed_status_codes.contains(&code) => {
                for span in spans {
                    report.findings.push(finding(&url, code, span, cached));
                }
            }
            // No status established: incomplete, not a verdict about the link.
            FetchOutcome::Transport(reason) if policy.strict || cancel.cancelled() => {
                let source = if cached {
                    " (cached URL observation)"
                } else {
                    ""
                };
                report
                    .errors
                    .push(format!("{ID}: {url}: {reason}{source}").into());
            }
            FetchOutcome::Status(_) | FetchOutcome::Transport(_) => {}
        }
    }
    omnicaliber_core::execution::order_findings(&mut report.findings);
    report
}

/// Markdown link, autolink, and image destinations with an `http`/`https` scheme,
/// each paired with its occurrence span. Other schemes (`mailto`, `ftp`) are out
/// of scope; a backend cannot resolve them to a reachability answer. A footnote
/// that holds only a URL counts as a link to it.
#[cfg(not(target_arch = "wasm32"))]
fn extract(document: &Document<'_>) -> Vec<(String, Range<usize>)> {
    let mut result = Vec::new();
    for (id, node) in document.nodes().iter().enumerate() {
        if let NodeKind::Link(link) | NodeKind::Image(link) = node.kind() {
            let destination = link.destination.as_ref();
            if is_http_url(destination) {
                result.push((destination.to_owned(), node.span()));
            }
        }
        result.extend(footnote_url(document, id));
    }
    result
}

/// The URL that is the whole text of the footnote definition `id`, if any.
#[cfg(not(target_arch = "wasm32"))]
fn footnote_url(document: &Document<'_>, id: usize) -> Option<(String, Range<usize>)> {
    let paragraph = id + 1;
    if !matches!(document.node(id)?.kind(), NodeKind::FootnoteDefinition(_))
        || !matches!(document.node(paragraph)?.kind(), NodeKind::Paragraph)
        || document.children(id).count() != 1
    {
        return None;
    }
    let mut url = String::new();
    let mut span: Option<Range<usize>> = None;
    for node in document.children(paragraph) {
        let NodeKind::Text(text) = node.kind() else {
            return None;
        };
        url.push_str(text);
        let start = span.map_or(node.span().start, |span| span.start);
        span = Some(start..node.span().end);
    }
    (is_http_url(&url) && !url.contains(char::is_whitespace))
        .then_some(url)
        .zip(span)
}

#[cfg(not(target_arch = "wasm32"))]
fn is_http_url(destination: &str) -> bool {
    // `get` returns `None` when the index is not a char boundary, so this stays
    // panic-free on a destination whose bytes 7/8 fall mid-codepoint (an accented
    // relative path, say); plain `[..8]` indexing would panic there.
    let destination = destination.trim_start();
    destination
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
        || destination
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
}

#[cfg(not(target_arch = "wasm32"))]
fn finding(url: &str, code: u16, span: Range<usize>, cached: bool) -> Finding {
    let source = if cached {
        " (cached URL observation)"
    } else {
        ""
    };
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
        finding_code: None,
        reference_type: None,
        structured: None,
        message: format!("URL is unreachable: {url} returned HTTP {code}{source}."),
        span,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
    }
}

#[allow(clippy::unused_async)] // Keep the native and browser adapter signatures identical.
#[cfg(target_arch = "wasm32")]
pub(crate) async fn lint(
    _document: &Document<'_>,
    _policy: &UrlReachabilityPolicy,
    _ignored: &regex::RegexSet,
    _services: omnicaliber_core::execution::Services<'_>,
    _cancel: &Cancellation,
    _suppressions: &Suppressions,
) -> CheckResult {
    CheckResult {
        target_selections: Vec::new(),
        claim_analyses: Vec::new(),
        unread: Vec::new(),
        findings: Vec::new(),
        errors: vec!["omnicaliber/url-reachability is unavailable in the browser".into()],
    }
}
