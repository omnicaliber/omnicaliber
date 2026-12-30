//! Provider protocol, retry, async scheduling, and source mapping tests.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use base64::Engine;
use omnicaliber_core::decision_cassette::Cassette;
use omnicaliber_core::decisions::DecisionOutcome;
use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    artifacts::markdown::Document,
    cancellation::Cancellation,
    decisions::{NoulQuestion, OpenRouter, OpenRouterConfig},
    rules::Rule,
    semantic::lint_async,
};
use rules_standard::evaluation::language::LanguagePolicy;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

fn server(
    responses: Vec<(u16, &'static str, Value)>,
) -> (String, Arc<Mutex<Vec<Value>>>, std::thread::JoinHandle<()>) {
    server_with_auth(responses, Some("authorization: bearer test-key"))
}

fn server_with_auth(
    responses: Vec<(u16, &'static str, Value)>,
    auth_header: Option<&'static str>,
) -> (String, Arc<Mutex<Vec<Value>>>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let worker = std::thread::spawn(move || {
        for (status, extra, body) in responses {
            listener.set_nonblocking(true).unwrap();
            let start = std::time::Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            start.elapsed() < Duration::from_secs(15),
                            "missing decision request"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept failed: {error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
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
            if let Some(expected) = auth_header {
                assert!(headers.contains(expected));
            } else {
                assert!(!headers.contains("authorization:"));
                assert!(!headers.contains("x-api-key:"));
            }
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
            let body = if body == json!("echo") {
                let answers: serde_json::Map<String, Value> = request["questions"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|key| (key.clone(), json!({"type":"noul", "noul":0.95})))
                    .collect();
                json!({"answers":answers})
            } else {
                body
            };
            captured.lock().unwrap().push(request);
            let body = body.to_string();
            write!(socket,"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",body.len()).unwrap();
        }
    });
    (endpoint, requests, worker)
}
fn questions() -> BTreeMap<String, NoulQuestion> {
    BTreeMap::from([("test".into(), NoulQuestion::new("Is this difficult?"))])
}

#[tokio::test]
async fn retry_yields_and_sends_typed_wire_format() {
    let (url, requests, worker) = server(vec![
        (429, "Retry-After: 1\r\n", json!({})),
        (200, "", json!("echo")),
    ]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let questions = questions();
    let (answer, ()) = tokio::join!(
        client.decide(json!({"sentence":"text"}), &questions),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(
                requests.lock().unwrap().len(),
                1,
                "unrelated work runs during cooldown"
            );
        }
    );
    assert!((evaluated(answer.unwrap())["test"] - 0.95).abs() < f64::EPSILON);
    worker.join().unwrap();
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    assert_eq!(captured[0]["questions"]["test"]["type"], "noul");
    assert_eq!(captured[0]["state"]["sentence"], "text");
    assert_eq!(captured[0], captured[1]);
}

#[tokio::test]
async fn http_failures_keep_charges_and_give_local_guidance() {
    for (status, attempts, hint) in [
        (400, 1, "provider's catalog"),
        (401, 1, "API key"),
        (403, 1, "permissions"),
        (429, 2, "Rate limit"),
        (503, 2, "service status"),
        (418, 1, "API documentation"),
    ] {
        let body = json!({"error":{"code":"unknown\u{1b}[31m","message":"private response"},
                          "usage":{"cost":0.25}});
        let (url, requests, worker) = server(vec![(status, "Retry-After: 0\r\n", body); attempts]);
        let account = account(5.0, false);
        let client = OpenRouter::with_endpoint(
            "test-key",
            OpenRouterConfig {
                max_retries: 1,
                ..Default::default()
            },
            &url,
        )
        .unwrap()
        .with_account(account.clone())
        .unwrap();
        let error = client
            .decide(json!("private source"), &questions())
            .await
            .unwrap_err();
        assert_eq!(requests.lock().unwrap().len(), attempts);
        worker.join().unwrap();
        let report = account.report().unwrap();
        assert_eq!(report.entries.len(), attempts);
        assert!(report.entries.iter().all(|e| e.reported_usd == Some(0.25)));
        assert!(
            error.contains(&format!("OpenRouter HTTP {status}")),
            "{error}"
        );
        assert!(
            error.contains("decisions.model=typesafe/jev-1.14"),
            "{error}"
        );
        assert!(error.contains(hint), "{error}");
        for secret in [
            "private",
            "test-key",
            "unknown",
            "Is this difficult?",
            "\u{1b}",
        ] {
            assert!(!error.contains(secret), "{error}");
        }
    }
}

#[tokio::test]
async fn http_guidance_matches_the_dialect_on_the_wire() {
    use omnicaliber_core::decisions::Dialect;
    for (dialect, status, hint) in [
        (Dialect::ParallelGrounded, 400, "Parallel Decisions API"),
        (Dialect::SystemOne, 400, "installed on the server"),
        (Dialect::SystemOne, 403, "Check access"),
    ] {
        let parallel = dialect == Dialect::ParallelGrounded;
        let (url, _, worker) = server_with_auth(
            vec![(status, "", json!({}))],
            parallel.then_some("x-api-key: test-key"),
        );
        let client = OpenRouter::with_endpoint_dialect(
            "test-key",
            OpenRouterConfig {
                model: "tev1:4b".into(),
                ..Default::default()
            },
            &url,
            dialect,
        )
        .unwrap();
        let error = client.decide(json!({}), &questions()).await.unwrap_err();
        worker.join().unwrap();
        assert!(error.contains(hint), "{error}");
        if parallel {
            assert!(
                !error.contains("decisions.model") && !error.contains("tev1:4b"),
                "{error}"
            );
        } else {
            assert!(error.contains("decisions.model=tev1:4b"), "{error}");
            assert!(!error.contains("API key"), "{error}");
        }
    }
}

#[tokio::test]
async fn unsafe_model_values_are_hidden_on_http_failure() {
    for model in [
        "vendor/test-key",
        "sk-or-fake",
        "jev\u{1b}[2J",
        "jev\nforged",
        "jev\u{202e}",
        "jev?token=secret",
    ] {
        let (url, _, worker) = server(vec![(400, "", json!({}))]);
        let client = OpenRouter::with_endpoint(
            "test-key",
            OpenRouterConfig {
                model: model.into(),
                ..Default::default()
            },
            &url,
        )
        .unwrap();
        let error = client.decide(json!({}), &questions()).await.unwrap_err();
        worker.join().unwrap();
        assert!(error.contains("decisions.model=[redacted]"), "{error}");
        assert!(!error.contains(model));
    }
}

#[tokio::test]
async fn invalid_answers_and_permanent_failures_are_errors() {
    for (status, body) in [
        (401, json!({"error":"secret"})),
        (200, json!({"answers":{}})),
        (200, json!({"answers":{"test":{"type":"noul","noul":1.1}}})),
        (
            200,
            json!({"answers":{"test":{"type":"choice","noul":0.9}}}),
        ),
    ] {
        let (url, _, worker) = server(vec![(status, "", body)]);
        let client =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let error = client.decide(json!({}), &questions()).await.unwrap_err();
        assert!(!error.contains("secret"));
        assert!(!error.contains("test-key"));
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn unslop_maps_entities_and_keeps_local_findings_on_failure() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo")), (401, "", json!({}))]);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            concurrency: 1,
            ..Default::default()
        },
        &url,
    )
    .unwrap();
    let doc =
        Document::parse("# Café **&amp;** tea.\n\n`hidden` one—two.\n\n```\nhidden code.\n```\n");
    let report = lint_async(
        &doc,
        &[
            common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
        ],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    worker.join().unwrap();
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(report.findings().len(), 11);
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.rule_id == "omnicaliber/no-em-dash")
    );
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    assert_eq!(captured[0]["questions"].as_object().unwrap().len(), 10);
    assert_eq!(captured[0]["state"]["sentence"], "Café & tea.");
    let finding = &report.findings()[0];
    assert_eq!(doc.position(finding.primary().span.start).unwrap().line, 1);
    let result = finding.frequency.as_ref().unwrap();
    assert!(
        result.occurrences.as_ref().unwrap()[0]
            .spans
            .iter()
            .any(|span| doc.source_text(span.clone()) == Some("&amp;"))
    );
}

#[tokio::test]
async fn missing_provider_is_not_a_clean_scan() {
    let doc = Document::parse("hello—world");
    let report = lint_async(
        &doc,
        &[
            common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        common::lint(
            &doc,
            &[common::rule(
                "omnicaliber/unslop-decision-model",
                serde_json::json!({})
            )]
        )
        .is_err()
    );
}

#[tokio::test]
async fn clones_share_concurrency_slots() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let peak_worker = peak.clone();
    let worker = std::thread::spawn(move || {
        let mut workers = Vec::new();
        for _ in 0..6 {
            let (mut socket, _) = listener.accept().unwrap();
            let active = active.clone();
            let peak = peak_worker.clone();
            workers.push(std::thread::spawn(move || {
                let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(current, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(50));
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).unwrap() > 0);
                let body = r#"{"answers":{"test":{"type":"noul","noul":0.5}}}"#;
                active.fetch_sub(1, Ordering::SeqCst);
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            concurrency: 2,
            ..Default::default()
        },
        &endpoint,
    )
    .unwrap();
    let results = futures_util::future::join_all((0..6).map(|_| {
        let client = client.clone();
        async move { client.decide(json!({}), &questions()).await }
    }))
    .await;
    assert!(results.iter().all(Result::is_ok));
    worker.join().unwrap();
    assert_eq!(peak.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn retries_are_bounded_and_deadlines_include_cooldown() {
    let (url, requests, worker) = server(vec![
        (503, "Retry-After: 0\r\n", json!({})),
        (503, "", json!({})),
    ]);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 1,
            ..Default::default()
        },
        &url,
    )
    .unwrap();
    assert!(
        client
            .decide(json!({}), &questions())
            .await
            .unwrap_err()
            .contains("503")
    );
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    let (url, _, worker) = server(vec![(429, "Retry-After: 60\r\n", json!({}))]);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            timeout_seconds: 1,
            ..Default::default()
        },
        &url,
    )
    .unwrap();
    assert!(
        client
            .decide(json!({}), &questions())
            .await
            .unwrap_err()
            .contains("deadline")
    );
    worker.join().unwrap();
}

#[tokio::test]
async fn rate_limit_pauses_other_calls_on_the_same_provider() {
    let (url, requests, worker) = server(vec![
        (429, "Retry-After: 1\r\n", json!({})),
        (200, "", json!("echo")),
    ]);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 0,
            ..Default::default()
        },
        &url,
    )
    .unwrap();
    assert!(client.decide(json!({}), &questions()).await.is_err());
    let other = client.clone();
    let questions = questions();
    let (result, ()) = tokio::join!(other.decide(json!({}), &questions), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(requests.lock().unwrap().len(), 1);
    });
    assert!(result.is_ok());
    worker.join().unwrap();
}

#[tokio::test]
async fn empty_prose_does_not_contact_provider() {
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap();
    let report = lint_async(
        &Document::parse("```\ncode only\n```"),
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert!(report.execution_errors().is_empty());
    assert!(report.findings().is_empty());
}

#[tokio::test]
async fn suppressed_sentences_are_not_sent_to_provider() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/unslop-decision-model -->\nHidden sentence.\nVisible sentence.";
    let report = lint_async(
        &Document::parse(source),
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    worker.join().unwrap();
    assert!(report.execution_errors().is_empty());
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(report.findings().len(), 10);
    let checks: std::collections::BTreeSet<_> = report
        .findings()
        .iter()
        .map(|finding| finding.finding_code.as_deref())
        .collect();
    assert_eq!(
        checks,
        std::collections::BTreeSet::from([
            Some("reduced_object_relative"),
            Some("long_dependency"),
            Some("low_frequency_phrasing"),
            Some("inanimate_subject_animate_verb"),
            Some("nouns_verbed"),
            Some("stacked_nouns"),
            Some("puffery"),
            Some("false_revelation"),
            Some("name_gesturing"),
            Some("goal_as_object"),
        ])
    );
    for finding in report.findings() {
        let result = finding.frequency.as_ref().unwrap();
        assert_eq!(result.occurrences.as_ref().unwrap().len(), 1);
        assert_eq!(
            result.occurrences.as_ref().unwrap()[0].spans[0].start,
            source.find("Visible").unwrap()
        );
    }
}

#[tokio::test]
async fn svg_vision_sends_png_and_keeps_local_findings() {
    use omnicaliber_core::artifacts::svg;
    let (url, requests, worker) = server(vec![(
        200,
        "",
        json!({"answers": {
            "overlapping_text": {"type":"noul", "noul":0.9},
            "clipped_text": {"type":"noul", "noul":0.1}
        }}),
    )]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50'><rect width='100' height='50' fill='red'/></svg>";
    let document = svg::Document::parse(source).unwrap();
    let report = omnicaliber_core::execution::lint_svg(
        &document,
        &[
            common::rule("omnicaliber/svg-viewbox", serde_json::json!({})),
            common::rule(
                "omnicaliber/svg-visual-decision-model",
                serde_json::json!({}),
            ),
        ],
        Some(&client),
    )
    .await;
    let report = evaluated_report(report);
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.findings().len(), 3);
    let overlapping = report
        .findings()
        .iter()
        .find(|finding| finding.finding_code.as_deref() == Some("overlapping_text"))
        .unwrap();
    assert!((overlapping.confidence.unwrap() - 0.9).abs() < f64::EPSILON);
    let clipped = report
        .findings()
        .iter()
        .find(|finding| finding.finding_code.as_deref() == Some("clipped_text"))
        .unwrap();
    assert!((clipped.confidence.unwrap() - 0.1).abs() < f64::EPSILON);
    worker.join().unwrap();
    let requests = requests.lock().unwrap();
    assert!(requests[0]["questions"].get("pie_chart").is_none());
    let url = requests[0]["state"][1]["image_url"]["url"]
        .as_str()
        .unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(url.strip_prefix("data:image/png;base64,").unwrap())
        .unwrap();
    let image = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert_eq!((image.width(), image.height()), (1024, 1024));
    assert_eq!(image.pixel(500, 0).unwrap().green(), 255);
    assert_eq!(image.pixel(500, 500).unwrap().green(), 0);
}

#[tokio::test]
async fn svg_pie_chart_warns_independently_of_defects() {
    let id = "omnicaliber/svg-pie-chart-decision-model";
    let (url, requests, worker) = server(vec![(
        200,
        "",
        json!({"answers":{
            "pie_chart":{"type":"noul","noul":0.95}
        }}),
    )]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let document = omnicaliber_core::artifacts::svg::Document::parse(include_str!(
        "../examples/charts/pie-chart.svg"
    ))
    .unwrap();
    let report = evaluated_report(
        omnicaliber_core::execution::lint_svg(
            &document,
            &[common::rule(id, json!({}))],
            Some(&client),
        )
        .await,
    );
    worker.join().unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests[0]["questions"].as_object().unwrap().len(), 1);
    assert!(
        requests[0]["questions"]["pie_chart"]["instructions"]
            .as_str()
            .unwrap()
            .contains("doughnut")
    );
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    let finding = &report.findings()[0];
    assert_eq!(finding.rule_id, id);
    assert_eq!(finding.finding_code.as_deref(), Some("pie_chart"));
    assert!(finding.message.contains("bar chart"));
    assert!((finding.confidence.unwrap() - 0.95).abs() < f64::EPSILON);
}

#[tokio::test]
async fn svg_semantic_checks_receive_extracted_text_with_source_evidence() {
    use omnicaliber_core::artifacts::svg;
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "<svg xmlns='http://www.w3.org/2000/svg'><title>Excluded.</title><text>Hello <tspan>world</tspan>&#33;</text></svg>";
    let report = omnicaliber_core::execution::lint_svg(
        &svg::Document::parse(source).unwrap(),
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        Some(&client),
    )
    .await;
    let report = evaluated_report(report);
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 10);
    assert_eq!(
        &source[report.findings()[0].primary().span.clone()],
        "Hello "
    );
    worker.join().unwrap();
    assert_eq!(
        requests.lock().unwrap()[0]["state"]["sentence"],
        "Hello world!"
    );
}

fn language_rule(threshold: f64) -> Rule {
    common::rule(
        "omnicaliber/ubiquitous-language-decision-model",
        serde_json::json!({"language": rules_standard::evaluation::language::LanguagePolicy {
            candidate_contains: Vec::new(),
            require_match: false,
            batch_size: 1,
            context_radius: None,
            glossary: "A rule is a reusable definition. A check is one execution of a rule.".into(),
            threshold,
        }}),
    )
}

use omnicaliber_core::decisions::transport::{
    DecisionResponse, DecisionTransport, TransportFuture,
};

#[derive(Default)]
struct Glossary(Mutex<Vec<Value>>);
impl DecisionTransport for Glossary {
    fn post(&self, request: Value) -> TransportFuture<'_> {
        let state = &request["state"];
        let score = if state["candidate"].as_str().unwrap().contains("registry") {
            1.0
        } else {
            0.0
        };
        self.0.lock().unwrap().push(state.clone());
        let answer = json!({"answers":{"terminology":{"type":"noul","noul":score}}});
        Box::pin(async move {
            Ok(DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move { Some(answer.to_string().into_bytes()) }),
            })
        })
    }
}

#[tokio::test]
async fn language_judges_blocks_independently_with_shared_context() {
    let disable =
        "<!-- omnicaliber-disable-next-line omnicaliber/ubiquitous-language-decision-model -->";
    let paragraph = "Each entry in our registry describes one product.";
    let files = "Read CLAUDE.md and SKILL.md before editing the registry.";
    for (source, candidates, quote, line, fragment) in [
        (
            format!("{disable}\nHidden SKILL.md.\n{files}\n"),
            vec![files],
            files,
            3,
            files,
        ),
        (
            format!("Check Python 3.12. {files}\nReady?"),
            vec!["Check Python 3.12.", files, "Ready?"],
            files,
            1,
            files,
        ),
        (
            format!("# Seeded wording\n\n{paragraph}"),
            vec!["Seeded wording", paragraph],
            paragraph,
            3,
            paragraph,
        ),
        (
            "# Our registry\n\nProducts.".into(),
            vec!["Our registry", "Products."],
            "Our registry",
            1,
            "Our registry",
        ),
        (
            format!("{disable}\n# Hidden registry\n\n{paragraph}"),
            vec![paragraph],
            paragraph,
            4,
            paragraph,
        ),
        (
            format!("# Our registry\n\n{disable}\n{paragraph}"),
            vec!["Our registry"],
            "Our registry",
            1,
            "Our registry",
        ),
        (
            "# Products\n\nEach entry in our\nregistry describes one product.".into(),
            vec!["Products", paragraph],
            paragraph,
            3,
            "Each entry in our",
        ),
    ] {
        let host = Arc::new(Glossary::default());
        let client =
            OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test").unwrap();
        let rule = common::rule(
            "omnicaliber/ubiquitous-language-decision-model",
            json!({"language":{"glossary":"Use catalog instead of registry.", "threshold":0.9}}),
        );
        let report = evaluated_report(
            lint_async(
                &Document::parse(&source),
                &[rule],
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        assert!(report.execution_errors().is_empty());
        let requests = host.0.lock().unwrap();
        assert_eq!(requests.len(), candidates.len(), "{source}");
        for candidate in &candidates {
            assert!(
                requests.iter().any(|state| state["candidate"] == *candidate
                    && state["context"] == candidates.join(" ")),
                "{requests:?}"
            );
        }
        assert_eq!(report.findings().len(), 1);
        let finding = &report.findings()[0];
        assert!(finding.message.contains(&format!("{quote:?}")));
        assert_eq!(finding.primary().line, line);
        let start = source.find(fragment).unwrap();
        assert_eq!(finding.primary().span, start..start + fragment.len());
    }
}

#[tokio::test]
async fn language_threshold_mapping_context_and_duplicate_selection() {
    for (score, expected) in [(0.899, 0), (0.9, 1), (1.0, 1)] {
        let (url, requests, worker) = server(vec![(
            200,
            "",
            json!({
                "answers":{"terminology":{"type":"noul","noul":score}}
            }),
        )]);
        let client =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let source = "Café **checks** &amp; rules are interchangeable.";
        let document = Document::parse(source);
        let report = lint_async(
            &document,
            &[language_rule(0.9), language_rule(0.9)],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await;
        let report = evaluated_report(report);
        worker.join().unwrap();
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), expected);
        if let Some(finding) = report.findings().first() {
            assert_eq!(&source[finding.primary().span.clone()], "Café ");
            assert_eq!(
                finding.rule_id,
                "omnicaliber/ubiquitous-language-decision-model"
            );
            assert!(
                finding
                    .message
                    .contains("Café checks & rules are interchangeable.")
            );
        }
        let captured = requests.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(
            captured[0]["state"]["candidate"],
            "Café checks & rules are interchangeable."
        );
        assert_eq!(
            captured[0]["state"]["candidate"],
            captured[0]["state"]["context"]
        );
        assert!(
            captured[0]["state"]["glossary"]
                .as_str()
                .unwrap()
                .contains("reusable definition")
        );
    }
}

#[tokio::test]
async fn language_omits_suppressed_and_code_content_from_requests() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/ubiquitous-language-decision-model -->\nHidden sentence.\n\nVisible sentence.\n\n```\nSecret code.\n```";
    let report = lint_async(
        &Document::parse(source),
        &[language_rule(0.9)],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    worker.join().unwrap();
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0]["state"]["candidate"], "Visible sentence.");
    assert_eq!(captured[0]["state"]["context"], "Visible sentence.");
}

#[tokio::test]
async fn language_empty_or_fully_suppressed_prose_makes_no_requests() {
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap();
    for source in [
        "",
        "```\nCode only.\n```",
        "<!-- omnicaliber-disable omnicaliber/ubiquitous-language-decision-model -->\nHidden.",
    ] {
        let report = lint_async(
            &Document::parse(source),
            &[language_rule(0.9)],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await;
        let report = evaluated_report(report);
        assert!(
            report.execution_errors().is_empty(),
            "{:?}",
            report.execution_errors()
        );
        assert!(report.findings().is_empty());
    }
}

#[tokio::test]
async fn language_retains_findings_on_provider_failure() {
    let (url, _, worker) = server(vec![
        (200, "", json!("echo")),
        (200, "", json!({"answers":{}})),
    ]);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            concurrency: 1,
            ..Default::default()
        },
        &url,
    )
    .unwrap();
    let report = lint_async(
        &Document::parse("A check is a reusable rule.\n\nAnother—sentence."),
        &[
            language_rule(0.9),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    worker.join().unwrap();
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(report.findings().len(), 2);
    assert_eq!(
        report.findings()[0].rule_id,
        "omnicaliber/ubiquitous-language-decision-model"
    );
    assert_eq!(report.findings()[1].rule_id, "omnicaliber/no-em-dash");
}

#[tokio::test]
async fn language_requires_async_provider_and_valid_policy() {
    let document = Document::parse("Text.");
    assert!(common::lint(&document, &[language_rule(0.9)]).is_err());
    assert!(common::lint_prose(&document, &[language_rule(0.9)]).is_err());
    let report = lint_async(
        &document,
        &[language_rule(0.9)],
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(report.findings().is_empty());
    for threshold in [f64::NAN, f64::INFINITY, 0.0, -0.1, 1.1] {
        let error = common::registry()
            .configure(
                "omnicaliber/ubiquitous-language-decision-model",
                json!({"language":{"glossary":"Rule means definition.","threshold":threshold}}),
            )
            .unwrap_err();
        assert!(error.contains("threshold"));
    }
}

#[tokio::test]
async fn language_shared_prose_maps_html_entities() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "<p>&#67;af&#233; rules are checks.</p>";
    let document = omnicaliber_core::artifacts::html::Document::parse(source).unwrap();
    let report = omnicaliber_core::semantic::lint_prose_async(
        &document,
        &[language_rule(0.9)],
        Some(&client),
    )
    .await;
    let report = evaluated_report(report);
    worker.join().unwrap();
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        &source[report.findings()[0].primary().span.clone()],
        "&#67;af&#233; rules are checks."
    );
    assert_eq!(
        requests.lock().unwrap()[0]["state"]["candidate"],
        "Café rules are checks."
    );
}

fn account(limit: f64, planning: bool) -> omnicaliber_core::accounting::Account {
    use omnicaliber_core::accounting::{Account, Assumptions};
    Account::new(
        Assumptions::parse(&format!(
            r"{{
        source: 'test prices', budget_usd: {limit}, models: {{
            'typesafe/jev-1.14': {{ per_request: 1, input_per_million: 0,
                output_per_million: 0, bytes_per_token: 4, output_tokens: 0 }}
        }}
    }}"
        ))
        .unwrap(),
        planning,
    )
    .unwrap()
}

fn assert_zero_spend(report: &omnicaliber_core::accounting::Report) {
    let ledger = serde_json::to_value(report).unwrap();
    for field in ["estimated_usd", "reported_usd", "accounted_usd"] {
        assert_eq!(ledger[field].to_string(), "0.0", "{field}");
    }
}

#[test]
fn accounting_serializes_empty_totals_as_positive_zero() {
    assert_zero_spend(&account(0.0, false).report().unwrap());
    let plan = account(0.0, true).report().unwrap();
    assert_zero_spend(&plan);
    let optimization = serde_json::to_value(plan.optimization).unwrap();
    for field in [
        "full_estimated_usd",
        "optimized_estimated_usd",
        "estimated_savings_usd",
    ] {
        assert_eq!(optimization[field].to_string(), "0.0", "{field}");
    }
}

#[tokio::test]
async fn accounting_preserves_small_charges() {
    let cost = 1.234_567_89e-18;
    let (url, _, worker) = server(vec![(
        200,
        "",
        json!({"answers":{"test":{"type":"noul","noul":0.5}},"usage":{"cost":cost}}),
    )]);
    let account = account(1.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    evaluated(client.decide(json!("one"), &questions()).await.unwrap());
    worker.join().unwrap();
    let ledger = serde_json::to_value(account.report().unwrap()).unwrap();
    assert_eq!(ledger["reported_usd"], json!(cost));
    assert_eq!(ledger["accounted_usd"], json!(cost));
}

#[tokio::test]
async fn accounting_reconciles_discount_and_zero_before_next_admission() {
    let (url, requests, worker) = server(vec![
        (
            200,
            "",
            json!({"answers":{"test":{"type":"noul","noul":0.5}},"usage":{"cost":0.25,"input_tokens":100,"cached_tokens":80}}),
        ),
        (
            200,
            "",
            json!({"answers":{"test":{"type":"noul","noul":0.5}},"usage":{"cost":0}}),
        ),
    ]);
    let account = account(1.25, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    evaluated(client.decide(json!("one"), &questions()).await.unwrap());
    evaluated(
        client
            .clone()
            .decide(json!("two"), &questions())
            .await
            .unwrap(),
    );
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    let report = account.report().unwrap();
    assert!((report.reported_usd - 0.25).abs() < f64::EPSILON);
    assert!((report.estimated_usd - 2.0).abs() < f64::EPSILON);
    assert_eq!(report.entries[1].reported_usd, Some(0.0));
    assert_eq!(
        report.entries[0].usage.as_ref().unwrap()["cached_tokens"],
        80
    );
}

#[tokio::test]
async fn accounting_retains_unknown_retry_cost_and_refuses_next_attempt() {
    let (url, requests, worker) = server(vec![(500, "Retry-After: 0\r\n", json!({}))]);
    let account = account(1.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    assert!(
        client
            .decide(json!("one"), &questions())
            .await
            .unwrap_err()
            .contains("budget exhausted")
    );
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    let report = account.report().unwrap();
    assert_eq!(report.entries[0].reported_usd, None);
    assert_eq!(serde_json::to_string(&report.reported_usd).unwrap(), "0.0");
    assert!((report.accounted_usd - 1.0).abs() < f64::EPSILON);
    assert_eq!(report.budget_skipped, 1);
}

#[tokio::test]
async fn planning_never_connects_and_ignores_admission_limit() {
    let account = account(0.0, true);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(account.clone())
    .unwrap();
    assert_eq!(
        client.decide(json!("one"), &questions()).await.unwrap(),
        DecisionOutcome::Planned
    );
    assert_eq!(
        client.decide(json!("two"), &BTreeMap::new()).await.unwrap(),
        DecisionOutcome::Planned
    );
    assert_eq!(account.report().unwrap().entries.len(), 1);
}

#[tokio::test]
async fn malformed_answers_still_record_reported_charge() {
    let (url, _, worker) = server(vec![(200, "", json!({"usage":{"cost":0.1}}))]);
    let account = account(1.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    assert!(client.decide(json!("one"), &questions()).await.is_err());
    worker.join().unwrap();
    assert!((account.report().unwrap().reported_usd - 0.1).abs() < f64::EPSILON);
}

#[tokio::test]
async fn concurrent_attempts_share_budget_and_transport_failure_keeps_reservation() {
    let account = account(1.0, false);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(account.clone())
    .unwrap();
    let q = questions();
    let (first, second) = tokio::join!(
        client.decide(json!("one"), &q),
        client.decide(json!("two"), &q)
    );
    assert!(first.is_err());
    assert!(second.is_err());
    let report = account.report().unwrap();
    assert_eq!(report.entries.len(), 1);
    assert!((report.accounted_usd - 1.0).abs() < f64::EPSILON);
    assert_eq!(report.budget_skipped, 1);
    assert!(!report.entries[0].response_received);
}

#[test]
fn assumptions_reject_invalid_prices_and_unknown_fields() {
    use omnicaliber_core::accounting::Assumptions;
    let source = include_str!("../examples/budget.json5");
    assert!(Assumptions::parse(source).is_ok());
    for bad in [
        source.replace("bytes_per_token: 4", "bytes_per_token: 0"),
        source.replace("per_request: 0", "per_request: -1"),
        source.replace("per_request: 0", "per_request: Infinity"),
        source.replace("budget_usd:", "typo:"),
    ] {
        assert!(Assumptions::parse(&bad).is_err());
    }
}

#[tokio::test]
async fn truncated_response_body_remains_unreceived_and_reserved() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/decisions", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        loop {
            let mut buffer = [0; 4096];
            let count = socket.read(&mut buffer).unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
            if let Some(index) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..index]).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                if request.len() >= index + 4 + length {
                    break;
                }
            }
        }
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"usage\":").unwrap();
    });
    let account = account(1.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    assert!(client.decide(json!("one"), &questions()).await.is_err());
    worker.join().unwrap();
    let report = account.report().unwrap();
    assert_eq!(report.entries.len(), 1);
    assert!(!report.entries[0].response_received);
    assert_eq!(report.entries[0].reported_usd, None);
    assert!((report.accounted_usd - 1.0).abs() < f64::EPSILON);
}

struct CacheDirectory(std::path::PathBuf);
impl CacheDirectory {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("lint-decision-cache-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
    async fn open(&self, namespace: &str) -> omnicaliber_core::decision_cache::DecisionCache {
        omnicaliber_core::decision_cache::DecisionCache::open(
            self.0.join("decisions.sqlite3"),
            Duration::from_secs(3600),
            namespace,
        )
        .await
        .unwrap()
    }
}
impl Drop for CacheDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn cache_reuses_negative_answers_after_key_rotation_without_budget() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(
        200,
        "",
        json!({"answers":{"test":{"type":"noul","noul":0.0}}, "usage":{"cost":0.025}}),
    )]);
    let first = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await);
    let question = questions();
    let expected = first
        .decide(json!({"sentence":"Fine."}), &question)
        .await
        .unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    worker.join().unwrap();
    drop(first);
    // The server has stopped, and this fresh client cannot spend any money.
    let ledger = account(0.0, false);
    let reopened = directory
        .open("test")
        .await
        .track_utilization()
        .await
        .unwrap();
    let second = OpenRouter::with_endpoint("rotated-test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(reopened.clone())
        .with_account(ledger.clone())
        .unwrap();
    assert_eq!(
        second
            .decide(json!({"sentence":"Fine."}), &question)
            .await
            .unwrap(),
        expected
    );
    assert!(ledger.report().unwrap().entries.is_empty());
    let report = ledger.report().unwrap();
    assert_eq!(report.cached_decisions, 1);
    assert_eq!(report.cache_savings.estimated_savings_usd, Some(0.025));
    assert_eq!(report.reuse[0].estimated_savings_usd, Some(0.025));
    let stats = reopened.savings().unwrap();
    assert_eq!(stats.hits, 1);
    assert_eq!(stats.estimated_savings_usd, Some(0.025));
    assert_eq!(stats.hit_rate_percent, Some(100.0));
    assert_eq!(stats.savings_percent, Some(100.0));
    assert_eq!(
        second
            .decide(json!({"sentence":"Fine."}), &question)
            .await
            .unwrap(),
        expected
    );
    let usage = reopened.utilization().unwrap().unwrap();
    assert_eq!(usage.starting_entries, 1);
    assert_eq!(usage.reused_entries, 1);
    assert_eq!(usage.utilization_percent, Some(100.0));
}

#[tokio::test]
async fn starting_inventory_counts_distinct_disk_hits_across_namespaces() {
    let directory = CacheDirectory::new();
    let response = |cost: f64| {
        (
            200,
            "",
            json!({
                "answers": {"test": {"type": "noul", "noul": 0.5}},
                "usage": {"cost": cost}
            }),
        )
    };
    let (url, requests, worker) = server(vec![response(0.25), response(0.5), response(0.125)]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    for namespace in ["test", "other"] {
        let client = provider.clone().with_cache(directory.open(namespace).await);
        evaluated(client.decide(json!({"id": 1}), &questions()).await.unwrap());
    }
    let cache = directory
        .open("test")
        .await
        .track_utilization()
        .await
        .unwrap();
    let client = provider.with_cache(cache.clone());
    for id in [1, 1, 2, 2] {
        evaluated(
            client
                .decide(json!({"id": id}), &questions())
                .await
                .unwrap(),
        );
    }
    assert_eq!(requests.lock().unwrap().len(), 3);
    worker.join().unwrap();
    let stats = cache.savings().unwrap();
    assert_eq!(stats.hits, 3);
    assert_eq!(stats.misses, 1);
    assert_eq!(stats.hit_rate_percent, Some(75.0));
    assert_eq!(stats.savings_percent, Some(0.625 / 0.75 * 100.0));
    let usage = cache.utilization().unwrap().unwrap();
    assert_eq!(usage.starting_entries, 2);
    assert_eq!(usage.reused_entries, 1);
    assert_eq!(usage.utilization_percent, Some(50.0));
}

#[tokio::test]
async fn cache_coalesces_concurrent_identical_requests() {
    let diagnostics = omnicaliber_core::cache_diagnostics::Diagnostics::new([7; 32], "private.md");
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let ledger = account(1.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await)
        .with_cache_diagnostics(diagnostics.clone())
        .with_account(ledger.clone())
        .unwrap();
    let question = questions();
    let contexts: Vec<_> = (0..12)
        .map(|index| {
            omnicaliber_core::accounting::RequestContext::new(
                format!("file-{index}"),
                format!("rule-{index}"),
            )
        })
        .collect();
    let results = futures_util::future::join_all(contexts.iter().map(|context| {
        client.decide_with_context(context, json!({"sentence":"Same."}), &question)
    }))
    .await;
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(ledger.report().unwrap().entries.len(), 1);
    let report = ledger.report().unwrap();
    assert_eq!(report.cached_decisions, 11);
    assert_eq!(report.cache_savings.estimated_savings_usd, Some(11.0));
    assert_eq!(report.cache_savings.unpriced_hits, 0);
    assert_eq!(report.cache_savings.misses, 1);
    assert_eq!(
        report.cache_savings.hit_rate_percent,
        Some(11.0 / 12.0 * 100.0)
    );
    let report = diagnostics.report();
    let events = report["events"].as_array().unwrap();
    assert_eq!(events.iter().filter(|e| e["kind"] == "answer").count(), 12);
    let prices: Vec<_> = events.iter().filter(|e| e["kind"] == "price").collect();
    assert_eq!(prices.len(), 1);
    assert_eq!(prices[0]["usd"], 1.0);
    assert_eq!(events.iter().filter(|e| e["kind"] == "attempt").count(), 1);
    assert_eq!(
        events
            .iter()
            .filter(|e| e["outcome"] == "shared_hit")
            .count(),
        11
    );
    for secret in ["private.md", "test-key", "Same.", "file-0", &url] {
        assert!(!report.to_string().contains(secret));
    }
    worker.join().unwrap();
}

#[tokio::test]
async fn host_cache_identity_separates_deployments() {
    use omnicaliber_core::decisions::transport::{
        DecisionResponse, DecisionTransport, TransportFuture,
    };

    struct Host(f64);
    impl DecisionTransport for Host {
        fn post(&self, _: Value) -> TransportFuture<'_> {
            let answer = json!({"answers":{"test":{"type":"noul","noul":self.0}}});
            Box::pin(async move {
                Ok(DecisionResponse {
                    status: 200,
                    retry_after: None,
                    body: Box::pin(async move { Some(answer.to_string().into_bytes()) }),
                })
            })
        }
    }

    let directory = CacheDirectory::new();
    let cache = directory.open("test").await;
    let ledger = account(2.0, false);
    for (deployment, live, expected) in [("a", 0.1, 0.1), ("b", 0.9, 0.9), ("a", 0.5, 0.1)] {
        let client = OpenRouter::with_transport(
            OpenRouterConfig::default(),
            Arc::new(Host(live)),
            deployment,
        )
        .unwrap()
        .with_cache(cache.clone())
        .with_account(ledger.clone())
        .unwrap();
        let answers = evaluated(
            client
                .decide(json!({"sentence":"Same."}), &questions())
                .await
                .unwrap(),
        );
        assert_eq!(answers.get("test"), Some(&expected));
    }
    let report = ledger.report().unwrap();
    assert_eq!(report.entries.len(), 2);
    assert_eq!(report.cached_decisions, 1);
}

fn changed_inputs(prior: &Value, report: &Value) -> std::collections::BTreeSet<String> {
    let inputs = &report["events"][0]["inputs"];
    let previous = prior["events"][0]["inputs"].as_object().unwrap();
    assert_eq!(inputs.as_object().unwrap().len(), previous.len());
    previous
        .keys()
        .filter(|k| previous[*k] != inputs[*k])
        .cloned()
        .collect()
}

#[tokio::test]
async fn cache_keys_cover_questions_context_model_namespace_and_endpoint() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(200, "", json!("echo")); 5]);
    let study = || omnicaliber_core::cache_diagnostics::Diagnostics::new([7; 32], "private.md");
    let first = study();
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await)
        .with_artifact("private.md")
        .with_cache_diagnostics(first.clone());
    let state = json!({"candidate":"Same.", "context":"Before.", "glossary":"Rule"});
    evaluated(client.decide(state.clone(), &questions()).await.unwrap());
    let prior = first.report();
    let second = study();
    let client = client.with_cache_diagnostics(second.clone());
    let changed_question =
        BTreeMap::from([("test".into(), NoulQuestion::new("Different instructions"))]);
    evaluated(
        client
            .decide(state.clone(), &changed_question)
            .await
            .unwrap(),
    );
    let report = second.report();
    assert_eq!(
        changed_inputs(&prior, &report),
        ["questions", "request"].map(String::from).into()
    );
    assert_eq!(report["events"][1]["outcome"], "absent");
    let third = study();
    let client = client.with_cache_diagnostics(third.clone());
    evaluated(
        client
            .decide(
                json!({"candidate":"Same.", "context":"After.", "glossary":"Rule"}),
                &questions(),
            )
            .await
            .unwrap(),
    );
    let report = third.report();
    assert_eq!(
        changed_inputs(&prior, &report),
        ["context", "request", "state"].map(String::from).into()
    );
    for secret in [
        "After.",
        "Before.",
        "Same.",
        "private.md",
        "Different instructions",
    ] {
        assert!(!report.to_string().contains(secret));
    }
    let model = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            model: "other-model".into(),
            ..OpenRouterConfig::default()
        },
        &url,
    )
    .unwrap()
    .with_cache(directory.open("test").await);
    evaluated(model.decide(state.clone(), &questions()).await.unwrap());
    evaluated(
        client
            .clone()
            .with_cache(directory.open("new-generation").await)
            .decide(state.clone(), &questions())
            .await
            .unwrap(),
    );
    let repeated = third.report();
    let decisions: Vec<_> = repeated["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "decision")
        .collect();
    assert_eq!(decisions.len(), 2);
    assert_ne!(
        decisions[0]["inputs"]["namespace"],
        decisions[1]["inputs"]["namespace"]
    );
    assert_eq!(requests.lock().unwrap().len(), 5);
    worker.join().unwrap();
    let (other_url, other_requests, other_worker) = server(vec![(200, "", json!("echo"))]);
    let other = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &other_url)
        .unwrap()
        .with_cache(directory.open("test").await);
    evaluated(other.decide(state, &questions()).await.unwrap());
    assert_eq!(other_requests.lock().unwrap().len(), 1);
    other_worker.join().unwrap();
}

#[tokio::test]
async fn cache_never_stores_errors_or_planning_placeholders() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![
        (200, "", json!({"answers":{}})),
        (200, "", json!("echo")),
    ]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await);
    let state = json!({"sentence":"Same."});
    let plan = client.clone().with_account(account(0.0, true)).unwrap();
    assert_eq!(
        plan.decide(state.clone(), &questions()).await.unwrap(),
        DecisionOutcome::Planned
    );
    assert!(client.decide(state.clone(), &questions()).await.is_err());
    assert!(evaluated(client.decide(state.clone(), &questions()).await.unwrap())["test"] > 0.9);
    // Planning must ignore a real cached answer too.
    assert_eq!(
        plan.decide(state, &questions()).await.unwrap(),
        DecisionOutcome::Planned
    );
    assert_eq!(requests.lock().unwrap().len(), 2);
    worker.join().unwrap();
}

#[tokio::test]
async fn cached_sentence_judgments_survive_edits_with_current_locations() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(200, "", json!("echo")); 3]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await);
    let before = Document::parse("First sentence. Second sentence.");
    let after = Document::parse("Changed first sentence. **Second** sentence.");
    assert!(
        evaluated_report(
            lint_async(
                &before,
                &[common::rule(
                    "omnicaliber/unslop-decision-model",
                    serde_json::json!({})
                )],
                Services::new(Some(&client)),
                &Cancellation::default()
            )
            .await
        )
        .execution_errors()
        .is_empty()
    );
    let incremental = lint_async(
        &after,
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let incremental = evaluated_report(incremental);
    assert!(incremental.execution_errors().is_empty());
    assert_eq!(requests.lock().unwrap().len(), 3);
    worker.join().unwrap();
    let (fresh_url, _, fresh_worker) = server(vec![(200, "", json!("echo")); 2]);
    let fresh_client =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &fresh_url).unwrap();
    let fresh = lint_async(
        &after,
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        Services::new(Some(&fresh_client)),
        &Cancellation::default(),
    )
    .await;
    let fresh = evaluated_report(fresh);
    assert_eq!(
        format!("{:?}", incremental.findings()),
        format!("{:?}", fresh.findings())
    );
    fresh_worker.join().unwrap();
}

#[tokio::test]
async fn cache_ignores_object_order_and_credentials_but_preserves_arrays_and_text() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let cache = directory.open("test").await;
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(cache.clone());
    let state = json!({"nested":{"a":1,"b":2},"ordered":[1,2],"glossary":"Before"});
    evaluated(client.decide(state.clone(), &questions()).await.unwrap());
    assert_eq!(requests.lock().unwrap().len(), 1);
    worker.join().unwrap();
    let ledger = account(0.0, false);
    let limited = client.with_account(ledger.clone()).unwrap();
    let reordered =
        serde_json::from_str(r#"{"glossary":"Before","ordered":[1,2],"nested":{"b":2,"a":1}}"#)
            .unwrap();
    evaluated(limited.decide(reordered, &questions()).await.unwrap());
    for changed in [
        json!({"nested":{"a":1,"b":2},"ordered":[2,1],"glossary":"Before"}),
        json!({"nested":{"a":1,"b":2},"ordered":[1,2],"glossary":"After"}),
    ] {
        assert!(
            limited
                .decide(changed, &questions())
                .await
                .unwrap_err()
                .contains("budget exhausted")
        );
    }
    let rotated = OpenRouter::with_endpoint("rotated-test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(cache)
        .with_account(ledger.clone())
        .unwrap();
    evaluated(rotated.decide(state, &questions()).await.unwrap());
    let report = ledger.report().unwrap();
    assert_eq!(report.cached_decisions, 2);
    assert_eq!(report.cache_savings.unpriced_hits, 2);
    assert_eq!(report.cache_savings.savings_percent, None);
    assert_eq!(report.cache_savings.misses, 2);
    assert_eq!(report.cache_savings.estimated_savings_usd, None);
    assert_eq!(ledger.report().unwrap().budget_skipped, 2);
}

#[tokio::test]
async fn broken_cache_does_not_silently_trigger_paid_work() {
    let diagnostics = omnicaliber_core::cache_diagnostics::Diagnostics::new([7; 32], "private.md");
    let directory = CacheDirectory::new();
    let cache = directory.open("test").await;
    std::fs::write(directory.0.join("decisions.sqlite3"), b"broken database").unwrap();
    let ledger = account(10.0, false);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1/decisions",
    )
    .unwrap()
    .with_cache(cache)
    .with_cache_diagnostics(diagnostics.clone())
    .with_account(ledger.clone())
    .unwrap();
    let error = client
        .decide(json!({"sentence":"Text."}), &questions())
        .await
        .unwrap_err();
    assert!(error.contains("decision cache"), "{error}");
    assert!(ledger.report().unwrap().entries.is_empty());
    let report = diagnostics.report();
    let events = report["events"].as_array().unwrap();
    assert!(events.iter().any(|e| e["outcome"] == "lookup_error"));
    assert!(!events.iter().any(|e| e["kind"] == "attempt"));
}

#[tokio::test]
async fn invalid_cached_probability_is_an_error_without_paid_work() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await);
    let state = json!({"sentence":"Same."});
    evaluated(client.decide(state.clone(), &questions()).await.unwrap());
    assert_eq!(requests.lock().unwrap().len(), 1);
    worker.join().unwrap();
    drop(client);

    let database = rusqlite::Connection::open(directory.0.join("decisions.sqlite3")).unwrap();
    let stored: String = database
        .query_row("SELECT value FROM decisions_v1", [], |row| row.get(0))
        .unwrap();
    let mut stored: Value = serde_json::from_str(&stored).unwrap();
    assert!(stored["snapshot_namespace"].is_string());
    stored["answers"]["test"] = json!(2.0);
    database
        .execute("UPDATE decisions_v1 SET value = ?1", [stored.to_string()])
        .unwrap();
    drop(database);

    let ledger = account(10.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("test").await)
        .with_account(ledger.clone())
        .unwrap();
    let error = client.decide(state, &questions()).await.unwrap_err();
    assert_eq!(error, "invalid decision cache entry");
    assert!(ledger.report().unwrap().entries.is_empty());
    assert_eq!(ledger.report().unwrap().cached_decisions, 0);
}

#[tokio::test]
async fn image_review_sends_pixels_and_uses_whole_image_evidence() {
    use omnicaliber_core::visual::Image;
    use rules_standard::evaluation::visual::check_image;
    let bytes = resvg::tiny_skia::Pixmap::new(32, 16)
        .unwrap()
        .encode_png()
        .unwrap();
    let image = Image::from_png(bytes.clone()).unwrap();
    assert_eq!(image.dimensions(), (32, 16));
    let (url, requests, worker) = server(vec![(
        200,
        "",
        json!({"answers": {
            "overlapping_text": {"type": "noul", "noul": 0.8},
            "clipped_text": {"type": "noul", "noul": 0.799},
            "malformed_anatomy": {"type": "noul", "noul": 0.95}
        }}),
    )]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let findings = evaluated(check_image(&image, &client).await.unwrap());
    worker.join().unwrap();
    // The check emits every judgment with its probability, in check order,
    // including the 0.799 one below the default threshold; the host policy, not
    // the check, decides what to hide and gate.
    assert_eq!(findings.len(), 3);
    assert_eq!(findings[0].finding_code, "overlapping_text");
    assert_eq!(findings[1].finding_code, "clipped_text");
    assert_eq!(findings[2].finding_code, "malformed_anatomy");
    assert!(
        requests.lock().unwrap()[0]["questions"]
            .get("pie_chart")
            .is_none()
    );
    assert!((findings[1].probability - 0.799).abs() < f64::EPSILON);
    assert_eq!(findings[0].bounds.width, 32);
    assert_eq!(findings[0].bounds.height, 16);
    let requests = requests.lock().unwrap();
    let url = requests[0]["state"][1]["image_url"]["url"]
        .as_str()
        .unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(url.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap(),
        bytes
    );
    assert!(
        requests[0]["questions"]["malformed_anatomy"]["instructions"]
            .as_str()
            .unwrap()
            .contains("intentional stylization")
    );
}

#[tokio::test]
async fn image_review_never_turns_missing_answers_into_a_clean_pass() {
    use omnicaliber_core::visual::Image;
    use rules_standard::evaluation::visual::check_image;
    assert!(Image::from_png(b"not a PNG".to_vec()).is_err());
    let image = Image::from_png(
        resvg::tiny_skia::Pixmap::new(1, 1)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let (url, _, worker) = server(vec![(200, "", json!({"answers": {}}))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    assert!(check_image(&image, &client).await.is_err());
    worker.join().unwrap();
}

fn evaluated_report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    assert!(!outcome.planned(), "expected evaluated results");
    outcome.into_artifacts().remove(0)
}

fn evaluated<T>(outcome: DecisionOutcome<T>) -> T {
    match outcome {
        DecisionOutcome::Evaluated(value) => value,
        DecisionOutcome::Planned => panic!("expected evaluated decisions"),
    }
}

#[tokio::test]
async fn planned_prose_is_never_an_evaluated_clean_report() {
    use omnicaliber_core::execution::lint_document;

    let ledger = account(0.0, true);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap();
    let document = Document::parse("Visible — sentence. Another sentence.");
    let outcome = lint_document(
        &document,
        &[
            common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
            language_rule(0.9),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/no-em-dash");
    assert_eq!(ledger.report().unwrap().entries.len(), 4);
    for source in [
        "",
        "<!-- omnicaliber-disable omnicaliber/unslop-decision-model omnicaliber/ubiquitous-language-decision-model -->\nHidden.",
    ] {
        let outcome = lint_async(
            &Document::parse(source),
            &[
                common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
                language_rule(0.9),
            ],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await;
        let report = outcome;
        assert!(report.planned());
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        let report = report.into_artifacts().remove(0);
        assert!(report.execution_errors().is_empty());
        assert!(report.findings().is_empty());
    }
    assert_eq!(ledger.report().unwrap().entries.len(), 4);
    assert!(
        common::registry()
            .configure(
                "omnicaliber/ubiquitous-language-decision-model",
                json!({"language":{"glossary":"Rule means definition.","threshold":0.0}}),
            )
            .is_err()
    );
    assert_eq!(ledger.report().unwrap().entries.len(), 4);
}

#[tokio::test]
async fn planned_visual_checks_have_no_judgments() {
    use omnicaliber_core::visual::Image;
    use rules_standard::evaluation::visual::check_image;
    let ledger = account(0.0, true);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap();
    let png = resvg::tiny_skia::Pixmap::new(2, 2)
        .unwrap()
        .encode_png()
        .unwrap();
    let image = Image::from_png(png).unwrap();
    assert!(matches!(
        check_image(&image, &client).await.unwrap(),
        DecisionOutcome::Planned
    ));
    let document = omnicaliber_core::artifacts::svg::Document::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="5" height="5"/></svg>"#,
    ).unwrap();
    let outcome = omnicaliber_core::execution::lint_svg(
        &document,
        &[
            common::rule(
                "omnicaliber/svg-visual-decision-model",
                serde_json::json!({}),
            ),
            common::rule("omnicaliber/svg-viewbox", serde_json::json!({})),
        ],
        Some(&client),
    )
    .await;
    let report = outcome;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/svg-viewbox");
    assert_eq!(ledger.report().unwrap().entries.len(), 2);
}

#[tokio::test]
async fn empty_execution_is_evaluated_without_a_request() {
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap();
    assert!(evaluated(client.decide(json!({}), &BTreeMap::new()).await.unwrap()).is_empty());
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "concurrent-accounting test already at the line cap; threading the cancellation parameter (ADR 0028) adds one line"
)]
async fn accounting_attributes_concurrent_rules_retries_and_reuse() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![
        (503, "Retry-After: 0\r\n", json!({"usage": {"cost": 0.25}})),
        (200, "", json!("echo")),
        (200, "", json!("echo")),
    ]);
    let ledger = account(10.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(ledger.clone())
        .unwrap()
        .with_cache(directory.open("attribution").await);
    let a = client.clone().with_artifact("a.md");
    let b = client.clone().with_artifact("b.md");
    let document = Document::parse("Private sentence.");
    let rules = [
        common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
        common::rule(
            "omnicaliber/ubiquitous-language-decision-model",
            serde_json::json!({"language": rules_standard::evaluation::language::LanguagePolicy {
                candidate_contains: Vec::new(),
                require_match: false,
                batch_size: 1,
                context_radius: None,
                glossary: "Private glossary.".into(),
                threshold: 0.9,
            }}),
        ),
    ];
    let cancel = Cancellation::default();
    let (a_result, b_result) = tokio::join!(
        lint_async(&document, &rules, Services::new(Some(&a)), &cancel),
        lint_async(&document, &rules, Services::new(Some(&b)), &cancel),
    );
    assert!(evaluated_report(a_result).execution_errors().is_empty());
    assert!(evaluated_report(b_result).execution_errors().is_empty());
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 3);
    let report = ledger.report().unwrap();
    assert_eq!(report.entries.len(), 3);
    assert_eq!(report.cached_decisions, 2);
    assert_eq!(report.cache_savings.estimated_savings_usd, Some(2.0));
    assert_eq!(report.cache_savings.misses, 2);
    assert_eq!(report.cache_savings.hit_rate_percent, Some(50.0));
    assert_eq!(
        report.cache_savings.savings_percent,
        Some(2.0 / 4.25 * 100.0)
    );
    assert!((report.accounted_usd - 2.25).abs() < f64::EPSILON);
    let retry = report
        .entries
        .iter()
        .find(|entry| entry.attempt == 1)
        .unwrap();
    assert!(
        report
            .entries
            .iter()
            .any(|entry| entry.attempt == 0 && entry.context == retry.context)
    );
    for rule in [
        "omnicaliber/unslop-decision-model",
        "omnicaliber/ubiquitous-language-decision-model",
    ] {
        let owner = &report
            .entries
            .iter()
            .find(|entry| entry.context.rule_id == rule)
            .unwrap()
            .context;
        let reuse = report
            .reuse
            .iter()
            .find(|reuse| reuse.context.rule_id == rule)
            .unwrap();
        assert_eq!(reuse.origin.as_ref(), Some(owner));
        assert_ne!(reuse.context.request_id, owner.request_id);
        assert_ne!(reuse.context.artifact, owner.artifact);
        assert!(matches!(owner.artifact.as_str(), "a.md" | "b.md"));
        assert!(matches!(reuse.context.artifact.as_str(), "a.md" | "b.md"));
    }
    let serialized = serde_json::to_string(&report).unwrap();
    for secret in ["Private sentence", "Private glossary", "test-key"] {
        assert!(!serialized.contains(secret));
    }
    // Memory hits retain an origin; a fresh disk reader gets no historical identity or spend.
    let c = client.with_artifact("c.md");
    assert!(
        evaluated_report(
            lint_async(
                &document,
                &rules,
                Services::new(Some(&c)),
                &Cancellation::default()
            )
            .await
        )
        .execution_errors()
        .is_empty()
    );
    assert_eq!(ledger.report().unwrap().entries.len(), 3);
    assert_eq!(ledger.report().unwrap().reuse.len(), 4);
    let fresh_ledger = account(0.0, false);
    let fresh = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(fresh_ledger.clone())
        .unwrap()
        .with_cache(directory.open("attribution").await)
        .with_artifact("d.md");
    assert!(
        evaluated_report(
            lint_async(
                &document,
                &rules,
                Services::new(Some(&fresh)),
                &Cancellation::default()
            )
            .await
        )
        .execution_errors()
        .is_empty()
    );
    let fresh_report = fresh_ledger.report().unwrap();
    assert!(fresh_report.entries.is_empty());
    assert_zero_spend(&fresh_report);
    assert_eq!(fresh_report.reuse.len(), 2);
    assert!(
        fresh_report
            .reuse
            .iter()
            .all(|reuse| reuse.context.artifact == "d.md" && reuse.origin.is_none())
    );
    assert_cache_omits_context(&directory);
}

#[tokio::test]
async fn coalesced_failures_keep_each_caller_and_the_paid_origin() {
    let directory = CacheDirectory::new();
    let cache = directory.open("failures").await;
    let (url, requests, worker) = server(vec![(500, "", json!({"usage": {"cost": 0.4}}))]);
    let ledger = account(10.0, false);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 0,
            ..OpenRouterConfig::default()
        },
        &url,
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap()
    .with_cache(cache.clone());
    let a = client.clone().with_artifact("a.md");
    let b = client.with_artifact("b.md");
    let document = Document::parse("Shared sentence.");
    let rules = [common::rule(
        "omnicaliber/unslop-decision-model",
        serde_json::json!({}),
    )];
    let cancel = Cancellation::default();
    let (a_result, b_result) = tokio::join!(
        lint_async(&document, &rules, Services::new(Some(&a)), &cancel),
        lint_async(&document, &rules, Services::new(Some(&b)), &cancel),
    );
    let a_report = evaluated_report(a_result);
    let b_report = evaluated_report(b_result);
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    let report = ledger.report().unwrap();
    assert_eq!(report.entries.len(), 1);
    assert!((report.accounted_usd - 0.4).abs() < f64::EPSILON);
    assert!(report.reuse.is_empty());
    for stats in [report.cache_savings, cache.savings().unwrap()] {
        assert_eq!(stats.misses, 2);
        assert_eq!(stats.hit_rate_percent, Some(0.0));
    }
    for (result, artifact) in [(&a_report, "a.md"), (&b_report, "b.md")] {
        assert_eq!(result.execution_errors().len(), 1);
        let error = &result.execution_errors()[0];
        assert_eq!(error.context.as_ref().unwrap().artifact, artifact);
        assert_eq!(
            error.context.as_ref().unwrap().rule_id,
            "omnicaliber/unslop-decision-model"
        );
        assert_eq!(error.origin.as_deref(), Some(&report.entries[0].context));
        assert!(error.message.contains("500"));
    }
    assert_ne!(
        a_report.execution_errors()[0].context,
        b_report.execution_errors()[0].context
    );
}

#[tokio::test]
async fn planned_and_refused_requests_preserve_context_without_spending() {
    let ledger = account(0.0, true);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1/decisions",
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap()
    .with_artifact("draft.md");
    let context = client.request_context("test-rule");
    assert_eq!(
        client
            .decide_with_context(&context, json!({}), &questions())
            .await
            .unwrap(),
        DecisionOutcome::Planned
    );
    assert_eq!(ledger.report().unwrap().entries[0].context, context);
    let refused = account(0.0, false);
    let client = client.with_account(refused.clone()).unwrap();
    let error = client
        .decide_with_context(&context, json!({}), &questions())
        .await
        .unwrap_err();
    assert_eq!(error.context.as_deref(), Some(&context));
    assert!(error.message.contains("budget exhausted"));
    assert!(refused.report().unwrap().entries.is_empty());
}

fn assert_cache_omits_context(directory: &CacheDirectory) {
    let database = rusqlite::Connection::open(directory.0.join("decisions.sqlite3")).unwrap();
    let stored: String = database
        .query_row("SELECT value FROM decisions_v1 LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!stored.contains("artifact"));
    assert!(!stored.contains("request_id"));
}

struct ImageBackend;
impl omnicaliber_core::ocr::OcrBackend for ImageBackend {
    fn recognize(
        &self,
        bytes: &[u8],
        language: &str,
    ) -> Result<omnicaliber_core::artifacts::image::Document, String> {
        use omnicaliber_core::artifacts::image::{
            BoundingBox, Document, Recognition, RecognizedWord,
        };
        assert_eq!(bytes, image_bytes());
        match language {
            "skip" => panic!("visual-only checks must skip OCR"),
            "fail" => return Err("OCR failed".into()),
            "eng" => {}
            _ => panic!("language was not forwarded"),
        }
        Document::from_recognition(Recognition {
            width: 32,
            height: 16,
            words: vec![RecognizedWord {
                text: "a—b".into(),
                bounds: BoundingBox {
                    x: 1,
                    y: 2,
                    width: 10,
                    height: 5,
                },
                confidence: Some(91.0),
                line: 0,
            }],
        })
    }
}

fn image_bytes() -> Vec<u8> {
    resvg::tiny_skia::Pixmap::new(32, 16)
        .unwrap()
        .encode_png()
        .unwrap()
}

fn image_report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    assert!(!outcome.planned());
    outcome.into_artifacts().remove(0)
}

#[tokio::test]
async fn mixed_image_library_preserves_text_on_visual_failure() {
    use omnicaliber_core::execution::lint_image;

    let (url, _, worker) = server(vec![(200, "", json!({"answers": {}}))]);
    let ledger = account(10.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(ledger.clone())
        .unwrap()
        .with_artifact("image.png");
    let report = image_report(
        lint_image(
            image_bytes(),
            &[
                common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
                common::rule(
                    "omnicaliber/image-visual-decision-model",
                    serde_json::json!({}),
                ),
            ],
            Some((&ImageBackend, "eng")),
            Some(&client),
        )
        .await,
    );
    worker.join().unwrap();
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.completed(), ["omnicaliber/no-em-dash"]);
    assert_eq!(report.findings()[0].primary().span, 1..4);
    let context = report.execution_errors()[0].context.as_deref().unwrap();
    assert_eq!(context.artifact, "image.png");
    assert_eq!(context.rule_id, "omnicaliber/image-visual-decision-model");
    assert_eq!(&ledger.report().unwrap().entries[0].context, context);
    let evidence = &report.findings()[0].primary().evidence;
    let omnicaliber_core::artifacts::evidence::Location::Pixels { bounds, confidence } =
        &evidence.locations()[0]
    else {
        panic!("expected pixels");
    };
    assert_eq!(bounds.x, 1);
    assert_eq!(*confidence, Some(91.0));
    assert!(
        report
            .findings()
            .iter()
            .all(|finding| finding.rule_id != "omnicaliber/image-visual-decision-model")
    );
}

#[tokio::test]
async fn mixed_image_library_retains_visuals_and_reuses_cache_after_ocr_failure() {
    use omnicaliber_core::execution::lint_image;

    let directory = CacheDirectory::new();
    let ledger = account(10.0, false);
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("mixed-image").await)
        .with_account(ledger.clone())
        .unwrap();
    for language in ["fail", "eng"] {
        let report = image_report(
            lint_image(
                image_bytes(),
                &[
                    common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
                    common::rule(
                        "omnicaliber/image-visual-decision-model",
                        serde_json::json!({}),
                    ),
                ],
                Some((&ImageBackend, language)),
                Some(&client),
            )
            .await,
        );
        let visual: Vec<_> = report
            .findings()
            .iter()
            .filter(|finding| finding.rule_id == "omnicaliber/image-visual-decision-model")
            .collect();
        assert_eq!(visual.len(), 3);
        let omnicaliber_core::artifacts::evidence::Location::Pixels { bounds, .. } =
            &visual[0].primary().evidence.locations()[0]
        else {
            panic!("expected pixels");
        };
        assert_eq!((bounds.width, bounds.height), (32, 16));
        if language == "fail" {
            assert_eq!(report.execution_errors().len(), 1);
            assert_eq!(report.execution_errors()[0].message, "OCR failed");
            assert_eq!(
                report.completed(),
                ["omnicaliber/image-visual-decision-model"]
            );
            assert_eq!(report.findings().len(), 3);
        } else {
            assert!(report.execution_errors().is_empty());
            assert_eq!(report.findings().len(), 4);
        }
    }
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(ledger.report().unwrap().entries.len(), 1);
    assert_eq!(ledger.report().unwrap().cached_decisions, 1);
}

#[tokio::test]
async fn mixed_image_library_planning_and_rule_selection() {
    use omnicaliber_core::execution::lint_image;

    let ledger = account(0.0, true);
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap();
    for (rules, language, count) in [
        (
            vec![common::rule(
                "omnicaliber/image-visual-decision-model",
                serde_json::json!({}),
            )],
            "skip",
            0,
        ),
        (
            vec![
                common::rule(
                    "omnicaliber/image-visual-decision-model",
                    serde_json::json!({}),
                ),
                common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            ],
            "eng",
            1,
        ),
    ] {
        let report = lint_image(
            image_bytes(),
            &rules,
            Some((&ImageBackend, language)),
            Some(&client),
        )
        .await;
        assert!(report.planned());
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        let report = report.into_artifacts().remove(0);
        assert!(report.execution_errors().is_empty());
        assert!(
            report
                .findings()
                .iter()
                .all(|finding| finding.rule_id != "omnicaliber/image-visual-decision-model")
        );
        assert_eq!(report.findings().len(), count);
    }
    assert_eq!(ledger.report().unwrap().entries.len(), 2);
    let report = image_report(
        lint_image(
            image_bytes(),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
            Some((&ImageBackend, "eng")),
            None,
        )
        .await,
    );
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    let report = image_report(
        lint_image(
            image_bytes(),
            &[common::rule(
                "omnicaliber/image-visual-decision-model",
                serde_json::json!({}),
            )],
            Some((&ImageBackend, "skip")),
            None,
        )
        .await,
    );
    assert_eq!(
        report.execution_errors()[0].message,
        "omnicaliber/image-visual-decision-model requires a decision-model provider"
    );
}

#[tokio::test]
async fn structured_execution_keeps_findings_and_remote_failure_attribution() {
    use omnicaliber_core::{
        artifacts::structured::{Input, Selection},
        execution::lint_structured,
    };

    let (url, requests, worker) = server(vec![
        (403, "", json!({"secret":"never expose this body"})),
        (200, "", json!("echo")),
    ]);
    let provider = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_artifact("records.jsonl");
    let source =
        "{\"id\":\"a\",\"text\":\"First—sentence.\"}\n{\"id\":\"b\",\"text\":\"Second sentence.\"}";
    let input = Input::parse_jsonl(source);
    let selection = serde_json::from_value::<Selection>(json!({
        "fields":["$.text"], "record_id":"$.id"
    }))
    .unwrap()
    .compile()
    .unwrap();
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule(
            "omnicaliber/ubiquitous-language-decision-model",
            serde_json::json!({"language": LanguagePolicy {
                candidate_contains: Vec::new(),
                require_match: false,
                batch_size: 1,
                context_radius: None,
                glossary: "Use snapshot.".into(),
                threshold: 0.8,
            }}),
        ),
    ];
    let report = lint_structured(&input, &selection, &rules, Some(&provider)).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(report.findings().len(), 2);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/no-em-dash");
    assert_eq!(
        report.findings()[1]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_id
            .as_deref(),
        Some("b")
    );
    assert_eq!(report.execution_errors().len(), 1);
    let error = &report.execution_errors()[0];
    assert_eq!(error.context.as_ref().unwrap().artifact, "records.jsonl");
    assert_eq!(
        error.context.as_ref().unwrap().rule_id,
        "omnicaliber/ubiquitous-language-decision-model"
    );
    assert_eq!(error.context, error.origin);
    assert!(error.local.is_none());
    assert!(!error.to_string().contains("never expose"));
    assert!(!error.to_string().contains("test-key"));
}

fn cassette_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "lint-cassette-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

#[tokio::test]
async fn cassette_replays_offline_after_credential_rotation() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
    let path = cassette_path();
    let questions = questions();

    // Record: one live call is made and captured to the cassette file.
    let writer = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cassette(Cassette::record(&path, "jev-1.14").unwrap());
    let DecisionOutcome::Evaluated(recorded) = writer
        .decide(json!({ "sentence": "text" }), &questions)
        .await
        .unwrap()
    else {
        panic!("expected evaluation");
    };
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(recorded.get("test"), Some(&0.95));
    assert!(path.exists());

    // Replay: the same request is served from the cassette with no server up.
    let reader = OpenRouter::with_endpoint("rotated-test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cassette(Cassette::replay(&path).unwrap());
    let DecisionOutcome::Evaluated(replayed) = reader
        .decide(json!({ "sentence": "text" }), &questions)
        .await
        .unwrap()
    else {
        panic!("expected evaluation");
    };
    assert_eq!(replayed, recorded);

    // A request the cassette never recorded fails loudly instead of calling live.
    let miss = reader
        .decide(json!({ "sentence": "different" }), &questions)
        .await
        .unwrap_err();
    assert!(miss.contains("cassette miss"), "{miss}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recording_cassette_requires_a_namespace() {
    let error = Cassette::record(cassette_path(), "  ").unwrap_err();
    assert!(error.contains("namespace"), "{error}");
}

#[tokio::test]
async fn documentation_retains_findings_uncertainty_and_provider_failures() {
    let policy: rules_contrib::evaluation::documentation::DocumentationPolicy =
        serde_json::from_value(
            json!({"edition":"ASD-STE100 Issue 9", "document_type":"reference", "mode":"descriptive"
            }),
        )
        .unwrap();
    let (url, requests, worker) = server(vec![
        (
            200,
            "",
            json!({"answers":{"violation":{"type":"noul","noul":0.85},"sufficient_context":{"type":"noul","noul":0.99}}}),
        ),
        (
            200,
            "",
            json!({"answers":{"violation":{"type":"noul","noul":0.5},"sufficient_context":{"type":"noul","noul":0.4}}}),
        ),
        (400, "", json!({})),
        (
            200,
            "",
            json!({"answers":{"violation":{"type":"noul","noul":0.01},"sufficient_context":{"type":"noul","noul":0.99}}}),
        ),
    ]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let source = "A reference document.\n\nA second paragraph.";
    let outcome = lint_async(
        &Document::parse(source),
        &[common::rule(
            "omnicaliber/documentation-decision-model",
            serde_json::json!({"documentation": policy}),
        )],
        Services::new(Some(&provider)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.findings()[0].finding_code.as_deref(),
        Some("page-purpose")
    );
    assert_eq!(report.findings()[0].confidence, Some(0.85));
    assert_ne!(report.findings()[0].related.len(), 0);
    assert_eq!(
        &source[report.findings()[0].primary().span.clone()],
        "A reference document."
    );
    assert_eq!(
        report.execution_errors().len(),
        3,
        "uncertainty, provider failure, missing dictionary"
    );
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn documentation_semantics_require_a_provider_without_losing_local_findings() {
    let policy: rules_contrib::evaluation::documentation::DocumentationPolicy =
        serde_json::from_value(json!({
            "edition":"ASD-STE100 Issue 9", "document_type":"technical", "mode":"descriptive"
        }))
        .unwrap();
    let outcome = lint_async(
        &Document::parse("Don't wait; run."),
        &[
            common::rule(
                "omnicaliber/documentation",
                serde_json::json!({"documentation": policy.clone()}),
            ),
            common::rule(
                "omnicaliber/documentation-decision-model",
                serde_json::json!({"documentation": policy}),
            ),
        ],
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.findings().len(), 2);
    assert_eq!(report.execution_errors().len(), 1);
}

#[tokio::test]
async fn documentation_planning_and_budget_refusal_do_not_claim_completed_checks() {
    let policy: rules_contrib::evaluation::documentation::DocumentationPolicy = serde_json::from_value(json!({"edition":"ASD-STE100 Issue 9", "document_type":"technical", "mode":"descriptive",
        "dictionary":{"edition":"ASD-STE100 Issue 9","source":"original test fixture","permission":"test data","entries":[{"spelling":"run","meaning":"execute","part_of_speech":"verb","context":"software"}]}
    })).unwrap();
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:9/decisions",
    )
    .unwrap();
    let planned = client.clone().with_account(account(0.0, true)).unwrap();
    let rules = [common::rule(
        "omnicaliber/documentation-decision-model",
        serde_json::json!({"documentation": policy}),
    )];
    let outcome = lint_async(
        &Document::parse("Run."),
        &rules,
        Services::new(Some(&planned)),
        &Cancellation::default(),
    )
    .await;
    assert!(outcome.planned());
    let refused = client.with_account(account(0.0, false)).unwrap();
    let outcome = lint_async(
        &Document::parse("Run."),
        &rules,
        Services::new(Some(&refused)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.findings().is_empty());
    assert_eq!(report.execution_errors().len(), 5);
    let outcome = lint_async(
        &Document::parse(""),
        &rules,
        Services::new(Some(&refused)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(!report.execution_errors().is_empty());
}

#[tokio::test]
async fn documentation_usage_receives_meanings_and_suppressed_content_is_not_sent() {
    let policy: rules_contrib::evaluation::documentation::DocumentationPolicy = serde_json::from_value(json!({"edition":"ASD-STE100 Issue 9", "document_type":"technical", "mode":"descriptive",
        "dictionary":{"edition":"ASD-STE100 Issue 9","source":"original fixture","permission":"original test data","entries":[{"spelling":"build","meaning":"compiled software output","part_of_speech":"noun","context":"software artifacts"}]}
    })).unwrap();
    let (url, requests, worker) = server(vec![(200, "", json!("echo")); 4]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let rules = [common::rule(
        "omnicaliber/documentation-decision-model",
        serde_json::json!({"documentation": policy}),
    )];
    let source = "---\ntitle: Build artifacts\n---\nBuild the file.\n\n<!-- omnicaliber-disable omnicaliber/documentation-decision-model -->\n## Secret plan\n\nSecret text.\n<!-- omnicaliber-enable omnicaliber/documentation-decision-model -->\n\nBuild output.\n";
    let outcome = lint_async(
        &Document::parse(source),
        &rules,
        Services::new(Some(&provider)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 5);
    assert!(
        !report
            .findings()
            .iter()
            .any(|f| f.finding_code.as_deref() == Some("required-content"))
    );
    assert!(
        report
            .findings()
            .iter()
            .any(|finding| finding.finding_code.as_deref() == Some("vocabulary-usage"))
    );
    worker.join().unwrap();
    for request in requests.lock().unwrap().iter() {
        assert_eq!(
            request["state"]["policy"]["dictionary"]["entries"][0]["part_of_speech"],
            "noun"
        );
        assert_eq!(request["state"]["title"], "Build artifacts");
        assert_eq!(request["state"]["scope"]["suppressed_blocks"], 2);
        assert_eq!(request["state"]["scope"]["complete_document"], false);
        assert!(!request["state"]["document"].to_string().contains("Secret"));
    }
    let outcome = lint_async(
        &Document::parse(
            "<!-- omnicaliber-disable omnicaliber/documentation-decision-model -->\nHidden text.",
        ),
        &rules,
        Services::new(Some(&provider)),
        &Cancellation::default(),
    )
    .await;
    let report = outcome;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        report.execution_errors()[0]
            .to_string()
            .contains("all document context was suppressed")
    );
    assert!(report.findings().is_empty());
}

#[tokio::test]
async fn documentation_omissions_prevent_absence_claims_even_with_confident_model_answers() {
    for (source, suppressed, literals) in [
        (
            "Learn the example.\n\n<!-- omnicaliber-disable omnicaliber/documentation-decision-model -->\nPrerequisites: private repository access.\n",
            1,
            0,
        ),
        ("Learn the example.\n\n```sh\necho example\n```\n", 0, 1),
    ] {
        let policy: rules_contrib::evaluation::documentation::DocumentationPolicy = serde_json::from_value(json!({"edition":"ASD-STE100 Issue 9", "document_type":"tutorial", "mode":"procedural"})).unwrap();
        let clean = json!({"answers":{"violation":{"type":"noul","noul":0.01},"sufficient_context":{"type":"noul","noul":0.99}}});
        let (url, requests, worker) = server(vec![(200, "", clean); 3]);
        let provider =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let outcome = lint_async(
            &Document::parse(source),
            &[common::rule(
                "omnicaliber/documentation-decision-model",
                serde_json::json!({"documentation": policy}),
            )],
            Services::new(Some(&provider)),
            &Cancellation::default(),
        )
        .await;
        let report = outcome;
        assert!(!report.planned());
        let report = report.into_artifacts().remove(0);
        assert!(report.findings().is_empty());
        assert!(!report.execution_errors().is_empty());
        assert!(
            report
                .execution_errors()
                .iter()
                .any(|e| e.to_string().contains("required-content incomplete"))
        );
        worker.join().unwrap();
        for request in requests.lock().unwrap().iter() {
            assert_ne!(request["state"]["check"], "required-content");
            assert_eq!(request["state"]["scope"]["suppressed_blocks"], suppressed);
            assert_eq!(request["state"]["scope"]["opaque_literals"], literals);
            assert_eq!(request["state"]["scope"]["complete_document"], false);
        }
    }
}

#[tokio::test]
async fn documentation_comments_do_not_hide_required_content_checks() {
    for (markup, requests_expected, opaque) in [
        ("<!-- Author note. -->", 4, 0),
        ("<div>Rendered content.</div>", 3, 1),
    ] {
        let policy: rules_contrib::evaluation::documentation::DocumentationPolicy = serde_json::from_value(json!({"edition":"ASD-STE100 Issue 9", "document_type":"reference", "mode":"descriptive"})).unwrap();
        let (url, requests, worker) = server(vec![(200, "", json!("echo")); requests_expected]);
        let provider =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let source = format!("This page describes checks.\n\n{markup}\n");
        let outcome = lint_async(
            &Document::parse(&source),
            &[common::rule(
                "omnicaliber/documentation-decision-model",
                serde_json::json!({"documentation": policy}),
            )],
            Services::new(Some(&provider)),
            &Cancellation::default(),
        )
        .await;
        let report = outcome;
        assert!(!report.planned());
        let report = report.into_artifacts().remove(0);
        assert_eq!(
            report.execution_errors().len(),
            1 + opaque,
            "missing dictionary plus any opaque content"
        );
        worker.join().unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(
            requests
                .iter()
                .any(|r| r["state"]["check"] == "required-content"),
            opaque == 0
        );
        for request in requests.iter() {
            assert_eq!(request["state"]["scope"]["opaque_literals"], opaque);
        }
    }
}

#[tokio::test]
async fn system_one_translates_questions_and_reads_probabilities_without_auth() {
    use omnicaliber_core::decisions::{ChoiceQuestion, Dialect, Question, ScoreQuestion};
    let (url, requests, worker) = server_with_auth(
        vec![(
            200,
            "",
            json!({
                "answers": {
                    "test": {"type":"noul","noul":0.9},
                    "rank": {"type":"score","score":0.4},
                    "kind": {"type":"choice","choice":"a","probabilities":{"a":0.8,"b":0.2}}
                }
            }),
        )],
        None,
    );
    let client = OpenRouter::with_endpoint_dialect(
        "must-not-be-sent",
        OpenRouterConfig::default(),
        &url,
        Dialect::SystemOne,
    )
    .unwrap();
    let questions = BTreeMap::from([
        (
            "test".into(),
            Question::Noul(NoulQuestion::new("Is it useful?")),
        ),
        (
            "rank".into(),
            Question::Score(ScoreQuestion::new("How relevant is it?")),
        ),
        (
            "kind".into(),
            Question::Choice(
                ChoiceQuestion::new("Which kind?", ["a".into(), "b".into()]).with_version(7),
            ),
        ),
    ]);
    let result = client
        .decide_grounded(&client.request_context("test"), json!("text"), &questions)
        .await
        .unwrap();
    let DecisionOutcome::Evaluated(result) = result else {
        panic!("expected judgments");
    };
    assert!((result.answers["test"] - 0.9).abs() < f64::EPSILON);
    assert!((result.answers["rank"] - 0.4).abs() < f64::EPSILON);
    assert!((result.choices["kind"].scores["a"] - 0.8).abs() < f64::EPSILON);
    worker.join().unwrap();
    let requests = requests.lock().unwrap();
    let body = &requests[0];
    assert_eq!(
        body["questions"]["kind"]["criteria"],
        json!({"a":null,"b":null})
    );
    assert!(body["questions"]["kind"].get("options").is_none());
    assert!(body["questions"]["kind"].get("version").is_none());
    assert_eq!(
        body["questions"]["rank"]["criteria"],
        json!(["Minimum (0)", "Maximum (1)"])
    );
    assert!(body.get("dialect").is_none());
}

#[tokio::test]
async fn system_one_rejects_images_without_contacting_server() {
    use omnicaliber_core::decisions::Dialect;
    let client = OpenRouter::with_endpoint_dialect(
        "",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1/v1/systemone",
        Dialect::SystemOne,
    )
    .unwrap();
    let error = client
        .decide(
            json!([{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]),
            &questions(),
        )
        .await
        .unwrap_err();
    assert!(error.contains("supports text only"), "{error}");
}

#[tokio::test]
async fn system_one_does_not_accept_missing_or_out_of_range_answers() {
    use omnicaliber_core::decisions::Dialect;
    for answer in [json!({}), json!({"test":{"type":"noul","noul":1.5}})] {
        let (url, _, worker) = server_with_auth(vec![(200, "", json!({"answers":answer}))], None);
        let client = OpenRouter::with_endpoint_dialect(
            "",
            OpenRouterConfig::default(),
            &url,
            Dialect::SystemOne,
        )
        .unwrap();
        assert!(client.decide(json!("text"), &questions()).await.is_err());
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn system_one_choice_versions_keep_distinct_cache_entries() {
    use omnicaliber_core::{
        decision_cache::DecisionCache,
        decisions::{ChoiceQuestion, Dialect},
    };
    let response = json!({"answers":{"kind":{"type":"choice","probabilities":{"a":0.8,"b":0.2}}}});
    let (url, requests, worker) =
        server_with_auth(vec![(200, "", response.clone()), (200, "", response)], None);
    let dir = tempfile::tempdir().unwrap();
    let cache = DecisionCache::open(
        dir.path().join("cache.sqlite3"),
        Duration::from_secs(60),
        "local",
    )
    .await
    .unwrap();
    let client = OpenRouter::with_endpoint_dialect(
        "",
        OpenRouterConfig::default(),
        &url,
        Dialect::SystemOne,
    )
    .unwrap()
    .with_cache(cache);
    for version in [1, 1, 2] {
        let question =
            ChoiceQuestion::new("Which?", ["a".into(), "b".into()]).with_version(version);
        let result = client
            .classify(
                &client.request_context("test"),
                json!("state"),
                "kind",
                question,
            )
            .await
            .unwrap();
        assert!(matches!(result, DecisionOutcome::Evaluated(_)));
    }
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    let database = rusqlite::Connection::open(dir.path().join("cache.sqlite3")).unwrap();
    let eligible: i64 = database.query_row(
        "SELECT COUNT(*) FROM decisions_v1 WHERE json_extract(value, '$.snapshot_namespace') IS NOT NULL",
        [], |row| row.get(0)).unwrap();
    assert_eq!(eligible, 0);
}

#[tokio::test]
async fn image_alt_compares_pixels_context_and_preserves_uncertainty() {
    use omnicaliber_core::visual::Image;
    use rules_standard::evaluation::image_alt::{self, Context};
    let responses = [(0.95, 0.95), (0.95, 0.05), (0.95, 0.5), (0.1, 0.01)]
        .into_iter()
        .map(|(assessable, mismatch)| {
            (
                200,
                "",
                json!({"answers": {
                    "assessable": {"type":"noul","noul":assessable},
                    "mismatch": {"type":"noul","noul":mismatch}
                }}),
            )
        })
        .collect();
    let (url, requests, worker) = server(responses);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let png = resvg::tiny_skia::Pixmap::new(2, 2)
        .unwrap()
        .encode_png()
        .unwrap();
    let image = Image::from_png(png.clone()).unwrap();
    let context = Context {
        page_title: "Shop".into(),
        heading: "Notebook".into(),
        nearby_text: "Pocket notebook".into(),
        link: Some("/product".into()),
    };
    for (index, expected) in ["mismatch", "consistent", "inconclusive", "inconclusive"]
        .iter()
        .enumerate()
    {
        let alt = format!("Description {index}");
        let DecisionOutcome::Evaluated(answer) = image_alt::check(&image, &alt, &context, &client)
            .await
            .unwrap()
        else {
            panic!("expected evaluated decision");
        };
        assert_eq!(answer.status(), *expected);
    }
    assert!(
        image_alt::check(&image, "  ", &context, &client)
            .await
            .is_err()
    );
    worker.join().unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 4, "empty alt makes no request");
    let state = &requests[0]["state"];
    assert!(
        state[1].is_string(),
        "multimodal context must be a text part"
    );
    assert!(state.to_string().contains("Pocket notebook"));
    assert!(state.to_string().contains("Description 0"));
    let encoded = state[2]["image_url"]["url"]
        .as_str()
        .unwrap()
        .strip_prefix("data:image/png;base64,")
        .unwrap();
    let sent = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let pixels = resvg::tiny_skia::Pixmap::decode_png(&sent).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (280, 280));
}

#[tokio::test]
async fn image_alt_planning_has_no_semantic_verdict() {
    use omnicaliber_core::visual::Image;
    use rules_standard::evaluation::image_alt::{self, Context};
    let client = OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig::default(),
        "http://127.0.0.1:1",
    )
    .unwrap()
    .with_account(account(0.0, true))
    .unwrap();
    let image = Image::from_png(
        resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let context = Context {
        page_title: String::new(),
        heading: String::new(),
        nearby_text: String::new(),
        link: None,
    };
    assert!(matches!(
        image_alt::check(&image, "A notebook", &context, &client)
            .await
            .unwrap(),
        DecisionOutcome::Planned
    ));
}

#[tokio::test]
async fn image_alt_rule_retains_findings_beside_uncertainty_and_missing_pixels() {
    use omnicaliber_core::{artifacts::website, execution::website::lint};
    let (url, requests, worker) = server(vec![
        (
            200,
            "",
            json!({"answers":{"assessable":{"type":"noul","noul":0.95},"mismatch":{"type":"noul","noul":0.95}}}),
        ),
        (
            200,
            "",
            json!({"answers":{"assessable":{"type":"noul","noul":0.95},"mismatch":{"type":"noul","noul":0.5}}}),
        ),
    ]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let png = resvg::tiny_skia::Pixmap::new(2, 2)
        .unwrap()
        .encode_png()
        .unwrap();
    let records: Vec<_> = (0..3).map(|index| json!({"index":index,"status":"ready","alt":format!("Description {index}"),"context":{"pageTitle":"Shop","heading":"Notebook","nearbyText":"Notebook","link":null},"image":if index == 2 {"missing.png"} else {"image.png"}})).collect();
    let source = json!({"version":1,"records":records,"errors":[]}).to_string();
    let document = website::Document::parse(
        source,
        BTreeMap::from([("image.png".into(), Ok(png))]),
        Vec::new(),
    )
    .unwrap();
    let report = lint(
        &document,
        &[common::rule(
            "omnicaliber/image-alt-decision-model",
            serde_json::json!({}),
        )],
        Some(&provider),
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.findings()[0].rule_id,
        "omnicaliber/image-alt-decision-model"
    );
    assert_eq!(report.findings()[0].related.len(), 1);
    assert_eq!(report.execution_errors().len(), 2);
    assert!(
        report
            .execution_errors()
            .iter()
            .any(|error| error.to_string().contains("human review"))
    );
    assert!(
        report
            .execution_errors()
            .iter()
            .any(|error| error.to_string().contains("missing captured image"))
    );
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn trace_separates_writes_hits_and_failures_without_content() {
    let directory = CacheDirectory::new();
    let path = directory.0.join("trace");
    let cache = directory
        .open("test")
        .await
        .with_trace(&path, [7; 32])
        .unwrap();
    assert!(cache.clone().with_trace(&path, [7; 32]).is_err());
    let (url, _, worker) = server(vec![
        (
            200,
            "",
            json!({"answers":{"test":{"type":"noul","noul":0.95}},"usage":{"cost":0.25}}),
        ),
        (401, "", json!({})),
    ]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(cache)
        .with_account(account(10.0, false))
        .unwrap();
    for text in ["private sentence", "private sentence", "other"] {
        let result = client.decide(json!(text), &questions()).await;
        assert_eq!(result.is_ok(), text != "other");
    }
    worker.join().unwrap();
    let raw = std::fs::read_to_string(path).unwrap();
    for value in ["test-key", "private sentence", "difficult", "0.95", &url] {
        assert!(!raw.contains(value));
    }
    let rows: Vec<Value> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[1]["key"], rows[3]["key"]);
    assert_ne!(rows[1]["key"], rows[5]["key"]);
    assert_eq!(rows[2]["outcome"], "write");
    assert_eq!(rows[2]["usd"], 0.25);
    assert_eq!(rows[4]["outcome"], "hit");
    assert_eq!(rows[6]["outcome"], "failure");
}

#[tokio::test]
async fn grounded_answer_without_citations_stays_out_of_snapshots() {
    use omnicaliber_core::decisions::Dialect;
    let directory = CacheDirectory::new();
    let (url, _, worker) =
        server_with_auth(vec![(200, "", json!("echo"))], Some("x-api-key: test-key"));
    let client = OpenRouter::with_endpoint_dialect(
        "test-key",
        OpenRouterConfig::default(),
        &url,
        Dialect::ParallelGrounded,
    )
    .unwrap()
    .with_cache(directory.open("test").await);
    evaluated(client.decide(json!("state"), &questions()).await.unwrap());
    worker.join().unwrap();
    let db = rusqlite::Connection::open(directory.0.join("decisions.sqlite3")).unwrap();
    let raw: String = db
        .query_row("SELECT value FROM decisions_v1", [], |row| row.get(0))
        .unwrap();
    let row: Value = serde_json::from_str(&raw).unwrap();
    assert!(row.get("citations").is_none());
    assert!(row.get("snapshot_namespace").is_none());
}

#[tokio::test]
async fn cache_diagnostics_separate_prose_and_threshold_from_submitted_state() {
    let directory = CacheDirectory::new();
    let (url, requests, worker) = server(vec![(
        200,
        "",
        json!({"answers":{"terminology":{"type":"noul","noul":0.85}}}),
    )]);
    let mut prior = None;
    for (source, threshold, expected) in [
        ("Café **checks** &amp; rules are interchangeable.", 0.9, 0),
        ("Café checks &amp; rules are interchangeable.", 0.8, 1),
    ] {
        let study = omnicaliber_core::cache_diagnostics::Diagnostics::new([7; 32], "note.md");
        let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
            .unwrap()
            .with_artifact("note.md")
            .with_cache(directory.open("test").await)
            .with_cache_diagnostics(study.clone());
        let result = lint_async(
            &Document::parse(source),
            &[language_rule(threshold)],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await;
        let report = evaluated_report(result);
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), expected);
        let trace = study.report();
        if let Some(previous) = &prior {
            assert_eq!(&trace["events"][0]["inputs"], previous);
            assert_eq!(trace["events"][1]["outcome"], "disk_hit");
            assert_eq!(trace["events"][2]["kind"], "answer");
        }
        prior = Some(trace["events"][0]["inputs"].clone());
    }
    assert_eq!(requests.lock().unwrap().len(), 1);
    worker.join().unwrap();
}

#[tokio::test]
async fn language_filters_judgments_independently_from_context_and_reuses_unchanged_windows() {
    let host = Arc::new(Glossary::default());
    let directory = CacheDirectory::new();
    let ledger = account(20.0, false);
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test")
        .unwrap()
        .with_cache(directory.open("test").await)
        .with_account(ledger.clone())
        .unwrap();
    let id = "omnicaliber/ubiquitous-language-decision-model";
    for (far, near, glossary, radius, expected_calls) in [
        ("Old", "Before", "Use catalog.", Some(1), 1),
        ("New", "Before", "Use catalog.", Some(1), 1),
        ("New", "Revised", "Use catalog.", Some(1), 2),
        ("New", "Revised", "Use index.", Some(1), 3),
        ("New", "Revised", "Use index.", Some(0), 4),
        ("New", "Revised", "Use index.", None, 5),
    ] {
        let source = format!(
            "{far}. {near}.\n\n<!-- omnicaliber-disable-next-line {id} -->\nHidden registry.\n\nOur registry. After. Later."
        );
        let rule = common::rule(
            id,
            json!({"language":{"glossary":glossary, "threshold":0.9,
            "candidate_contains":["other","REGISTRY"], "context_radius":radius}}),
        );
        let report = evaluated_report(
            lint_async(
                &Document::parse(&source),
                &[rule],
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), 1);
        assert_eq!(
            &source[report.findings()[0].primary().span.clone()],
            "Our registry."
        );
        assert_eq!(host.0.lock().unwrap().len(), expected_calls);
    }
    let requests = host.0.lock().unwrap();
    assert_eq!(requests[0]["context"], "Before. Our registry. After.");
    assert_eq!(requests[3]["context"], "Our registry.");
    assert_eq!(
        requests[4]["context"],
        "New. Revised. Our registry. After. Later."
    );
    let costs = ledger.report().unwrap();
    assert_eq!(costs.cached_decisions, 1);
    assert_eq!(costs.selections.len(), 6);
    for selection in costs.selections {
        assert_eq!(
            (selection.selected, selection.excluded, selection.suppressed),
            (1, 4, 1)
        );
    }
}

#[tokio::test]
async fn language_plan_records_empty_selection_without_charging() {
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let options = |term: &str| json!({"language":{"glossary":"Use catalog.", "threshold":0.9, "candidate_contains":[term]}});
    assert!(common::registry().configure(id, options(" ")).is_err());
    let ledger = account(0.0, true);
    let client = OpenRouter::with_transport(
        OpenRouterConfig::default(),
        Arc::new(Glossary::default()),
        "test",
    )
    .unwrap()
    .with_account(ledger.clone())
    .unwrap();
    let report = lint_async(
        &Document::parse("Unrelated."),
        &[common::rule(id, options("registry"))],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    let costs = ledger.report().unwrap();
    assert_eq!(costs.selections[0].excluded, 1);
    assert_eq!(costs.selections[0].selected, 0);
    assert!(costs.entries.is_empty());
    assert_zero_spend(&costs);
    assert!(report.artifacts()[0].execution_errors().is_empty());
}

#[test]
fn unslop_rejects_invalid_scopes() {
    for options in [
        json!({"detectors":{}}),
        json!({"detectors":{"made_up":{}}}),
        json!({"detectors":{"puffery":{"threshold":0}}}),
        json!({"detectors":{"goal_as_object":{"threshold":1.01}}}),
        json!({"detectors":{"puffery":{"candidate_contains":["   "]}}}),
        json!({"context":"document"}),
    ] {
        assert!(
            common::registry()
                .configure("omnicaliber/unslop-decision-model", options)
                .is_err()
        );
    }
}

#[tokio::test]
async fn unslop_applies_inclusive_cutoffs_per_detector() {
    let (url, _, worker) = server(vec![(200, "", json!("echo"))]);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let rule = common::rule(
        "omnicaliber/unslop-decision-model",
        json!({"detectors":{"puffery":{"threshold":0.95},"goal_as_object":{"threshold":1.0}}}),
    );
    let report = evaluated_report(
        lint_async(
            &Document::parse("We shipped a pivotal update."),
            &[rule],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    worker.join().unwrap();
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    let hit = &report.findings()[0];
    assert_eq!(hit.finding_code.as_deref(), Some("puffery"));
    assert!(hit.message.contains("1 sentence scored at or above 0.95"));
}

#[tokio::test]
async fn unslop_batches_only_matching_questions_and_preserves_paragraph_evidence() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo")); 2]);
    let ledger = account(2.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_account(ledger.clone())
        .unwrap();
    let source = "# News\n\n<!-- omnicaliber-disable-next-line omnicaliber/unslop-decision-model -->\nHidden release.\nRead SKILL.md for version 3.12. We added a pivotal fix. We added a test.\n\nOther paragraph.";
    let rule = common::rule(
        "omnicaliber/unslop-decision-model",
        json!({
            "context":"paragraph", "detectors":{
                "puffery":{"candidate_contains":["PIVOTAL","pivotal"]},
                "goal_as_object":{"candidate_contains":["added"]},
                "name_gesturing":{"candidate_contains":["company"]}
            }
        }),
    );
    let report = evaluated_report(
        lint_async(
            &Document::parse(source),
            &[rule],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    worker.join().unwrap();
    assert!(report.execution_errors().is_empty());
    let captured = requests.lock().unwrap();
    for request in captured.iter() {
        let state = &request["state"];
        assert_eq!(
            state["context"],
            json!([
                "Read SKILL.md for version 3.12.",
                "We added a pivotal fix.",
                "We added a test."
            ])
        );
        let i = state["sentence_index"].as_u64().unwrap();
        assert!(i == 1 || i == 2);
        assert_eq!(
            state["sentence"],
            state["context"][usize::try_from(i).unwrap()]
        );
        let questions = request["questions"].as_object().unwrap();
        assert!(questions.contains_key("goal_as_object"));
        assert_eq!(questions.contains_key("puffery"), i == 1);
        assert!(!questions.contains_key("name_gesturing"));
    }
    assert_eq!(report.findings().len(), 2);
    for finding in report.findings() {
        let expected = if finding.finding_code.as_deref() == Some("puffery") {
            1
        } else {
            2
        };
        let frequency = finding.frequency.as_ref().unwrap();
        assert_eq!(frequency.count, expected);
        assert_eq!(frequency.words, 21);
        assert_eq!(
            finding.primary().span.start,
            source.find("We added").unwrap()
        );
    }
    let costs = ledger.report().unwrap();
    let scope = &costs.selections[0];
    assert_eq!(
        (scope.selected, scope.excluded, scope.suppressed),
        (2, 3, 1)
    );
    assert_eq!(scope.question_counts["name_gesturing"], 0);
    assert_eq!(scope.question_counts["goal_as_object"], 2);
    assert_eq!(scope.question_counts["puffery"], 1);
    assert_eq!(costs.entries.len(), 2);
}

#[tokio::test]
async fn unslop_reuses_only_unchanged_context_and_question_sets() {
    let (url, requests, worker) = server(vec![(200, "", json!("echo")); 3]);
    let directory = CacheDirectory::new();
    let ledger = account(3.0, false);
    let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(directory.open("unslop").await)
        .with_account(ledger.clone())
        .unwrap();
    for (near, far, term, findings) in [
        ("Before", "Old", "pivotal", 1),
        ("Before", "New", "pivotal", 1),
        ("Revised", "New", "pivotal", 1),
        ("Revised", "New", "shipped", 2),
        ("Revised", "New", "unused", 1),
    ] {
        let source = format!("{near}. We shipped it.\n\n{far}.");
        let rule = common::rule(
            "omnicaliber/unslop-decision-model",
            json!({
                "context":"paragraph","detectors":{
                    "puffery":{"candidate_contains":[term]},
                    "goal_as_object":{"candidate_contains":["shipped"]}
                }
            }),
        );
        let report = evaluated_report(
            lint_async(
                &Document::parse(&source),
                &[rule],
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), findings);
    }
    worker.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 3);
    let costs = ledger.report().unwrap();
    assert_eq!(costs.cached_decisions, 2);
    assert_eq!(costs.selections.len(), 5);
}

#[derive(Default)]
struct GlossaryBatch(Mutex<Vec<Value>>);

impl DecisionTransport for GlossaryBatch {
    fn post(&self, request: Value) -> TransportFuture<'_> {
        let mut calls = self.0.lock().unwrap();
        calls.push(request);
        let mut answers = json!({
            "terminology_1":{"type":"noul","noul":0.91},
            "terminology_2":{"type":"noul","noul":0.1},
            "terminology_3":{"type":"noul","noul":0.99}
        });
        match calls.len() {
            1 => {
                answers.as_object_mut().unwrap().remove("terminology_2");
            }
            2 => answers["terminology_2"]["noul"] = json!("bad"),
            _ => {}
        }
        Box::pin(async move {
            let body = json!({"answers":answers}).to_string().into_bytes();
            Ok(DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move { Some(body) }),
            })
        })
    }
}

#[tokio::test]
async fn language_batches_keep_siblings_and_cache_only_complete_answers() {
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let host = Arc::new(GlossaryBatch::default());
    let directory = CacheDirectory::new();
    let ledger = account(20.0, false);
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test")
        .unwrap()
        .with_cache(directory.open("batch").await)
        .with_account(ledger.clone())
        .unwrap();
    let rule = common::rule(
        id,
        json!({"language":{"glossary":"Use catalog.","batch_size":3,
        "candidate_contains":["registry"],"threshold":0.9}}),
    );
    for (context, expected_calls, failures) in [
        ("Definition", 1, 1),
        ("Definition", 2, 1),
        ("Definition", 3, 0),
        ("Definition", 3, 0),
        ("Changed", 4, 0),
    ] {
        let source = format!(
            "{context}.\n\n<!-- omnicaliber-disable-next-line {id} -->\nHidden registry.\n\nFirst registry. Second registry. Third registry."
        );
        let report = evaluated_report(
            lint_async(
                &Document::parse(&source),
                std::slice::from_ref(&rule),
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        assert_eq!(report.execution_errors().len(), failures);
        assert_eq!(
            report
                .findings()
                .iter()
                .map(|f| &source[f.primary().span.clone()])
                .collect::<Vec<_>>(),
            ["First registry.", "Third registry."]
        );
        let calls = host.0.lock().unwrap();
        assert_eq!(calls.len(), expected_calls);
        assert_eq!(calls[0]["questions"].as_object().unwrap().len(), 3);
        assert_eq!(
            calls[0]["state"]["sentences"],
            json!([
                "Definition.",
                {"id":"terminology_1","candidate":"First registry."},
                {"id":"terminology_2","candidate":"Second registry."},
                {"id":"terminology_3","candidate":"Third registry."}
            ])
        );
    }
    let costs = ledger.report().unwrap();
    assert_eq!(costs.cached_decisions, 1);
    assert_eq!(costs.entries.len(), 4);
    assert_eq!(costs.selections[0].question_counts["terminology"], 3);
}

#[tokio::test]
async fn language_batch_targets_follow_occurrences_when_reordered() {
    struct Reversed(&'static str);
    impl DecisionTransport for Reversed {
        fn post(&self, request: Value) -> TransportFuture<'_> {
            let questions = request["questions"].as_object().unwrap();
            assert_eq!(questions.len(), 3);
            for (i, sentence) in self.0.split_inclusive('.').enumerate() {
                if i == 1 {
                    continue;
                }
                assert_eq!(
                    request["state"]["sentences"][i]["candidate"],
                    sentence.trim()
                );
                let id = format!("terminology_{i}");
                assert_eq!(request["state"]["sentences"][i]["id"], id);
                assert!(
                    questions[&id]["instructions"]
                        .as_str()
                        .unwrap()
                        .contains(&format!("candidate with id {id} "))
                );
            }
            assert_eq!(request["state"]["sentences"][1], "Context.");
            Box::pin(async {
                let body = br#"{"answers":{
                    "terminology_3":{"type":"noul","noul":0.96},
                    "terminology_2":{"type":"noul","noul":0.1},
                    "terminology_0":{"type":"noul","noul":0.2}
                }}"#;
                Ok(DecisionResponse {
                    status: 200,
                    retry_after: None,
                    body: Box::pin(async move { Some(body.to_vec()) }),
                })
            })
        }
    }

    let rule = common::rule(
        "omnicaliber/ubiquitous-language-decision-model",
        json!({"language":{"glossary":"Qualify agent.","batch_size":4,
            "candidate_contains":["agent"],"threshold":0.5}}),
    );
    for source in [
        "Ask the agent. Context. Ask the AI agent. Ask the agent.",
        "Ask the AI agent. Context. Ask the agent. Ask the agent.",
    ] {
        let client = OpenRouter::with_transport(
            OpenRouterConfig::default(),
            Arc::new(Reversed(source)),
            "test",
        )
        .unwrap();
        let report = evaluated_report(
            lint_async(
                &Document::parse(source),
                std::slice::from_ref(&rule),
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), 1);
        assert_eq!(
            report.findings()[0].primary().span,
            source.rfind("Ask the agent.").unwrap()..source.len()
        );
    }
}

#[tokio::test]
async fn language_batch_plan_counts_requests_and_rejects_ambiguous_windows() {
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let options = |size: u8| json!({"language":{"glossary":"Use catalog.","threshold":0.9,"batch_size":size}});
    for size in [0, 9] {
        assert!(common::registry().configure(id, options(size)).is_err());
    }
    let mut window = options(2);
    window["language"]["context_radius"] = json!(1);
    assert!(common::registry().configure(id, window).is_err());
    let ledger = account(0.0, true);
    let host = Arc::new(GlossaryBatch::default());
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test")
        .unwrap()
        .with_account(ledger.clone())
        .unwrap();
    let report = lint_async(
        &Document::parse("First sentence. Second sentence. Third sentence."),
        &[common::rule(id, options(2))],
        Services::new(Some(&client)),
        &Cancellation::default(),
    )
    .await;
    assert!(report.artifacts()[0].execution_errors().is_empty());
    assert!(host.0.lock().unwrap().is_empty());
    let costs = ledger.report().unwrap();
    assert_eq!(costs.entries.len(), 2);
    assert_eq!(costs.selections[0].selected, 3);
}

#[tokio::test]
async fn language_batch_budget_refusal_leaves_every_target_incomplete() {
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let ledger = account(0.0, false);
    let host = Arc::new(GlossaryBatch::default());
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test")
        .unwrap()
        .with_account(ledger.clone())
        .unwrap();
    let rule = common::rule(
        id,
        json!({"language":{"glossary":"Use catalog.","threshold":0.9,"batch_size":4}}),
    );
    let report = evaluated_report(
        lint_async(
            &Document::parse("First sentence. Second sentence."),
            &[rule],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert!(host.0.lock().unwrap().is_empty());
    assert_eq!(report.execution_errors().len(), 2);
    let costs = ledger.report().unwrap();
    assert_eq!(costs.budget_skipped, 1);
    assert_zero_spend(&costs);
}

const TABLE: &str = include_str!("../examples/docs/glossary/table.md");

#[tokio::test]
async fn table_glossary_costs_and_evidence() {
    use omnicaliber_core::reporting::{Detail, write_diagnostic};
    for (size, calls) in [(1, 3), (2, 2), (3, 1)] {
        for plan in [true, false] {
            let expected = if plan { 0 } else { calls };
            let (url, requests, worker) = server(vec![(200, "", json!("echo")); expected]);
            let ledger = account(5.0, plan);
            let client = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
                .unwrap()
                .with_account(ledger.clone())
                .unwrap();
            let rule = common::rule(
                "omnicaliber/ubiquitous-language-decision-model",
                json!({"language":{"glossary":"Use rule suite for a crate.", "threshold":0.9,
                    "candidate_contains":["rule package"], "batch_size":size}}),
            );
            let run = lint_async(
                &Document::parse(TABLE),
                &[rule],
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await;
            worker.join().unwrap();
            let report = &run.artifacts()[0];
            assert!(
                report.execution_errors().is_empty(),
                "{:?}",
                report.execution_errors()
            );
            let costs = ledger.report().unwrap();
            assert_eq!(costs.selections[0].selected, 3);
            assert_eq!(costs.selections[0].excluded, 7);
            assert_eq!(costs.entries.len(), calls);
            assert!(
                (costs.estimated_usd - f64::from(u32::try_from(calls).unwrap())).abs()
                    < f64::EPSILON
            );
            let requests = requests.lock().unwrap();
            assert_eq!(requests.len(), expected);
            if plan {
                continue;
            }
            for request in requests.iter() {
                let state = request["state"].to_string();
                assert!(!state.contains("src"), "{state}");
                assert!(
                    state.contains("Project")
                        && state.contains("A | B")
                        && state.contains("This rule suite")
                );
                assert!(!state.contains("---"));
            }
            assert_eq!(
                report
                    .findings()
                    .iter()
                    .map(|f| f.primary().line)
                    .collect::<Vec<_>>(),
                [3, 4, 5]
            );
            let finding = &report.findings()[0];
            assert_eq!(finding.primary().column, 14);
            assert_eq!(finding.primary().excerpt, "A ");
            let excerpt = "A **rule package** checks `src` files";
            assert!(finding.message.contains(excerpt));
            assert!(
                finding
                    .fragments()
                    .iter()
                    .all(|f| !f.excerpt.contains("src"))
            );
            assert!(
                finding
                    .fragments()
                    .iter()
                    .any(|f| f.excerpt == "rule package")
            );
            let json = serde_json::to_value(finding).unwrap();
            assert!(json["message"].as_str().unwrap().contains(excerpt));
            assert_eq!(json["fragments"][0]["line"], 3);
            let mut text = Vec::new();
            write_diagnostic(&mut text, "table.md", finding, Detail::Readable).unwrap();
            let text = String::from_utf8(text).unwrap();
            assert!(text.contains("table.md:3:14") && text.contains(excerpt));
        }
    }
}

#[tokio::test]
async fn table_row_suppression_removes_only_that_rows_context() {
    let comment = "<!-- omnicaliber-disable-line omnicaliber/ubiquitous-language-decision-model: quoted wording -->";
    let row = TABLE
        .lines()
        .find(|line| line.contains("defines checks"))
        .unwrap();
    for source in [
        TABLE.replace("defines checks", &format!("defines checks {comment}")),
        TABLE.replace(row, &format!("{row} {comment}")),
    ] {
        let (url, requests, worker) = server(vec![(200, "", json!("echo")); 2]);
        let client =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let rule = common::rule(
            "omnicaliber/ubiquitous-language-decision-model",
            json!({"language":{"glossary":"Use rule suite.", "threshold":0.9,"candidate_contains":["rule package"]}}),
        );
        let report = evaluated_report(
            lint_async(
                &Document::parse(&source),
                &[rule],
                Services::new(Some(&client)),
                &Cancellation::default(),
            )
            .await,
        );
        worker.join().unwrap();
        assert_eq!(
            report
                .findings()
                .iter()
                .map(|f| f.primary().line)
                .collect::<Vec<_>>(),
            [3, 5]
        );
        for request in requests.lock().unwrap().iter() {
            let context = request["state"]["context"].as_str().unwrap();
            assert!(!context.contains("A | B") && !context.contains("defines checks"));
        }
    }
}

#[tokio::test]
async fn trailing_enable_restores_checks_after_a_table() {
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let source = format!(
        "<!-- omnicaliber-disable {id}: quoted table -->\n| Key | Value |\n| --- | --- |\n| a | registry | `<!-- omnicaliber-enable {id} -->`\n| b | registry | <!-- omnicaliber-enable {id} -->\n\nOutside registry."
    );
    let host = Arc::new(Glossary::default());
    let client =
        OpenRouter::with_transport(OpenRouterConfig::default(), host.clone(), "test").unwrap();
    let report = evaluated_report(
        lint_async(
            &Document::parse(&source),
            &[language_rule(0.9)],
            Services::new(Some(&client)),
            &Cancellation::default(),
        )
        .await,
    );
    assert!(report.execution_errors().is_empty());
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|f| f.primary().line)
            .collect::<Vec<_>>(),
        [5, 7]
    );
    assert_eq!(host.0.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn unslop_paragraph_context_stops_at_markdown_and_html_cells() {
    use omnicaliber_core::artifacts::text::ProseArtifact;
    let html = "<table><tr><th>Project</th><th>Description</th></tr>\n<tr><td>Café</td><td>A <b>rule package</b> checks <code>src</code> files</td></tr></table>";
    let standalone = omnicaliber_core::artifacts::html::Document::parse(html).unwrap();
    for document in [
        &Document::parse(TABLE) as &dyn ProseArtifact,
        &Document::parse(html),
        &standalone,
    ] {
        let (url, requests, worker) = server(vec![(200, "", json!("echo"))]);
        let client =
            OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
        let rule = common::rule(
            "omnicaliber/unslop-decision-model",
            json!({"context":"paragraph","detectors":{"puffery":{"candidate_contains":["package checks"]}}}),
        );
        let report = evaluated_report(
            omnicaliber_core::semantic::lint_prose_async(document, &[rule], Some(&client)).await,
        );
        worker.join().unwrap();
        assert!(report.execution_errors().is_empty());
        let requests = requests.lock().unwrap();
        let state = &requests[0]["state"];
        assert_eq!(state["context"], json!([state["sentence"]]));
        assert!(
            state["sentence"]
                .as_str()
                .unwrap()
                .starts_with("A rule package checks")
        );
        assert!(!state.to_string().contains("src"));
    }
}

const TERMINOLOGY: &str = "omnicaliber/ubiquitous-language-decision-model";

#[tokio::test]
async fn reference_glossary_preserves_sections_evidence_and_independent_findings() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let terms = root.join("spec.md");
    let target = root.join("review.md");
    let config = root.join("policy.json");
    let model = Arc::new(Glossary::default());
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), model.clone(), "test")
        .unwrap()
        .with_account(account(100., false))
        .unwrap();
    let run = |glossary: Value| {
        let config = config.clone();
        let target = target.clone();
        let client = client.clone();
        async move {
            let policy = common::only(json!({"sources":{"terms":"spec.md"},"rules":{
                TERMINOLOGY:{"options":{"language":{"glossary":glossary,"threshold":0.9}}},
                "omnicaliber/no-em-dash":{}
            }}));
            fs::write(&config, policy.to_string()).unwrap();
            common::Checker::load(common::registry(), &config)
                .unwrap()
                .with_models(client)
                .run(&[target], &[], false, &Cancellation::default())
                .await
                .unwrap()
        }
    };
    let section = json!({"source":"terms","section":"Terms"});
    let text = "Use the registry\u{2014}today.";
    fs::write(&target, text).unwrap();
    for bad in [
        None,
        Some(&b""[..]),
        Some(b"\xff"),
        Some(b"# Terms\n  \n# Other\nsecret"),
        Some(b"# Other\nsecret"),
        Some(b"# Terms\nA\n# Terms\nB"),
    ] {
        if let Some(bytes) = bad {
            fs::write(&terms, bytes).unwrap();
        }
        let report = run(section.clone()).await;
        assert!(!report.artifacts()[0].failures().is_empty(), "{report:?}");
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
    assert!(model.0.lock().unwrap().is_empty());
    let body = "Only in reports, use catalog.\n### Exceptions\nKeep Registry in product names.\n";
    let source = format!("# Secret\nprivate\n## **Terms**\n{body}## Unrelated\nprivate");
    fs::write(&terms, &source).unwrap();
    let report = run(section).await;
    let artifact = &report.artifacts()[0];
    assert!(artifact.failures().is_empty(), "{report:?}");
    assert_eq!(artifact.findings().len(), 2);
    assert!(artifact.path().ends_with("review.md"));
    let evidence = &report.details().unwrap()["reference_views"][0];
    assert_eq!(evidence["file"], "spec.md");
    let span = &evidence["spans"][0];
    let range: std::ops::Range<usize> = serde_json::from_value(span.clone()).unwrap();
    assert_eq!(&source[range], body);
    assert_eq!(model.0.lock().unwrap()[0]["glossary"], body);
    let whole = run(json!({"source":"terms"})).await;
    assert!(whole.artifacts()[0].failures().is_empty());
    assert_eq!(model.0.lock().unwrap()[1]["glossary"], source);
}

#[tokio::test]
async fn reference_glossary_collects_once_per_run_and_prices_the_actual_requests() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["glossary.json", "glossary-policy.json", "glossary.txt"] {
        fs::copy(repo.join("examples/plugins").join(name), root.join(name)).unwrap();
    }
    let script = include_str!("../examples/plugins/glossary.py").replace(
        "    offset = 0",
        "    open(__file__ + '.calls','a').write('x')\n    offset = 0",
    );
    fs::write(
        root.join("glossary.py"),
        format!(
            "import sys\nsys.path.insert(0,{})\n{script}",
            json!(repo.join("python"))
        ),
    )
    .unwrap();
    let config = root.join("glossary-policy.json");
    let mut policy: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    policy["semantic_views"]["alias"] = policy["semantic_views"]["catalog"].clone();
    let mut options = policy["rules"][TERMINOLOGY].clone();
    options["options"]["language"]["glossary"]["view"] = json!("alias");
    policy["overrides"] = json!([{"files":["b.md"], "rules":{TERMINOLOGY:options}}]);
    fs::write(&config, policy.to_string()).unwrap();
    let targets = ["a.md", "b.md"].map(|file| {
        let path = root.join(file);
        fs::write(&path, format!("Use the registry in {file} today.")).unwrap();
        path
    });
    let model = Arc::new(Glossary::default());
    let storage = CacheDirectory::new();
    let client = OpenRouter::with_transport(OpenRouterConfig::default(), model.clone(), "test")
        .unwrap()
        .with_cache(storage.open("reference").await);
    let checker = common::Checker::load(common::registry(), &config).unwrap();
    let plan = account(100., true);
    let estimate = checker
        .with_models(client.clone().with_account(plan.clone()).unwrap())
        .run(&targets, &[], true, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        estimate.completion(),
        omnicaliber_core::execution::run_results::Completion::Planned,
        "{estimate:?}"
    );
    assert_eq!(plan.report().unwrap().entries.len(), 2);
    assert!(model.0.lock().unwrap().is_empty());
    assert_ne!(
        estimate.artifacts()[0].target_selections()[0].configuration,
        estimate.artifacts()[1].target_selections()[0].configuration
    );
    let provider = root.join("glossary.py");
    let code = fs::read_to_string(&provider).unwrap();
    fs::write(provider, format!("{code}\n# New provider revision\n")).unwrap();
    let ledger = account(100., false);
    let checker = common::Checker::load(common::registry(), &config)
        .unwrap()
        .with_models(client.with_account(ledger.clone()).unwrap());
    let terms = root.join("glossary.txt");
    for (iteration, expected) in [2, 2, 4, 4].into_iter().enumerate() {
        if iteration == 2 {
            fs::write(&terms, "Catalog\tOnly for hardware.\n").unwrap();
        }
        if iteration == 3 {
            fs::write(&terms, "Catalog\tValid.\nIncomplete\n").unwrap();
        }
        let report = checker
            .run(&targets, &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.join("glossary.py.calls"))
                .unwrap()
                .len(),
            iteration + 2
        );
        assert_eq!(model.0.lock().unwrap().len(), expected);
        for file in report.artifacts() {
            assert_eq!(!file.failures().is_empty(), iteration == 3, "{report:?}");
        }
        if iteration == 0 {
            assert_ne!(
                estimate.details().unwrap()["reference_views"][0]["identity"],
                report.details().unwrap()["reference_views"][0]["identity"]
            );
            assert_eq!(ledger.report().unwrap().entries.len(), 2);
            assert_eq!(
                ledger.report().unwrap().estimated_usd,
                plan.report().unwrap().estimated_usd
            );
        }
    }
    assert_eq!(
        model.0.lock().unwrap()[2]["glossary"],
        "Catalog: Only for hardware."
    );
}
