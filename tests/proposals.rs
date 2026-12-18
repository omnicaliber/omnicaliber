//! Model proposal safety, validation, cache, and shared-budget behavior.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use omnicaliber_core::{
    accounting::{Account, Assumptions, ModelAssumptions, RequestContext},
    artifacts::markdown::Document,
    cancellation::Cancellation,
    decisions::DecisionOutcome,
    execution::fix::{FixSafety, Tier, apply_pass},
    execution::run_results::Diagnostic as Finding,
    proposals::{ProposalCache, ProposalClient, ProposalConfig, ProposalRequest, Validation},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    time::Duration,
};

const SOURCE: &str = "Café opens at eight—not nine.\n\nAnother sentence—unchanged.";
const REPLACEMENT: &str = "Café opens at eight (not nine).";

fn account(budget: f64, planning: bool) -> Account {
    Account::new(
        Assumptions {
            source: "test pricing".into(),
            budget_usd: Some(budget),
            models: BTreeMap::from([(
                "test-model".into(),
                ModelAssumptions {
                    per_request: 0.01,
                    input_per_million: 0.0,
                    output_per_million: 0.0,
                    bytes_per_token: 1.0,
                    output_tokens: 1024.0,
                },
            )]),
        },
        planning,
    )
    .unwrap()
}
fn check(source: &str) -> Result<Vec<Finding>, String> {
    common::lint(
        &Document::parse(source),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .map_err(|failures| failures.join("; "))
}
fn request(finding: &Finding) -> ProposalRequest<'_> {
    ProposalRequest {
        source: SOURCE,
        editable: 0..SOURCE.find("\n\n").unwrap(),
        finding,
        style: "Preserve facts and negation. Use parentheses for this aside.",
        rule_config: json!({"omnicaliber/no-em-dash": {"revision": 1}}),
        validation_scope: vec!["omnicaliber/no-em-dash".into()],
    }
}
fn response(replacement: &str) -> Value {
    json!({"model": "reported-test-model", "usage": {"cost": 0.005},
        "choices": [{"finish_reason": "stop", "message": {"content": json!({"replacement": replacement}).to_string()}}]})
}
fn server(
    body: Value,
) -> (
    String,
    tokio::sync::oneshot::Receiver<Value>,
    std::thread::JoinHandle<()>,
) {
    server_with_gate(body, None)
}

fn server_with_gate(
    body: Value,
    gate: Option<std::sync::mpsc::Receiver<()>>,
) -> (
    String,
    tokio::sync::oneshot::Receiver<Value>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    let (send, receive) = tokio::sync::oneshot::channel();
    let thread = std::thread::spawn(move || {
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
            if let Some(index) = data.windows(4).position(|b| b == b"\r\n\r\n") {
                break index + 4;
            }
        };
        let headers = String::from_utf8_lossy(&data[..header_end]).to_lowercase();
        assert!(headers.contains("authorization: bearer test-key"));
        let length: usize = headers
            .lines()
            .find_map(|l| l.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        while data.len() < header_end + length {
            let mut bytes = [0; 4096];
            let count = socket.read(&mut bytes).unwrap();
            assert!(count > 0);
            data.extend_from_slice(&bytes[..count]);
        }
        send.send(serde_json::from_slice(&data[header_end..header_end + length]).unwrap())
            .unwrap();
        if let Some(gate) = gate {
            gate.recv().unwrap();
        }
        let body = body.to_string();
        let _ = write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    (url, receive, thread)
}
async fn client(endpoint: &str, account: Account, path: &std::path::Path) -> ProposalClient {
    ProposalClient::new(
        "test-key",
        ProposalConfig {
            model: "test-model".into(),
            endpoint: endpoint.into(),
            max_tokens: 1024,
            timeout_seconds: 5,
        },
        account,
        ProposalCache::open(path, "test", Duration::from_secs(3600))
            .await
            .unwrap(),
    )
    .unwrap()
}
fn evaluated<T>(outcome: DecisionOutcome<T>) -> T {
    match outcome {
        DecisionOutcome::Evaluated(value) => value,
        DecisionOutcome::Planned => panic!("expected evaluated"),
    }
}

#[tokio::test]
async fn validates_shifted_findings_and_persists_display_only_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proposals.sqlite3");
    let account = account(0.1, false);
    let (url, received, thread) = server(response(REPLACEMENT));
    let client = client(&url, account.clone(), &path).await;
    let findings = check(SOURCE).unwrap();
    let req = request(&findings[0]);
    let context = RequestContext::new("demo.md", "omnicaliber/no-em-dash");
    let cancel = Cancellation::default();
    let proposal = evaluated(
        client
            .propose(&context, &req, &cancel, check)
            .await
            .unwrap(),
    );
    assert!(matches!(proposal.validation, Validation::Passed));
    assert!(!proposal.cached);
    assert_eq!(proposal.fix.safety, FixSafety::Display);
    assert_eq!(proposal.reported_model, "reported-test-model");
    assert_eq!(
        apply_pass(SOURCE, std::slice::from_ref(&proposal.fix), Tier::Unsafe).output,
        SOURCE
    );
    assert!(proposal.preview("changed source").is_err());
    assert_eq!(
        proposal.preview(SOURCE).unwrap(),
        SOURCE.replacen(&SOURCE[req.editable.clone()], REPLACEMENT, 1)
    );
    let wire = received.await.unwrap();
    assert_eq!(wire["model"], "test-model");
    assert_eq!(wire["max_tokens"], 1024);
    assert_eq!(wire["response_format"]["type"], "json_schema");
    thread.join().unwrap();
    drop(client);
    let reopened = self::client(&url, account.clone(), &path).await;
    let cached = evaluated(
        reopened
            .propose(&context, &req, &cancel, check)
            .await
            .unwrap(),
    );
    assert!(cached.cached);
    assert!(matches!(cached.validation, Validation::Passed));
    let report = account.report().unwrap();
    assert_eq!(report.entries.len(), 1);
    assert_eq!(report.cached_decisions, 1);
    assert_eq!(report.cache_savings.estimated_savings_usd, Some(0.005));
    assert_eq!(report.cache_savings.hit_rate_percent, Some(50.0));
    assert_eq!(report.cache_savings.savings_percent, Some(50.0));
    assert!((report.reported_usd - 0.005).abs() < f64::EPSILON);
    let changed = ProposalRequest {
        style: "Use commas",
        ..req
    };
    assert!(
        reopened
            .propose(&context, &changed, &cancel, check)
            .await
            .is_err()
    );
    assert_eq!(account.report().unwrap().entries.len(), 2);
}

#[tokio::test]
async fn refuses_budget_without_network_and_plans_without_reusing_answers() {
    let dir = tempfile::tempdir().unwrap();
    let findings = check(SOURCE).unwrap();
    let req = request(&findings[0]);
    let context = RequestContext::new("demo.md", "omnicaliber/no-em-dash");
    for planning in [false, true] {
        let account = account(0.0, planning);
        let client = client(
            "http://127.0.0.1:1",
            account.clone(),
            &dir.path().join("cache"),
        )
        .await;
        let result = client
            .propose(&context, &req, &Cancellation::default(), check)
            .await;
        if planning {
            assert!(matches!(result.unwrap(), DecisionOutcome::Planned));
            assert_eq!(account.report().unwrap().entries.len(), 1);
        } else {
            assert!(result.unwrap_err().to_string().contains("budget exhausted"));
            assert_eq!(account.report().unwrap().budget_skipped, 1);
            assert!(account.report().unwrap().entries.is_empty());
        }
    }
}

#[tokio::test]
async fn malformed_and_declined_responses_retain_paid_accounting() {
    for body in [
        json!({"model": "test", "usage": {"cost": 0.002}}),
        response(""),
        response(&SOURCE[..SOURCE.find("\n\n").unwrap()]),
        json!({"model": "test", "choices": [{"finish_reason": "length", "message": {"content": "{}"}}]}),
        json!({"model": "test", "choices": [{"finish_reason": "stop", "message": {"content": "{\"replacement\":null}"}}]}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (url, _receive, thread) = server(body);
        let account = account(0.1, false);
        let client = client(&url, account.clone(), &dir.path().join("cache")).await;
        let findings = check(SOURCE).unwrap();
        assert!(
            client
                .propose(
                    &RequestContext::new("demo", "omnicaliber/no-em-dash"),
                    &request(&findings[0]),
                    &Cancellation::default(),
                    check
                )
                .await
                .is_err()
        );
        thread.join().unwrap();
        let report = account.report().unwrap();
        assert_eq!(report.entries.len(), 1);
        assert!(report.accounted_usd > 0.0);
        assert_eq!(findings.len(), 2);
    }
}

#[tokio::test]
async fn surviving_findings_and_validator_failures_never_pass() {
    for (replacement, fail_validation) in [
        ("Café opens at eight—still nine.", false),
        (REPLACEMENT, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (url, _receive, thread) = server(response(replacement));
        let client = client(&url, account(0.1, false), &dir.path().join("cache")).await;
        let findings = check(SOURCE).unwrap();
        let proposal = evaluated(
            client
                .propose(
                    &RequestContext::new("demo", "omnicaliber/no-em-dash"),
                    &request(&findings[0]),
                    &Cancellation::default(),
                    |source| {
                        if fail_validation && source != SOURCE {
                            Err("validator failed".into())
                        } else {
                            check(source)
                        }
                    },
                )
                .await
                .unwrap(),
        );
        thread.join().unwrap();
        if fail_validation {
            assert!(matches!(proposal.validation, Validation::Incomplete(_)));
        } else {
            assert!(matches!(proposal.validation, Validation::Rejected(_)));
        }
    }
}

#[tokio::test]
async fn cancellation_before_dispatch_spends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.1, false);
    let client = client(
        "http://127.0.0.1:1",
        account.clone(),
        &dir.path().join("cache"),
    )
    .await;
    let findings = check(SOURCE).unwrap();
    let cancel = Cancellation::default();
    cancel.cancel();
    assert!(
        client
            .propose(
                &RequestContext::new("demo", "omnicaliber/no-em-dash"),
                &request(&findings[0]),
                &cancel,
                check
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(account.report().unwrap().entries.is_empty());
}

#[tokio::test]
async fn refuses_missing_context_and_unpriced_models_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.1, false);
    let cache = ProposalCache::open(dir.path().join("cache"), "test", Duration::from_secs(3600))
        .await
        .unwrap();
    for (model, max_tokens) in [("unpriced", 1024), ("test-model", 2048)] {
        assert!(
            ProposalClient::new(
                "test-key",
                ProposalConfig {
                    model: model.into(),
                    endpoint: "http://127.0.0.1:1".into(),
                    max_tokens,
                    timeout_seconds: 5,
                },
                account.clone(),
                cache.clone()
            )
            .is_err()
        );
    }
    let client = client(
        "http://127.0.0.1:1",
        account.clone(),
        &dir.path().join("cache"),
    )
    .await;
    let findings = check(SOURCE).unwrap();
    let mut req = request(&findings[0]);
    req.style = "";
    assert!(
        client
            .propose(
                &RequestContext::new("demo", "omnicaliber/no-em-dash"),
                &req,
                &Cancellation::default(),
                check
            )
            .await
            .is_err()
    );
    assert!(account.report().unwrap().entries.is_empty());
}

#[tokio::test]
async fn cancelling_in_flight_retains_reservation_and_cancels_queued_work() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.1, false);
    let (release, gate) = std::sync::mpsc::channel();
    let (url, received, thread) = server_with_gate(response(REPLACEMENT), Some(gate));
    let client = client(&url, account.clone(), &dir.path().join("cache")).await;
    let findings = check(SOURCE).unwrap();
    let req = request(&findings[0]);
    let cancel = Cancellation::default();
    let context = RequestContext::new("demo", "omnicaliber/no-em-dash");
    let queued_context = RequestContext::new("demo", "omnicaliber/no-em-dash");
    let (first, second, ()) = tokio::join!(
        client.propose(&context, &req, &cancel, check),
        client.propose(&queued_context, &req, &cancel, check),
        async {
            received.await.unwrap();
            cancel.cancel();
        }
    );
    assert!(first.unwrap_err().to_string().contains("cancelled"));
    assert!(second.unwrap_err().to_string().contains("cancelled"));
    release.send(()).unwrap();
    thread.join().unwrap();
    let report = account.report().unwrap();
    assert_eq!(report.entries.len(), 1);
    assert!(report.entries[0].reported_usd.is_none());
    assert!((report.accounted_usd - 0.01).abs() < f64::EPSILON);
    assert_eq!(report.cached_decisions, 0);
}

#[tokio::test]
async fn independent_clients_share_the_run_budget() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.01, false);
    let (url, _received, thread) = server(response(REPLACEMENT));
    let first = client(&url, account.clone(), &dir.path().join("one")).await;
    let second = client(
        "http://127.0.0.1:1",
        account.clone(),
        &dir.path().join("two"),
    )
    .await;
    let findings = check(SOURCE).unwrap();
    let req = request(&findings[0]);
    let context = RequestContext::new("demo", "omnicaliber/no-em-dash");
    let cancel = Cancellation::default();
    assert!(first.propose(&context, &req, &cancel, check).await.is_ok());
    thread.join().unwrap();
    assert!(
        second
            .propose(&context, &req, &cancel, check)
            .await
            .unwrap_err()
            .to_string()
            .contains("budget exhausted")
    );
    assert_eq!(account.report().unwrap().entries.len(), 1);
    assert_eq!(account.report().unwrap().budget_skipped, 1);
}

#[tokio::test]
async fn cache_hits_are_revalidated_and_new_distant_findings_reject() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.1, false);
    let (url, _received, thread) = server(response(REPLACEMENT));
    let client = client(&url, account.clone(), &dir.path().join("cache")).await;
    let findings = check(SOURCE).unwrap();
    let req = request(&findings[0]);
    let context = RequestContext::new("demo", "omnicaliber/no-em-dash");
    let cancel = Cancellation::default();
    assert!(client.propose(&context, &req, &cancel, check).await.is_ok());
    thread.join().unwrap();
    let proposal = evaluated(
        client
            .propose(&context, &req, &cancel, |source| {
                let mut result = check(source)?;
                if source != SOURCE {
                    let mut extra = result[0].clone();
                    extra.fragments_mut()[0].span = source.len() - 1..source.len();
                    result.push(extra);
                }
                Ok(result)
            })
            .await
            .unwrap(),
    );
    assert!(proposal.cached);
    assert!(matches!(proposal.validation, Validation::Rejected(_)));
    assert_eq!(account.report().unwrap().entries.len(), 1);
}

#[tokio::test]
async fn relational_evidence_fails_admission_without_a_paid_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let account = account(0.1, false);
    let client = client(
        "http://127.0.0.1:1",
        account.clone(),
        &dir.path().join("cache"),
    )
    .await;
    let findings = check(SOURCE).unwrap();
    let error = client
        .propose(
            &RequestContext::new("demo", "omnicaliber/no-em-dash"),
            &request(&findings[0]),
            &Cancellation::default(),
            |source| {
                let mut findings = check(source)?;
                findings[0].related.push(
                    omnicaliber_core::execution::RelatedLocation::SameArtifact(0..4),
                );
                Ok(findings)
            },
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("relational or aggregate"));
    assert!(account.report().unwrap().entries.is_empty());
}
