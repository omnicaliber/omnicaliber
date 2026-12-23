//! End-to-end tests for the conceptual-type facet pipeline (ADR 0026): the
//! deterministic-first cascade, the gated/cached `Choice` classifier, and
//! type-targeted union dispatch. The two worked examples from internal/188 drive
//! it: a markdown document classified as the `email` genre gates a
//! placeholder-flagging prose rule; the same mechanism gates the image visual
//! rule on the `chart` type.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;
use omnicaliber_core::execution::Services;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use omnicaliber_core::artifacts::markdown::Document;
use omnicaliber_core::classify::{self, ArtifactSignals, Modality};
use omnicaliber_core::config::Config;
use omnicaliber_core::decisions::{OpenRouter, OpenRouterConfig};
use omnicaliber_core::semantic::lint_async;
use serde_json::{Value, json};

/// A one-shot decision server returning each queued response in order. Each
/// element is the JSON body for one request; the handler answers and closes.
fn server(responses: Vec<Value>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    std::thread::spawn(move || {
        for body in responses {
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
                if let Some(index) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = String::from_utf8_lossy(&data[..header_end]).to_lowercase();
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

/// A choice answer naming one score per option value.
fn choice(scores: &[(&str, f64)]) -> Value {
    let scores: serde_json::Map<String, Value> = scores
        .iter()
        .map(|(option, score)| ((*option).to_owned(), json!(score)))
        .collect();
    json!({"answers": {"genre": {"type": "choice", "probabilities": scores}}})
}

/// The email-genre demo config: a placeholder rule gated on `genre/email@1`,
/// with a front-matter/path signal and a model fallback over {email, other}.
fn email_demo_config() -> Config {
    serde_json::from_value(json!({
        "rules": {
            "omnicaliber/prose-placeholder": { "requires": "genre/email@1" }
        },
        "facets": {
            "genre": {
                "question": "Is this document an email or newsletter intended to be sent to recipients?",
                "version": 1,
                "threshold": 0.6,
                "signals": [
                    {
                        "type": "genre/email@1",
                        "front_matter": ["email", "newsletter"],
                        "paths": ["emails/**"]
                    }
                ]
            }
        }
    }))
    .unwrap()
}

const BODY: &str = "# Hello\n\nWelcome {{first_name}}, your code is here.\n";

fn findings(outcome: &omnicaliber_core::execution::run_results::RunReport) -> Vec<String> {
    outcome
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .map(|finding| finding.rule_id.as_str().to_owned())
        .collect()
}

/// Compose the pipeline: classify, gate the selected rules, then lint.
async fn run(
    config: &omnicaliber_core::config::ScopedConfig,
    path: &Path,
    signals: ArtifactSignals<'_>,
    modality: &Modality,
    document: &Document<'_>,
    provider: Option<&OpenRouter>,
) -> Vec<String> {
    let plan = config.facet_plan(Some(path)).unwrap();
    let rules = config.select(Some(path), &[]).unwrap().builtin;
    let (facets, errors) = classify::classify(&plan, &signals, modality, provider).await;
    assert!(errors.is_empty(), "classification failed: {errors:?}");
    let gated = classify::gate(rules, &plan, &facets, |rule| rule.id());
    findings(
        &lint_async(
            document,
            &gated,
            Services::new(provider),
            &omnicaliber_core::cancellation::Cancellation::default(),
        )
        .await,
    )
}

#[tokio::test]
async fn front_matter_signal_wins_and_activates_the_gated_rule() {
    let root = std::env::temp_dir().join("facet-fm");
    let config = email_demo_config()
        .compile(common::opt_in_registry(), &root)
        .unwrap();
    let path = root.join("message.md");
    let document = Document::parse(BODY);
    let signals = ArtifactSignals {
        front_matter_type: Some("email"),
        relative_path: Some(Path::new("message.md")),
        filename: Some("message.md"),
    };
    let modality = Modality::Prose(classify::prose_slice(
        Some("type: email"),
        Some("# Hello"),
        BODY,
    ));
    // The declared signal classifies it `email` for free; the placeholder fires.
    let fired = run(&config, &path, signals, &modality, &document, None).await;
    assert!(
        fired.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{fired:?}"
    );
}

#[tokio::test]
async fn path_signal_classifies_without_front_matter() {
    let root = std::env::temp_dir().join("facet-path");
    let config = email_demo_config()
        .compile(common::opt_in_registry(), &root)
        .unwrap();
    let path = root.join("emails/weekly.md");
    let document = Document::parse(BODY);
    let signals = ArtifactSignals {
        front_matter_type: None,
        relative_path: Some(Path::new("emails/weekly.md")),
        filename: Some("weekly.md"),
    };
    let modality = Modality::Prose(classify::prose_slice(None, Some("# Hello"), BODY));
    let fired = run(&config, &path, signals, &modality, &document, None).await;
    assert!(
        fired.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{fired:?}"
    );
}

#[tokio::test]
async fn unmatched_deterministic_signal_gates_the_rule_off() {
    // A deterministic-only namespace (no model `Choice`): a document whose
    // signals do not match is left unclassified, so the rule gated on
    // `genre/email@1` simply does not run. No provider is needed.
    let config: Config = serde_json::from_value(json!({
        "rules": { "omnicaliber/prose-placeholder": { "requires": "genre/email@1" } },
        "facets": {
            "genre": {
                "signals": [ { "type": "genre/email@1", "front_matter": ["email"] } ]
            }
        }
    }))
    .unwrap();
    let root = std::env::temp_dir().join("facet-off");
    let config = config.compile(common::opt_in_registry(), &root).unwrap();
    let path = root.join("notes.md");
    let document = Document::parse(BODY);
    let signals = ArtifactSignals {
        front_matter_type: Some("blog"),
        relative_path: Some(Path::new("notes.md")),
        filename: Some("notes.md"),
    };
    let modality = Modality::Prose(classify::prose_slice(None, Some("# Hello"), BODY));
    let fired = run(&config, &path, signals, &modality, &document, None).await;
    assert!(
        !fired.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{fired:?}"
    );
}

#[tokio::test]
async fn model_classifies_the_remainder_and_gates_on_the_calibrated_score() {
    let root = std::env::temp_dir().join("facet-model");
    let config = email_demo_config()
        .compile(common::opt_in_registry(), &root)
        .unwrap();
    let path = root.join("ambiguous.md");
    let document = Document::parse(BODY);
    let modality = Modality::Prose(classify::prose_slice(None, None, BODY));

    // Confident email: above threshold, the gated rule runs.
    let (url, _) = server(vec![choice(&[("email", 0.9), ("other", 0.1)])]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let fired = run(
        &config,
        &path,
        ArtifactSignals::default(),
        &modality,
        &document,
        Some(&provider),
    )
    .await;
    assert!(
        fired.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{fired:?}"
    );

    // Confident other: the classifier picks `other`, which satisfies nothing.
    let (url, _) = server(vec![choice(&[("email", 0.1), ("other", 0.9)])]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let silent = run(
        &config,
        &path,
        ArtifactSignals::default(),
        &modality,
        &document,
        Some(&provider),
    )
    .await;
    assert!(
        !silent.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{silent:?}"
    );

    // Low confidence: the uncertain middle routes to `unknown`, not a guess.
    let (url, _) = server(vec![choice(&[("email", 0.4), ("other", 0.3)])]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let unsure = run(
        &config,
        &path,
        ArtifactSignals::default(),
        &modality,
        &document,
        Some(&provider),
    )
    .await;
    assert!(
        !unsure.contains(&"omnicaliber/prose-placeholder".to_owned()),
        "{unsure:?}"
    );
}

#[tokio::test]
async fn image_modality_classifies_a_chart_and_gates_the_visual_rule() {
    // The same pipeline over the image modality: the vision `Choice` classifies
    // the image, and the gate runs `omnicaliber/image-visual-decision-model` (its pie-chart check) only
    // when the image is a chart.
    let config: Config = serde_json::from_value(json!({
        "rules": { "omnicaliber/image-visual-decision-model": { "requires": "chart/chart@1" } },
        "facets": {
            "chart": {
                "question": "Is this image primarily a chart or graph?",
                "version": 1,
                "threshold": 0.6
            }
        }
    }))
    .unwrap();
    let scoped = config
        .compile(
            common::opt_in_registry(),
            &std::env::temp_dir().join("facet-chart"),
        )
        .unwrap();
    let plan = scoped.facet_plan(None).unwrap();
    let modality = Modality::image(b"png-bytes-stand-in");
    let chart_type = omnicaliber_core::facet::ConceptualType::parse("chart/chart@1").unwrap();

    // Classified a chart: the visual rule survives the gate.
    let (url, _) = server(vec![
        json!({"answers": {"chart": {"type": "choice", "probabilities": {"chart": 0.95, "other": 0.05}}}}),
    ]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let (facets, errors) = classify::classify(
        &plan,
        &ArtifactSignals::default(),
        &modality,
        Some(&provider),
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(facets.satisfies(&chart_type));
    let gated = classify::gate(
        scoped.select(None, &[]).unwrap().builtin,
        &plan,
        &facets,
        |rule| rule.id(),
    );
    assert!(
        gated
            .iter()
            .any(|rule| rule.id() == "omnicaliber/image-visual-decision-model"),
        "chart should activate the rule"
    );

    // Classified not-a-chart: the gate drops the rule entirely.
    let (url, _) = server(vec![
        json!({"answers": {"chart": {"type": "choice", "probabilities": {"chart": 0.1, "other": 0.9}}}}),
    ]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let (facets, _) = classify::classify(
        &plan,
        &ArtifactSignals::default(),
        &modality,
        Some(&provider),
    )
    .await;
    assert!(!facets.satisfies(&chart_type));
    let gated = classify::gate(
        scoped.select(None, &[]).unwrap().builtin,
        &plan,
        &facets,
        |rule| rule.id(),
    );
    assert!(
        !gated
            .iter()
            .any(|rule| rule.id() == "omnicaliber/image-visual-decision-model"),
        "non-chart gates the rule off"
    );
}

#[tokio::test]
async fn unsatisfiable_requirement_fails_loud() {
    // A rule targets a type no signal declares and no classifier namespace can
    // emit (no facets entry for `topic`): compilation rejects it, never a
    // silent pass (ADR 0026, internal/183).
    let config: Config = serde_json::from_value(json!({
        "rules": { "omnicaliber/prose-placeholder": { "requires": "topic/legal@1" } }
    }))
    .unwrap();
    let error = config
        .compile(
            common::opt_in_registry(),
            &std::env::temp_dir().join("facet-fail"),
        )
        .err()
        .expect("unsatisfiable requirement must fail loud");
    assert!(error.contains("topic/legal@1"), "{error}");
}

#[tokio::test]
async fn adding_a_type_changes_the_option_set_and_the_cache_key() {
    // The candidate option set rides in the decision body, so widening it (a new
    // target type) changes the cache key: a classification cached against the old
    // set is not reused. We observe this through the decision server being hit
    // again after the option set changes, and not when it is unchanged.
    let directory = std::env::temp_dir().join("facet-cache-invalidation");
    // Start from a clean cache so the first classification is a guaranteed miss,
    // independent of any earlier run.
    let _ = std::fs::remove_dir_all(&directory);
    let cache = omnicaliber_core::decision_cache::DecisionCache::open(
        directory.join("decisions.sqlite3"),
        Duration::from_secs(3600),
        "test",
    )
    .await
    .unwrap();

    let modality = Modality::Prose("a short document body".to_owned());

    // First option set {email, other}: one server hit, then a cache hit.
    let narrow = email_demo_config()
        .compile(
            common::registry(),
            &std::env::temp_dir().join("facet-cache-a"),
        )
        .unwrap();
    let (url, requests) = server(vec![
        choice(&[("email", 0.9), ("other", 0.1)]),
        // A second response is available but should go unused on a cache hit.
        choice(&[("email", 0.9), ("other", 0.1)]),
    ]);
    let provider = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(cache.clone());
    for _ in 0..2 {
        let plan = narrow.facet_plan(None).unwrap();
        let (facets, errors) = classify::classify(
            &plan,
            &ArtifactSignals::default(),
            &modality,
            Some(&provider),
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        assert!(
            facets.satisfies(
                &omnicaliber_core::facet::ConceptualType::parse("genre/email@1").unwrap()
            )
        );
    }
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "second call should hit cache"
    );

    // Widen the option set with a second target type: the key changes, so the
    // cached narrow answer is not reused and the server is hit again.
    let wide: Config = serde_json::from_value(json!({
        "rules": {
            "omnicaliber/prose-placeholder": { "requires": "genre/email@1" },
            "omnicaliber/no-em-dash": { "requires": "genre/spec@1" }
        },
        "facets": {
            "genre": {
                "question": "Is this document an email or newsletter intended to be sent to recipients?",
                "version": 1,
                "threshold": 0.6,
                "signals": [
                    { "type": "genre/email@1", "front_matter": ["email"] }
                ]
            }
        }
    }))
    .unwrap();
    let wide = wide
        .compile(
            common::registry(),
            &std::env::temp_dir().join("facet-cache-b"),
        )
        .unwrap();
    let (url, requests) = server(vec![choice(&[
        ("email", 0.9),
        ("other", 0.05),
        ("spec", 0.05),
    ])]);
    let provider = OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url)
        .unwrap()
        .with_cache(cache);
    let plan = wide.facet_plan(None).unwrap();
    let (_facets, errors) = classify::classify(
        &plan,
        &ArtifactSignals::default(),
        &modality,
        Some(&provider),
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "a widened option set must miss the cache and hit the server"
    );
}

#[tokio::test]
async fn extracted_images_gate_visual_checks_and_preserve_parent_and_partial_failures() {
    use omnicaliber_core::{
        artifacts::evidence::Snapshot,
        execution::lint_extracted_images,
        image_extraction::{Candidate, Coverage, Extraction, Location},
    };
    let config: Config = serde_json::from_value(json!({
        "rules": {"omnicaliber/image-visual-decision-model": {"requires": "chart/chart@1"}},
        "facets": {"chart": {"question": "Is this image primarily a chart?", "threshold": 0.8}}
    }))
    .unwrap();
    let plan = config
        .facet_plan()
        .unwrap()
        .for_rules(&["omnicaliber/image-visual-decision-model"]);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let (url, requests) = server(vec![
        json!({"answers":{"chart":{"type":"choice","probabilities":{"chart":0.95,"other":0.05}}}}),
        json!({"answers":{
            "overlapping_text":{"type":"noul","noul":0.01},
            "clipped_text":{"type":"noul","noul":0.01},
            "malformed_anatomy":{"type":"noul","noul":0.01},
            "pie_chart":{"type":"noul","noul":0.95}
        }}),
        json!({"answers":{"chart":{"type":"choice","probabilities":{"chart":0.05,"other":0.95}}}}),
        json!({"answers":{"chart":{"type":"choice","probabilities":{"chart":0.5,"other":0.5}}}}),
    ]);
    let provider =
        OpenRouter::with_endpoint("test-key", OpenRouterConfig::default(), &url).unwrap();
    let report = lint_extracted_images(
        Extraction {
            parent: Snapshot::new(b"original PDF"),
            method: "fixture extraction".into(),
            coverage: Coverage::EmbeddedImages,
            images: (0..3)
                .map(|number| Candidate {
                    png: png.clone(),
                    location: Location::Pdf {
                        page: 1,
                        image: number,
                    },
                })
                .collect(),
            errors: vec!["page 2 failed to extract".into()],
        },
        &[common::rule(
            "omnicaliber/image-visual-decision-model",
            serde_json::json!({}),
        )],
        None,
        Some(&plan),
        Some(&provider),
    )
    .await;
    assert_eq!(
        report.completion(),
        omnicaliber_core::execution::run_results::Completion::Partial
    );
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    let details = report.details().unwrap();
    assert_eq!(details["parent"], json!(Snapshot::new(b"original PDF")));
    let artifact = &report.artifacts()[0];
    assert_eq!(
        artifact.execution_errors()[0].message,
        "page 2 failed to extract"
    );
    assert_eq!(artifact.findings().len(), 4);
    assert!(
        artifact
            .findings()
            .iter()
            .any(
                |finding| finding.finding_code.as_deref() == Some("pie_chart")
                    && (finding.confidence.unwrap() - 0.95).abs() < f64::EPSILON
            )
    );
    assert_eq!(
        artifact.findings()[0]
            .primary()
            .evidence
            .representation()
            .original(),
        &Snapshot::new(&png)
    );
    assert_eq!(details["images"][1]["skipped"], true);
    assert_eq!(details["images"][2]["skipped"], true);
    assert!(
        details["images"][2]["facets"]
            .to_string()
            .contains("chart/unknown@1")
    );
    assert_eq!(requests.lock().unwrap().len(), 4);
}
