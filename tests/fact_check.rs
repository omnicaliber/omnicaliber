//! End-to-end omnicaliber/fact-check: extraction, the local egress gate, the salience floor,
//! and both verifier dialects (ungrounded Jev, web-grounded Parallel) against a
//! mock decision server (ADR 0023).
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::artifacts::text::TextSource;
use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    artifacts::markdown::Document,
    cancellation::Cancellation,
    decisions::{Dialect, OpenRouter, OpenRouterConfig},
    execution::RelatedLocation,
    semantic::lint_async,
};
use rules_standard::evaluation::fact_check::inspect_claims;
use rules_standard::evaluation::fact_check::{FactCheckPolicy, Verifier};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

/// A mock decision endpoint that answers each request by inspecting its
/// questions: a `score` question gets the configured salience, every named
/// `noul` gets the value registered for it. A Parallel request (`x-api-key`)
/// also returns a citation. Serves `rounds` connections, asserting the auth header.
fn server(
    expect_auth: &'static str,
    rounds: usize,
    values: Vec<(&'static str, f64)>,
    cite: bool,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    std::thread::spawn(move || {
        for _ in 0..rounds {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = Vec::new();
            let header_end = loop {
                let mut bytes = [0; 4096];
                let count = socket.read(&mut bytes).unwrap();
                assert!(count > 0);
                data.extend_from_slice(&bytes[..count]);
                if let Some(index) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = String::from_utf8_lossy(&data[..header_end]).to_lowercase();
            assert!(headers.contains(expect_auth), "missing auth: {headers}");
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            while data.len() < header_end + length {
                let mut bytes = [0; 4096];
                let count = socket.read(&mut bytes).unwrap();
                assert!(count > 0);
                data.extend_from_slice(&bytes[..count]);
            }
            let request: Value =
                serde_json::from_slice(&data[header_end..header_end + length]).unwrap();
            let grounded = headers.contains("x-api-key");
            let answers: serde_json::Map<String, Value> = request["questions"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(id, question)| {
                    let value = values
                        .iter()
                        .find(|(name, _)| name == id)
                        .map_or(0.0, |(_, value)| *value);
                    let answer = if question["type"] == json!("score") {
                        json!({"type": "score", "score": value})
                    } else {
                        json!({"type": "noul", "noul": value})
                    };
                    (id.clone(), answer)
                })
                .collect();
            let mut body = json!({ "answers": answers });
            if grounded && cite {
                body["citations"] = json!([{
                    "url": "https://example.org/eiffel",
                    "title": "Eiffel Tower",
                    "excerpts": ["The Eiffel Tower is in Paris, France."],
                }]);
            }
            captured.lock().unwrap().push(request);
            let body = body.to_string();
            write!(
                socket,
                "HTTP/1.1 200 Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    (endpoint, requests)
}

fn policy(verifier: Verifier, salience_floor: f64) -> FactCheckPolicy {
    FactCheckPolicy {
        salience_floor,
        verifier,
        ..FactCheckPolicy::default()
    }
}

fn findings(
    outcome: &omnicaliber_core::execution::run_results::RunReport,
) -> Vec<omnicaliber_core::execution::run_results::Diagnostic> {
    assert!(!outcome.planned());
    for artifact in outcome.artifacts() {
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
    }
    outcome
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .cloned()
        .collect()
}

const DOC: &str = "The Eiffel Tower is in Paris.\n";

#[tokio::test]
async fn jev_verifier_reports_a_supported_verdict_without_citations() {
    // Resolver clears the gate (suitable, salient); verifier supports the claim.
    let (url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("supported", 0.96),
            ("contradicted", 0.04),
        ],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].finding_code.as_deref(), Some("supported"));
    assert!(findings[0].related.is_empty(), "jev is ungrounded");
    assert_eq!(findings[0].confidence, Some(0.96));
    assert_eq!(
        requests.lock().unwrap().len(),
        2,
        "one gate call, one verdict call"
    );
}

#[tokio::test]
async fn jev_verifier_ignores_a_web_verifier_that_another_rule_needs() {
    // The run attaches a web verifier for another rule. This rule declares no
    // web search, so its claims must stay with the decision model.
    let (jev_url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("supported", 0.96),
            ("contradicted", 0.04),
        ],
        false,
    );
    let parallel = OpenRouter::with_endpoint_dialect(
        "parallel-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1/unreachable",
        Dialect::ParallelGrounded,
    )
    .unwrap();
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &jev_url)
        .unwrap()
        .with_verifier(parallel);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let findings = findings(
        &lint_async(
            &Document::parse(DOC),
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings[0].finding_code.as_deref(), Some("supported"));
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn internal_claim_is_withheld_and_never_sent() {
    // The gate judges the claim unsuitable: no verdict call is made at all.
    let (url, requests) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.05), ("salience", 0.9)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].finding_code.as_deref(),
        Some("withheld-internal")
    );
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "gate only; nothing sent to verify"
    );
}

#[tokio::test]
async fn selection_uses_only_eligible_neighbors_in_the_same_paragraph() {
    let (url, requests) = server(
        "authorization: bearer test-key",
        5,
        vec![("open_world_suitable", 0.95), ("salience", 0.2)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(
        "# Upgrade **guide**\n\nOld version. New default. Restart required.\n\n<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\n# Hidden heading\n\nSeparate paragraph.",
    );
    let rules = [common::rule(
        "omnicaliber/fact-check",
        json!({"fact_check": {"salience_floor": 0.5, "salience_context": "Integrators rely on defaults."}}),
    )];
    let report = lint_async(
        &document,
        &rules,
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    assert_eq!(findings(&report).len(), 5);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert!(!json!(*requests).to_string().contains("Hidden heading"));
    let state = |text: &str| {
        &requests
            .iter()
            .find(|r| r["state"]["claim"] == text)
            .unwrap()["state"]
    };
    assert_eq!(
        *state("New default."),
        json!({
            "claim":"New default.",
            "heading":"Upgrade guide",
            "salience_context":"Integrators rely on defaults.",
            "previous_sentence":"Old version.",
            "next_sentence":"Restart required."
        })
    );
    assert!(state("Old version.").get("previous_sentence").is_none());
    assert!(state("Restart required.").get("next_sentence").is_none());
    assert!(state("Separate paragraph.").get("heading").is_none());
}

#[tokio::test]
async fn a_suppressed_line_clears_the_entire_setext_heading() {
    let (url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![("open_world_suitable", 0.05), ("salience", 0.2)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(
        "Public.\nPrivate. <!-- omnicaliber-disable-line omnicaliber/fact-check -->\n===\n\nBody.",
    );
    let rules = [common::rule("omnicaliber/fact-check", json!({}))];
    let report = lint_async(
        &document,
        &rules,
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    assert_eq!(findings(&report).len(), 2);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests.iter() {
        assert!(request["state"].get("heading").is_none());
        assert!(!request.to_string().contains("Private."));
    }
}

#[tokio::test]
async fn salience_floor_skips_a_low_salience_claim() {
    let (url, _requests) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.95), ("salience", 0.2)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.5)}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].finding_code.as_deref(),
        Some("skipped-low-salience")
    );
}

#[tokio::test]
async fn parallel_verifier_grounds_the_verdict_with_citations() {
    // Gate runs on the local Jev provider; the verdict runs on the Parallel
    // verifier, which authenticates with x-api-key and returns citations.
    let (jev_url, gate_requests) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.95), ("salience", 0.9)],
        false,
    );
    let (parallel_url, parallel_requests) = server(
        "x-api-key: parallel-key",
        1,
        vec![("supported", 0.97), ("contradicted", 0.03)],
        true,
    );
    let jev = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &jev_url).unwrap();
    let parallel = OpenRouter::with_endpoint_dialect(
        "parallel-key",
        OpenRouterConfig::default(),
        &parallel_url,
        Dialect::ParallelGrounded,
    )
    .unwrap();
    let client = jev.with_verifier(parallel);
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        json!({"fact_check": {"verifier": "parallel", "salience_context": "Company priority"}}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].finding_code.as_deref(), Some("supported"));
    assert!(
        matches!(
            findings[0].related.as_slice(),
            [RelatedLocation::ExternalCitation { url, .. }] if url == "https://example.org/eiffel"
        ),
        "a grounded verdict carries its citation: {:?}",
        findings[0].related
    );
    assert_eq!(
        gate_requests.lock().unwrap()[0]["state"]["salience_context"],
        "Company priority"
    );
    let recorded = parallel_requests.lock().unwrap();
    assert_eq!(recorded[0]["state"], json!({"claim": DOC.trim()}));
    // Parallel rejects unknown fields, so the model and the cache-only
    // dialect tag stay off the wire.
    let fields: Vec<_> = recorded[0].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["questions", "state"]);
}

#[tokio::test]
async fn grounded_verifier_with_no_evidence_is_a_retrieval_failure() {
    // The Parallel verdict returns no citations: evidence could not be
    // established, so this is a retrieval failure, not a verdict.
    let (jev_url, _) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.95), ("salience", 0.9)],
        false,
    );
    let (parallel_url, _) = server("x-api-key: parallel-key", 1, Vec::new(), false);
    let jev = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &jev_url).unwrap();
    let parallel = OpenRouter::with_endpoint_dialect(
        "parallel-key",
        OpenRouterConfig::default(),
        &parallel_url,
        Dialect::ParallelGrounded,
    )
    .unwrap();
    let client = jev.with_verifier(parallel);
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Parallel, 0.0)}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].finding_code.as_deref(),
        Some("retrieval-failure")
    );
}

#[tokio::test]
async fn a_raised_suitability_threshold_tightens_the_gate() {
    // Suitability scores 0.6: it clears the default 0.5 gate but not a 0.9 one,
    // so the claim is withheld and never sent to the verifier.
    let (url, requests) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.6), ("salience", 0.9)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse(DOC);
    let strict = FactCheckPolicy {
        salience_floor: 0.0,
        verifier: Verifier::Jev,
        suitability_threshold: 0.9,
        ..FactCheckPolicy::default()
    };
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": strict}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].finding_code.as_deref(),
        Some("withheld-internal")
    );
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "gate only; a sub-threshold claim is not sent to verify"
    );
}

fn assert_fragmented_evidence(
    document: &dyn omnicaliber_core::artifacts::text::ProseArtifact,
    finding: &omnicaliber_core::execution::run_results::Diagnostic,
    has_citation: bool,
) {
    let source = document.source();
    assert_eq!(&source[finding.primary().span.clone()], "The ");
    let fragments: Vec<_> = finding
        .fragments()
        .iter()
        .skip(1)
        .map(|fragment| &source[fragment.span.clone()])
        .collect();
    assert_eq!(
        format!("The {}", fragments.concat()),
        "The café &amp; tower are in Paris."
    );
    assert!(fragments.contains(&"café"));
    for fragment in finding.fragments() {
        assert_eq!(
            fragment.evidence,
            document.resolve_evidence(fragment.span.clone()).unwrap()
        );
    }
    assert_eq!(
        finding
            .related
            .iter()
            .filter(|item| matches!(item, RelatedLocation::ExternalCitation { .. }))
            .count(),
        usize::from(has_citation)
    );
    if has_citation {
        assert!(finding.related.iter().any(|location| matches!(
            location, RelatedLocation::ExternalCitation { url, title, excerpts }
            if url == "https://example.org/eiffel"
                && title.as_deref() == Some("Eiffel Tower")
                && excerpts == &["The Eiffel Tower is in Paris, France."]
        )));
    }
}

#[tokio::test]
async fn fragmented_claim_evidence_survives_every_outcome() {
    use omnicaliber_core::{
        artifacts::{html, text::ProseArtifact},
        semantic::lint_prose_async,
    };

    let markdown = Document::parse("The **café** &amp; tower are in Paris.");
    let html = html::Document::parse("<p>The <em>café</em> &amp; tower are in Paris.</p>").unwrap();
    for document in [&markdown as &dyn ProseArtifact, &html] {
        for (expected, suitable, salience, supported, contradicted, cite) in [
            ("withheld-internal", 0.05, 0.9, 0.9, 0.1, true),
            ("skipped-low-salience", 0.95, 0.1, 0.9, 0.1, true),
            ("retrieval-failure", 0.95, 0.9, 0.9, 0.1, false),
            ("supported", 0.95, 0.9, 0.9, 0.1, true),
            ("contradicted", 0.95, 0.9, 0.1, 0.9, true),
            ("insufficient-evidence", 0.95, 0.9, 0.1, 0.1, true),
            ("ambiguous", 0.95, 0.9, 0.9, 0.9, true),
        ] {
            let verifies = suitable >= 0.5 && salience >= 0.5;
            let (local_url, local_requests) = server(
                "authorization: bearer test-key",
                1,
                vec![("open_world_suitable", suitable), ("salience", salience)],
                false,
            );
            let (remote_url, remote_requests) = server(
                "x-api-key: parallel-key",
                usize::from(verifies),
                vec![("supported", supported), ("contradicted", contradicted)],
                cite,
            );
            let local =
                OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &local_url)
                    .unwrap();
            let remote = OpenRouter::with_endpoint_dialect(
                "parallel-key",
                OpenRouterConfig::default(),
                &remote_url,
                Dialect::ParallelGrounded,
            )
            .unwrap();
            let client = local.with_verifier(remote);
            let result = findings(
                &lint_prose_async(
                    document,
                    &[common::rule(
                        "omnicaliber/fact-check",
                        serde_json::json!({"fact_check": policy(Verifier::Parallel, 0.5)}),
                    )],
                    Some(&client),
                )
                .await,
            );
            assert_eq!(result.len(), 1);
            let finding = &result[0];
            assert_eq!(finding.finding_code.as_deref(), Some(expected));
            assert_fragmented_evidence(document, finding, verifies && cite);
            let local_requests = local_requests.lock().unwrap();
            let remote_requests = remote_requests.lock().unwrap();
            assert_eq!(local_requests.len(), 1);
            assert_eq!(remote_requests.len(), usize::from(verifies));
            for request in local_requests.iter().chain(remote_requests.iter()) {
                assert!(
                    request
                        .to_string()
                        .contains("The café & tower are in Paris.")
                );
            }
        }
    }
}

#[tokio::test]
async fn suppressed_fragmented_claim_makes_no_provider_requests() {
    use omnicaliber_core::{
        artifacts::{html, text::ProseArtifact},
        semantic::lint_prose_async,
    };
    let markdown = Document::parse(
        "<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\nThe **café** &amp; tower are in Paris.",
    );
    let html = html::Document::parse(
        "<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\n<p>The <em>café</em> &amp; tower are in Paris.</p>",
    ).unwrap();
    let (url, requests) = server("authorization: bearer test-key", 0, vec![], false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    for document in [&markdown as &dyn ProseArtifact, &html] {
        assert!(
            findings(
                &lint_prose_async(
                    document,
                    &[common::rule(
                        "omnicaliber/fact-check",
                        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)})
                    )],
                    Some(&client),
                )
                .await
            )
            .is_empty()
        );
    }
    assert!(requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn failed_verifier_call_retains_fragmented_claim_evidence() {
    let (local_url, requests) = server(
        "authorization: bearer test-key",
        1,
        vec![("open_world_suitable", 0.95), ("salience", 0.9)],
        false,
    );
    let (remote_url, _) = server("x-api-key: parallel-key", 0, vec![], false);
    let local =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &local_url).unwrap();
    let remote = OpenRouter::with_endpoint_dialect(
        "parallel-key",
        OpenRouterConfig {
            max_retries: 0,
            timeout_seconds: 1,
            ..OpenRouterConfig::default()
        },
        &remote_url,
        Dialect::ParallelGrounded,
    )
    .unwrap();
    let client = local.with_verifier(remote);
    let document = Document::parse("The **Eiffel Tower** is in Paris.");
    let outcome = lint_async(
        &document,
        &[common::rule(
            "omnicaliber/fact-check",
            serde_json::json!({"fact_check": policy(Verifier::Parallel, 0.0)}),
        )],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(report.findings().len(), 1);
    let finding = &report.findings()[0];
    assert_eq!(finding.finding_code.as_deref(), Some("retrieval-failure"));
    assert_eq!(finding.primary().span, 0..4);
    assert_eq!(
        finding.related,
        vec![
            RelatedLocation::SameArtifact(6..18),
            RelatedLocation::SameArtifact(20..33),
        ]
    );
    assert!(
        report.findings()[0]
            .fragments()
            .iter()
            .all(|fragment| fragment.evidence
                == document.resolve_evidence(fragment.span.clone()).unwrap())
    );
    assert_eq!(requests.lock().unwrap().len(), 1);
}

fn report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    outcome.into_artifacts().remove(0)
}

#[tokio::test]
async fn inspection_survives_capture_and_report_composition() {
    use omnicaliber_core::claims::{ClaimId, FeatureStatus, VerificationStatus};
    let (url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![("open_world_suitable", 0.05), ("salience", 0.9)],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "The **café** &amp; tower are in Paris.";
    let document = Document::parse(source);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let first = lint_async(
        &document,
        &rules,
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let second = lint_async(
        &Document::parse(source),
        &rules,
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = first.merge(second);
    let analyses: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::claim_analyses)
        .collect();
    assert_eq!(analyses.len(), 2);
    let first = analyses[0];
    let reference = first.reference(ClaimId(0));
    assert!(first.claim(reference).is_some());
    assert!(
        analyses[1].claim(reference).is_none(),
        "identical bytes do not share capture identity"
    );
    assert!(first.matches_source(source));
    assert!(!first.matches_source("Changed source."));
    assert_eq!(first.evaluations[0].features, FeatureStatus::Completed);
    assert_eq!(
        first.evaluations[0].verification,
        VerificationStatus::Withheld
    );
    assert!(first.evaluations[0].evidence.len() > 1);
    assert!(first.evaluations[0].evidence.iter().all(Result::is_ok));
    assert_eq!(
        first.claim(reference).unwrap().text,
        "The café & tower are in Paris."
    );
    assert!(analyses[0].claim(reference).is_some());
    assert_eq!(
        requests.lock().unwrap().len(),
        2,
        "inspection adds no requests"
    );
}

#[tokio::test]
async fn inspection_distinguishes_unrequested_empty_suppressed_and_setup_failure() {
    use omnicaliber_core::claims::ExtractionState;
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let (url, requests) = server("authorization: bearer test-key", 0, vec![], false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let cancel = Cancellation::default();
    let empty = Document::parse("");
    assert!(
        report(lint_async(&empty, &[], Services::new(None), &cancel).await)
            .claim_analyses()
            .is_empty()
    );
    let successful =
        report(lint_async(&empty, &rules, Services::new(Some(&client)), &cancel).await);
    assert_eq!(
        successful.claim_analyses()[0].overlay.state(),
        ExtractionState::Present
    );
    assert_eq!(successful.claim_analyses()[0].overlay.claims().count(), 0);
    let suppressed = Document::parse(
        "<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\nPrivate fact.",
    );
    let excluded =
        report(lint_async(&suppressed, &rules, Services::new(Some(&client)), &cancel).await);
    assert_eq!(excluded.claim_analyses()[0].suppressed_candidates, 1);
    assert_eq!(excluded.claim_analyses()[0].overlay.claims().count(), 0);
    assert!(excluded.findings().is_empty());
    let failed = report(lint_async(&empty, &rules, Services::new(None), &cancel).await);
    assert_eq!(
        failed.claim_analyses()[0].overlay.state(),
        ExtractionState::Failed
    );
    assert_ne!(failed.claim_analyses()[0].errors.len(), 0);
    assert!(requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn inspection_keeps_candidates_when_features_are_planned_or_fail() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        claims::{ExtractionState, FeatureStatus, VerificationStatus},
    };
    let (url, requests) = server("authorization: bearer test-key", 0, vec![], false);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 0,
            timeout_seconds: 1,
            ..OpenRouterConfig::default()
        },
        &url,
    )
    .unwrap();
    let document = Document::parse(DOC);
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let account = Account::new(
        Assumptions::parse(include_str!("../examples/budget.json5")).unwrap(),
        true,
    )
    .unwrap();
    let planning_client = client.clone().with_account(account).unwrap();
    let planned = lint_async(
        &document,
        &rules,
        Services::new(Some(&planning_client)),
        &Cancellation::default(),
    )
    .await;
    assert!(planned.planned());
    let planned = report(planned);
    assert!(planned.findings().is_empty());
    assert_eq!(
        planned.claim_analyses()[0].evaluations[0].features,
        FeatureStatus::Planned
    );
    let failed = report(
        lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    let analysis = &failed.claim_analyses()[0];
    assert_eq!(
        analysis.overlay.state(),
        ExtractionState::Present,
        "candidate extraction succeeded"
    );
    assert_eq!(analysis.overlay.claims().count(), 1);
    assert!(matches!(
        analysis.evaluations[0].features,
        FeatureStatus::Failed(_)
    ));
    assert_eq!(
        analysis.evaluations[0].verification,
        VerificationStatus::NotRequested
    );
    assert!(
        analysis
            .overlay
            .claims()
            .next()
            .unwrap()
            .open_world_suitable
            .is_none()
    );
    assert!(failed.findings().is_empty());
    assert!(!failed.execution_errors().is_empty());
    assert!(requests.lock().unwrap().is_empty());
}

#[test]
fn local_inspection_retains_fragments_and_suppressions_without_judgments() {
    use omnicaliber_core::claims::{ExtractionState, FeatureStatus, VerificationStatus};
    let document = Document::parse(
        "<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\nPrivate fact.\n\nThe **café** is in Paris.",
    );
    let analysis = inspect_claims(&document);
    assert_eq!(analysis.overlay.state(), ExtractionState::Present);
    assert_eq!(analysis.suppressed_candidates, 1);
    assert_eq!(analysis.errors, [""; 0]);
    let claims: Vec<_> = analysis.overlay.claims().collect();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].text, "The café is in Paris.");
    assert_eq!(claims[0].supporting_spans.len(), 2);
    assert!(claims[0].open_world_suitable.is_none());
    assert!(claims[0].salience.is_none());
    assert_eq!(
        analysis.evaluations[0].features,
        FeatureStatus::NotRequested
    );
    assert_eq!(
        analysis.evaluations[0].verification,
        VerificationStatus::NotRequested
    );
    assert!(analysis.evaluations[0].evidence.iter().all(Result::is_ok));
    let empty = inspect_claims(&Document::parse(""));
    assert_eq!(empty.overlay.state(), ExtractionState::Present);
    assert_eq!(empty.overlay.claims().count(), 0);
}

fn claim_texts(analysis: &omnicaliber_core::claims::ClaimAnalysis) -> Vec<&str> {
    analysis
        .overlay
        .claims()
        .map(|claim| claim.text.as_str())
        .collect()
}

#[test]
fn claim_candidates_do_not_span_block_boundaries() {
    let markdown = Document::parse(
        "# A clean document\n\nThe sky is green.\n\n- First item\n- Second item ends.\n\nSoft\nwrapped sentence.\n",
    );
    assert_eq!(
        claim_texts(&inspect_claims(&markdown)),
        [
            "A clean document",
            "The sky is green.",
            "First item",
            "Second item ends.",
            "Soft wrapped sentence."
        ]
    );
    let html = omnicaliber_core::artifacts::html::Document::parse(
        "<h1>Heading</h1><p>Body <em>text</em> here.</p>",
    )
    .unwrap();
    assert_eq!(
        claim_texts(&inspect_claims(&html)),
        ["Heading", "Body text here."]
    );
    let inline = omnicaliber_core::artifacts::html::Document::parse(
        "<p>Run <code>npm</code> to install. The <font>sky</font><br>is <img alt=x> green.</p>",
    )
    .unwrap();
    assert_eq!(
        claim_texts(&inspect_claims(&inline)),
        ["Run  to install.", "The sky is  green."]
    );
}

#[test]
fn punctuation_without_words_is_not_a_claim() {
    // Without table support, inline code leaves a row's pipes as prose.
    let markdown = Document::parse("| `created` | Made. |\n| `deleted` |\n");
    let analysis = inspect_claims(&markdown);
    let claims = claim_texts(&analysis);
    assert_ne!(claims.len(), 0);
    assert!(
        claims
            .iter()
            .all(|claim| claim.contains(char::is_alphanumeric)),
        "{claims:?}"
    );
}

/// Run the rule on one claim with the given mock answers, returning findings
/// and the number of provider requests.
async fn run_one(
    rounds: usize,
    values: Vec<(&'static str, f64)>,
    policy: FactCheckPolicy,
) -> (
    Vec<omnicaliber_core::execution::run_results::Diagnostic>,
    usize,
) {
    let (url, requests) = server("authorization: bearer test-key", rounds, values, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse("The sky is green.\n");
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({ "fact_check": policy }),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    let count = requests.lock().unwrap().len();
    (findings, count)
}

#[tokio::test]
async fn the_prior_never_overrides_the_gate_or_a_weak_prior() {
    let (withheld, requests) = run_one(
        1,
        vec![
            ("open_world_suitable", 0.05),
            ("salience", 0.9),
            ("prior_contradicted", 0.99),
        ],
        FactCheckPolicy::default(),
    )
    .await;
    assert_eq!(
        withheld[0].finding_code.as_deref(),
        Some("withheld-internal")
    );
    assert_eq!(requests, 1);

    let (weak, requests) = run_one(
        2,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("prior_contradicted", 0.8),
            ("supported", 0.9),
        ],
        FactCheckPolicy::default(),
    )
    .await;
    assert_eq!(weak[0].finding_code.as_deref(), Some("supported"));
    assert_eq!(
        requests, 2,
        "a prior below the threshold reaches the verifier"
    );
}

#[tokio::test]
async fn strong_background_prior_reports_contradicted_without_the_verifier() {
    let (url, requests) = server(
        "authorization: bearer test-key",
        1,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("prior_contradicted", 0.97),
        ],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse("The sky is green.\n");
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": policy(Verifier::Jev, 0.0)}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].finding_code.as_deref(),
        Some("prior-contradicted")
    );
    assert_eq!(findings[0].confidence, Some(0.97));
    assert!(findings[0].message.contains("no retrieved evidence"));
    assert_eq!(requests.lock().unwrap().len(), 1, "gate call only");
}

#[tokio::test]
async fn disabled_prior_threshold_always_calls_the_verifier() {
    let (url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("prior_contradicted", 0.97),
            ("contradicted", 0.96),
        ],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = Document::parse("The sky is green.\n");
    let disabled = FactCheckPolicy {
        prior_contradiction_threshold: None,
        ..FactCheckPolicy::default()
    };
    let rules = [common::rule(
        "omnicaliber/fact-check",
        serde_json::json!({"fact_check": disabled}),
    )];
    let findings = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].finding_code.as_deref(), Some("contradicted"));
    assert_eq!(findings[0].confidence, Some(0.96));
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn protected_claim_is_still_sent_for_verification() {
    let (url, requests) = server(
        "authorization: bearer test-key",
        2,
        vec![
            ("open_world_suitable", 0.95),
            ("salience", 0.9),
            ("supported", 0.96),
            ("contradicted", 0.04),
        ],
        false,
    );
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let config: omnicaliber_core::config::Config = serde_json::from_value(json!({"rules":{
        "omnicaliber/fact-check":{"allow_inline_suppression":false,"options":{"fact_check":policy(Verifier::Jev,0.0)}}
    }})).unwrap();
    let rules = config.select(common::registry(), &[]).unwrap();
    let source =
        format!("<!-- omnicaliber-disable-next-line omnicaliber/fact-check: fixture -->\n{DOC}");
    let document = Document::parse(&source);
    let found = findings(
        &lint_async(
            &document,
            &rules,
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(found[0].rule_id, "omnicaliber/forbidden-suppression");
    assert_eq!(found[1].finding_code.as_deref(), Some("supported"));
}
