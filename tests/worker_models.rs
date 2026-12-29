//! Host-managed decisions retain shared budgets, evidence, and incomplete checks.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;

use omnicaliber_core::{
    accounting::{Account, Assumptions},
    decisions::{
        OpenRouter, OpenRouterConfig,
        transport::{DecisionResponse, DecisionTransport, TransportFuture},
    },
    execution::{
        model_calls::ModelService,
        run_results::{Completion, Gate},
    },
    plugins::Cancellation,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Fake {
    calls: AtomicUsize,
    mode: &'static str,
    dispatched: tokio::sync::Notify,
}
impl DecisionTransport for Fake {
    fn post(&self, body: Value) -> TransportFuture<'_> {
        Box::pin(async move {
            let attempt = self.calls.fetch_add(1, Ordering::SeqCst);
            self.dispatched.notify_one();
            let status = if self.mode == "retry" && attempt == 0 {
                500
            } else {
                200
            };
            let mut answers = serde_json::Map::new();
            let state = body["state"].to_string();
            for (key, _) in body["questions"].as_object().unwrap() {
                let probability = match key.as_str() {
                    "coherent" => 0.99,
                    "contradiction" => {
                        if state.contains("including backups") {
                            0.99
                        } else {
                            0.01
                        }
                    }
                    "supported"
                        if (state.contains("Sign in with SAML")
                            || state.contains("Store primary data in the EU.")) =>
                    {
                        0.99
                    }
                    _ => 0.01,
                };
                answers.insert(key.clone(), json!({"type":"noul","noul":probability}));
            }
            let mut response = json!({"answers": answers});
            if self.mode != "unknown" && self.mode != "retry" {
                response["usage"] = json!({"cost": 0.25});
            }
            let stall = self.mode == "stall";
            Ok(DecisionResponse {
                status,
                retry_after: Some("0".into()),
                body: Box::pin(async move {
                    if stall {
                        std::future::pending::<()>().await;
                    }
                    Some(response.to_string().into_bytes())
                }),
            })
        })
    }
}
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let package = dir.path().join("omnicaliber_worker");
    fs::create_dir(&package).unwrap();
    for file in [
        "__init__.py",
        "_channel.py",
        "_limits.py",
        "document.py",
        "file_sets.py",
        "prose.py",
    ] {
        fs::copy(
            root.join("python/omnicaliber_worker").join(file),
            package.join(file),
        )
        .unwrap();
    }
    for file in [
        "review-policy.json",
        "review-local-policy.json",
        "review-document.json",
        "review-approved.json",
        "review-entity-policy.json",
        "review-entity-catalog.json",
        "review-entities.json",
        "proposal.py",
        "proposal.json",
        "proposal-policy.json",
        "capabilities.json",
        "proposal-contradiction.json",
        "proposal-supported.json",
        "proposal-unknown.json",
    ] {
        fs::copy(
            root.join("examples/plugins").join(file),
            dir.path().join(file),
        )
        .unwrap();
    }
    dir
}
fn provider(mode: &'static str, budget: f64) -> (OpenRouter, Account, Arc<Fake>) {
    let assumptions = Assumptions::parse(&json!({"source":"offline test", "budget_usd":budget, "models":{"test":{"per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}).to_string()).unwrap();
    let account = Account::new(assumptions, false).unwrap();
    let fake = Arc::new(Fake {
        calls: AtomicUsize::new(0),
        mode,
        dispatched: tokio::sync::Notify::new(),
    });
    let provider = OpenRouter::with_transport(
        OpenRouterConfig {
            model: "test".into(),
            concurrency: 2,
            max_retries: 1,
            timeout_seconds: 2,
        },
        fake.clone(),
        "test",
    )
    .unwrap()
    .with_account(account.clone())
    .unwrap();
    (provider, account, fake)
}
fn host(dir: &Path, provider: OpenRouter) -> common::Checker {
    common::Checker::load(common::registry(), &dir.join("proposal-policy.json"))
        .unwrap()
        .with_models(provider)
}
fn paths(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(|name| dir.join(name)).collect()
}

#[tokio::test]
async fn proposal_outcomes_preserve_evidence_and_uncertainty() {
    let dir = fixture();
    let (provider, account, fake) = provider("success", 10.0);
    let host = host(dir.path(), provider);
    let report = host
        .run(
            &paths(
                dir.path(),
                &[
                    "proposal-contradiction.json",
                    "proposal-supported.json",
                    "proposal-unknown.json",
                ],
            ),
            &[],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.artifacts()[0].findings().len(), 1, "{report:#?}");
    assert_eq!(report.artifacts()[0].findings()[0].fragments().len(), 2);
    assert!(report.artifacts()[1].failures().is_empty());
    assert!(report.artifacts()[1].findings().is_empty());
    assert!(!report.artifacts()[2].failures().is_empty());
    assert_eq!(fake.calls.load(Ordering::SeqCst), 3);
    let ledger = account.report().unwrap();
    assert_eq!(ledger.entries.len(), 3);
    for entry in ledger.entries {
        assert_eq!(entry.context.rule_id, "proposal/capabilities");
        assert_eq!(entry.context.sources.len(), 2);
        assert_eq!(entry.reported_usd, Some(0.25));
    }
}

#[tokio::test]
async fn planning_and_deterministic_selection_do_not_need_models() {
    let dir = fixture();
    let host = common::Checker::load(common::registry(), &dir.path().join("proposal-policy.json"))
        .unwrap();
    let paths = paths(dir.path(), &["proposal-supported.json"]);
    let selected = vec!["omnicaliber/json-schema".into()];
    let plan = host
        .run(&paths, &[], true, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(plan.completion(), Completion::Planned);
    let artifact = &plan.artifacts()[0];
    let rule = "proposal/capabilities";
    assert_eq!(artifact.inputs()[rule].len(), 2);
    assert!(!artifact.completed().iter().any(|id| id.as_str() == rule));

    let (client, ledger, fake) = provider("success", 5.0);
    let connected = host.with_models(client);
    let plan = connected
        .run(&paths, &[], true, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(plan.completion(), Completion::Planned);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    assert!(ledger.report().unwrap().entries.is_empty());

    fs::remove_file(dir.path().join("capabilities.json")).unwrap();
    let missing = connected
        .run(&paths, &[], true, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(missing.gate(), Gate::Error);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    let local = connected
        .run(&paths, &selected, false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(local.gate(), Gate::Clean);
}

#[tokio::test]
async fn exhaustion_and_failed_retries_retain_local_findings() {
    for (mode, budget, calls) in [("success", 0.0, 0), ("retry", 1.0, 1), ("retry", 3.0, 2)] {
        let dir = fixture();
        let policy_path = dir.path().join("proposal-policy.json");
        let mut policy: Value =
            serde_json::from_str(&fs::read_to_string(&policy_path).unwrap()).unwrap();
        policy["rules"]["omnicaliber/json-schema"]["options"]["schema"]["required"] =
            json!(["missing"]);
        fs::write(&policy_path, policy.to_string()).unwrap();
        let (provider, account, fake) = provider(mode, budget);
        let report = host(dir.path(), provider)
            .run(
                &paths(dir.path(), &["proposal-supported.json"]),
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        assert_eq!(fake.calls.load(Ordering::SeqCst), calls);
        assert!(
            report.artifacts()[0]
                .findings()
                .iter()
                .any(|f| f.rule_id == "omnicaliber/json-schema")
        );
        if calls < 2 {
            assert_eq!(report.completion(), Completion::Partial);
        }
        assert_eq!(account.report().unwrap().entries.len(), calls);
    }
}

#[tokio::test]
async fn unknown_usage_and_cancelled_dispatch_keep_reservations() {
    for mode in ["unknown", "stall"] {
        let dir = fixture();
        let (provider, account, fake) = provider(mode, 1.0);
        let host = host(dir.path(), provider);
        let cancellation = Cancellation::default();
        let paths = paths(dir.path(), &["proposal-contradiction.json"]);
        let run = host.run(&paths, &[], false, &cancellation);
        tokio::pin!(run);
        if mode == "stall" {
            tokio::select! { () = fake.dispatched.notified() => {}, _ = &mut run => panic!("completed before dispatch") }
            cancellation.cancel();
        }
        let report = run.await.unwrap();
        if mode == "stall" {
            assert_eq!(report.completion(), Completion::Partial);
        }
        let ledger = account.report().unwrap();
        assert_eq!(ledger.entries.len(), 1);
        assert_eq!(ledger.entries[0].reported_usd, None);
        assert!((ledger.entries[0].estimated_usd - 1.0).abs() < f64::EPSILON);
    }
}

#[tokio::test]
async fn worker_deadline_includes_callback_wait() {
    let dir = fixture();
    let policy_path = dir.path().join("proposal-policy.json");
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(&policy_path).unwrap()).unwrap();
    policy["plugins"][0]["timeout_seconds"] = json!(1);
    fs::write(&policy_path, policy.to_string()).unwrap();
    let (provider, account, _) = provider("stall", 1.0);
    let report = tokio::time::timeout(
        Duration::from_secs(3),
        host(dir.path(), provider).run(
            &paths(dir.path(), &["proposal-supported.json"]),
            &[],
            false,
            &Cancellation::default(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(account.report().unwrap().entries.len(), 1);
}

#[tokio::test]
async fn builtins_and_workers_share_admission_and_source_attribution() {
    let dir = fixture();
    let policy_path = dir.path().join("proposal-policy.json");
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(&policy_path).unwrap()).unwrap();
    policy["overrides"] = json!([{"files":["*.md"], "rules":{"omnicaliber/json-schema":{"enabled":false},"proposal/capabilities":{"enabled":false},"omnicaliber/unslop-decision-model":{}}}]);
    fs::write(&policy_path, policy.to_string()).unwrap();
    fs::write(dir.path().join("note.md"), "A plain sentence.").unwrap();
    let (provider, account, fake) = provider("stall", 1.0);
    let host = host(dir.path(), provider);
    let cancellation = Cancellation::default();
    let paths = paths(dir.path(), &["note.md", "proposal-supported.json"]);
    let report = host.run(&paths, &[], false, &cancellation).await.unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    let ledger = account.report().unwrap();
    assert_eq!(ledger.budget_skipped, 1);
    assert_eq!(ledger.entries.len(), 1);
    assert_eq!(
        ledger.entries[0].context.rule_id,
        "omnicaliber/unslop-decision-model"
    );
    assert_eq!(ledger.entries[0].context.sources.len(), 1);
}

#[tokio::test]
async fn duplicate_worker_requests_reuse_once_and_keep_each_dependency() {
    let dir = fixture();
    let (provider, account, fake) = provider("success", 10.0);
    let cache = omnicaliber_core::decision_cache::DecisionCache::open(
        dir.path().join("cache.sqlite"),
        Duration::from_secs(60),
        "test",
    )
    .await
    .unwrap();
    let host = host(dir.path(), provider.with_cache(cache));
    fs::copy(
        dir.path().join("proposal-supported.json"),
        dir.path().join("copy.json"),
    )
    .unwrap();
    let paths = paths(dir.path(), &["proposal-supported.json", "copy.json"]);
    let report = host
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean, "{report:#?}");
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    let ledger = account.report().unwrap();
    assert_eq!(ledger.entries.len(), 1);
    assert_eq!(ledger.reuse.len(), 1);
    assert_ne!(
        ledger.entries[0].context.artifact,
        ledger.reuse[0].context.artifact
    );
    assert_eq!(ledger.reuse[0].context.sources.len(), 2);
    assert_eq!(
        ledger.reuse[0].origin.as_ref().unwrap().request_id,
        ledger.entries[0].context.request_id
    );
}

#[tokio::test]
async fn discarded_answers_and_ignored_failures_cannot_hide_work() {
    for budget in [0.0, 10.0] {
        let dir = fixture();
        let script = dir.path().join("proposal.py");
        let text = fs::read_to_string(&script).unwrap();
        let start = text.find("def check(").unwrap();
        let end = text.find("\n\nIDENTITY").unwrap();
        let check = r#"def check(facts: Facts, _options: dict) -> Iterable[Finding]:
    claim = facts.field("proposal", "claim")
    yield facts.finding("completed finding before callback", claim)
    try:
        facts.decide(claim.text(), {"supported": "Supported?"})
    except ValueError:
        return
    raise ValueError("discarded answer")
"#;
        fs::write(
            script,
            format!("{}{}{}", &text[..start], check, &text[end..]),
        )
        .unwrap();
        let (provider, account, fake) = provider("success", budget);
        let report = host(dir.path(), provider)
            .run(
                &paths(dir.path(), &["proposal-supported.json"]),
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
        if budget == 0.0 {
            assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
        } else {
            assert_eq!(
                account.report().unwrap().entries[0].reported_usd,
                Some(0.25)
            );
        }
    }
}

#[tokio::test]
async fn mismatched_or_missing_product_evidence_makes_no_paid_call() {
    for changes in [
        json!({"product":"wrong", "plan":"Growth", "claim":"A claim"}),
        json!({"product":"Acme Cloud", "plan":"Growth"}),
    ] {
        let dir = fixture();
        let path = dir.path().join("proposal-supported.json");
        fs::write(&path, changes.to_string()).unwrap();
        let (provider, _, fake) = provider("success", 10.0);
        let report = host(dir.path(), provider)
            .run(&[path], &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn cancelled_builtin_model_preserves_completed_local_findings() {
    let dir = fixture();
    let policy =
        json!({"rules":{"omnicaliber/no-em-dash":{}, "omnicaliber/unslop-decision-model":{}}});
    fs::write(dir.path().join("proposal-policy.json"), policy.to_string()).unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "A sentence — with a dash.").unwrap();
    let (provider, account, fake) = provider("stall", 1.0);
    let host = host(dir.path(), provider);
    let cancel = Cancellation::default();
    let paths = [path];
    let run = host.run(&paths, &[], false, &cancel);
    tokio::pin!(run);
    tokio::select! { () = fake.dispatched.notified() => {}, _ = &mut run => panic!("completed before dispatch") }
    cancel.cancel();
    let report = run.await.unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0]
            .completed()
            .iter()
            .any(|id| *id == "omnicaliber/no-em-dash")
    );
    assert_eq!(account.report().unwrap().entries.len(), 1);
}

#[test]
fn attached_verifiers_are_rejected_before_any_dispatch() {
    let (main, account, main_fake) = provider("success", 10.0);
    let (_, _, verifier_fake) = provider("success", 10.0);
    let verifier = OpenRouter::with_transport(
        OpenRouterConfig {
            model: "test".into(),
            ..Default::default()
        },
        verifier_fake.clone(),
        "unmetered verifier",
    )
    .unwrap();
    let error = ModelService::new(main.with_verifier(verifier))
        .err()
        .expect("attached verifier must be rejected");
    assert!(error.contains("attached verifiers are unsupported"));
    assert_eq!(main_fake.calls.load(Ordering::SeqCst), 0);
    assert_eq!(verifier_fake.calls.load(Ordering::SeqCst), 0);
    assert!(account.report().unwrap().entries.is_empty());
}

#[tokio::test]
async fn document_consistency_examples_preserve_findings_and_failures() {
    let dir = fixture();
    let paths = paths(dir.path(), &["review-document.json"]);
    let local = common::Checker::load(
        common::registry(),
        &dir.path().join("review-local-policy.json"),
    )
    .unwrap();
    let report = local
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.completion(), Completion::Partial, "{report:#?}");
    assert_eq!(report.artifacts()[0].findings().len(), 3, "{report:#?}");
    assert_eq!(report.artifacts()[0].failures().len(), 1, "{report:#?}");
    for budget in [0.0, 10.0] {
        let (provider, account, _) = provider("success", budget);
        let host =
            common::Checker::load(common::registry(), &dir.path().join("review-policy.json"))
                .unwrap()
                .with_models(provider);
        let report = host
            .run(&paths, &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.completion(), Completion::Partial, "{report:#?}");
        assert_eq!(
            report.artifacts()[0].findings().len(),
            if budget == 0.0 { 3 } else { 4 },
            "{report:#?}"
        );
        for finding in report.artifacts()[0].findings() {
            assert_eq!(finding.fragments().len(), 2);
            assert_ne!(finding.primary().source, finding.fragments()[1].source);
        }
        assert_eq!(
            account.report().unwrap().entries.len(),
            if budget == 0.0 { 0 } else { 6 }
        );
    }
}

#[tokio::test]
async fn document_consistency_invalidates_either_input_and_reuses_unchanged_decisions() {
    let dir = fixture();
    let (provider, _, fake) = provider("success", 20.0);
    let cache = omnicaliber_core::decision_cache::DecisionCache::open(
        dir.path().join("review-cache.sqlite"),
        Duration::from_secs(60),
        "test",
    )
    .await
    .unwrap();
    let host = common::Checker::load(common::registry(), &dir.path().join("review-policy.json"))
        .unwrap()
        .with_models(provider.with_cache(cache));
    let paths = paths(dir.path(), &["review-document.json"]);
    for (file, key, expected_calls) in [
        (None, "", 5),
        (None, "", 5),
        (Some("review-document.json"), "supported", 6),
        (Some("review-approved.json"), "storage", 9),
    ] {
        if let Some(file) = file {
            let path = dir.path().join(file);
            let mut value: Value =
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            value[key]["value"] = json!(format!(
                "{} Updated qualification.",
                value[key]["value"].as_str().unwrap()
            ));
            fs::write(path, value.to_string()).unwrap();
        }
        let report = host
            .run(&paths, &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(
            fake.calls.load(Ordering::SeqCst),
            expected_calls,
            "{report:#?}"
        );
    }
}

#[tokio::test]
async fn document_consistency_extraction_failure_preserves_another_document() {
    let dir = fixture();
    fs::write(dir.path().join("broken.json"), "{broken").unwrap();
    let host = common::Checker::load(
        common::registry(),
        &dir.path().join("review-local-policy.json"),
    )
    .unwrap();
    let report = host
        .run(
            &paths(dir.path(), &["broken.json", "review-document.json"]),
            &[],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert!(!report.artifacts()[0].failures().is_empty());
    assert_eq!(report.artifacts()[1].findings().len(), 3, "{report:#?}");
}

#[tokio::test]
async fn document_consistency_entity_join_retains_failures_and_tracks_catalog_edits() {
    let dir = fixture();
    let policy = dir.path().join("review-entity-policy.json");
    let catalog = dir.path().join("review-entity-catalog.json");
    let paths = paths(dir.path(), &["review-entities.json"]);
    let host = common::Checker::load(common::registry(), &policy).unwrap();
    for step in 0..4 {
        let report = host
            .run(&paths, &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.completion(), Completion::Partial, "{report:#?}");
        let findings = report.artifacts()[0].findings();
        assert_eq!(findings.len(), usize::from(step != 2), "{report:#?}");
        if step != 2 {
            assert!(findings[0].message.contains("alpha"));
            assert_eq!(findings[0].fragments().len(), 2);
            assert_ne!(
                findings[0].primary().source,
                findings[0].fragments()[1].source
            );
        }
        let errors = format!("{:?}", report.artifacts()[0].failures());
        assert!(errors.contains("0 approved matches"), "{errors}");
        assert!(errors.contains("2 approved matches"), "{errors}");
        assert!(errors.contains("malformed record"), "{errors}");
        let mut value: Value =
            serde_json::from_str(&fs::read_to_string(&catalog).unwrap()).unwrap();
        let rows = value["products"].as_array_mut().unwrap();
        rows.reverse();
        if step == 1 {
            let alpha = rows
                .iter()
                .find(|row| row["entity"] == "alpha")
                .unwrap()
                .clone();
            rows.push(alpha);
        } else if step == 2 {
            let index = rows
                .iter()
                .position(|row| row["entity"] == "alpha")
                .unwrap();
            rows.remove(index);
        }
        fs::write(&catalog, value.to_string()).unwrap();
    }
}

#[tokio::test]
async fn document_consistency_entity_join_uses_context_and_rejects_unknown_keys() {
    let dir = fixture();
    let policy_path = dir.path().join("review-entity-policy.json");
    let catalog = dir.path().join("review-entity-catalog.json");
    let primary = dir.path().join("review-entities.json");
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(&policy_path).unwrap()).unwrap();
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&primary).unwrap()).unwrap();
    let mut rows = vec![data["claims"][0].clone()];
    rows[0]["customer_id"] = rows[0]["entity"].take();
    data["claims"] = json!(rows);
    fs::write(&primary, data.to_string()).unwrap();
    let target = &mut policy["rules"]["proposal/review-local"]["options"]["targets"][0];
    target["fields"] = json!({"entity":"$.customer_id","product":"$.product","plan":"$.plan","context":"$.context","unit":"$.unit","qualification":"$.qualification","complete":"$.complete","value":"$.value"});
    fs::write(&policy_path, policy.to_string()).unwrap();
    let mut approved: Value = serde_json::from_str(&fs::read_to_string(&catalog).unwrap()).unwrap();
    approved["products"] = json!([approved["products"][1].clone()]);
    for scenario in ["matching", "context", "key"] {
        if scenario == "context" {
            approved["products"][0]["context"] = json!("another contract");
        }
        if scenario == "key" {
            approved["products"][0]["entity"] = Value::Null;
        }
        fs::write(&catalog, approved.to_string()).unwrap();
        let report = common::Checker::load(common::registry(), &policy_path)
            .unwrap()
            .run(
                std::slice::from_ref(&primary),
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            report.artifacts()[0].findings().len(),
            usize::from(scenario == "matching"),
            "{report:#?}"
        );
        assert_eq!(
            report.completion(),
            if scenario == "matching" {
                Completion::Complete
            } else {
                Completion::Partial
            },
            "{report:#?}"
        );
    }
}

#[tokio::test]
async fn document_consistency_entity_join_supports_compound_keys_in_one_document() {
    let dir = fixture();
    let policy_path = dir.path().join("review-entity-policy.json");
    let primary = dir.path().join("review-entities.json");
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(&policy_path).unwrap()).unwrap();
    policy["rules"]["proposal/review-local"]["options"]["targets"][0]["references"] =
        json!([{"source":"primary","records":"$.catalog[*]"}]);
    fs::write(&policy_path, policy.to_string()).unwrap();
    let data: Value = serde_json::from_str(&fs::read_to_string(&primary).unwrap()).unwrap();
    let claim = data["claims"][0].clone();
    let mut missing_key = claim.clone();
    missing_key["entity"] = Value::Null;
    let mut growth = claim.clone();
    growth["value"] = json!(25);
    let mut enterprise = claim.clone();
    enterprise["plan"] = json!("Enterprise");
    enterprise["value"] = json!(100);
    fs::write(
        &primary,
        json!({"claims":[claim,missing_key],"catalog":[enterprise,growth]}).to_string(),
    )
    .unwrap();
    let report = common::Checker::load(common::registry(), &policy_path)
        .unwrap()
        .run(&[primary], &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.completion(), Completion::Partial, "{report:#?}");
    assert_eq!(report.artifacts()[0].findings().len(), 1, "{report:#?}");
    let fragments = report.artifacts()[0].findings()[0].fragments();
    assert_eq!(
        fragments[0].structured.as_ref().unwrap().record_pointer,
        "/claims/0"
    );
    assert_eq!(
        fragments[1].structured.as_ref().unwrap().record_pointer,
        "/catalog/1"
    );
    assert_eq!(report.artifacts()[0].failures().len(), 1, "{report:#?}");
}
