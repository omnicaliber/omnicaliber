//! Downstream rules consume managed prose without private modules or worker envelopes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;
#[path = "../examples/native/compare.rs"]
mod comparison;
use omnicaliber_core::execution::run_results::OutcomeStatus;
use omnicaliber_core::{
    artifacts::evidence::Snapshot,
    execution::{
        native::ProseCheck,
        run_results::{Completion, Gate},
    },
    plugins::{Cancellation, Host},
};
use serde_json::json;
use std::{collections::BTreeMap, fs};

fn fixture(reference: Option<&str>) -> (tempfile::TempDir, Host) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("statement.txt"),
        "Refunds are available for 30 days.",
    )
    .unwrap();
    if let Some(reference) = reference {
        fs::write(dir.path().join("reference.txt"), reference).unwrap();
    }
    fs::write(dir.path().join("policy.json"), json!({"plugins":[],"rules":{},"sources":{"reference":"reference.txt"},"source_memory_mib":8}).to_string()).unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    (dir, host)
}
async fn prepare(host: &Host, dir: &std::path::Path, cancel: &Cancellation) -> ProseCheck {
    host.prepare_prose_check(
        "example/compare",
        &dir.join("statement.txt"),
        &BTreeMap::from([
            ("statement".into(), "primary".into()),
            ("reference".into(), "reference".into()),
        ]),
        cancel,
    )
    .await
    .unwrap()
}
#[tokio::test]
async fn captured_operands_keep_distinct_sources_and_survive_file_changes() {
    let (dir, host) = fixture(Some("Refunds are available only within 14 days."));
    let mut check = prepare(&host, dir.path(), &Cancellation::default()).await;
    let left = check.input("statement").unwrap();
    assert!(left.complete());
    let snapshot = left.snapshot().clone();
    let identity = left.identity().to_owned();
    let references = [
        left.segments()[0].evidence(),
        check.input("reference").unwrap().segments()[0].evidence(),
    ];
    fs::write(dir.path().join("statement.txt"), "changed").unwrap();
    fs::remove_file(dir.path().join("reference.txt")).unwrap();
    check.report_finding("contradiction", &references);
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.completion(), Completion::Complete);
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.snapshot().as_ref(), Some(&snapshot));
    assert_eq!(
        artifact.findings()[0].producer,
        omnicaliber_core::execution::run_results::Producer::Native
    );
    let fragments = artifact.findings()[0].fragments();
    assert_eq!(fragments[0].source, "primary");
    assert_eq!(fragments[1].source, "reference");
    assert!(fragments[0].excerpt.contains("30 days"));
    assert!(fragments[1].excerpt.contains("14 days"));
    assert_eq!(fragments[0].evidence.representation().original(), &snapshot);
    assert!(
        serde_json::to_string(&artifact.inputs())
            .unwrap()
            .contains(&identity)
    );
}
#[tokio::test]
async fn foreign_invocation_evidence_is_rejected_without_losing_valid_findings() {
    let (dir, host) = fixture(Some("reference"));
    let first = prepare(&host, dir.path(), &Cancellation::default()).await;
    let foreign = first.input("statement").unwrap().segments()[0].evidence();
    let mut second = prepare(&host, dir.path(), &Cancellation::default()).await;
    let own = second.input("statement").unwrap().segments()[0].evidence();
    second.report_finding("valid", &[own]);
    second.report_finding("foreign", &[foreign]);
    second.report_finding("ungrounded", &[]);
    let report = second.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].findings()[0].message, "valid");
    assert_eq!(report.artifacts()[0].failures().len(), 2);
}
#[tokio::test]
async fn missing_and_empty_references_preserve_positive_findings_and_block_absence() {
    for reference in [None, Some("")] {
        let (dir, host) = fixture(reference);
        let mut check = prepare(&host, dir.path(), &Cancellation::default()).await;
        let target = check.input("statement").unwrap().segments()[0].evidence();
        check.report_finding("observed statement", std::slice::from_ref(&target));
        check.report_absence("reference lacks refund terms", &target);
        let report = check.finish(Ok(()));
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        assert!(
            report.artifacts()[0]
                .outcomes()
                .iter()
                .any(|o| o.reason.contains("absence requires"))
        );
        if reference.is_none() {
            assert!(
                report.artifacts()[0].inputs()["example/compare"]["reference"]
                    .error
                    .is_some()
            );
        } else {
            assert!(
                report.artifacts()[0]
                    .outcomes()
                    .iter()
                    .any(|o| o.reason.contains("no mapped prose"))
            );
        }
    }
}
#[tokio::test]
async fn complete_scope_allows_absence_for_a_registered_target() {
    let (dir, host) = fixture(Some("Returns require a receipt."));
    let mut check = prepare(&host, dir.path(), &Cancellation::default()).await;
    let target = check.input("statement").unwrap().segments()[0].evidence();
    check.report_absence("reference has no refund duration", &target);
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
}
#[tokio::test]
async fn cancellation_and_rule_failure_cannot_certify_clean_results() {
    let (dir, host) = fixture(Some("reference"));
    let cancel = Cancellation::default();
    let check = prepare(&host, dir.path(), &cancel).await;
    cancel.cancel();
    assert_eq!(check.finish(Ok(())).gate(), Gate::Error);
    let check = prepare(&host, dir.path(), &Cancellation::default()).await;
    assert_eq!(
        check.finish(Err("evaluation failed".into())).gate(),
        Gate::Error
    );
    let check = prepare(&host, dir.path(), &cancel).await;
    assert_eq!(check.finish(Ok(())).completion(), Completion::Partial);
}
#[cfg(unix)]
#[tokio::test]
async fn docx_omissions_keep_original_mapping_and_valid_sibling_findings() {
    use omnicaliber_core::artifacts::evidence::Location;
    let (dir, _) = fixture(Some("reference"));
    let original = b"PK\x00\xffcaptured docx";
    fs::write(dir.path().join("statement.docx"), original).unwrap();
    let output = json!({"result":{"content":"Refunds last 30 days.","mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document","document":{"nodes":[{"id":"n1","content_layer":"body","content":{"node_type":"paragraph","text":"Refunds last 30 days."}},{"id":"drawing","content_layer":"body","content":{"node_type":"drawing"}}]}}});
    let script = dir.path().join("extractor");
    common::write_executable(
        &script,
        &format!(
            "#!/usr/bin/env python3\nimport sys\nif '--version' in sys.argv: print('xberg 1.5.5')\nelse:\n sys.stdin.buffer.read()\n print({:?})\n",
            output.to_string()
        ),
    );
    fs::write(dir.path().join("policy.json"), json!({"plugins":[],"rules":{},"extractors":{"docx-text":{"backend":"xberg","command":"./extractor"}},"source_memory_mib":8}).to_string()).unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    let mut check = host
        .prepare_prose_check(
            "example/docx",
            &dir.path().join("statement.docx"),
            &BTreeMap::from([("statement".into(), "primary".into())]),
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let input = check.input("statement").unwrap();
    assert!(!input.complete());
    assert_eq!(input.snapshot(), &Snapshot::new(original));
    let target = input.segments()[0].evidence();
    check.report_finding("observed refund term", std::slice::from_ref(&target));
    check.report_absence("no other refund terms", &target);
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(matches!(
        report.artifacts()[0].findings()[0]
            .primary()
            .evidence
            .locations()[0],
        Location::DerivedNode { .. }
    ));
    assert!(report.artifacts()[0].outcomes().len() >= 2);
}

struct Decisions {
    contradiction: f64,
    supported: f64,
    stall: bool,
    dispatched: tokio::sync::Notify,
}
impl omnicaliber_core::decisions::transport::DecisionTransport for Decisions {
    fn post(
        &self,
        _body: serde_json::Value,
    ) -> omnicaliber_core::decisions::transport::TransportFuture<'_> {
        Box::pin(async move {
            self.dispatched.notify_one();
            let stall = self.stall;
            let response = json!({"answers":{"contradiction":{"type":"noul","noul":self.contradiction},"supported":{"type":"noul","noul":self.supported}},"usage":{"cost":0.25}});
            Ok(omnicaliber_core::decisions::transport::DecisionResponse {
                status: 200,
                retry_after: None,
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
fn with_models(
    host: Host,
    budget: f64,
    contradiction: f64,
    supported: f64,
    stall: bool,
) -> (
    Host,
    omnicaliber_core::accounting::Account,
    std::sync::Arc<Decisions>,
) {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
        execution::model_calls::ModelService,
    };
    let account = Account::new(Assumptions::parse(&json!({"source":"offline test","budget_usd":budget,"models":{"test":{"per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}).to_string()).unwrap(), false).unwrap();
    let transport = std::sync::Arc::new(Decisions {
        contradiction,
        supported,
        stall,
        dispatched: tokio::sync::Notify::new(),
    });
    let provider = OpenRouter::with_transport(
        OpenRouterConfig {
            model: "test".into(),
            concurrency: 1,
            max_retries: 0,
            timeout_seconds: 10,
        },
        transport.clone(),
        "test",
    )
    .unwrap()
    .with_account(account.clone())
    .unwrap();
    (
        host.with_models(ModelService::new(provider).unwrap()),
        account,
        transport,
    )
}
#[tokio::test]
async fn semantic_example_preserves_evidence_uncertainty_and_accounting() {
    for (contradiction, supported, gate) in [
        (0.99, 0.01, Gate::Findings),
        (0.01, 0.99, Gate::Clean),
        (0.4, 0.4, Gate::Error),
    ] {
        let (dir, host) = fixture(Some("Refunds are available only within 14 days."));
        let (host, account, _) = with_models(host, 10.0, contradiction, supported, false);
        let mut check = prepare(&host, dir.path(), &Cancellation::default()).await;
        let result = comparison::compare(&host, &mut check).await;
        let report = check.finish(result);
        assert_eq!(report.gate(), gate);
        if gate == Gate::Findings {
            assert_eq!(report.artifacts()[0].findings()[0].fragments().len(), 2);
        }
        if gate == Gate::Error {
            assert_eq!(
                report.artifacts()[0].outcomes()[0].status,
                OutcomeStatus::Inconclusive
            );
        }
        let ledger = account.report().unwrap();
        assert_eq!(ledger.entries.len(), 1);
        let entry = &ledger.entries[0];
        assert_eq!(entry.context.rule_id, "example/compare");
        assert_eq!(entry.context.sources.len(), 2);
        assert_eq!(entry.context.sources["statement"].role, "primary");
        assert_eq!(entry.context.sources["reference"].role, "reference");
        assert_eq!(entry.reported_usd, Some(0.25));
    }
}
#[tokio::test]
async fn native_model_calls_share_budget_and_cancellation() {
    let (dir, host) = fixture(Some("reference"));
    let (host, account, _) = with_models(host, 0.0, 0.99, 0.01, false);
    let mut check = prepare(&host, dir.path(), &Cancellation::default()).await;
    let result = comparison::compare(&host, &mut check).await;
    assert!(result.is_err());
    assert_eq!(check.finish(result).gate(), Gate::Error);
    assert!(
        account
            .report()
            .unwrap()
            .entries
            .iter()
            .all(|e| e.reported_usd.is_none())
    );

    let (dir, host) = fixture(Some("reference"));
    let (host, _, transport) = with_models(host, 10.0, 0.99, 0.01, true);
    let cancel = Cancellation::default();
    let mut check = prepare(&host, dir.path(), &cancel).await;
    let (result, ()) = tokio::join!(comparison::compare(&host, &mut check), async {
        transport.dispatched.notified().await;
        cancel.cancel();
    });
    assert!(result.is_err());
    assert_eq!(check.finish(result).completion(), Completion::Partial);
}
#[tokio::test]
async fn native_capture_honors_policy_memory_limit() {
    let (dir, _) = fixture(Some("reference"));
    fs::write(dir.path().join("statement.txt"), "x".repeat(2 * 1_048_576)).unwrap();
    fs::write(dir.path().join("policy.json"), json!({"plugins":[],"rules":{},"sources":{"reference":"reference.txt"},"source_memory_mib":1}).to_string()).unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    let check = prepare(&host, dir.path(), &Cancellation::default()).await;
    assert!(check.input("statement").is_err());
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|f| f.message.contains("source_memory_mib"))
    );
}

#[tokio::test]
async fn original_and_derived_buffers_share_one_policy_allowance() {
    let (dir, _) = fixture(Some(&"r".repeat(1_048_576)));
    fs::write(dir.path().join("statement.txt"), "s".repeat(1_048_576)).unwrap();
    fs::write(dir.path().join("policy.json"), json!({"plugins":[],"rules":{},"sources":{"reference":"reference.txt"},"source_memory_mib":3}).to_string()).unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    let check = prepare(&host, dir.path(), &Cancellation::default()).await;
    assert!(check.input("reference").is_ok());
    assert!(check.input("statement").is_err());
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|f| f.message.contains("allowance"))
    );
}

#[tokio::test]
async fn repeated_bindings_count_toward_the_input_payload_limit() {
    let (dir, host) = fixture(Some("reference"));
    fs::write(dir.path().join("statement.txt"), "s".repeat(1_048_576)).unwrap();
    let requests = (0..9)
        .map(|index| (format!("input{index}"), "primary".into()))
        .collect();
    let mut check = host
        .prepare_prose_check(
            "example/repeated",
            &dir.path().join("statement.txt"),
            &requests,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let target = check.input("input0").unwrap().segments()[0].evidence();
    assert!(check.input("input8").is_err());
    check.report_finding("retained passage", &[target]);
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0].inputs()["example/repeated"]["input8"]
            .error
            .is_some()
    );
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|f| f.message.contains("inputs exceed 8 MiB"))
    );
}

#[tokio::test]
async fn worker_and_native_prose_share_identity_omissions_and_original_evidence() {
    for reference in ["Reference text.", ""] {
        let (dir, _) = fixture(Some(reference));
        fs::write(dir.path().join("worker.py"), r#"import json, pathlib, sys
request = json.loads(sys.stdin.readline())
inputs = request["inputs"]
pathlib.Path(__file__).with_name("observed.json").write_text(json.dumps(inputs))
statement = inputs["statement"]
print(json.dumps({"protocol":2,"request":request["request"],"export":request["export"],"id":"example","version":"1.0.0","result":{
    "inputs":{name:{key:value[key] for key in ("identity","capability","snapshot")} for name,value in inputs.items()},
    "findings":[{"message":"observed statement","facts":[{"input":"statement","identity":statement["identity"],"fact":statement["segments"][0]["id"]}]}]
}}))
"#).unwrap();
        fs::write(dir.path().join("worker.json"), json!({
            "protocol":2,"id":"example","version":"1.0.0","command":["python3","./worker.py"],
            "rules":{"compare":{"requires":["omnicaliber/fact-inputs@1"],"options_schema":{"type":"object"},"inputs":{
                "statement":{"capability":"omnicaliber/mapped-prose@1"},
                "reference":{"capability":"omnicaliber/mapped-prose@1","source":"reference"}
            }}}
        }).to_string()).unwrap();
        fs::write(dir.path().join("policy.json"), json!({
            "plugins":[{"manifest":"worker.json","version":"1.0.0"}],
            "rules":{"example/compare":{}},"sources":{"reference":"reference.txt"},"source_memory_mib":8
        }).to_string()).unwrap();
        let host =
            common::Checker::load(common::registry(), &dir.path().join("policy.json")).unwrap();
        let worker = host
            .run(
                &[dir.path().join("statement.txt")],
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        let observed: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("observed.json")).unwrap())
                .unwrap();
        let mut native = prepare(&host.host().unwrap(), dir.path(), &Cancellation::default()).await;
        for name in ["statement", "reference"] {
            let input = native.input(name).unwrap();
            assert_eq!(input.identity(), observed[name]["identity"]);
            assert_eq!(json!(input.snapshot()), observed[name]["snapshot"]);
            assert_eq!(input.complete(), observed[name]["complete"]);
            assert_eq!(
                input.segments().len(),
                observed[name]["segments"].as_array().unwrap().len()
            );
            for (segment, supplied) in input
                .segments()
                .iter()
                .zip(observed[name]["segments"].as_array().unwrap())
            {
                assert_eq!(segment.text(), supplied["text"]);
                assert_eq!(json!(segment.confidence()), supplied["confidence"]);
            }
        }
        let target = native.input("statement").unwrap().segments()[0].evidence();
        native.report_finding("observed statement", &[target]);
        let native = native.finish(Ok(()));
        assert_eq!(native.gate(), worker.gate());
        assert_eq!(native.completion(), worker.completion());
        // A run leaves out the path of evidence in the checked file.
        let mut native_findings = native.artifacts()[0].findings().to_vec();
        for finding in &mut native_findings {
            for fragment in finding.fragments_mut() {
                if fragment.source == "primary" {
                    fragment.path = None;
                }
            }
        }
        let mut worker_findings = worker.artifacts()[0].findings().to_vec();
        for finding in &mut worker_findings {
            assert_eq!(
                finding.producer,
                omnicaliber_core::execution::run_results::Producer::Worker {
                    name: "example".into(),
                    version: "1.0.0".into(),
                }
            );
            finding.producer = omnicaliber_core::execution::run_results::Producer::Native;
        }
        assert_eq!(json!(native_findings), json!(worker_findings));
        assert_eq!(
            json!(native.artifacts()[0].outcomes()),
            json!(worker.artifacts()[0].outcomes())
        );
    }
}
