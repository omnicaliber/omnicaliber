//! Shared native, worker, and SDK baseline and completion semantics.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;
use common::Primary;

use omnicaliber_core::{
    artifacts::markdown::Document,
    execution::{
        run_results::{ArtifactAccumulator, Completion, Gate, RunReport},
        sdk,
    },
    finding_management::baseline::Baseline,
    plugins::Cancellation,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let examples = root.join("examples/plugins");
    let package = directory.path().join("omnicaliber_worker");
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
        "multi-artifact.json",
        "multi_artifact.py",
        "approved-catalog.json",
        "approved-costs.json",
        "offer.json",
    ] {
        fs::copy(examples.join(file), directory.path().join(file)).unwrap();
    }
    fs::write(directory.path().join("policy.json"), json!({
        "plugins": [{"manifest": "multi-artifact.json", "version": "1.0.0"}],
        "sources": {"catalog": "approved-catalog.json", "costs": "approved-costs.json"},
        "rules": {"omnicaliber/json-schema": { "options": { "schema": {"type": "object", "required": ["absent"]} } }, "multi-artifact/price-floor": {}}
    }).to_string()).unwrap();
    directory
}

#[tokio::test]
async fn mixed_results_retain_dependencies_and_baselines_ignore_unrelated_reference_edits() {
    let directory = fixture();
    let root = directory.path();
    let host = common::Checker::load(common::opt_in_registry(), &root.join("policy.json")).unwrap();
    let paths = [root.join("offer.json")];
    // Bind the cancellation token across each future.
    let cancellation = Cancellation::default();
    let mut report = host.run(&paths, &[], false, &cancellation).await.unwrap();
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.artifacts()[0].completed().len(), 2);
    for finding in report.artifacts()[0].findings() {
        use omnicaliber_core::execution::run_results::Producer;
        let expected = if finding.rule_id.starts_with("omnicaliber/") {
            Producer::Builtin
        } else {
            Producer::Worker {
                name: "multi-artifact".into(),
                version: "1.0.0".into(),
            }
        };
        assert_eq!(finding.producer, expected);
    }

    assert!(
        report.artifacts()[0]
            .findings()
            .iter()
            .any(|finding| finding.rule_id == "omnicaliber/json-schema")
    );
    assert!(
        report.artifacts()[0]
            .inputs()
            .contains_key("multi-artifact/price-floor")
    );
    let captured_gate = report.gate();
    let visible = omnicaliber_core::reporting::FindingFilter {
        minimum: omnicaliber_core::severity::Severity::Info,
        quiet: true,
        ..Default::default()
    }
    .project(&report)
    .unwrap();
    assert_eq!(visible["artifacts"][0]["findings"], json!([]));
    assert_eq!(
        visible["gate"],
        serde_json::to_value(captured_gate).unwrap()
    );
    assert_eq!(report.gate(), captured_gate);
    assert!(!report.artifacts()[0].findings().is_empty());
    let baseline = Baseline::from_report(&report).unwrap();
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    let catalog_path = root.join("approved-catalog.json");
    let mut catalog: Value =
        serde_json::from_str(&fs::read_to_string(&catalog_path).unwrap()).unwrap();
    catalog["unrelated"] = json!(42);
    fs::write(&catalog_path, catalog.to_string()).unwrap();
    let mut changed = host.run(&paths, &[], false, &cancellation).await.unwrap();
    baseline.apply(&mut changed).unwrap();
    assert_eq!(changed.gate(), Gate::Clean);
    catalog["minimum_price"] = json!(120);
    fs::write(&catalog_path, catalog.to_string()).unwrap();
    let mut relevant = host.run(&paths, &[], false, &cancellation).await.unwrap();
    baseline.apply(&mut relevant).unwrap();
    assert_eq!(relevant.gate(), Gate::Findings);
    assert!(
        relevant.artifacts()[0]
            .findings()
            .iter()
            .any(|finding| finding.rule_id == "multi-artifact/price-floor" && !finding.accepted())
    );
    let original = &report.artifacts()[0];
    let mut capture = ArtifactAccumulator::new(
        original.path().clone(),
        "unevaluated",
        original.selected().to_vec(),
    )
    .with_identities(original.evaluation_identities().clone());
    capture.capture_snapshot(original.snapshot().clone().unwrap());
    for id in original.selected() {
        let findings = original
            .findings()
            .iter()
            .filter(|finding| &finding.rule_id == id)
            .cloned()
            .map(|mut finding| {
                for fragment in finding.fragments_mut() {
                    fragment.source = "different-role".into();
                }
                Ok(finding)
            });
        capture.record(id, findings);
    }
    let mut role_collision = RunReport::new(vec![capture.finish()], false);
    baseline.apply(&mut role_collision).unwrap();
    assert_eq!(role_collision.gate(), Gate::Findings);
    fs::remove_file(catalog_path).unwrap();
    let mut partial = host.run(&paths, &[], false, &cancellation).await.unwrap();
    assert_eq!(partial.completion(), Completion::Partial);
    assert!(!partial.artifacts()[0].findings().is_empty());
    baseline.apply(&mut partial).unwrap();
    assert_eq!(partial.gate(), Gate::Error);
    assert!(Baseline::from_report(&partial).is_err());
}

#[tokio::test]
async fn plans_cancellation_and_empty_selections_remain_distinct() {
    let directory = fixture();
    let host = common::Checker::load(
        common::opt_in_registry(),
        &directory.path().join("policy.json"),
    )
    .unwrap();
    let cancellation = Cancellation::default();
    let planned = host.run(&[], &[], true, &cancellation).await.unwrap();
    assert_eq!(planned.gate(), Gate::NotEvaluated);
    assert!(Baseline::from_report(&planned).is_err());
    let empty = host.run(&[], &[], false, &cancellation).await.unwrap();
    assert_eq!(empty.completion(), Completion::Complete);
    cancellation.cancel();
    let cancelled = host
        .run(
            &[directory.path().join("offer.json")],
            &[],
            false,
            &cancellation,
        )
        .await
        .unwrap();
    assert_eq!(cancelled.gate(), Gate::Error);
    assert_eq!(cancelled.artifacts()[0].completed(), [""; 0]);
}

#[test]
fn sdk_baselines_match_native_findings_and_preserve_partial_callback_results() {
    let source = "An example—aside.";
    let document = Document::parse(source);
    let findings = common::raw_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    let mut native = Baseline::empty();
    native.record("input.md", &document, &findings[0], "source-check-v1");
    let request = json!({"path": "input.md", "source": source, "checks": [{
        "id": "omnicaliber/no-em-dash", "findings": [{"message": "custom wording", "spans": [{"start": findings[0].span().start, "end": findings[0].span().end}]}], "failures": []
    }]});
    let baseline = String::from_utf8(native.to_json().unwrap()).unwrap();
    let result: Value = serde_json::from_str(
        &sdk::finish_json(&request.to_string(), Some(&baseline), false).unwrap(),
    )
    .unwrap();
    assert_eq!(result["report"]["gate"], "clean");
    assert_eq!(
        result["report"]["artifacts"][0]["findings"][0]["producer"]["runner"],
        "sdk"
    );
    assert_eq!(
        result["report"]["artifacts"][0]["findings"][0]["accepted"],
        true
    );
    let mut partial = request.clone();
    partial["checks"][0]["failures"] = json!(["callback failed after yielding"]);
    let compared: Value = serde_json::from_str(
        &sdk::finish_json(&partial.to_string(), Some(&baseline), false).unwrap(),
    )
    .unwrap();
    assert_eq!(compared["report"]["gate"], "error");
    assert_eq!(
        compared["report"]["artifacts"][0]["findings"][0]["accepted"],
        false
    );
    assert!(!compared["report"]["artifacts"][0]["comparison"].is_null());

    let result: Value =
        serde_json::from_str(&sdk::finish_json(&partial.to_string(), None, true).unwrap()).unwrap();
    assert_eq!(result["report"]["gate"], "error");
    assert_eq!(
        result["report"]["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(result["baseline"].is_null());
    assert!(result["baseline_error"].is_string());
    let mut duplicates = request;
    let finding = duplicates["checks"][0]["findings"][0].clone();
    duplicates["checks"][0]["findings"]
        .as_array_mut()
        .unwrap()
        .push(finding);
    let result: Value = serde_json::from_str(
        &sdk::finish_json(&duplicates.to_string(), Some(&baseline), false).unwrap(),
    )
    .unwrap();
    assert_eq!(result["report"]["gate"], "findings");
}

#[test]
fn sdk_rule_identity_and_evidence_changes_do_not_reuse_acceptance() {
    let request = json!({"path": "input.md", "source": "a violation", "checks": [{
        "id": "first/check", "findings": [{"message": "finding", "spans": [{"start": 2, "end": 11}]}], "failures": []
    }]});
    let initial: Value =
        serde_json::from_str(&sdk::finish_json(&request.to_string(), None, true).unwrap()).unwrap();
    let baseline = initial["baseline"].to_string();
    let mut other_plugin = request.clone();
    other_plugin["checks"][0]["id"] = json!("second/check");
    let mut changed_source = request.clone();
    changed_source["source"] = json!("a different");
    for changed in [other_plugin, changed_source] {
        let result: Value = serde_json::from_str(
            &sdk::finish_json(&changed.to_string(), Some(&baseline), false).unwrap(),
        )
        .unwrap();
        assert_eq!(result["report"]["gate"], "findings");
        assert_eq!(
            result["report"]["artifacts"][0]["findings"][0]["accepted"],
            false
        );
    }
    let mut warning = request;
    warning["checks"][0]["findings"][0]["severity"] = json!("warning");
    let result: Value =
        serde_json::from_str(&sdk::finish_json(&warning.to_string(), None, true).unwrap()).unwrap();
    assert_eq!(result["report"]["gate"], "clean");
    assert_eq!(
        result["baseline"]["entries"]["input.md"]["revision"]["occurrences"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn malformed_sdk_findings_preserve_valid_siblings() {
    let request = json!({"path": "input.md", "source": "text", "checks": [{
        "id": "project/check", "findings": [
            {"message": "retained", "spans": [{"start": 0, "end": 4}]},
            {"message": "invalid", "severity": "typo", "spans": [{"start": 0, "end": 4}]}
        ], "failures": []
    }]});
    let result: Value =
        serde_json::from_str(&sdk::finish_json(&request.to_string(), None, true).unwrap()).unwrap();
    assert_eq!(result["report"]["gate"], "error");
    assert_eq!(
        result["report"]["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(result["baseline"].is_null());
}

#[tokio::test]
async fn mixed_preflight_rejects_unknown_selection_and_reserves_builtin_namespace() {
    let directory = fixture();
    let policy = directory.path().join("policy.json");
    let host = common::Checker::load(common::opt_in_registry(), &policy).unwrap();
    assert!(
        host.run(
            &[directory.path().join("missing.json")],
            &["omnicaliber/unknown-rule".into()],
            true,
            &Cancellation::default()
        )
        .await
        .is_err()
    );
    assert!(
        host.run(
            &[directory.path().join("missing.md")],
            &["omnicaliber/json-schema".into()],
            true,
            &Cancellation::default()
        )
        .await
        .is_err()
    );
    let manifest = directory.path().join("multi-artifact.json");
    let mut value: Value = serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    value["id"] = json!("builtin");
    fs::write(manifest, value.to_string()).unwrap();
    assert!(
        common::Checker::load(common::opt_in_registry(), &policy)
            .err()
            .unwrap()
            .contains("reserved")
    );
}

#[test]
fn sdk_and_native_frequency_reports_preserve_the_same_measurements() {
    let document = Document::parse("a—b");
    let findings = common::raw_prose(&document, &[common::frequency(0.0).unwrap()]);
    let native = omnicaliber_core::execution::capture::diagnostic(
        "a—b",
        &findings[0],
        omnicaliber_core::severity::Severity::Error,
    )
    .unwrap();
    let frequency = native.frequency.as_ref().unwrap();
    let request = json!({"path": "input.md", "source": "a—b", "checks": [{
        "id": "omnicaliber/em-dash-frequency", "findings": [{
            "message": "frequency", "spans": [{"start": 1, "end": 4}],
            "frequency": {"count": frequency.count, "words": frequency.words, "rate": frequency.rate, "per": frequency.per, "maximum": frequency.maximum}
        }], "failures": []
    }]});
    let result: Value =
        serde_json::from_str(&sdk::finish_json(&request.to_string(), None, false).unwrap())
            .unwrap();
    let mut measurements = serde_json::to_value(frequency).unwrap();
    measurements["occurrences"] = Value::Null;
    assert_eq!(
        result["report"]["artifacts"][0]["findings"][0]["frequency"],
        measurements
    );
    assert_eq!(frequency.occurrences.as_ref().unwrap()[0].spans, vec![1..4]);
    assert_eq!(
        result["report"]["artifacts"][0]["findings"][0]["fragments"],
        serde_json::to_value(native.fragments()).unwrap()
    );
    assert_eq!(
        omnicaliber_core::finding_management::baseline::diagnostic_digest(&native).unwrap(),
        omnicaliber_core::finding_management::baseline::fingerprint_digest(&document, &findings[0]),
    );
}

#[test]
fn normalized_duplicates_and_whole_artifact_dependencies_do_not_inherit_acceptance() {
    for (before, after, old_end, new_end, state) in [
        ("a\r\nb\r\na\nb", "a\nb", 4, 3, "ambiguous"),
        ("a\na\na", "a\na", 3, 3, "ambiguous"),
        ("é\né\né", "é\né", 5, 5, "ambiguous"),
        (
            "heading\nold dependency",
            "heading\nnew dependency",
            0,
            0,
            "unmatched",
        ),
    ] {
        let request = |source: &str, end| {
            json!({"path":"input.md", "source":source,
            "checks":[{"id":"test/check", "failures":[], "findings":[{
                "message":"finding", "spans":[{"start":0,"end":end}]}]}]})
        };
        let old: Value = serde_json::from_str(
            &sdk::finish_json(&request(before, old_end).to_string(), None, true).unwrap(),
        )
        .unwrap();
        let result: Value = serde_json::from_str(
            &sdk::finish_json(
                &request(after, new_end).to_string(),
                Some(&old["baseline"].to_string()),
                false,
            )
            .unwrap(),
        )
        .unwrap();
        let artifact = &result["report"]["artifacts"][0];
        assert_eq!(artifact["findings"][0]["accepted"], false);
        assert_eq!(artifact["comparison"]["matches"][0]["state"], state);
    }
}

#[test]
fn successful_rule_completion_resolves_prior_subchecks_only_with_compatible_semantics() {
    let request = |semantics: &str, findings: Value, failures: Value| {
        json!({
            "path":"input.md", "source":"text", "semantics":semantics,
            "checks":[{"id":"test/check", "findings":findings, "failures":failures}]
        })
    };
    let old: Value = serde_json::from_str(&sdk::finish_json(
        &request("v1", json!([{"message":"finding", "finding_code":"subcheck", "spans":[{"start":0,"end":4}]}]), json!([])).to_string(),
        None, true).unwrap()).unwrap();
    for (semantics, failures, selected, resolved) in [
        ("v1", json!([]), true, true),
        ("v2", json!([]), true, false),
        ("v1", json!(["incomplete"]), true, false),
        ("v1", json!([]), false, false),
    ] {
        let mut input = request(semantics, json!([]), failures);
        if !selected {
            input["checks"] = json!([]);
        }
        let current: Value = serde_json::from_str(
            &sdk::finish_json(
                &input.to_string(),
                Some(&old["baseline"].to_string()),
                false,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            current["report"]["artifacts"][0]["comparison"]["previous"][0]["resolved"],
            resolved
        );
    }
}

#[test]
fn an_incomplete_revision_without_findings_cannot_generate_a_baseline() {
    let request = |failures: Value, complete: bool| {
        json!({"path": "input.md", "source": "Clean prose.", "checks": [
            {"id": "omnicaliber/no-em-dash", "findings": [], "failures": []}
        ], "revision": {
            "document": {"namespace": "test", "id": "document"},
            "snapshot": "one", "representation": "one",
            "evaluations": [{
                "check": "22:omnicaliber/no-em-dash-", "semantics": "v1", "extraction": "v1",
                "scope": "source", "complete": complete, "absence_complete": true
            }],
            "occurrences": [], "failures": failures
        }})
    };
    let generate = |request: Value| -> Value {
        serde_json::from_str(&sdk::finish_json(&request.to_string(), None, true).unwrap()).unwrap()
    };
    let valid = generate(request(json!([]), true));
    assert_eq!(valid["baseline"]["entries"], json!({}));
    for incomplete in [
        request(json!(["page 3 unreadable"]), true),
        request(json!([]), false),
    ] {
        let result = generate(incomplete);
        assert!(result["baseline"].is_null(), "{result}");
        assert!(result["baseline_error"].is_string(), "{result}");
    }
}

#[test]
fn baseline_acceptance_is_per_artifact_before_or_after_combining_reports() {
    use omnicaliber_core::execution::{lint_document_sync, run_results::Failure};

    let document = Document::parse("a — b");
    let mut first = lint_document_sync(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    first.identify("a.md");
    let mut second = lint_document_sync(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    second.identify("b.md");
    let baseline = Baseline::from_report(&first.clone().merge(second.clone())).unwrap();
    second.fail(Failure::rule(
        omnicaliber_core::rule_id::RuleId::new("test/another-check").unwrap(),
        "failed after capture",
    ));
    let mut combined = first.clone().merge(second.clone());
    sdk::apply_baseline(&mut combined, &baseline).unwrap();
    sdk::apply_baseline(&mut first, &baseline).unwrap();
    sdk::apply_baseline(&mut second, &baseline).unwrap();
    let streamed = first.merge(second);
    for report in [combined, streamed] {
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.gate(), Gate::Error);
        assert!(report.artifacts()[0].findings()[0].accepted());
        assert!(!report.artifacts()[1].findings()[0].accepted());
        assert!(Baseline::from_report(&report).is_err());
        let value = serde_json::to_value(report).unwrap();
        assert!(!value["artifacts"][1]["comparison"].is_null());
    }
}

#[test]
fn check_file_fails_worker_rules_by_name_and_runs_the_others() {
    let directory = fixture();
    let config = fs::read_to_string(directory.path().join("policy.json")).unwrap();
    let data = fs::read(directory.path().join("offer.json")).unwrap();
    let result: Value = serde_json::from_str(
        &sdk::check_file_json(
            common::opt_in_registry(),
            &sdk::FileCheck {
                data: &data,
                format: None,
                config: &config,
                config_dir: directory.path(),
                path: "offer.json",
                programs: omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
            },
            None,
            false,
        )
        .unwrap(),
    )
    .unwrap();
    let report = &result["report"];
    assert_eq!(report["gate"], "error", "{report}");
    let artifacts = report["artifacts"].to_string();
    assert!(
        artifacts.contains("worker rules run only in the CLI"),
        "{artifacts}"
    );
    assert!(
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|artifact| {
                artifact["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|finding| finding["rule_id"] == "omnicaliber/json-schema")
            }),
        "{artifacts}"
    );
}

#[test]
fn check_file_runs_no_adapters_even_where_the_caller_allows_programs() {
    use omnicaliber_core::extractors::ConfiguredPrograms;
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    let config = serde_json::json!({
        "plugins": [{"manifest": "notes.json", "version": "1.0.0"}],
        "formats": {"notes": {"id": "notes/text", "options": {}}},
        "rules": {"omnicaliber/no-em-dash": {}}
    })
    .to_string();
    let check = |path, source: &str| -> Value {
        let result = sdk::check_file_json(
            common::registry(),
            &sdk::FileCheck {
                data: source.as_bytes(),
                format: None,
                config: &config,
                config_dir: &directory,
                path,
                programs: ConfiguredPrograms::Allowed,
            },
            None,
            false,
        )
        .unwrap();
        serde_json::from_str(&result).unwrap()
    };
    let result = check("a.notes", "text: a — b\n");
    assert_eq!(result["report"]["gate"], "error", "{result}");
    let failures = result["report"]["artifacts"][0]["failures"].to_string();
    assert!(
        failures.contains("omnicaliber/no-em-dash") && failures.contains("runs no plugins"),
        "{result}"
    );
    // Bundled grammars need no plugin.
    let result = check("a.py", "# a — b\nx = '—'\n");
    let findings = result["report"]["artifacts"][0]["findings"]
        .as_array()
        .unwrap();
    assert_eq!(findings.len(), 1, "{result}");
}

#[test]
fn check_file_leaves_a_bare_directive_that_a_rule_it_cannot_run_might_use() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let reports_unused = |path: &str, source: &str, rules: Value| {
        let mut config = serde_json::json!({
            "plugins": [
                {"manifest": "plugins/phrases.json", "version": "1.0.0"},
                {"manifest": "file-sets/project.json", "version": "1.0.0"}
            ],
            "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unused-suppression": {}}
        });
        for (id, rule) in rules.as_object().unwrap() {
            config["rules"][id] = rule.clone();
        }
        let result = sdk::check_file_json(
            common::registry(),
            &sdk::FileCheck {
                data: source.as_bytes(),
                format: None,
                config: &config.to_string(),
                config_dir: &directory,
                path,
                programs: omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
            },
            None,
            false,
        )
        .unwrap();
        result.contains("This suppression directive matched no finding")
    };
    let document = "<!-- omnicaliber-disable-next-line -->\nText.\n";
    let todo = || serde_json::json!({"omnicaliber/todo-date": {}});
    assert!(reports_unused("a.md", document, serde_json::json!({})));
    assert!(!reports_unused("a.md", document, todo()));
    let worker = serde_json::json!({"phrases/avoid": {"options": {"phrase": "Text"}}});
    assert!(!reports_unused("a.md", document, worker));
    let file_set = serde_json::json!({"project/one-action-version": {
        "sets": {"workflows": {"files": ["*.md"]}}
    }});
    assert!(!reports_unused("a.md", document, file_set));
    let code = "# <!-- omnicaliber-disable-next-line -->\nx = 1\n";
    assert!(reports_unused("a.py", code, json!({})));
    assert!(!reports_unused("a.py", code, todo()));
}

/// The rule is off for the only named file, and still compares the files of its set.
#[tokio::test]
async fn a_rule_that_is_off_for_its_member_still_compares_files() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-sets/project.json");
    let directory = tempfile::tempdir().unwrap();
    let member = directory.path().join("d.yml");
    fs::write(&member, "on: push\n").unwrap();
    let policy = directory.path().join("policy.json");
    let rule = "project/one-action-version";
    let config = json!({
        "plugins": [{"manifest": manifest, "version": "1.0.0"}],
        "rules": {rule: {"sets": {"workflows": {"files": ["*.yml"]}}}},
        "overrides": [{"files": ["*.yml"], "rules": {rule: {"enabled": false}}}],
    });
    fs::write(&policy, config.to_string()).unwrap();
    let host = common::Checker::load(common::opt_in_registry(), &policy).unwrap();
    let cancel = Cancellation::default();
    let report = host.run(&[member], &[], false, &cancel).await.unwrap();
    assert_eq!(report.completion(), Completion::Complete, "{report:?}");
    assert_eq!(report.file_sets().len(), 1);
    assert_eq!(report.file_sets()[0].rule.as_str(), rule);
}

/// The `rule` of each skip in a report's only artifact.
fn skipped(report: &Value) -> Vec<&str> {
    let [artifact] = &report["artifacts"].as_array().unwrap()[..] else {
        panic!("one artifact: {report}");
    };
    let skips = artifact["skipped"].as_array().into_iter().flatten();
    skips.map(|skip| skip["rule"].as_str().unwrap()).collect()
}

#[test]
fn default_rules_that_cannot_check_a_file_are_skipped_in_the_report() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let (data, policy) = (root.join("a.json"), root.join("policy.json"));
    fs::write(&data, "{}").unwrap();
    let schema = json!({"options": {"schema": {"required": ["name"]}}});
    let check = |config: &Value| {
        sdk::check_file_json(
            common::registry(),
            &sdk::FileCheck {
                data: b"{}",
                format: None,
                config: &config.to_string(),
                config_dir: root,
                path: "a.json",
                programs: omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
            },
            None,
            false,
        )
        .map(|result| serde_json::from_str::<Value>(&result).unwrap()["report"].clone())
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let host = |config: &Value, selected: &[String], plan| {
        fs::write(&policy, config.to_string()).unwrap();
        let host = common::Checker::load(common::registry(), &policy).unwrap();
        let (files, cancel) = ([data.clone()], Cancellation::default());
        runtime
            .block_on(host.run(&files, selected, plan, &cancel))
            .map(|report| serde_json::to_value(report).unwrap())
    };

    let config = json!({"rules": {"omnicaliber/json-schema": schema}});
    let defaults = [
        "omnicaliber/front-matter-truncated-value",
        "omnicaliber/unused-suppression",
    ];
    for report in [check(&config).unwrap(), host(&config, &[], false).unwrap()] {
        assert_eq!(skipped(&report), defaults, "{report}");
        assert_eq!(report["completion"], "complete", "{report}");
        let findings = report["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{report}");
    }
    let plan = host(&config, &[], true).unwrap();
    assert_eq!(skipped(&plan), defaults, "{plan}");

    // A library call fails instead for a rule that the configuration names. A run covers
    // many files, so only a rule that the caller named fails there.
    let asked = json!({"rules": {"omnicaliber/no-em-dash": {}}});
    let overridden = json!({
        "rules": {},
        "overrides": [{"files": ["*.json"], "rules": {"omnicaliber/no-em-dash": {}}}]
    });
    for config in [&asked, &overridden] {
        assert!(check(config).unwrap_err().contains("fields selectors"));
        let report = host(config, &[], false).unwrap();
        assert_eq!(
            skipped(&report),
            [defaults[0], "omnicaliber/no-em-dash", defaults[1]],
            "{report}"
        );
    }
    let named = ["omnicaliber/no-em-dash".to_owned()];
    let error = host(&asked, &named, false).unwrap_err();
    assert!(error.contains("no-em-dash"), "{error}");
}
