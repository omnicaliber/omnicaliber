//! Managed native selections share worker values, evidence, and completion.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;
#[path = "../examples/native/records.rs"]
mod comparison;
use omnicaliber_core::{
    artifacts::structured::ScalarValue,
    execution::{
        native::structured::{Request, StructuredCheck},
        run_results::Gate,
    },
    plugins::{Cancellation, Host},
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

fn request(source: &str, records: Option<&str>, fields: &[(&str, &str)]) -> Request {
    Request {
        source: source.into(),
        records: records.map(str::to_owned),
        fields: fields
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect(),
    }
}
fn requests() -> BTreeMap<String, Request> {
    BTreeMap::from([
        (
            "offers".into(),
            request("primary", Some("$.offers[*]"), &[("price", "$.price")]),
        ),
        (
            "reference".into(),
            request("reference", None, &[("minimum", "$.minimum")]),
        ),
    ])
}
fn fixture(source: &str) -> (tempfile::TempDir, Host) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("offers.json"), source).unwrap();
    fs::write(dir.path().join("reference.json"), r#"{"minimum":10.00}"#).unwrap();
    fs::write(dir.path().join("policy.json"), json!({"plugins":[],"rules":{},"sources":{"reference":"reference.json"},"source_memory_mib":8}).to_string()).unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    (dir, host)
}
async fn prepare(host: &Host, dir: &Path, requests: &BTreeMap<String, Request>) -> StructuredCheck {
    host.prepare_structured_check(
        "example/prices",
        &dir.join("offers.json"),
        requests,
        &Cancellation::default(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn example_retains_findings_and_independent_record_and_input_failures() {
    let (dir, host) =
        fixture(r#"{"offers":[{"price":9.000000000000000001},{"price":[]},{"price":8}]}"#);
    let mut inputs = requests();
    inputs.insert("broken".into(), request("reference", None, &[("bad", "$")]));
    let mut check = prepare(&host, dir.path(), &inputs).await;
    assert!(check.input("broken").is_err());
    let offers = check.input("offers").unwrap();
    assert!(offers.complete());
    assert_eq!(
        offers.records()[0].fields["price"].value,
        ScalarValue::Decimal("9.000000000000000001".into())
    );
    assert_ne!(offers.records()[1].errors.len(), 0);
    assert!(offers.records()[1].fields["price"].evidence().is_none());
    let snapshot = offers.snapshot().clone();
    fs::write(dir.path().join("offers.json"), "{}").unwrap();
    fs::remove_file(dir.path().join("reference.json")).unwrap();
    let result = comparison::compare(&mut check);
    let report = check.finish(result);
    assert_eq!(report.gate(), Gate::Error);
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 2);
    assert!(artifact.failures().len() >= 2);
    let fragments = artifact.findings()[0].fragments();
    assert_eq!(fragments[0].source, "primary");
    assert_eq!(fragments[1].source, "reference");
    assert_eq!(fragments[0].evidence.representation().original(), &snapshot);
    assert_eq!(fragments[0].excerpt, "9.000000000000000001");
    assert_eq!(fragments[1].excerpt, "10.00");
}

#[tokio::test]
async fn missing_null_dates_and_absence_have_distinct_contracts() {
    let (dir, host) = fixture(r#"{"nil":null,"day":"2026-12-07","numeric":"1.00"}"#);
    let inputs = BTreeMap::from([(
        "root".into(),
        request(
            "primary",
            None,
            &[
                ("absent", "$.absent"),
                ("nil", "$.nil"),
                ("day", "$.day"),
                ("numeric", "$.numeric"),
            ],
        ),
    )]);
    let mut check = prepare(&host, dir.path(), &inputs).await;
    let fields = check.input("root").unwrap().fields();
    assert_eq!(fields["absent"].value, ScalarValue::Missing);
    assert!(fields["absent"].evidence().is_none());
    assert!(fields["absent"].address.is_none());
    assert_eq!(fields["nil"].value, ScalarValue::Null);
    assert!(fields["nil"].evidence().is_some());
    assert!(fields["day"].value.date().is_ok());
    assert!(fields["numeric"].value.decimal(false).is_err());
    assert_eq!(
        fields["numeric"].value.decimal(true).unwrap(),
        "1".parse().unwrap()
    );
    let target = fields["day"].evidence().unwrap();
    check.report_absence("required value absent", &target);
    assert_eq!(check.finish(Ok(())).gate(), Gate::Findings);
}

#[tokio::test]
async fn malformed_records_block_absence_even_when_enumeration_is_complete() {
    let (dir, host) = fixture(r#"{"offers":[{"price":9},{"price":[]},null]}"#);
    let mut check = prepare(&host, dir.path(), &requests()).await;
    let target = check.input("offers").unwrap().records()[0].fields["price"]
        .evidence()
        .unwrap();
    check.report_absence("no matching offers", &target);
    let report = check.finish(Ok(()));
    assert_eq!(report.gate(), Gate::Error);
    assert!(report.artifacts()[0].findings().is_empty());
    assert!(!report.artifacts()[0].outcomes().is_empty());
}

#[tokio::test]
async fn recaptures_primary_and_reference_and_rejects_stale_handles() {
    let (dir, host) = fixture(r#"{"offers":[{"price":9}]}"#);
    let mut first = prepare(&host, dir.path(), &requests()).await;
    let old = first.input("offers").unwrap().records()[0].fields["price"]
        .evidence()
        .unwrap();
    let old_identity = first.input("reference").unwrap().identity().to_owned();
    let result = comparison::compare(&mut first);
    assert_eq!(first.finish(result).gate(), Gate::Findings);
    fs::write(dir.path().join("reference.json"), r#"{"minimum":8}"#).unwrap();
    let mut second = prepare(&host, dir.path(), &requests()).await;
    assert_ne!(old_identity, second.input("reference").unwrap().identity());
    let result = comparison::compare(&mut second);
    assert_eq!(second.finish(result).gate(), Gate::Clean);
    fs::write(
        dir.path().join("offers.json"),
        r#"{"offers":[{"price":7}]}"#,
    )
    .unwrap();
    let mut third = prepare(&host, dir.path(), &requests()).await;
    let result = comparison::compare(&mut third);
    third.report_finding("stale", &[old]);
    let report = third.finish(result);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("another invocation")
    );
}

#[tokio::test]
async fn invalid_requests_fail_before_capture() {
    let (dir, host) = fixture("{}");
    for input in [
        request("unknown", None, &[("x", "$.x")]),
        request("../bad", None, &[("x", "$.x")]),
        request("primary", None, &[("x", "$[")]),
        request("primary", Some("$["), &[("x", "$.x")]),
        request("primary", None, &[]),
        request("primary", None, &[("bad/name", "$.x")]),
        request(
            "primary",
            None,
            &[("x", &format!("$.{}", "x".repeat(16_384)))],
        ),
    ] {
        assert!(
            host.prepare_structured_check(
                "example/prices",
                &dir.path().join("offers.json"),
                &BTreeMap::from([("input".into(), input)]),
                &Cancellation::default()
            )
            .await
            .is_err()
        );
    }
}

#[tokio::test]
async fn bounded_enumeration_and_missing_sources_preserve_usable_siblings() {
    for source in [
        json!({"offers":vec![json!({"price":1});257]}).to_string(),
        r#"{"offers":[]}"#.into(),
        "{broken".into(),
    ] {
        let (dir, host) = fixture(&source);
        let mut check = prepare(&host, dir.path(), &requests()).await;
        assert!(check.input("offers").is_err());
        let reference = check.input("reference").unwrap().fields()["minimum"]
            .evidence()
            .unwrap();
        check.report_finding("reference observed", &[reference]);
        let report = check.finish(Ok(()));
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
    let (dir, host) = fixture(r#"{"offers":[{"price":9}]}"#);
    fs::remove_file(dir.path().join("reference.json")).unwrap();
    let check = prepare(&host, dir.path(), &requests()).await;
    assert!(check.input("offers").is_ok());
    assert!(check.input("reference").is_err());
    let report = check.finish(Ok(()));
    assert!(
        report.artifacts()[0].inputs()["example/prices"]["reference"]
            .error
            .is_some()
    );
    assert_eq!(report.gate(), Gate::Error);
}

#[tokio::test]
async fn cancellation_before_preparation_and_before_finish_is_incomplete() {
    let (dir, host) = fixture(r#"{"offers":[{"price":9}]}"#);
    let cancel = Cancellation::default();
    cancel.cancel();
    let check = host
        .prepare_structured_check(
            "example/prices",
            &dir.path().join("offers.json"),
            &requests(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(check.finish(Ok(())).gate(), Gate::Error);
    let cancel = Cancellation::default();
    let mut check = host
        .prepare_structured_check(
            "example/prices",
            &dir.path().join("offers.json"),
            &requests(),
            &cancel,
        )
        .await
        .unwrap();
    let result = comparison::compare(&mut check);
    cancel.cancel();
    let report = check.finish(result);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
}

fn worker_host(dir: &Path) -> common::Checker {
    fs::write(dir.join("worker.py"), r#"
import json, sys
from pathlib import Path
from decimal import Decimal
r = json.loads(sys.stdin.readline())
inputs = r["inputs"]
with Path(__file__).with_name("observed.json").open("w") as out:
    json.dump(inputs, out)
minimum = inputs["reference"]["fields"][0]["value"]["value"]
findings = []
for cell in inputs["offers"]["fields"]:
    value = cell["value"]
    if value["kind"] == "decimal" and Decimal(value["value"]) < Decimal(minimum):
        findings.append({"message":"below minimum", "facts":[
            {"input":"offers","identity":inputs["offers"]["identity"],"fact":cell["id"]},
            {"input":"reference","identity":inputs["reference"]["identity"],"fact":"minimum"}
        ]})
print(json.dumps({"protocol":2,"request":r["request"],"export":r["export"],"id":"example","version":"1.0.0","result":{
    "inputs":{name:{key:input[key] for key in ("identity","capability","snapshot")} for name,input in inputs.items()},
    "findings":findings
}}))
"#).unwrap();
    fs::write(dir.join("worker.json"), json!({
            "protocol":2,"id":"example","version":"1.0.0","command":["python3","./worker.py"],
            "rules":{"prices":{"requires":["omnicaliber/fact-inputs@1"],"options_schema":{"type":"object"},
                "inputs":{
                    "offers":{"capability":"omnicaliber/structured-records@1","records":"$.offers[*]","fields":{"price":"$.price"}},
                    "reference":{"capability":"omnicaliber/structured-fields@1","source":"reference","fields":{"minimum":"$.minimum"}}
                }
            }}
        }).to_string()).unwrap();
    fs::write(
        dir.join("policy.json"),
        json!({
            "plugins":[{"manifest":"worker.json","version":"1.0.0"}],"rules":{"example/prices":{}},
            "sources":{"reference":"reference.json"},"source_memory_mib":8
        })
        .to_string(),
    )
    .unwrap();
    common::Checker::load(common::registry(), &dir.join("policy.json")).unwrap()
}

#[tokio::test]
async fn equivalent_worker_requests_keep_values_evidence_completeness_and_gates() {
    for (source, gate) in [
        (
            r#"{"offers":[{"price":9.000000000000000001},{"price":null},{}]}"#,
            Gate::Findings,
        ),
        (
            r#"{"offers":[{"price":9.000000000000000001},{"price":[]},null]}"#,
            Gate::Error,
        ),
        (r#"{"offers":[{"price":12}]}"#, Gate::Clean),
    ] {
        let (dir, _) = fixture(source);
        let host = worker_host(dir.path());
        let worker = host
            .run(
                &[dir.path().join("offers.json")],
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        let observed: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("observed.json")).unwrap())
                .unwrap();
        let mut native = prepare(&host.host().unwrap(), dir.path(), &requests()).await;
        for name in ["offers", "reference"] {
            let input = native.input(name).unwrap();
            assert_eq!(input.identity(), observed[name]["identity"]);
            assert_eq!(
                serde_json::to_value(input.snapshot()).unwrap(),
                observed[name]["snapshot"]
            );
            assert_eq!(input.complete(), observed[name]["complete"]);
        }
        let records = native.input("offers").unwrap().records().to_vec();
        let minimum = native.input("reference").unwrap().fields()["minimum"].clone();
        assert_eq!(
            minimum.value,
            serde_json::from_value(observed["reference"]["fields"][0]["value"].clone()).unwrap()
        );
        for (index, record) in records.iter().enumerate() {
            let field = &record.fields["price"];
            assert_eq!(
                field.value,
                serde_json::from_value(observed["offers"]["fields"][index]["value"].clone())
                    .unwrap()
            );
            assert_eq!(
                record.errors,
                serde_json::from_value::<Vec<String>>(
                    observed["offers"]["records"][index]["errors"].clone()
                )
                .unwrap()
            );
            if let ScalarValue::Decimal(_) = &field.value
                && field.value.decimal(false).unwrap() < minimum.value.decimal(false).unwrap()
            {
                native.report_finding(
                    "below minimum",
                    &[field.evidence().unwrap(), minimum.evidence().unwrap()],
                );
            }
        }
        let native = native.finish(Ok(()));
        assert_eq!(worker.gate(), gate, "{worker:#?}");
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
        assert_eq!(
            serde_json::to_value(native_findings).unwrap(),
            serde_json::to_value(worker_findings).unwrap()
        );
        assert_eq!(
            native.artifacts()[0].failures().len(),
            worker.artifacts()[0].failures().len()
        );
    }
}

#[tokio::test]
async fn resource_limits_fail_without_truncation() {
    let source = json!({"offers":vec![json!({"price":1});33]}).to_string();
    let (dir, host) = fixture(&source);
    let mut bounded = request("primary", Some("$.offers[*]"), &[]);
    bounded.fields = (0..125)
        .map(|i| (format!("field{i}"), "$.price".into()))
        .collect();
    let inputs = BTreeMap::from([("rows".into(), bounded)]);
    let check = prepare(&host, dir.path(), &inputs).await;
    assert!(check.input("rows").is_err());
    assert_eq!(check.finish(Ok(())).gate(), Gate::Error);

    let (dir, _) = fixture(&json!({"text":"x".repeat(900_000)}).to_string());
    fs::write(
        dir.path().join("policy.json"),
        json!({"plugins":[],"rules":{},"source_memory_mib":64}).to_string(),
    )
    .unwrap();
    let host = Host::load(common::registry(), &dir.path().join("policy.json")).unwrap();
    let inputs = (0..10)
        .map(|i| {
            (
                format!("input{i}"),
                request("primary", None, &[("text", "$.text")]),
            )
        })
        .collect();
    let check = prepare(&host, dir.path(), &inputs).await;
    assert!(check.input("input0").is_ok());
    assert!(check.input("input9").is_err());
    let report = check.finish(Ok(()));
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|e| e.message.contains("8 MiB"))
    );

    fs::write(
        dir.path().join("offers.json"),
        json!({"text":"x".repeat(1_048_576)}).to_string(),
    )
    .unwrap();
    let check = prepare(
        &host,
        dir.path(),
        &BTreeMap::from([(
            "root".into(),
            request("primary", None, &[("text", "$.text")]),
        )]),
    )
    .await;
    assert!(check.input("root").is_err());
    assert_eq!(check.finish(Ok(())).gate(), Gate::Error);
}

#[tokio::test]
async fn coarse_yaml_fields_retain_precision_and_selector_changes_recompute() {
    let (dir, host) = fixture("{}");
    fs::write(
        dir.path().join("offers.yaml"),
        "text: >\n  hello\n  world\nother: 12.00\n",
    )
    .unwrap();
    let mut inputs = BTreeMap::from([(
        "root".into(),
        request("primary", None, &[("value", "$.text")]),
    )]);
    let mut first = host
        .prepare_structured_check(
            "example/prices",
            &dir.path().join("offers.yaml"),
            &inputs,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let input = first.input("root").unwrap();
    let identity = input.identity().to_owned();
    let field = &input.fields()["value"];
    assert!(field.address.as_ref().unwrap().coarse);
    assert_eq!(field.address.as_ref().unwrap().field_pointer, "/text");
    first.report_finding("observed", &[field.evidence().unwrap()]);
    assert_eq!(first.finish(Ok(())).gate(), Gate::Findings);
    inputs
        .get_mut("root")
        .unwrap()
        .fields
        .insert("value".into(), "$.other".into());
    let second = host
        .prepare_structured_check(
            "example/prices",
            &dir.path().join("offers.yaml"),
            &inputs,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let input = second.input("root").unwrap();
    assert_ne!(identity, input.identity());
    assert_eq!(
        input.fields()["value"].value,
        ScalarValue::Decimal("12.00".into())
    );
}
