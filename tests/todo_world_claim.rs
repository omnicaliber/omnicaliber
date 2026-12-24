//! `omnicaliber/todo-world-claim` against mock decision servers: the local gate
//! decides which TODO conditions reach the web-grounded verifier, the
//! background-knowledge prior is never asked, verdicts are reused only within
//! the recheck window, and a failed or unaffordable check leaves the TODO not
//! checked.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::{
    accounting::{Account, Assumptions, ModelAssumptions},
    cancellation::Cancellation,
    decision_cache::DecisionCache,
    decisions::{Dialect, OpenRouter, OpenRouterConfig},
    execution::{
        RelatedLocation, Services,
        linked_source::{Linked, LinkedFiles, LinkedInputs, lint_linked_source_async},
        run_results::RunReport,
    },
    formats::Format,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

type Respond = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

/// Serve decision requests until the test ends, answering each with
/// `respond(request)` and recording every request.
fn server(expect_auth: &'static str, respond: Respond) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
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
            let body = respond(&request).to_string();
            captured.lock().unwrap().push(request);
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

/// Answer every question in `request` from `values`, defaulting to 0.
fn answers(request: &Value, values: &[(&str, f64)]) -> Value {
    request["questions"]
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
        .collect::<serde_json::Map<_, _>>()
        .into()
}

const SOURCE: &str = "\
// TODO: remove this polyfill once Safari supports the Popover API.
// TODO: drop the shim after our Q3 billing migration finishes.
// TODO: switch to fetch when Bun ships HTTP/3.
// TODO: use the native API once Deno ships WebTransport.
// TODO(acme/api#12): remove once fixed.
";

/// The local gate: every condition is public except the internal migration.
/// It would also say every condition is false from background knowledge,
/// if it were ever asked.
fn gate() -> (String, Arc<Mutex<Vec<Value>>>) {
    server(
        "authorization: bearer test-key",
        Arc::new(|request| {
            let internal = request["state"]["claim"]
                .as_str()
                .unwrap()
                .contains("migration");
            json!({ "answers": answers(request, &[
                ("open_world_suitable", if internal { 0.1 } else { 0.95 }),
                ("salience", 0.8),
                ("prior_contradicted", 0.99),
            ]) })
        }),
    )
}

/// The web verifier: Safari holds, Bun doesn't yet, Deno is unsettled.
fn verifier(cite: bool) -> (String, Arc<Mutex<Vec<Value>>>) {
    server(
        "x-api-key: parallel-key",
        Arc::new(move |request| {
            let condition = request["state"]["condition"].as_str().unwrap();
            let values: &[(&str, f64)] = if condition.contains("Safari") {
                &[("holds", 0.93), ("not_yet", 0.04)]
            } else if condition.contains("Bun") {
                &[("holds", 0.05), ("not_yet", 0.9)]
            } else {
                &[("holds", 0.1), ("not_yet", 0.1)]
            };
            let mut body = json!({ "answers": answers(request, values) });
            if cite {
                body["citations"] = json!([{
                    "url": "https://example.org/popover",
                    "title": "Popover API support",
                    "excerpts": ["Safari 17 supports the Popover API."],
                }]);
            }
            body
        }),
    )
}

fn local(url: &str) -> OpenRouter {
    OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 0,
            ..OpenRouterConfig::default()
        },
        url,
    )
    .unwrap()
}

fn web(url: &str) -> OpenRouter {
    OpenRouter::with_endpoint_dialect(
        "parallel-key",
        OpenRouterConfig {
            max_retries: 0,
            ..OpenRouterConfig::default()
        },
        url,
        Dialect::ParallelGrounded,
    )
    .unwrap()
}

struct NoFiles;
impl LinkedFiles for NoFiles {
    fn read(&self, _path: &str) -> Linked {
        Linked::Missing
    }
}

async fn run(provider: &OpenRouter, today: &str) -> RunReport {
    run_on(SOURCE, provider, today).await
}

async fn run_on(source: &str, provider: &OpenRouter, today: &str) -> RunReport {
    let path = "src/polyfill.ts";
    let rules = [common::rule(
        "omnicaliber/todo-world-claim",
        json!({"todo_world_claim": {"today": today, "salience_context": "Browser compatibility"}}),
    )];
    let (report, _) = lint_linked_source_async(
        Format::from_path(path).unwrap(),
        source,
        &rules,
        LinkedInputs {
            path,
            files: &NoFiles,
        },
        Services::new(Some(provider)),
        &Cancellation::default(),
    )
    .await;
    report.unwrap()
}

/// Each finding as `check-id:subject`, naming the TODO by its subject.
fn checks(report: &RunReport) -> Vec<String> {
    report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .map(|finding| {
            let subject = ["Safari", "Q3", "Bun", "Deno"]
                .into_iter()
                .find(|subject| finding.message.contains(subject))
                .unwrap();
            format!("{}:{subject}", finding.finding_code.as_deref().unwrap())
        })
        .collect()
}

fn errors(report: &RunReport) -> Vec<String> {
    report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|failure| failure.message.clone())
        .collect()
}

fn conditions(requests: &Mutex<Vec<Value>>, field: &str) -> Vec<String> {
    let mut sent: Vec<_> = requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| request["state"][field].as_str().unwrap().to_owned())
        .collect();
    sent.sort();
    sent
}

#[tokio::test]
async fn the_gate_decides_what_is_verified_and_only_a_held_condition_is_actionable() {
    let (gate_url, gate_requests) = gate();
    let (web_url, web_requests) = verifier(true);
    let provider = local(&gate_url).with_verifier(web(&web_url));
    let report = run(&provider, "2026-12-10").await;

    assert_eq!(
        checks(&report),
        ["condition-met:Safari", "insufficient:Deno"]
    );
    assert!(errors(&report).is_empty(), "{:?}", errors(&report));
    let met = &report.artifacts()[0].findings()[0];
    assert!(met.message.contains("Safari supports the Popover API"));
    assert!(
        met.message.contains("verified on or after 2026-12-10"),
        "{}",
        met.message
    );
    assert!(matches!(
        met.related.as_slice(),
        [RelatedLocation::ExternalCitation { url, .. }] if url == "https://example.org/popover"
    ));

    // The issue-reference TODO belongs to todo-issue and never reaches a model.
    assert_eq!(conditions(&gate_requests, "claim").len(), 4);
    // The prior is never asked, so it can't settle a condition.
    for request in gate_requests.lock().unwrap().iter() {
        let asked: Vec<_> = request["questions"].as_object().unwrap().keys().collect();
        assert_eq!(asked, ["open_world_suitable", "salience"]);
        assert_eq!(
            request["state"]["salience_context"],
            "Browser compatibility"
        );
    }
    for request in web_requests.lock().unwrap().iter() {
        assert!(request["state"].get("salience_context").is_none());
    }
    // The internal migration is withheld and never sent to the web.
    assert_eq!(
        conditions(&web_requests, "condition"),
        [
            "Bun ships HTTP/3",
            "Deno ships WebTransport",
            "Safari supports the Popover API"
        ]
    );
}

#[tokio::test]
async fn without_web_evidence_conditions_are_not_checked() {
    // No web-grounded verifier: the gate runs, but nothing is verified.
    let (gate_url, _) = gate();
    let report = run(&local(&gate_url), "2026-12-10").await;
    assert_eq!(checks(&report), [""; 0]);
    let failed = errors(&report);
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|error| error.contains("needs a web-grounded verifier")),
        "{failed:?}"
    );

    // A verifier that returns no sources establishes nothing either.
    let (gate_url, _) = gate();
    let (web_url, _) = verifier(false);
    let report = run(&local(&gate_url).with_verifier(web(&web_url)), "2026-12-10").await;
    assert_eq!(checks(&report), [""; 0]);
    let failed = errors(&report);
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|error| error.contains("returned no evidence")),
        "{failed:?}"
    );
}

#[tokio::test]
async fn verdicts_are_reused_within_the_recheck_window_and_then_expire() {
    let directory = tempfile::tempdir().unwrap();
    let cache = DecisionCache::open(
        directory.path().join("decisions.sqlite3"),
        Duration::from_hours(24 * 365),
        "test",
    )
    .await
    .unwrap();
    let (gate_url, gate_requests) = gate();
    let (web_url, web_requests) = verifier(true);
    let provider = local(&gate_url)
        .with_cache(cache.clone())
        .with_verifier(web(&web_url).with_cache(cache));

    // 2026-12-10 is day 20_797 since 1970-01-01, so the 7-day window runs
    // 2026-12-10 through 2026-12-16.
    for today in ["2026-12-10", "2026-12-16"] {
        let report = run(&provider, today).await;
        assert_eq!(checks(&report).len(), 2);
    }
    assert_eq!(gate_requests.lock().unwrap().len(), 4);
    assert_eq!(web_requests.lock().unwrap().len(), 3);

    // A new window asks the verifier again; the gate's answers don't age.
    let report = run(&provider, "2026-12-17").await;
    assert_eq!(checks(&report).len(), 2);
    assert_eq!(gate_requests.lock().unwrap().len(), 4);
    assert_eq!(web_requests.lock().unwrap().len(), 6);
    let windows: Vec<_> = web_requests.lock().unwrap()[3..]
        .iter()
        .map(|request| request["state"]["recheck_window"].clone())
        .collect();
    assert_eq!(windows, vec![json!("2026-12-17"); 3]);
}

#[tokio::test]
async fn an_exhausted_budget_leaves_conditions_not_checked() {
    let (gate_url, _) = gate();
    let (web_url, web_requests) = verifier(true);
    let web = web(&web_url);
    let account = Account::new(
        Assumptions {
            source: "test".into(),
            budget_usd: Some(0.0),
            models: BTreeMap::from([(
                web.model().into(),
                ModelAssumptions {
                    per_request: 0.01,
                    input_per_million: 0.0,
                    output_per_million: 0.0,
                    bytes_per_token: 4.0,
                    output_tokens: 0.0,
                },
            )]),
        },
        false,
    )
    .unwrap();
    let provider = local(&gate_url).with_verifier(web.with_account(account.clone()).unwrap());
    let report = run(&provider, "2026-12-10").await;
    assert_eq!(checks(&report), [""; 0]);
    let failed = errors(&report);
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|error| error.contains("was not checked") && error.contains("budget exhausted")),
        "{failed:?}"
    );
    assert!(web_requests.lock().unwrap().is_empty());
    assert_eq!(account.report().unwrap().budget_skipped, 3);
}

#[tokio::test]
async fn a_suppressed_todo_makes_no_model_call() {
    let (gate_url, gate_requests) = gate();
    let (web_url, web_requests) = verifier(true);
    let provider = local(&gate_url).with_verifier(web(&web_url));
    let todo = "// TODO: remove this polyfill once Safari supports the Popover API.\n";
    let directive = "// omnicaliber-disable-next-line omnicaliber/todo-world-claim\n";
    let report = run_on(&format!("{directive}{todo}"), &provider, "2026-12-10").await;
    assert_eq!(checks(&report), Vec::<String>::new());
    assert!(errors(&report).is_empty(), "{:?}", errors(&report));
    assert!(gate_requests.lock().unwrap().is_empty());
    assert!(web_requests.lock().unwrap().is_empty());

    // The same TODO without the directive reaches both models.
    let report = run_on(todo, &provider, "2026-12-10").await;
    assert_eq!(checks(&report), ["condition-met:Safari"]);
    assert_eq!(gate_requests.lock().unwrap().len(), 1);
    assert_eq!(web_requests.lock().unwrap().len(), 1);
}
