//! URL reachability against isolated stub backends, without real network access.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::execution::Services;
use rules_standard::evaluation::url_reachability::UrlReachabilityPolicy;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use omnicaliber_core::artifacts::markdown::Document;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::lint_document;
use omnicaliber_core::url_fetch::{self, FetchOutcome, UrlFetcher};

/// Decodes the outcome from the URL: a trailing `/<number>` becomes that status, `/boom` a transport error,
/// anything else a reachable `200`.
static CACHED_RUN_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

static IGNORED_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct StubFetcher;
impl UrlFetcher for StubFetcher {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _cancel: &'a Cancellation,
    ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
        Box::pin(async move {
            if url.contains("/ignored-private/") {
                IGNORED_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            if url.contains("/cached-runs/") {
                CACHED_RUN_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            let last = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            if last == "boom" {
                FetchOutcome::Transport("stub transport failure".to_owned())
            } else if let Ok(code) = last.parse::<u16>() {
                FetchOutcome::Status(code)
            } else {
                FetchOutcome::Status(200)
            }
        })
    }
}

fn run(
    source: &str,
    policy: UrlReachabilityPolicy,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    let retrieval =
        url_fetch::UrlRetrieval::new(Arc::new(StubFetcher), url_fetch::CacheStorage::Memory);
    run_with(source, policy, &retrieval)
}

fn run_with(
    source: &str,
    policy: UrlReachabilityPolicy,
    retrieval: &url_fetch::UrlRetrieval,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    let document = Document::parse(source);
    let options = serde_json::to_value(policy).unwrap();
    let outcome = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(lint_document(
            &document,
            &[common::rule(
                "omnicaliber/url-reachability",
                serde_json::json!({"url_reachability": options}),
            )],
            Services {
                provider: None,
                urls: Some(retrieval),
                issues: None,
                project: None,
            },
            &Cancellation::default(),
        ));
    assert!(!outcome.planned());
    outcome.into_artifacts().remove(0)
}

fn messages(findings: &[omnicaliber_core::execution::run_results::Diagnostic]) -> Vec<&str> {
    findings
        .iter()
        .map(|finding| finding.message.as_str())
        .collect()
}

#[test]
fn a_footnote_that_is_only_a_url_is_checked() {
    let source =
        "Text[^1] and[^2].\n\n[^1]: https://example.com/404\n[^2]: See https://example.com/404\n";
    let report = run(source, UrlReachabilityPolicy::default());
    let [finding] = report.findings() else {
        panic!("{:?}", report.findings());
    };
    let start = source.find("https").unwrap();
    assert_eq!(finding.primary().span, start..start + 23);
}

#[test]
fn flags_404_and_410_by_default() {
    let report = run(
        "Dead [one](https://example.com/404) and gone [two](https://example.com/410).",
        UrlReachabilityPolicy::default(),
    );
    assert_eq!(report.findings().len(), 2);
    assert!(
        report
            .findings()
            .iter()
            .all(|f| f.rule_id == "omnicaliber/url-reachability")
    );
    assert!(
        messages(report.findings())
            .iter()
            .all(|m| m.contains("unreachable"))
    );
    assert!(report.execution_errors().is_empty());
}

#[test]
fn tolerates_bot_wall_statuses_by_default() {
    // 403 (forbidden) and 429 (rate limited) are walls the free backend cannot
    // tell from a genuine block, so the default policy leaves them clean.
    let report = run(
        "Walled [a](https://example.com/403) and throttled [b](https://example.com/429).",
        UrlReachabilityPolicy::default(),
    );
    assert!(report.findings().is_empty());
    assert!(report.execution_errors().is_empty());
}

#[test]
fn transport_failures_are_skipped_by_default_and_errors_when_strict() {
    let retrieval =
        url_fetch::UrlRetrieval::new(Arc::new(StubFetcher), url_fetch::CacheStorage::Memory);
    let run = |source: &str, policy| run_with(source, policy, &retrieval);
    let source = "Unresolvable [x](https://example.com/strict-policy/boom).";
    let report = run(source, UrlReachabilityPolicy::default());
    assert!(report.findings().is_empty());
    assert!(report.execution_errors().is_empty());
    let strict = run(
        source,
        UrlReachabilityPolicy {
            strict: true,
            ..UrlReachabilityPolicy::default()
        },
    );
    assert!(strict.findings().is_empty());
    assert_eq!(strict.execution_errors().len(), 1);
    assert!(
        strict.execution_errors()[0]
            .to_string()
            .contains("cached URL observation")
    );
    let tolerant = run(source, UrlReachabilityPolicy::default());
    assert!(tolerant.findings().is_empty());
    assert!(tolerant.execution_errors().is_empty());
}

#[test]
fn configurable_failed_status_codes_widen_the_set() {
    let report = run(
        "Forbidden [x](https://example.com/403).",
        UrlReachabilityPolicy {
            failed_status_codes: vec![403],
            ..UrlReachabilityPolicy::default()
        },
    );
    assert_eq!(report.findings().len(), 1);
    assert!(report.findings()[0].message.contains("403"));
}

#[test]
fn a_directive_suppresses_a_reachability_finding() {
    let report = run(
        "<!-- omnicaliber-disable-next-line omnicaliber/url-reachability -->\n[x](https://example.com/404)",
        UrlReachabilityPolicy::default(),
    );
    assert!(report.findings().is_empty());
    assert!(report.execution_errors().is_empty());
}

#[test]
fn a_distinct_url_is_fetched_once_but_anchors_every_occurrence() {
    let report = run(
        "First [a](https://example.com/404) then again [b](https://example.com/404).",
        UrlReachabilityPolicy::default(),
    );
    // Two occurrences of the same dead URL: one finding each, both anchored.
    assert_eq!(report.findings().len(), 2);
    assert_ne!(
        report.findings()[0].primary().span,
        report.findings()[1].primary().span
    );
}

#[test]
fn non_http_schemes_are_out_of_scope() {
    let report = run(
        "Mail [me](mailto:a@example.com) or FTP [f](ftp://example.com/404).",
        UrlReachabilityPolicy::default(),
    );
    assert!(report.findings().is_empty());
    assert!(report.execution_errors().is_empty());
}

#[test]
fn non_ascii_destinations_do_not_panic() {
    // `aaaaaaé` puts a multibyte codepoint across byte 7, where plain `[..7]`
    // byte indexing would panic during extraction. The relative link is not http
    // (skipped); the https link with a non-ASCII path is fetched and flagged.
    let report = run(
        "Local [a](aaaaaaé) and remote [b](https://example.com/café/404)",
        UrlReachabilityPolicy::default(),
    );
    assert_eq!(report.findings().len(), 1);
    assert!(report.execution_errors().is_empty());
}

#[test]
fn cached_responses_follow_the_current_status_policy() {
    let retrieval =
        url_fetch::UrlRetrieval::new(Arc::new(StubFetcher), url_fetch::CacheStorage::Memory);
    let run = |source: &str, policy| run_with(source, policy, &retrieval);
    let source = "[x](https://example.com/policy-change/403)";
    assert!(
        run(source, UrlReachabilityPolicy::default())
            .findings()
            .is_empty()
    );
    let report = run(
        source,
        UrlReachabilityPolicy {
            failed_status_codes: vec![403],
            ..UrlReachabilityPolicy::default()
        },
    );
    assert_eq!(report.findings().len(), 1);
}

#[test]
fn ttl_defaults_validation_and_description_agree() {
    let policy: UrlReachabilityPolicy = serde_json::from_str("{}").unwrap();
    assert_eq!(policy.cache_ttl_seconds, 300);
    for ttl in [0, 1, 300, 31_536_000] {
        let policy: UrlReachabilityPolicy = serde_json::from_value(serde_json::json!({
            "cache_ttl_seconds": ttl,
        }))
        .unwrap();
        assert!(policy.validate().is_ok());
        let parameters = (common::rule(
            "omnicaliber/url-reachability",
            serde_json::json!({"url_reachability": policy}),
        ))
        .options()
        .clone();
        assert_eq!(
            parameters["url_reachability"]["cache_ttl_seconds"],
            serde_json::json!(ttl)
        );
    }
    let policy = UrlReachabilityPolicy {
        cache_ttl_seconds: 31_536_001,
        ..UrlReachabilityPolicy::default()
    };
    assert!(policy.validate().is_err());
    for value in [serde_json::json!(-1), serde_json::json!(1.5)] {
        assert!(
            serde_json::from_value::<UrlReachabilityPolicy>(
                serde_json::json!({"cache_ttl_seconds": value})
            )
            .is_err()
        );
    }
}

#[test]
fn dropping_a_batch_removes_only_its_outstanding_checks() {
    let retrieval =
        url_fetch::UrlRetrieval::new(Arc::new(StubFetcher), url_fetch::CacheStorage::Memory);
    let progress = retrieval.progress();
    let mut first = retrieval.begin_batch(20);
    let mut second = retrieval.begin_batch(1);
    assert_eq!(progress.borrow().pending, 21);
    first.complete_one();
    drop(first);
    assert_eq!(progress.borrow().pending, 1);
    assert_eq!(progress.borrow().completed, 1);
    second.complete_one();
    assert_eq!(progress.borrow().pending, 0);
    assert_eq!(progress.borrow().completed, 2);
}

#[test]
fn repeated_runs_reuse_successes_and_failures() {
    let retrieval =
        url_fetch::UrlRetrieval::new(Arc::new(StubFetcher), url_fetch::CacheStorage::Memory);
    let run = |source: &str, policy| run_with(source, policy, &retrieval);
    let source = "[ok](https://example.com/cached-runs/200) [dead](https://example.com/cached-runs/404) [error](https://example.com/cached-runs/boom)";
    let progress = retrieval.progress();
    for cached in [false, true] {
        let report = run(
            source,
            UrlReachabilityPolicy {
                strict: true,
                ..UrlReachabilityPolicy::default()
            },
        );
        let counts = *progress.borrow();
        assert_eq!(counts.pending, 0);
        assert_eq!(counts.completed, if cached { 6 } else { 3 });
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.execution_errors().len(), 1);
        assert_eq!(
            report.execution_errors()[0]
                .to_string()
                .contains("cached URL observation"),
            cached
        );
        assert_eq!(
            report.findings()[0]
                .message
                .contains("cached URL observation"),
            cached
        );
    }
    assert_eq!(
        CACHED_RUN_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        4
    );
    run(
        source,
        UrlReachabilityPolicy {
            cache_ttl_seconds: 0,
            ..UrlReachabilityPolicy::default()
        },
    );
    assert_eq!(
        CACHED_RUN_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        8
    );
}

#[test]
fn ignored_urls_are_never_fetched_and_public_urls_still_fail() {
    let report = run(
        "[private](https://github.com/owner/ignored-private/404) [error](https://github.com/owner/ignored-private/boom) [public](https://github.com/owner/ignored-private-other/404)",
        UrlReachabilityPolicy {
            ignore_patterns: vec![r"^https://github\.com/owner/ignored-private(?:/|$)".into()],
            ..UrlReachabilityPolicy::default()
        },
    );
    assert_eq!(IGNORED_CALLS.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    assert!(
        report.findings()[0]
            .message
            .contains("ignored-private-other/404")
    );
}

#[test]
fn invalid_ignore_patterns_are_rejected_and_description_includes_patterns() {
    let invalid = UrlReachabilityPolicy {
        ignore_patterns: vec!["[".into()],
        ..UrlReachabilityPolicy::default()
    };
    assert!(invalid.validate().is_err());
    assert!(
        common::opt_in_registry()
            .configure(
                "omnicaliber/url-reachability",
                serde_json::json!({"url_reachability": invalid})
            )
            .is_err()
    );
    let policy = UrlReachabilityPolicy {
        ignore_patterns: vec!["private".into()],
        ..UrlReachabilityPolicy::default()
    };
    assert_eq!(
        (common::rule(
            "omnicaliber/url-reachability",
            serde_json::json!({"url_reachability": policy})
        ))
        .options()["url_reachability"]["ignore_patterns"],
        serde_json::json!(["private"])
    );
}

#[test]
fn retry_defaults_and_description_agree() {
    let policy: UrlReachabilityPolicy = serde_json::from_str("{}").unwrap();
    assert_eq!(policy.retry_count, 1);
    for retry_count in [0, 1, 10] {
        let policy: UrlReachabilityPolicy = serde_json::from_value(serde_json::json!({
            "retry_count": retry_count,
        }))
        .unwrap();
        assert!(policy.validate().is_ok());
        let parameters = (common::rule(
            "omnicaliber/url-reachability",
            serde_json::json!({"url_reachability": policy}),
        ))
        .options()
        .clone();
        assert_eq!(
            parameters["url_reachability"]["retry_count"],
            serde_json::json!(retry_count)
        );
    }
}

#[test]
fn strict_and_timeout_defaults_and_description_agree() {
    let policy: UrlReachabilityPolicy = serde_json::from_str("{}").unwrap();
    assert!(!policy.strict);
    assert_eq!(policy.timeout_seconds, 10);
    for (strict, timeout_seconds) in [(false, 1), (true, 10), (true, 3600)] {
        let policy: UrlReachabilityPolicy = serde_json::from_value(serde_json::json!({
            "strict": strict, "timeout_seconds": timeout_seconds,
        }))
        .unwrap();
        assert!(policy.validate().is_ok());
        let parameters = (common::rule(
            "omnicaliber/url-reachability",
            serde_json::json!({"url_reachability": policy}),
        ))
        .options()
        .clone();
        assert_eq!(
            parameters["url_reachability"]["strict"],
            serde_json::json!(strict)
        );
        assert_eq!(
            parameters["url_reachability"]["timeout_seconds"],
            serde_json::json!(timeout_seconds)
        );
    }
}

#[tokio::test]
async fn hosts_isolate_backends_and_cache_policies() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingFetcher {
        status: u16,
        calls: AtomicUsize,
    }
    impl UrlFetcher for CountingFetcher {
        fn fetch<'a>(
            &'a self,
            _: &'a str,
            _: &'a Cancellation,
        ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                FetchOutcome::Status(self.status)
            })
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let policy = directory.path().join("policy.json");
    let document = directory.path().join("links.md");
    std::fs::write(&policy, r#"{"rules":{"omnicaliber/url-reachability":{}}}"#).unwrap();
    std::fs::write(&document, "[link](https://example.invalid/shared)").unwrap();
    let broken = Arc::new(CountingFetcher {
        status: 404,
        calls: AtomicUsize::new(0),
    });
    let healthy = Arc::new(CountingFetcher {
        status: 200,
        calls: AtomicUsize::new(0),
    });
    let cached = common::Checker::load(common::opt_in_registry(), &policy)
        .unwrap()
        .with_url_retrieval(url_fetch::UrlRetrieval::new(
            broken.clone(),
            url_fetch::CacheStorage::Memory,
        ));
    let uncached = common::Checker::load(common::opt_in_registry(), &policy)
        .unwrap()
        .with_url_retrieval(url_fetch::UrlRetrieval::new(
            healthy.clone(),
            url_fetch::CacheStorage::Disabled,
        ));
    let absent = common::Checker::load(common::opt_in_registry(), &policy).unwrap();
    let paths = [document];
    let cancel = Cancellation::default();
    for reused in [false, true] {
        let (a, b, missing) = tokio::join!(
            cached.run(&paths, &[], false, &cancel),
            uncached.run(&paths, &[], false, &cancel),
            absent.run(&paths, &[], false, &cancel),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        let missing = missing.unwrap();
        assert!(a.artifacts()[0].execution_errors().is_empty());
        assert_eq!(a.artifacts()[0].findings().len(), 1);
        assert_eq!(
            a.artifacts()[0].findings()[0]
                .message
                .contains("cached URL observation"),
            reused
        );
        assert!(b.artifacts()[0].execution_errors().is_empty());
        assert!(b.artifacts()[0].findings().is_empty());
        assert_eq!(missing.artifacts()[0].execution_errors().len(), 1);
        assert!(missing.artifacts()[0].findings().is_empty());
    }
    assert_eq!(broken.calls.load(Ordering::SeqCst), 1);
    assert_eq!(healthy.calls.load(Ordering::SeqCst), 2);
    // A second memory cache must not inherit the first service's observation.
    let fresh = common::Checker::load(common::opt_in_registry(), &policy)
        .unwrap()
        .with_url_retrieval(url_fetch::UrlRetrieval::new(
            broken.clone(),
            url_fetch::CacheStorage::Memory,
        ));
    let report = fresh.run(&paths, &[], false, &cancel).await.unwrap();
    assert!(
        !report.artifacts()[0].findings()[0]
            .message
            .contains("cached URL observation")
    );
    assert_eq!(broken.calls.load(Ordering::SeqCst), 2);
}
