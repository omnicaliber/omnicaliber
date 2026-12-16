//! Execution contracts only; mock scores do not measure semantic accuracy.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    artifacts::evidence::ArtifactRef,
    artifacts::markdown::Document,
    decisions::{
        OpenRouter, OpenRouterConfig,
        transport::{DecisionResponse, DecisionTransport, TransportFuture},
    },
    references::{Inventory, ReferenceIndex, Scope},
    rules::citation_integrity::{self as citation, CapturedSource, Policy, Status, Verdict},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Mock {
    requests: Mutex<Vec<Value>>,
    values: Mutex<BTreeMap<String, f64>>,
}
impl DecisionTransport for Mock {
    fn post(&self, body: Value) -> TransportFuture<'_> {
        self.requests.lock().unwrap().push(body);
        let values = self.values.lock().unwrap().clone();
        Box::pin(async move {
            let answers: BTreeMap<_, _> = values
                .into_iter()
                .map(|(k, v)| (k, json!({"type":"noul","noul":v})))
                .collect();
            let bytes = serde_json::to_vec(&json!({"answers":answers})).unwrap();
            Ok(DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move { Some(bytes) }),
            })
        })
    }
}
fn target(path: &str) -> ArtifactRef {
    ArtifactRef {
        project: "test".into(),
        path: path.into(),
        revision: "v1".into(),
    }
}
fn source() -> CapturedSource {
    CapturedSource {
        target: target("source.md"),
        text: "The app works online. Offline mode is unsupported.".into(),
        complete: true,
        urls: vec!["https://example.org/source".into()],
        locators: BTreeMap::from([("online".into(), 0..21)]),
        locators_complete: true,
    }
}
fn index() -> ReferenceIndex {
    ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "test".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![target("proposal.md"), target("source.md")],
        symlinks: vec![],
        reference_types: vec![],
    })
    .unwrap()
}
fn policy() -> Policy {
    Policy {
        sharing_policy: "synthetic-test-data".into(),
        ..Policy::default()
    }
}
fn setup() -> (OpenRouter, Arc<Mock>) {
    let mock = Arc::new(Mock::default());
    *mock.values.lock().unwrap() = [
        ("attached", 0.99),
        ("navigation", 0.01),
        ("full", 0.99),
        ("partial", 0.01),
        ("distorted", 0.01),
        ("relevant", 0.99),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    (
        OpenRouter::with_transport(
            OpenRouterConfig {
                max_retries: 0,
                ..OpenRouterConfig::default()
            },
            mock.clone(),
            "test-provider",
        )
        .unwrap(),
        mock,
    )
}

#[tokio::test]
async fn resolutions_and_incomplete_sources_preserve_sibling_findings() {
    let (provider, mock) = setup();
    mock.values
        .lock()
        .unwrap()
        .extend([("full".into(), 0.01), ("distorted".into(), 0.99)]);
    let document = Document::parse(
        "Offline works [a](source.md).\n\nUnknown [b](missing.md).\n\nBad locator [c](source.md#absent).\n\nUncaptured [d](https://example.org/other).\n\nOffline works [e](source.md#online).\n",
    );
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert_eq!(report.lint.findings.len(), 4);
    assert_eq!(report.lint.errors.len(), 1);
    assert_eq!(
        report.evaluations[0].status,
        Status::Verdict(Verdict::Mischaracterized)
    );
    assert!(matches!(report.evaluations[1].status, Status::Missing(_)));
    assert!(matches!(
        report.evaluations[2].status,
        Status::InvalidLocator(_)
    ));
    assert!(matches!(
        report.evaluations[3].status,
        Status::Unavailable(_)
    ));
    assert_eq!(
        report.evaluations[4].selection.as_ref().unwrap().span,
        0..21
    );
    assert_eq!(mock.requests.lock().unwrap().len(), 2);
    assert_eq!(report.lint.findings[0].related.len(), 2);
    assert_eq!(report.lint.findings[3].related.len(), 3);
    let mut incomplete = source();
    incomplete.complete = false;
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[incomplete],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(
        report.evaluations[0].status,
        Status::Unresolved(_)
    ));
    assert_eq!(mock.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_citation_of_a_directory_is_unsupported() {
    let (provider, mock) = setup();
    let index = ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "test".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![target("records/source.md")],
        symlinks: vec![],
        reference_types: vec![],
    })
    .unwrap();
    let report = citation::check(
        &Document::parse("Offline works [a](records/)."),
        &target("proposal.md"),
        &index,
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(
        report.evaluations[0].status,
        Status::Unsupported(_)
    ));
    assert!(report.lint.findings.is_empty());
    assert_eq!(report.lint.errors.len(), 1);
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn semantic_quadrants_abstain_on_uncertainty_and_conflict() {
    let (provider, mock) = setup();
    let document = Document::parse("A claim [source](source.md).");
    for (full, partial, distorted, relevant, expected) in [
        (0.99, 0.01, 0.01, 0.99, Some(Verdict::Supported)),
        (0.01, 0.99, 0.01, 0.99, Some(Verdict::PartiallySupported)),
        (0.01, 0.01, 0.99, 0.99, Some(Verdict::Mischaracterized)),
        (0.01, 0.01, 0.01, 0.01, Some(Verdict::Irrelevant)),
        (0.01, 0.01, 0.01, 0.99, Some(Verdict::InsufficientEvidence)),
        (0.99, 0.01, 0.99, 0.99, None),
        (0.5, 0.01, 0.01, 0.99, None),
    ] {
        mock.values.lock().unwrap().extend([
            ("full".into(), full),
            ("partial".into(), partial),
            ("distorted".into(), distorted),
            ("relevant".into(), relevant),
        ]);
        let report = citation::check(
            &document,
            &target("proposal.md"),
            &index(),
            &[source()],
            &provider,
            &policy(),
        )
        .await;
        if let Some(verdict) = expected {
            assert_eq!(report.evaluations[0].status, Status::Verdict(verdict));
        } else {
            assert!(matches!(
                report.evaluations[0].status,
                Status::Unresolved(_)
            ));
            assert_eq!(report.lint.errors.len(), 1);
        }
    }
}

#[tokio::test]
async fn reference_links_groups_unicode_and_navigation_keep_original_locations() {
    let (provider, mock) = setup();
    let text = "Café supports *online* [a][ref] and [b](https://example.org/source).\n\n[ref]: source.md\n";
    let document = Document::parse(text);
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert_eq!(report.evaluations.len(), 2);
    assert_eq!(&text[report.evaluations[0].citation.clone()], "[a][ref]");
    assert_eq!(report.evaluations[0].passage, report.evaluations[1].passage);
    assert_eq!(mock.requests.lock().unwrap().len(), 2);
    mock.values
        .lock()
        .unwrap()
        .extend([("attached".into(), 0.01), ("navigation".into(), 0.99)]);
    let report = citation::check(
        &Document::parse("See also [a](source.md)."),
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert_eq!(report.evaluations[0].status, Status::NotAssertion);
    assert!(report.lint.findings.is_empty());
    mock.values
        .lock()
        .unwrap()
        .insert("navigation".into(), 0.01);
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(
        report.evaluations[0].status,
        Status::Unresolved(_)
    ));
}

#[tokio::test]
async fn duplicate_captures_invalid_spans_limits_and_cancellation_never_pass() {
    let (provider, mock) = setup();
    let document = Document::parse("A claim [a](source.md#online).");
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source(), source()],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(report.evaluations[0].status, Status::Ambiguous(_)));
    let mut invalid = source();
    invalid.locators.insert("online".into(), 0..999);
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[invalid],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(
        report.evaluations[0].status,
        Status::Unavailable(_)
    ));
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &Policy {
            max_bytes: 5,
            ..policy()
        },
    )
    .await;
    assert!(matches!(
        report.evaluations[0].status,
        Status::Unresolved(_)
    ));
    let cancel = omnicaliber_core::cancellation::Cancellation::default();
    cancel.cancel();
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider.with_cancellation(cancel),
        &policy(),
    )
    .await;
    assert!(matches!(report.evaluations[0].status, Status::Failed(_)));
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn request_identity_changes_with_both_snapshots_and_policy() {
    let (provider, mock) = setup();
    let directory = tempfile::tempdir().unwrap();
    let cache = omnicaliber_core::decision_cache::DecisionCache::open(
        directory.path().join("decisions.db"),
        std::time::Duration::from_secs(60),
        "test",
    )
    .await
    .unwrap();
    let provider = provider.with_cache(cache);

    for (text, source_text, sharing) in [
        ("A [a](source.md).", "One.", "a"),
        ("A [a](source.md).", "One.", "a"),
        ("B [a](source.md).", "One.", "a"),
        ("B [a](source.md).", "Two.", "a"),
        ("B [a](source.md).", "Two.", "b"),
    ] {
        let mut captured = source();
        captured.text = source_text.into();
        citation::check(
            &Document::parse(text),
            &target("proposal.md"),
            &index(),
            &[captured],
            &provider,
            &Policy {
                sharing_policy: sharing.into(),
                ..policy()
            },
        )
        .await;
    }
    let requests = mock.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    for pair in requests.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

#[tokio::test]
async fn unsupported_forms_and_failed_decisions_remain_incomplete() {
    let (provider, mock) = setup();
    let doc = Document::parse(
        "A [reference][missing].\n\nA footnote[^1].\n\n![image](source.md)\n\n<https://example.org/source>\n",
    );
    let report = citation::check(
        &doc,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert!(report.evaluations.len() >= 4);
    assert!(
        report
            .evaluations
            .iter()
            .all(|e| matches!(e.status, Status::Unsupported(_)))
    );
    assert!(mock.requests.lock().unwrap().is_empty());
    let report = citation::check(
        &Document::parse("A footnote[^1].\n\n[^1]: source.md\n\n    Later [missing].\n"),
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    let cited: Vec<_> = report
        .evaluations
        .iter()
        .map(|evaluation| evaluation.destination.as_str())
        .collect();
    assert_eq!(cited, ["^1", "missing"]);
    assert!(
        report
            .evaluations
            .iter()
            .all(|e| matches!(e.status, Status::Unsupported(_)))
    );
    mock.values.lock().unwrap().clear();
    let report = citation::check(
        &Document::parse("A [claim](source.md)."),
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(report.evaluations[0].status, Status::Failed(_)));
    assert_eq!(report.lint.errors.len(), 1);
}

#[tokio::test]
async fn planning_and_exhausted_budget_preserve_accounting() {
    use omnicaliber_core::accounting::{Account, Assumptions, ModelAssumptions};
    for planning in [true, false] {
        let (provider, mock) = setup();
        let assumptions = Assumptions {
            source: "test".into(),
            budget_usd: Some(0.0),
            models: BTreeMap::from([(
                provider.model().into(),
                ModelAssumptions {
                    per_request: 0.01,
                    input_per_million: 0.0,
                    output_per_million: 0.0,
                    bytes_per_token: 4.0,
                    output_tokens: 0.0,
                },
            )]),
        };
        let account = Account::new(assumptions, planning).unwrap();
        let report = citation::check(
            &Document::parse("A [claim](source.md)."),
            &target("proposal.md"),
            &index(),
            &[source()],
            &provider.with_account(account.clone()).unwrap(),
            &policy(),
        )
        .await;
        if planning {
            assert_eq!(report.evaluations[0].status, Status::Planned);
        } else {
            assert!(matches!(report.evaluations[0].status, Status::Failed(_)));
        }
        assert!(mock.requests.lock().unwrap().is_empty());
        assert!(account.report().is_ok());
    }
}

#[tokio::test]
async fn metadata_is_excluded_and_html_citations_are_explicit() {
    let (provider, mock) = setup();
    let document = Document::parse_with_front_matter("---\ntitle: '[metadata]'\n---\nA claim [a](source.md).\n\n<a href=\"source.md\">HTML</a>\n").unwrap();
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source()],
        &provider,
        &policy(),
    )
    .await;
    assert_eq!(report.evaluations.len(), 2);
    assert_eq!(
        report.evaluations[0].status,
        Status::Verdict(Verdict::Supported)
    );
    assert!(matches!(
        report.evaluations[1].status,
        Status::Unsupported(_)
    ));
    assert_eq!(mock.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn url_bindings_cannot_hide_duplicate_capture_identities() {
    let (provider, mock) = setup();
    let mut duplicate = source();
    duplicate.urls.clear();
    duplicate.text = "A conflicting capture.".into();
    let document = Document::parse("A [claim](https://example.org/source).");
    let report = citation::check(
        &document,
        &target("proposal.md"),
        &index(),
        &[source(), duplicate],
        &provider,
        &policy(),
    )
    .await;
    assert!(matches!(report.evaluations[0].status, Status::Ambiguous(_)));
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mdx_captures_are_judged() {
    let (provider, _) = setup();
    let mut capture = source();
    capture.target = target("source.mdx");
    let result = citation::check(
        &Document::parse("The app works [a](https://example.org/source)."),
        &target("proposal.md"),
        &index(),
        &[capture],
        &provider,
        &policy(),
    )
    .await;
    assert_eq!(
        result.evaluations[0].status,
        Status::Verdict(Verdict::Supported)
    );
}
