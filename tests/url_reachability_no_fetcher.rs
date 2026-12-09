//! Missing retrieval services leave URL checks incomplete.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::Document;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::Services;
use omnicaliber_core::execution::lint_document;
use rules_standard::evaluation::url_reachability::UrlReachabilityPolicy;

#[test]
fn missing_service_is_incomplete_not_clean() {
    let document = Document::parse("A dead [link](https://example.com/404).");
    let outcome = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(lint_document(
            &document,
            &[common::rule(
                "omnicaliber/url-reachability",
                serde_json::json!({"url_reachability": UrlReachabilityPolicy::default()}),
            )],
            Services::new(None),
            None,
            &Cancellation::default(),
        ));
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    // No fetcher: no finding (we cannot assert the link is broken), and an error
    // so the run reads incomplete rather than falsely clean.
    assert!(report.findings().is_empty());
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        report.execution_errors()[0]
            .to_string()
            .contains("retrieval service")
    );
}
#[tokio::test]
async fn ignored_urls_need_no_fetcher() {
    let document = Document::parse(
        "[private](https://github.com/owner/private/issues/1) [query](https://github.com/owner/private?tab=readme) [fragment](https://github.com/owner/private#readme)",
    );
    let outcome = lint_document(
        &document,
        &[common::rule(
            "omnicaliber/url-reachability",
            serde_json::json!({"url_reachability": UrlReachabilityPolicy {
                ignore_patterns: vec![r"^https://github\.com/owner/private(?:[/?#]|$)".into()],
                ..UrlReachabilityPolicy::default()
            }}),
        )],
        Services::new(None),
        None,
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.execution_errors().is_empty());
    assert!(report.findings().is_empty());
}
