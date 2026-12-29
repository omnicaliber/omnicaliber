//! Review execution behavior with scripted models; these tests do not measure accuracy.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    accounting::{Account, Assumptions, ModelAssumptions},
    cache_diagnostics::Diagnostics,
    cancellation::Cancellation,
    decision_cache::DecisionCache,
    decisions::{
        OpenRouter, OpenRouterConfig,
        transport::{DecisionResponse, DecisionTransport, TransportFuture},
    },
    document_review::{Policy, review},
    generation,
    retrieval::{Corpus, Source},
    rule_id::RuleId,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

fn source(text: &str) -> Source {
    Source {
        path: "spec.md".into(),
        text: text.into(),
        markdown: true,
        authority: "approved".into(),
        scope: "current".into(),
    }
}
fn account(budget: f64, planning: bool) -> Account {
    Account::new(
        Assumptions {
            source: "test".into(),
            budget_usd: Some(budget),
            models: BTreeMap::from([(
                "test".into(),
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
fn generator(endpoint: &str, account: &Account) -> generation::Client {
    generation::Client::new(
        "key",
        generation::Config {
            model: "test".into(),
            endpoint: endpoint.into(),
            max_tokens: 1024,
            timeout_seconds: 5,
        },
        account.clone(),
    )
    .unwrap()
}
struct Decisions {
    scores: Mutex<Vec<BTreeMap<String, f64>>>,
    calls: Mutex<Vec<Value>>,
    selection_calls: Mutex<Vec<Value>>,
}
impl DecisionTransport for Decisions {
    fn post(&self, body: Value) -> TransportFuture<'_> {
        Box::pin(async move {
            let selecting = body["questions"].get("document_suitable").is_some();
            let scores = if selecting {
                self.selection_calls.lock().unwrap().push(body.clone());
                let mut scripted = self.scores.lock().unwrap();
                if scripted
                    .first()
                    .is_some_and(|scores| scores.contains_key("document_suitable"))
                {
                    scripted.remove(0)
                } else {
                    selection_scores(0.99, 0.8)
                }
            } else {
                self.calls.lock().unwrap().push(body.clone());
                self.scores.lock().unwrap().remove(0)
            };
            let answers: BTreeMap<_, _> = if body["questions"]["relation"]["type"] == "choice" {
                BTreeMap::from([(
                    "relation".into(),
                    json!({"type": "choice", "probabilities": scores}),
                )])
            } else {
                scores
                    .into_iter()
                    .map(|(id, score)| {
                        let answer = if body["questions"][&id]["type"] == "score" {
                            json!({"type": "score", "score": score})
                        } else {
                            json!({"type": "noul", "noul": score})
                        };
                        (id, answer)
                    })
                    .collect()
            };
            let bytes = serde_json::to_vec(&json!({"answers": answers})).unwrap();
            Ok(DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move { Some(bytes) }),
            })
        })
    }
}
fn decisions(
    scores: Vec<BTreeMap<String, f64>>,
    account: &Account,
) -> (OpenRouter, Arc<Decisions>) {
    let mock = Arc::new(Decisions {
        scores: Mutex::new(scores),
        calls: Mutex::new(Vec::new()),
        selection_calls: Mutex::new(Vec::new()),
    });
    (
        OpenRouter::with_transport(
            OpenRouterConfig {
                model: "test".into(),
                max_retries: 0,
                ..OpenRouterConfig::default()
            },
            mock.clone(),
            "test",
        )
        .unwrap()
        .with_account(account.clone())
        .unwrap(),
        mock,
    )
}
fn coherent(score: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([("coherent".into(), score)])
}
fn judgment(category: &str) -> BTreeMap<String, f64> {
    ["supported", "insufficient", "irrelevant", "contradiction"]
        .into_iter()
        .map(|option| (option.into(), if option == category { 0.99 } else { 0.01 }))
        .collect()
}
fn uncertain_judgment() -> BTreeMap<String, f64> {
    ["supported", "insufficient", "irrelevant", "contradiction"]
        .into_iter()
        .map(|option| (option.into(), 0.25))
        .collect()
}

fn server(actions: Vec<Value>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let thread = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for action in actions {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "missing generation request"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut data = Vec::new();
            let end = loop {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).unwrap();
                assert!(n > 0);
                data.extend_from_slice(&buf[..n]);
                if let Some(i) = data.windows(4).position(|b| b == b"\r\n\r\n") {
                    break i + 4;
                }
            };
            let headers = String::from_utf8_lossy(&data[..end]).to_lowercase();
            let len: usize = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            while data.len() < end + len {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).unwrap();
                assert!(n > 0);
                data.extend_from_slice(&buf[..n]);
            }
            requests.push(serde_json::from_slice(&data[end..end + len]).unwrap());
            let response = json!({"model": "test-revision", "usage": {"cost":0.007}, "choices": [{"finish_reason": "stop", "message": {"content": action.to_string()}}]}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        }
        requests
    });
    (url, thread)
}

#[tokio::test]
async fn uncached_generation_repeats_identical_requests() {
    let (url, thread) = server(vec![json!({"attempt": 1}), json!({"attempt": 2})]);
    let account = account(1.0, false);
    let client = generator(&url, &account).without_cache();
    for attempt in 1..=2 {
        let outcome = client
            .generate(
                &omnicaliber_core::accounting::RequestContext::new("offer.md", "review"),
                "Select evidence",
                json!({}),
                json!({"type":"object"}),
                &Cancellation::default(),
            )
            .await
            .unwrap();
        let omnicaliber_core::decisions::DecisionOutcome::Evaluated(reply) = outcome else {
            panic!("expected a generation response");
        };
        assert_eq!(reply.value["attempt"], attempt);
    }
    assert_eq!(thread.join().unwrap().len(), 2);
    assert_eq!(account.report().unwrap().cached_decisions, 0);
}

#[tokio::test]
async fn local_ranking_prefers_identifiers_and_keeps_ties_in_source_order() {
    let account = account(1.0, false);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, _) = decisions(vec![coherent(0.99), judgment("supported")], &account);
    let target = source("The `--rule` option selects checks.");
    let corpus = Corpus::new(vec![source(
        "# Other\nThis option selects checks.\n# --rule\nThis option selects checks.\n# --rule\nThis option selects checks.\n# --rule\nThis option selects checks.",
    )]).unwrap();
    let report = review(
        &target,
        &corpus,
        &Policy {
            whole_corpus: false,
            ..Policy::default()
        },
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let result = &report.evaluations[0];
    assert_eq!(result.status, "supported");
    assert_eq!(result.trace.len(), 2);
    assert_eq!(result.trace[0]["passage"], 1);
    assert_eq!(result.trace[1]["passage"], 2);
    assert_eq!(result.evidence[0].omitted.len(), 2);
    assert!(!result.complete_corpus);
    assert!(
        account
            .report()
            .unwrap()
            .entries
            .iter()
            .all(|entry| entry.context.rule_id != "document-review/discovery")
    );
}

#[tokio::test]
async fn local_ranking_uses_phrase_order_and_scoped_headings_only_for_matches() {
    for (scope, first, expected) in [
        ("Current", "Backups daily.", 1),
        ("Current: Review policy", "Daily backups.", 0),
    ] {
        let mut reference = source(&format!(
            "# Review policy ##\n{first}\n# Storage policy\nDaily backups."
        ));
        reference.scope = scope.into();
        let account = account(1.0, false);
        let (decisions, _) = decisions(vec![coherent(0.99), judgment("supported")], &account);
        let report = review(
            &source("Daily backups.\n\nExports."),
            &Corpus::new(vec![reference]).unwrap(),
            &Policy {
                whole_corpus: false,
                ..Policy::default()
            },
            &generator("http://127.0.0.1:1", &account),
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.evaluations[0].trace.len(), 1);
        assert_eq!(report.evaluations[0].trace[0]["passage"], expected);
        assert_eq!(report.evaluations[1].status, "no_evidence");
        assert_eq!(report.evaluations[1].trace[0]["matching_sections"], 0);
    }
}

#[tokio::test]
async fn plain_text_hashes_do_not_boost_a_section() {
    let mut plain = source("# Review policy\nDaily backups.");
    plain.markdown = false;
    plain.scope = "Review policy".into();
    let mut other = plain.clone();
    other.path = "other.txt".into();
    other.text = "Review policy\nDaily backups.".into();
    let account = account(1.0, false);
    let (decisions, _) = decisions(vec![coherent(0.99), judgment("supported")], &account);
    let report = review(
        &source("Review policy requires daily backups."),
        &Corpus::new(vec![plain, other]).unwrap(),
        &Policy {
            whole_corpus: false,
            ..Policy::default()
        },
        &generator("http://127.0.0.1:1", &account),
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.evaluations[0].evidence.len(), 2);
}

#[tokio::test]
async fn conflict_insufficient_missing_and_failure_do_not_erase_independent_findings() {
    let account = account(1.0, false);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, _) = decisions(
        vec![
            coherent(0.99),
            judgment("contradiction"),
            coherent(0.01),
            coherent(0.99),
            judgment("insufficient"),
            BTreeMap::new(),
            coherent(0.99),
            uncertain_judgment(),
        ],
        &account,
    );
    let target = source(
        "Contradicted claim.\n\nConflicting sources.\n\nPartial claim.\n\nProvider failure.\n\nMissing support.",
    );
    let corpus = Corpus::new(vec![source("Approved context.")]).unwrap();
    let report = review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.exit_status(), 2);
    assert_eq!(
        report
            .evaluations
            .iter()
            .map(|e| e.status.as_str())
            .collect::<Vec<_>>(),
        [
            "contradiction",
            "coherence_failure",
            "insufficient",
            "failed",
            "unresolved"
        ]
    );
}

#[tokio::test]
async fn section_reads_keep_exceptions_and_omit_large_unrelated_sections() {
    let corpus = Corpus::new(vec![source(&format!(
        "# Terms\nFor current plans.\n## Exports\nEnabled.\n### Exceptions\nExcept private tenants.\n## Other\n{}",
        "Unrelated. ".repeat(8000)
    ))])
    .unwrap();
    let account = account(1.0, false);
    let (model, _) = decisions(vec![coherent(0.99), judgment("insufficient")], &account);
    let report = review(
        &source("Exports are enabled for everyone."),
        &corpus,
        &Policy::default(),
        &generator("http://127.0.0.1:1", &account),
        &model,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let result = &report.evaluations[0];
    assert_eq!(result.status, "insufficient", "{:?}", result.reason);
    assert_eq!(result.trace[0]["passage"], 1);
    assert!(!result.complete_corpus);
    assert_eq!(result.evidence[0].omitted.len(), 1);
    assert!(
        result.evidence[0].passages[2]
            .text
            .contains("Except private tenants")
    );
}

#[tokio::test]
async fn local_misses_and_oversized_evidence_never_reach_judgment() {
    for (reference, status, exit) in [
        ("Unrelated.".to_owned(), "no_evidence", 0),
        ("Exports. ".repeat(1000), "failed", 2),
    ] {
        let account = account(1.0, false);
        let (decisions, calls) = decisions(vec![], &account);
        let report = review(
            &source("Exports are enabled."),
            &Corpus::new(vec![source(&reference)]).unwrap(),
            &Policy {
                whole_corpus: false,
                context_bytes: 1024,
                ..Policy::default()
            },
            &generator("http://127.0.0.1:1", &account),
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.exit_status(), exit);
        assert_eq!(report.evaluations[0].status, status);
        assert!(report.evaluations[0].evidence.is_empty());
        assert!(calls.calls.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn planning_cancellation_budget_and_selection_remain_visible() {
    for (budget, planning, cancelled, expected) in [
        (1.0, true, false, "planned"),
        (0.0, false, false, "failed"),
        (1.0, false, true, "failed"),
    ] {
        let account = account(budget, planning);
        let (decisions, calls) = decisions(vec![], &account);
        let cancel = Cancellation::default();
        if cancelled {
            cancel.cancel();
        }
        let report = review(
            &source("Selected claim.\n\nOmitted claim."),
            &Corpus::new(vec![source("Reference.")]).unwrap(),
            &Policy {
                whole_corpus: false,
                max_claims: 1,
                ..Policy::default()
            },
            &generator("http://127.0.0.1:1", &account),
            &decisions,
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(report.evaluations[0].status, expected);
        assert_eq!(report.omitted, 1);
        assert!(calls.calls.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn edited_sources_rebuild_local_evidence() {
    let url = "http://127.0.0.1:1";
    let account = account(1.0, false);
    let generator = generator(url, &account);
    let (decisions, _) = decisions(
        vec![
            coherent(0.99),
            judgment("supported"),
            coherent(0.99),
            judgment("contradiction"),
        ],
        &account,
    );
    let target = source("Exports are enabled.");
    let policy = Policy {
        whole_corpus: false,
        ..Policy::default()
    };
    let mut statuses = Vec::new();
    for text in ["Exports are enabled.", "Exports are disabled."] {
        let corpus = Corpus::new(vec![source(text)]).unwrap();
        let report = review(
            &target,
            &corpus,
            &policy,
            &generator,
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.evaluations[0].evidence[0].passages[0].text, text);
        statuses.push(report.evaluations[0].status.clone());
    }
    assert_eq!(statuses, ["supported", "contradiction"]);
}

#[tokio::test]
async fn plain_text_is_not_markdown_and_empty_selection_is_an_error() {
    let account = account(1.0, true);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, _) = decisions(vec![], &account);
    let target = Source {
        markdown: false,
        ..source("    Literal code is reviewed.")
    };
    let corpus = Corpus::new(vec![source("Approved context.")]).unwrap();
    let report = review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.evaluations.len(), 1);
    assert_eq!(report.evaluations[0].claim, "Literal code is reviewed.");
    let report = review(
        &target,
        &corpus,
        &Policy {
            claim_contains: vec!["absent".into()],
            ..Policy::default()
        },
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.evaluations.is_empty());
    assert_eq!(report.omitted, 1);
    assert_ne!(report.errors.len(), 0);
}

#[tokio::test]
async fn paragraph_selection_retains_inline_identifiers_and_qualifications() {
    let account = account(1.0, true);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, _) = decisions(vec![], &account);
    let target = source(
        "# Heading without punctuation\n\n```sh\nexample command\n```\n\nThe default rule is `omnicaliber/no-em-dash`. Except when configuration replaces it.\n\nUnrelated paragraph.",
    );
    let corpus = Corpus::new(vec![source("Approved context.")]).unwrap();
    let policy = Policy {
        claim_contains: vec!["default rule".into()],
        ..Policy::default()
    };
    let report = review(
        &target,
        &corpus,
        &policy,
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.candidates, 3);
    assert_eq!(report.omitted, 2);
    assert!(
        report.evaluations[0]
            .target_context
            .contains("Except when configuration replaces it.")
    );
    assert_eq!(
        report.evaluations[0].claim,
        "The default rule is `omnicaliber/no-em-dash`."
    );
    assert_eq!(
        &target.text[report.evaluations[0].spans[0].clone()],
        report.evaluations[0].claim
    );
}

#[tokio::test]
async fn local_retrieval_keeps_the_target_out_of_coherence() {
    let account = account(1.0, false);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, calls) = decisions(vec![coherent(0.99), judgment("supported")], &account);
    let target = source("Approved claim.");
    let corpus = Corpus::new(vec![source("Approved context.")]).unwrap();
    let policy = Policy {
        whole_corpus: false,
        ..Policy::default()
    };
    let first = review(
        &target,
        &corpus,
        &policy,
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(first.evaluations[0].status, "supported");
    let requests = calls.calls.lock().unwrap();
    assert!(requests[0]["state"].get("claim").is_none());
    assert!(requests[0]["state"].get("target_only_context").is_none());
    assert_eq!(requests[1]["state"]["claim"], "Approved claim.");
    let ledger = account.report().unwrap();
    assert_eq!(
        ledger
            .entries
            .iter()
            .find(|entry| entry.context.rule_id == "document-review/coherence")
            .unwrap()
            .context
            .sources["approved-0"]
            .path,
        "spec.md"
    );
}

#[tokio::test]
async fn separate_accounts_and_web_grounding_are_rejected_before_dispatch() {
    let account = account(1.0, false);
    let generator = generator("http://127.0.0.1:1", &account);
    let corpus = Corpus::new(vec![source("Approved context.")]).unwrap();
    for grounded in [false, true] {
        let other = Account::new(account.report().unwrap().assumptions, false).unwrap();
        let decisions = OpenRouter::with_endpoint_dialect(
            "key",
            OpenRouterConfig {
                model: "test".into(),
                ..OpenRouterConfig::default()
            },
            "http://127.0.0.1:1",
            if grounded {
                omnicaliber_core::decisions::Dialect::ParallelGrounded
            } else {
                omnicaliber_core::decisions::Dialect::Jev
            },
        )
        .unwrap()
        .with_account(if grounded { account.clone() } else { other })
        .unwrap();
        let error = review(
            &source("A claim."),
            &corpus,
            &Policy::default(),
            &generator,
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap_err();
        assert!(error.contains(if grounded {
            "without web grounding"
        } else {
            "share one account"
        }));
        assert!(account.report().unwrap().entries.is_empty());
    }
}

fn conflict_proposal(quotes: &[(usize, usize, &str)]) -> Value {
    json!({"explanation": "The references give different retention periods for the same accounts.",
        "fragments": quotes.iter().map(|(document, passage, quote)|
            json!({"document": document, "passage": passage, "quote": quote})).collect::<Vec<_>>()})
}

#[tokio::test]
async fn coherence_warning_locates_unicode_fragments_within_one_reference() {
    let reference = source(
        "# Café\n\nLogs are kept for 30 days. Logs are kept for 90 days instead.\n\nExcept private tenants, which keep logs for 7 days.",
    );
    let corpus = Corpus::new(vec![reference.clone()]).unwrap();
    let (url, thread) = server(vec![conflict_proposal(&[
        (0, 0, "Logs are kept for 30 days."),
        (0, 0, "Logs are kept for 90 days instead."),
    ])]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, calls) = decisions(
        vec![
            coherent(0.79),
            BTreeMap::from([("reference_conflict".into(), 0.96)]),
        ],
        &account,
    );
    let target = source("This target sentence must stay out of coherence localization.");
    let report = review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let evaluation = &report.evaluations[0];
    assert_eq!(evaluation.status, "coherence_failure");
    assert_eq!(evaluation.scores["coherent"].to_bits(), 0.79_f64.to_bits());
    let warning = evaluation.coherence_warning.as_ref().unwrap();
    assert_eq!(warning.code, "reference-coherence");
    assert_eq!(warning.severity, omnicaliber_core::Severity::Warning);
    assert!(warning.confirmed);
    assert!(warning.error.is_none());
    assert_eq!(warning.fragments.len(), 2);
    for fragment in &warning.fragments {
        assert_eq!(fragment.path, reference.path);
        assert_eq!(fragment.digest, corpus.documents()[0].digest);
        assert_eq!(&reference.text[fragment.span.clone()], fragment.quote);
    }
    let generation_requests = thread.join().unwrap();
    assert!(!generation_requests[0].to_string().contains(&target.text));
    let decision_requests = calls.calls.lock().unwrap();
    for request in decision_requests.iter() {
        assert!(!request["state"].to_string().contains(&target.text));
    }
    assert!(
        decision_requests[1]["state"]
            .to_string()
            .contains("Except private tenants")
    );
}

fn assert_localization_attempts(diagnostics: &Diagnostics, mode: &str, count: usize) {
    let report = diagnostics.report();
    let events = report["events"].as_array().unwrap();
    let request = events
        .iter()
        .find(|e| e["step"] == "document-review/coherence-localization")
        .unwrap();
    assert_eq!(request["cache"], mode);
    assert_eq!(
        events
            .iter()
            .filter(|e| e["kind"] == "attempt" && e["id"] == request["id"])
            .count(),
        count
    );
}

#[tokio::test]
async fn localization_survives_restart_and_an_unrelated_watch_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("decisions.db");
    let open = || DecisionCache::open(path.clone(), Duration::from_secs(60), "review");
    let corpus = Corpus::new(vec![source("First. Second.")]).unwrap();
    let (url, thread) = server(vec![conflict_proposal(&[
        (0, 0, "First."),
        (0, 0, "Second."),
    ])]);
    let mut original = None;
    let mut watch = None;
    for (cycle, text) in ["A claim.", "A claim.", "A revised claim."]
        .into_iter()
        .enumerate()
    {
        let account = account(1.0, false);
        let scores = if cycle == 0 {
            vec![
                coherent(0.1),
                BTreeMap::from([("reference_conflict".into(), 0.95)]),
            ]
        } else {
            vec![]
        };
        let (model, _) = decisions(scores, &account);
        // Watch rebuilds both clients and retains the open cache across cycles.
        let cache = if let Some(cache) = watch.take() {
            cache
        } else {
            open().await.unwrap()
        };
        if cycle == 1 {
            watch = Some(cache.clone());
        }
        let diagnostics = Diagnostics::new([1; 32], "spec.md");
        let report = review(
            &source(text),
            &corpus,
            &Policy::default(),
            &generator(&url, &account),
            &model
                .with_cache(cache)
                .with_cache_diagnostics(diagnostics.clone()),
            &Cancellation::default(),
        )
        .await
        .unwrap();
        let warning = report.evaluations[0].coherence_warning.as_ref().unwrap();
        assert!(warning.confirmed, "{warning:?}");
        assert_localization_attempts(&diagnostics, "enabled", usize::from(cycle == 0));
        let events = diagnostics.report().to_string();
        assert!(events.contains("coherence-localization"));
        assert!(!events.contains("First."));
        assert!(!events.contains(warning.explanation.as_ref().unwrap()));
        let snapshot = serde_json::to_value(warning).unwrap();
        assert_eq!(original.get_or_insert(snapshot.clone()), &snapshot);
        let ledger = account.report().unwrap();
        if cycle > 0 {
            assert!(
                ledger
                    .entries
                    .iter()
                    .all(|e| !e.context.rule_id.contains("coherence"))
            );
            let hit = ledger
                .reuse
                .iter()
                .find(|e| e.context.rule_id == "document-review/coherence-localization")
                .unwrap();
            assert_eq!(hit.estimated_savings_usd, Some(0.007));
            assert!(
                ledger
                    .reuse
                    .iter()
                    .any(|e| e.context.rule_id == "document-review/coherence-confirmation")
            );
        }
    }
    assert_eq!(thread.join().unwrap().len(), 1);
}

#[tokio::test]
async fn localization_retries_invalid_responses_and_keys_uncertainty_by_exact_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("decisions.db");
    let empty = conflict_proposal(&[]);
    let (url, thread) = server(vec![
        json!({"unexpected": "private text"}),
        conflict_proposal(&[(0, 0, "Invented."), (0, 0, "Second.")]),
        empty.clone(),
        empty.clone(),
        empty.clone(),
        empty.clone(),
        empty,
    ]);
    for (index, (text, cap, namespace, bypass)) in [
        ("First. Second.", 1024, "one", false),
        ("First. Second.", 1024, "one", false),
        ("First. Second.", 1024, "one", false),
        ("First. Second.", 1024, "one", false),
        ("Edited. Second.", 1024, "one", false),
        ("Edited. Second.", 512, "one", false),
        ("Edited. Second.", 512, "two", false),
        ("Edited. Second.", 512, "two", true),
    ]
    .into_iter()
    .enumerate()
    {
        let account = account(1.0, false);
        let (model, _) = decisions(vec![coherent(0.1)], &account);
        let cache = DecisionCache::open(&path, Duration::from_secs(60), namespace)
            .await
            .unwrap();
        let client = generation::Client::new(
            "key",
            generation::Config {
                model: "test".into(),
                endpoint: url.clone(),
                max_tokens: cap,
                timeout_seconds: 5,
            },
            account.clone(),
        )
        .unwrap();
        let client = if bypass {
            client.without_cache()
        } else {
            client
        };
        let diagnostics = Diagnostics::new([2; 32], "spec.md");
        let corpus = Corpus::new(vec![source(text)]).unwrap();
        let report = review(
            &source("A claim."),
            &corpus,
            &Policy::default(),
            &client,
            &model
                .with_cache(cache)
                .with_cache_diagnostics(diagnostics.clone()),
            &Cancellation::default(),
        )
        .await
        .unwrap();
        let warning = report.evaluations[0].coherence_warning.as_ref().unwrap();
        assert_localization_attempts(
            &diagnostics,
            if bypass { "bypass" } else { "enabled" },
            usize::from(index != 3),
        );
        if index == 1 {
            let trace = report.evaluations[0].trace.last().unwrap();
            assert_eq!(trace["proposal"]["fragments"][0]["quote"], "Invented.");
            assert_eq!(trace["error"], warning.error.as_ref().unwrap().as_str());
            assert!(!diagnostics.report().to_string().contains("Invented."));
        }
        assert_eq!(warning.error.is_some(), index < 2, "{warning:?}");
        assert_eq!(warning.explanation.is_some(), index >= 2);
        assert!(!warning.confirmed && warning.fragments.is_empty());
        assert_eq!(
            account
                .report()
                .unwrap()
                .reuse
                .iter()
                .any(|e| e.context.rule_id.ends_with("localization")),
            index == 3
        );
    }
    assert_eq!(thread.join().unwrap().len(), 7);
}

#[tokio::test]
async fn unresolvable_stored_quotes_fail_the_trace_without_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("decisions.db");
    let trace = dir.path().join("trace.jsonl");
    let corpus = Corpus::new(vec![source("First. Second.")]).unwrap();
    let (url, thread) = server(vec![conflict_proposal(&[
        (0, 0, "First."),
        (0, 0, "Second."),
    ])]);
    for corrupt in [false, true] {
        let account = account(1.0, false);
        let (model, _) = decisions(
            vec![
                coherent(0.1),
                BTreeMap::from([("reference_conflict".into(), 0.95)]),
            ],
            &account,
        );
        let mut cache = DecisionCache::open(&path, Duration::from_secs(60), "review")
            .await
            .unwrap();
        if corrupt {
            let db = rusqlite::Connection::open(&path).unwrap();
            assert_eq!(db.execute("UPDATE decisions_v1 SET value = replace(value, 'First.', 'Invented.') WHERE value LIKE '%localization%'", []).unwrap(), 1);
            cache = cache.with_trace(&trace, [4; 32]).unwrap();
        }
        let report = review(
            &source("A claim."),
            &corpus,
            &Policy::default(),
            &generator(&url, &account),
            &model.with_cache(cache),
            &Cancellation::default(),
        )
        .await
        .unwrap();
        let warning = report.evaluations[0].coherence_warning.as_ref().unwrap();
        assert_eq!(warning.error.is_some(), corrupt);
        assert_eq!(warning.confirmed, !corrupt);
        assert!(
            account
                .report()
                .unwrap()
                .reuse
                .iter()
                .all(|e| !e.context.rule_id.ends_with("localization"))
        );
    }
    let events = std::fs::read_to_string(trace).unwrap();
    let last: Value = serde_json::from_str(events.lines().last().unwrap()).unwrap();
    assert_eq!(last["outcome"], "failure");
    assert!(!events.contains("Invented."));
    thread.join().unwrap();
}

#[tokio::test]
async fn uncertain_cross_document_conflict_retains_candidates_and_warning() {
    let primary = source("Logs are kept for 30 days.");
    let mut secondary = source("Logs are kept for 90 days.");
    secondary.path = "other.md".into();
    let corpus = Corpus::new(vec![primary, secondary]).unwrap();
    let (url, thread) = server(vec![conflict_proposal(&[
        (0, 0, "Logs are kept for 30 days."),
        (1, 1, "Logs are kept for 90 days."),
    ])]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, _) = decisions(
        vec![
            coherent(0.6),
            BTreeMap::from([("reference_conflict".into(), 0.55)]),
        ],
        &account,
    );
    let report = review(
        &source("Audit logs persist."),
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let evaluation = &report.evaluations[0];
    assert_eq!(evaluation.status, "coherence_failure");
    assert_eq!(
        evaluation.scores["reference_conflict"].to_bits(),
        0.55_f64.to_bits()
    );
    let warning = evaluation.coherence_warning.as_ref().unwrap();
    assert!(!warning.confirmed);
    assert!(warning.error.is_none());
    assert_eq!(warning.fragments[1].path, "other.md");
    thread.join().unwrap();
}

#[tokio::test]
async fn invalid_conflict_quotes_never_acquire_trusted_locations() {
    let corpus = Corpus::new(vec![source("Café. First. Second. Repeated. Repeated. aaa")]).unwrap();
    let invalid = [
        conflict_proposal(&[(100, 0, "First."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 100, "First."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "Invented."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "First."), (0, 0, "First.")]),
        conflict_proposal(&[(0, 0, "First. Second."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "Repeated."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "aa"), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "First.")]),
    ];
    for proposal in invalid {
        let (url, thread) = server(vec![proposal]);
        let account = account(1.0, false);
        let generator = generator(&url, &account);
        let (decisions, _) = decisions(vec![coherent(0.4)], &account);
        let report = review(
            &source("A claim."),
            &corpus,
            &Policy::default(),
            &generator,
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        let evaluation = &report.evaluations[0];
        assert_eq!(evaluation.status, "coherence_failure");
        let warning = evaluation.coherence_warning.as_ref().unwrap();
        assert!(warning.fragments.is_empty());
        assert!(warning.error.is_some());
        assert!(!warning.confirmed);
        thread.join().unwrap();
    }
}

#[tokio::test]
async fn uncertain_coherence_can_have_no_localizable_conflict() {
    let (url, thread) = server(vec![
        json!({"explanation": "No specific conflicting assertion could be isolated.", "fragments": []}),
    ]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, _) = decisions(vec![coherent(0.79)], &account);
    let corpus = Corpus::new(vec![source("A qualified reference.")]).unwrap();
    let report = review(
        &source("A claim."),
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let evaluation = &report.evaluations[0];
    assert_eq!(evaluation.status, "coherence_failure");
    let warning = evaluation.coherence_warning.as_ref().unwrap();
    assert!(warning.fragments.is_empty());
    assert!(warning.error.is_none());
    assert!(!warning.confirmed);
    assert!(
        warning
            .explanation
            .as_ref()
            .unwrap()
            .contains("No specific")
    );
    thread.join().unwrap();
}

#[tokio::test]
async fn localization_budget_failure_preserves_the_warning() {
    let account = account(0.025, false);
    let generator = generator("http://127.0.0.1:1", &account);
    let (decisions, _) = decisions(vec![coherent(0.2)], &account);
    let diagnostics = Diagnostics::new([3; 32], "spec.md");
    let decisions = decisions.with_cache_diagnostics(diagnostics.clone());
    let corpus = Corpus::new(vec![source("A reference.")]).unwrap();
    let report = review(
        &source("A claim."),
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let warning = report.evaluations[0].coherence_warning.as_ref().unwrap();
    assert_eq!(report.evaluations[0].status, "coherence_failure");
    assert!(warning.error.as_ref().unwrap().contains("budget"));
    assert_localization_attempts(&diagnostics, "bypass", 0);
    assert_eq!(account.report().unwrap().entries.len(), 2);
}

#[tokio::test]
async fn conflict_confirmation_failure_retains_verified_source_locations() {
    let (url, thread) = server(vec![conflict_proposal(&[
        (0, 0, "First."),
        (0, 0, "Second."),
    ])]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, _) = decisions(vec![coherent(0.1), BTreeMap::new()], &account);
    let corpus = Corpus::new(vec![source("First. Second.")]).unwrap();
    let report = review(
        &source("A claim."),
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let warning = report.evaluations[0].coherence_warning.as_ref().unwrap();
    assert_eq!(report.evaluations[0].status, "coherence_failure");
    assert!(warning.error.is_some());
    assert_eq!(warning.fragments.len(), 2);
    assert!(!warning.confirmed);
    thread.join().unwrap();
}

#[tokio::test]
async fn invalid_localization_is_evicted_and_can_be_retried() {
    let (url, thread) = server(vec![
        conflict_proposal(&[(0, 0, "Invented."), (0, 0, "Second.")]),
        conflict_proposal(&[(0, 0, "First."), (0, 0, "Second.")]),
    ]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, _) = decisions(
        vec![
            coherent(0.1),
            coherent(0.1),
            BTreeMap::from([("reference_conflict".into(), 0.95)]),
        ],
        &account,
    );
    let corpus = Corpus::new(vec![source("First. Second.")]).unwrap();
    let target = source("A claim.");
    let first = review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(
        first.evaluations[0]
            .coherence_warning
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    let second = review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let warning = second.evaluations[0].coherence_warning.as_ref().unwrap();
    assert!(warning.error.is_none());
    assert!(warning.confirmed);
    assert_eq!(warning.fragments.len(), 2);
    thread.join().unwrap();
}

#[tokio::test]
async fn claim_categories_only_fail_lint_for_a_confident_contradiction() {
    let mut threshold = judgment("contradiction");
    threshold.insert("contradiction".into(), 0.9);
    let mut below_threshold = threshold.clone();
    below_threshold.insert("contradiction".into(), 0.899);
    let mut mixed_support = judgment("contradiction");
    mixed_support.insert("supported".into(), 0.7);
    let mut tied = judgment("contradiction");
    tied.insert("supported".into(), 0.99);
    for (scores, status, exit) in [
        (judgment("supported"), "supported", 0),
        (judgment("insufficient"), "insufficient", 0),
        (judgment("irrelevant"), "irrelevant", 0),
        (judgment("contradiction"), "contradiction", 1),
        (uncertain_judgment(), "unresolved", 0),
        (threshold, "contradiction", 1),
        (below_threshold, "unresolved", 0),
        (mixed_support, "contradiction", 1),
        (tied, "unresolved", 0),
    ] {
        let account = account(1.0, false);
        let generator = generator("http://127.0.0.1:1", &account);
        let (decisions, calls) = decisions(vec![coherent(0.8), scores.clone()], &account);
        let report = review(
            &source("The claim to check."),
            &Corpus::new(vec![source("Approved context.")]).unwrap(),
            &Policy::default(),
            &generator,
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.evaluations[0].status, status);
        assert_eq!(report.exit_status(), exit);
        assert!(report.evaluations[0].coherence_warning.is_none());
        for (category, probability) in scores {
            assert_eq!(
                report.evaluations[0].scores[&category].to_bits(),
                probability.to_bits()
            );
        }
        assert_eq!(
            calls.calls.lock().unwrap()[1]["questions"]["relation"]["type"],
            "choice"
        );
        let requests = calls.calls.lock().unwrap();
        let question = &requests[1]["questions"]["relation"];
        assert_eq!(
            question["criteria"],
            json!({
                "supported": null, "insufficient": null,
                "irrelevant": null, "contradiction": null
            })
        );
        assert!(question.get("options").is_none());
    }
}

#[tokio::test]
async fn coherence_gate_accepts_point_eight_and_warns_below_it() {
    for score in [0.8, 0.82, 0.99] {
        let account = account(1.0, false);
        let generator = generator("http://127.0.0.1:1", &account);
        let (decisions, _) = decisions(vec![coherent(score), judgment("insufficient")], &account);
        let report = review(
            &source("The claim to check."),
            &Corpus::new(vec![source("Approved context.")]).unwrap(),
            &Policy::default(),
            &generator,
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.evaluations[0].status, "insufficient");
        assert_eq!(report.exit_status(), 0);
    }
    let (url, thread) = server(vec![
        json!({"explanation":"No precise conflict located.","fragments":[]}),
    ]);
    let account = account(1.0, false);
    let generator = generator(&url, &account);
    let (decisions, _) = decisions(vec![coherent(0.799)], &account);
    let report = review(
        &source("The claim to check."),
        &Corpus::new(vec![source("Approved context.")]).unwrap(),
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.evaluations[0].status, "coherence_failure");
    assert_eq!(report.exit_status(), 1);
    thread.join().unwrap();
}

fn selection_scores(suitability: f64, salience: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([
        ("document_suitable".into(), suitability),
        ("salience".into(), salience),
    ])
}

#[tokio::test]
async fn suitability_and_salience_gate_retrieval_without_hiding_candidates() {
    for (suitability, salience, floor, expected) in [
        (0.49, 1.0, 0.0, "unsuitable"),
        (0.5, 0.0, 0.0, "supported"),
        (0.99, 0.49, 0.5, "low_salience"),
        (0.99, 0.5, 0.5, "supported"),
    ] {
        let account = account(1.0, false);
        let mut scores = vec![selection_scores(suitability, salience)];
        if expected == "supported" {
            scores.extend([coherent(0.99), judgment("supported")]);
        }
        let (decisions, calls) = decisions(scores, &account);
        let target = source("# Retention policy\n\nPrivate tenants retain audit logs for 30 days.");
        let report = review(
            &target,
            &Corpus::new(vec![source("Private audit policy.")]).unwrap(),
            &Policy {
                salience_floor: floor,
                salience_context: Some("Auditors rely on retention periods".into()),
                ..Policy::default()
            },
            &generator("http://127.0.0.1:1", &account),
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.candidates, 1);
        assert_eq!(report.omitted, 0);
        assert_eq!(report.exit_status(), 0);
        let evaluation = &report.evaluations[0];
        assert_eq!(evaluation.status, expected);
        assert_eq!(
            evaluation.selection.as_ref().unwrap().suitability.to_bits(),
            suitability.to_bits()
        );
        assert_eq!(
            evaluation.selection.as_ref().unwrap().salience.to_bits(),
            salience.to_bits()
        );
        assert_eq!(&target.text[evaluation.spans[0].clone()], evaluation.claim);
        let requests = calls.selection_calls.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["state"]["target_scope"], "current");
        assert_eq!(requests[0]["state"]["heading"], "Retention policy");
        assert_eq!(
            requests[0]["state"]["salience_context"],
            "Auditors rely on retention periods"
        );
        for call in calls.calls.lock().unwrap().iter() {
            assert!(call["state"].get("salience_context").is_none());
            assert!(call["state"].get("heading").is_none());
        }
        assert!(requests[0]["state"].get("approved_evidence").is_none());
        assert_eq!(requests[0]["questions"]["salience"]["type"], "score");
        assert_eq!(
            requests[0]["questions"]["salience"]["criteria"],
            json!(["Minimum (0)", "Maximum (1)"])
        );
        if expected != "supported" {
            assert!(calls.calls.lock().unwrap().is_empty());
            assert!(evaluation.evidence.is_empty());
            assert_eq!(evaluation.trace, [] as [Value; 0]);
        }
    }
}

#[tokio::test]
async fn malformed_selection_keeps_later_findings_and_failed_candidate() {
    let account = account(1.0, false);
    let (decisions, calls) = decisions(
        vec![
            BTreeMap::from([("document_suitable".into(), 0.9)]),
            selection_scores(0.99, 0.8),
            coherent(0.99),
            judgment("contradiction"),
        ],
        &account,
    );
    let report = review(
        &source("First assertion.\n\nSecond assertion."),
        &Corpus::new(vec![source("Reference.")]).unwrap(),
        &Policy::default(),
        &generator("http://127.0.0.1:1", &account),
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(report.exit_status(), 2);
    assert_eq!(report.evaluations[0].status, "failed");
    assert!(report.evaluations[0].selection.is_none());
    assert_eq!(report.evaluations[1].status, "contradiction");
    assert_eq!(calls.selection_calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn dotted_tokens_leave_claim_slots_for_the_next_sentence() {
    let version = "The CLI supports Windows with Python 3.12.";
    let file = "Read SKILL.md.";
    for separator in [" ", "\n"] {
        let target = source(&format!("{version}{separator}{file} Another claim."));
        let account = account(1.0, false);
        let (decisions, calls) = decisions(vec![selection_scores(0.1, 0.8); 2], &account);
        let report = review(
            &target,
            &Corpus::new(vec![source("Reference.")]).unwrap(),
            &Policy {
                max_claims: 2,
                ..Policy::default()
            },
            &generator("http://127.0.0.1:1", &account),
            &decisions,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        assert_eq!(report.omitted, 1);
        assert_eq!(calls.selection_calls.lock().unwrap().len(), 2);
        assert_eq!(report.evaluations.len(), 2);
        for (evaluation, expected) in report.evaluations.iter().zip([version, file]) {
            assert_eq!(evaluation.claim, expected);
            assert_eq!(&target.text[evaluation.spans[0].clone()], expected);
        }
    }
}

#[tokio::test]
async fn selection_limits_and_suppressions_prevent_model_calls() {
    let account = account(1.0, false);
    let (decisions, calls) = decisions(vec![selection_scores(0.1, 0.8)], &account);
    let report = review(&source("<!-- omnicaliber-disable omnicaliber/fact-check -->\n\nHidden assertion.\n\n<!-- omnicaliber-enable omnicaliber/fact-check -->\n\nA question?\n\nAnother assertion."),
        &Corpus::new(vec![source("Reference.")]).unwrap(),
        &Policy {max_claims: 1, suppression_rule: Some(RuleId::new("omnicaliber/fact-check").unwrap()), ..Policy::default()},
        &generator("http://127.0.0.1:1", &account), &decisions, &Cancellation::default()
    ).await.unwrap();
    assert_eq!(report.suppressed, 1);
    assert_eq!(report.omitted, 1);
    assert_eq!(report.evaluations[0].status, "unsuitable");
    assert_eq!(calls.selection_calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn heading_suppressions_count_only_for_selected_paragraphs() {
    use omnicaliber_core::{
        artifacts::markdown::Document, document_review::review_with_suppressions,
        finding_management::suppressions::Suppressions,
    };
    let id = "omnicaliber/fact-check-with-approved-sources";
    let text = format!(
        "<!-- omnicaliber-disable-next-line {id} -->\n# First\n\nSelected.\n\n<!-- omnicaliber-disable-next-line {id} -->\n# Second\n\nOmitted.\n\n<!-- omnicaliber-disable-next-line {id} -->\n# Trailing"
    );
    let directives = Suppressions::new(&Document::parse(&text));
    let account = account(1.0, false);
    let (decisions, calls) = decisions(vec![selection_scores(0.1, 0.8)], &account);
    let report = review_with_suppressions(
        &source(&text),
        &Corpus::new(vec![source("Reference.")]).unwrap(),
        &Policy {
            max_claims: 1,
            suppression_rule: Some(RuleId::new(id).unwrap()),
            ..Policy::default()
        },
        &generator("http://127.0.0.1:1", &account),
        &decisions,
        &Cancellation::default(),
        Some(&directives),
    )
    .await
    .unwrap();
    assert_eq!(report.omitted, 1);
    assert!(
        calls.selection_calls.lock().unwrap()[0]["state"]
            .get("heading")
            .is_none()
    );
    assert_eq!(directives.unused(&[id].into_iter().collect()).len(), 2);
}

#[tokio::test]
async fn unnamed_suppression_rule_still_honours_blanket_comments() {
    let account = account(1.0, false);
    let (decisions, calls) = decisions(vec![selection_scores(0.1, 0.8)], &account);
    let text = "<!-- omnicaliber-disable omnicaliber/fact-check -->\n\nNamed assertion.\n\n<!-- omnicaliber-enable omnicaliber/fact-check -->\n\n<!-- omnicaliber-disable -->\n\nBlanket assertion.\n\n<!-- omnicaliber-enable -->\n\nAnother assertion.";
    let report = review(
        &source(text),
        &Corpus::new(vec![source("Reference.")]).unwrap(),
        &Policy {
            max_claims: 1,
            ..Policy::default()
        },
        &generator("http://127.0.0.1:1", &account),
        &decisions,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    // Only the blanket region is suppressed; the named region is evaluated.
    assert_eq!(report.suppressed, 1);
    assert_eq!(report.omitted, 1);
    assert_eq!(report.evaluations[0].claim, "Named assertion.");
    assert_eq!(calls.selection_calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn invalid_selection_thresholds_fail_before_requests() {
    for (suitability_threshold, salience_floor) in [
        (0.0, 0.0),
        (1.1, 0.0),
        (f64::NAN, 0.0),
        (0.5, -0.1),
        (0.5, f64::INFINITY),
    ] {
        let account = account(1.0, false);
        let (decisions, calls) = decisions(vec![], &account);
        assert!(
            review(
                &source("Assertion."),
                &Corpus::new(vec![source("Reference.")]).unwrap(),
                &Policy {
                    suitability_threshold,
                    salience_floor,
                    ..Policy::default()
                },
                &generator("http://127.0.0.1:1", &account),
                &decisions,
                &Cancellation::default()
            )
            .await
            .is_err()
        );
        assert!(calls.selection_calls.lock().unwrap().is_empty());
    }
}

mod common;

#[tokio::test]
async fn approved_source_rule_keeps_findings_evidence_and_uncertainty_together() {
    use omnicaliber_core::{
        execution::{
            Services,
            linked_source::{Linked, LinkedFiles, lint_linked_source_async},
            run::linked_files::Checkout,
        },
        formats::Format,
    };
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("offer.txt");
    let text = "Phone support runs all day. We ship worldwide. Our logo is blue.";
    std::fs::write(&target, text).unwrap();
    std::fs::write(
        dir.path().join("hours.md"),
        "Weekdays only.\n\n## Draft\n\nSaturday too.",
    )
    .unwrap();
    let checkout = Checkout::new(dir.path().to_owned());
    let reader = checkout.reader(&target, "offer.txt", Format::Text).unwrap();
    std::fs::write(dir.path().join("ref.txt"), "Weekdays").unwrap();
    assert!(matches!(reader.read("ref.txt"), Linked::Unsupported(_)));
    assert!(matches!(reader.read_document("ref.txt"), Linked::Found(_)));
    assert!(matches!(reader.read("ref.txt"), Linked::Unsupported(_)));
    let account = account(1.0, false);
    let (model, calls) = decisions(
        vec![
            coherent(0.99),
            judgment("contradiction"),
            coherent(0.99),
            uncertain_judgment(),
            selection_scores(0.99, 0.3),
        ],
        &account,
    );
    let model = model.with_review_generator(generator("http://127.0.0.1:1", &account));
    let rule = common::rule(
        "omnicaliber/fact-check-with-approved-sources",
        json!({"scope":"Enterprise","references":["*.md"],"salience_context":"Support hours matter", "salience_floor":0.5}),
    );
    let (report, _) = lint_linked_source_async(
        Format::Text,
        text,
        &[rule],
        reader.inputs(),
        Services::new(Some(&model)),
        &Cancellation::default(),
    )
    .await;
    let report = report.unwrap();
    let artifact = &report.artifacts()[0];
    assert!(artifact.failures().is_empty(), "{artifact:?}");
    let review = &artifact.document_reviews()[0];
    assert_eq!(review.evaluations[1].status, "unresolved");
    assert_eq!(review.evaluations[2].status, "low_salience");
    assert_eq!(
        calls.selection_calls.lock().unwrap()[0]["state"]["salience_context"],
        "Support hours matter"
    );
    assert_eq!(review.corpus.documents()[0].excluded.len(), 1);
    assert_eq!(artifact.findings().len(), 1);
    let finding = &artifact.findings()[0];
    assert_eq!(finding.finding_code.as_deref(), Some("contradiction"));
    assert_eq!(
        &text[finding.primary().span.clone()],
        "Phone support runs all day."
    );
    assert_eq!(
        json!(finding)["related"][0]["CrossArtifact"]["artifact"]["path"],
        "hours.md"
    );
}

#[tokio::test]
async fn approved_source_reopens_decisions_and_rechecks_changed_evidence() {
    use omnicaliber_core::{
        execution::{
            Services, linked_source::lint_linked_source_async, run::linked_files::Checkout,
        },
        formats::Format,
    };
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("offer.md");
    let text = "We offer phone support every day.";
    std::fs::write(&target, text).unwrap();
    let contracts = dir.path().join("contracts");
    std::fs::create_dir(&contracts).unwrap();
    let exception = contracts.join("exception.txt");
    let account = account(1.0, false);
    let (model, calls) = decisions(
        vec![
            coherent(0.99),
            judgment("supported"),
            coherent(0.99),
            judgment("contradiction"),
            coherent(0.99),
            judgment("contradiction"),
        ],
        &account,
    );
    for (hours, restricted, status, requests, context, selections) in [
        ("Every day.", false, "supported", 2, None, 1),
        ("Every day.", false, "supported", 2, Some("  "), 1),
        ("Every day.", true, "contradiction", 4, None, 1),
        ("Every day.", false, "supported", 4, None, 1),
        ("Weekdays only.", false, "contradiction", 6, None, 1),
        (
            "Weekdays only.",
            false,
            "contradiction",
            6,
            Some("Customers"),
            2,
        ),
        (
            "Weekdays only.",
            false,
            "contradiction",
            6,
            Some("Customers"),
            2,
        ),
        (
            "Weekdays only.",
            false,
            "contradiction",
            6,
            Some("Staff"),
            3,
        ),
    ] {
        let rule = common::rule(
            "omnicaliber/fact-check-with-approved-sources",
            json!({"scope":"Enterprise","references":["contracts/*.txt"],"salience_context":context}),
        );
        std::fs::write(contracts.join("hours.txt"), hours).unwrap();
        if restricted {
            std::fs::write(&exception, "Exception: no phone support on Sundays.").unwrap();
        } else if exception.exists() {
            std::fs::remove_file(&exception).unwrap();
        }
        let cache = DecisionCache::open(
            dir.path().join("decisions.db"),
            Duration::from_secs(60),
            "test",
        )
        .await
        .unwrap();
        let provider = model
            .clone()
            .with_cache(cache)
            .with_review_generator(generator("http://127.0.0.1:1", &account));
        let checkout = Checkout::new(dir.path().to_owned());
        let reader = checkout
            .reader(&target, "offer.md", Format::Markdown)
            .unwrap();
        let (report, _) = lint_linked_source_async(
            Format::Markdown,
            text,
            std::slice::from_ref(&rule),
            reader.inputs(),
            Services::new(Some(&provider)),
            &Cancellation::default(),
        )
        .await;
        let report = report.unwrap();
        let artifact = &report.artifacts()[0];
        assert!(artifact.failures().is_empty(), "{artifact:?}");
        assert_eq!(artifact.document_reviews()[0].evaluations[0].status, status);
        assert_eq!(calls.calls.lock().unwrap().len(), requests);
        assert_eq!(calls.selection_calls.lock().unwrap().len(), selections);
    }
}

#[tokio::test]
#[ignore = "requires a host adapter and a counting provider"]
async fn named_review_process() {
    use omnicaliber_core::decision_cache::adapter;
    let endpoint = std::env::var("REVIEW_TEST_ENDPOINT").unwrap();
    let scope = std::env::var("REVIEW_TEST_SCOPE").unwrap();
    let staging = adapter::staging_directory().unwrap();
    let (session, lookup) = adapter::Session::open(&scope, staging.path().to_owned())
        .await
        .unwrap();
    let trace = staging.path().join("trace.jsonl");
    let cache = DecisionCache::open(
        session.cache_dir().join("decisions.sqlite3"),
        Duration::from_secs(3600),
        &scope,
    )
    .await
    .unwrap()
    .with_remote_lookup(move |key| lookup.clone().get(key))
    .with_trace(&trace, [3; 32])
    .unwrap();
    let account = account(1.0, false);
    let model = OpenRouter::with_endpoint(
        "test",
        OpenRouterConfig {
            model: "test".into(),
            max_retries: 0,
            ..OpenRouterConfig::default()
        },
        &endpoint,
    )
    .unwrap()
    .with_account(account.clone())
    .unwrap()
    .with_cache(cache);
    let mut evaluations = Vec::new();
    let suffix = std::env::var("REVIEW_TEST_SUFFIX").unwrap();
    for text in ["Weekdays only.", "First. Second."] {
        let report = review(
            &source("Phone lines are always open."),
            &Corpus::new(vec![source(&format!("{text}{suffix}"))]).unwrap(),
            &Policy::default(),
            &generator(&endpoint, &account),
            &model,
            &Cancellation::default(),
        )
        .await
        .unwrap();
        evaluations.extend(report.evaluations);
    }
    drop(model);
    let events = std::fs::read_to_string(trace).unwrap();
    assert_eq!(events.matches(r#""sharing":"remote_only""#).count(), 2);
    assert!(!events.contains("First."));
    let result = json!({"evaluations": evaluations, "account": account.report().unwrap()});
    std::fs::write(
        std::env::var("REVIEW_TEST_REPORT").unwrap(),
        result.to_string(),
    )
    .unwrap();
    if evaluations.iter().all(|e| {
        e.status != "failed"
            && e.coherence_warning
                .as_ref()
                .is_none_or(|w| w.error.is_none())
    }) {
        assert!(matches!(
            session.finish(true).await.unwrap(),
            adapter::Publication::Skipped | adapter::Publication::Published(_)
        ));
    }
}
