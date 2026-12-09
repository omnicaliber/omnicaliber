//! Completion invariants shared by every execution adapter.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[allow(clippy::wildcard_imports, reason = "test fixtures")]
use super::run_results::*;

fn capture(selected: &[&str]) -> ArtifactAccumulator {
    ArtifactAccumulator::new(
        "example.md".into(),
        "test".into(),
        selected.iter().map(|id| (*id).into()).collect(),
    )
}

fn finding() -> Diagnostic {
    Diagnostic {
        producer: super::run_results::Producer::Native,
        rule_id: "test/check".into(),
        check_id: None,
        severity: crate::severity::Severity::Error,
        confidence: None,
        accepted: false,
        low_confidence: false,
        origin: None,
        related: vec![],
        frequency: None,
        message: "finding".into(),
        fragments: vec![super::capture::fragment("x", 0..1).unwrap()],
        fix: None,
    }
}

fn run(capture: ArtifactAccumulator) -> RunReport {
    RunReport::new(vec![capture.finish()], false)
}

#[test]
fn valid_findings_survive_failed_checks() {
    let mut capture = capture(&["test/check", "test/clean"]);
    capture.record(
        "test/check",
        [Ok(finding()), Err("invalid evidence".into())],
    );
    capture.record("test/clean", []);
    let report = run(capture);
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
    assert_eq!(report.artifacts()[0].completed(), &["test/clean"]);
}

#[test]
fn late_target_uncertainty_prevents_completion() {
    for status in ["failed", "inconclusive", "unresolved", "cancelled"] {
        let mut capture = capture(&["test/check"]);
        capture.record("test/check", [Ok(finding())]);
        capture.record_outcome(TargetOutcome {
            rule: "test/check".into(),
            input: "primary".into(),
            target: "unknown".into(),
            status: status.into(),
            reason: "incomplete target".into(),
        });
        let report = run(capture);
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.gate(), Gate::Error);
        assert!(report.artifacts()[0].completed().is_empty());
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
}

#[test]
fn failed_input_and_host_cancellation_prevent_clean_results() {
    let mut capture = capture(&["test/check"]);
    capture.record("test/check", []);
    capture.set_dependencies(
        "test".into(),
        std::collections::BTreeMap::from([(
            "test/check".into(),
            std::collections::BTreeMap::from([(
                "primary".into(),
                InputSource {
                    evaluation: None,
                    source: "primary".into(),
                    path: "missing".into(),
                    snapshot: None,
                    error: Some("unreadable".into()),
                },
            )]),
        )]),
        Vec::new(),
    );
    let report = run(capture);
    assert_eq!(report.gate(), Gate::Error);
    assert!(report.artifacts()[0].completed().is_empty());
    let mut cancelled = self::capture(&[]);
    cancelled.fail(Failure {
        extension: "input".into(),
        message: "cancelled".into(),
    });
    assert_eq!(run(cancelled).completion(), Completion::Partial);
}

#[test]
fn missing_duplicate_and_unselected_results_are_incomplete() {
    assert_eq!(run(capture(&["test/check"])).gate(), Gate::Error);
    let mut duplicate = capture(&["test/check"]);
    duplicate.record("test/check", []);
    duplicate.record("test/check", []);
    assert_eq!(run(duplicate).gate(), Gate::Error);
    let mut unselected = capture(&[]);
    unselected.record("test/check", [Ok(finding())]);
    let report = run(unselected);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    let mut selection = capture(&["test/check", "test/check"]);
    selection.record("test/check", []);
    assert_eq!(run(selection).gate(), Gate::Error);
}

#[test]
fn empty_and_nonempty_plans_are_unevaluated() {
    for artifacts in [
        vec![],
        vec![capture(&[]).finish()],
        vec![capture(&["test/check"]).finish()],
    ] {
        let report = RunReport::new(artifacts, true);
        assert_eq!(report.completion(), Completion::Planned);
        assert_eq!(report.gate(), Gate::NotEvaluated);
    }
    assert_eq!(RunReport::new(vec![], false).gate(), Gate::Clean);
}

#[test]
fn successful_checks_derive_finding_policy() {
    let mut clean = capture(&["test/check"]);
    clean.record("test/check", []);
    assert_eq!(run(clean).gate(), Gate::Clean);
    let mut found = capture(&["test/check"]);
    found.record("test/check", [Ok(finding())]);
    let report = run(found);
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.gate(), Gate::Findings);
    let artifact = report.into_artifacts().remove(0).with_failure(Failure {
        extension: "output".into(),
        message: "write failed".into(),
    });
    assert_eq!(artifact.completed(), &["test/check"]);
    assert_eq!(RunReport::new(vec![artifact], false).gate(), Gate::Error);
}

#[test]
fn baseline_updates_are_atomic_and_recompute_policy() {
    use crate::finding_management::baseline::Baseline;
    let mut capture = capture(&["test/check"]);
    capture.record("test/check", [Ok(finding())]);
    let mut report = run(capture);
    let baseline = Baseline::from_report(&report).unwrap();
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert!(report.artifacts()[0].findings()[0].accepted);
    let artifact = report.artifacts()[0].clone();
    let mut duplicate = RunReport::new(vec![artifact.clone(), artifact], false);
    let before = serde_json::to_value(&duplicate).unwrap();
    assert!(baseline.apply(&mut duplicate).is_err());
    assert_eq!(serde_json::to_value(&duplicate).unwrap(), before);
    assert!(report.map_paths(|_| Err("invalid path".into())).is_err());
    assert_eq!(report.gate(), Gate::Clean);
    report.map_paths(|_| Ok("renamed.md".into())).unwrap();
    assert_eq!(report.gate(), Gate::Findings);
    assert!(report.artifacts()[0].comparison().is_none());
    assert!(!report.artifacts()[0].findings()[0].accepted);
}

#[test]
fn baseline_cannot_hide_uncertainty() {
    use crate::finding_management::baseline::Baseline;
    let mut complete = capture(&["test/check"]);
    complete.record("test/check", [Ok(finding())]);
    let baseline = Baseline::from_report(&run(complete)).unwrap();
    let mut partial = capture(&["test/check"]);
    partial.record("test/check", [Ok(finding()), Err("cancelled".into())]);
    let mut report = run(partial);
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(Baseline::from_report(&report).is_err());
}

#[test]
fn finding_identity_mismatch_cannot_complete_selected_work() {
    let mut capture = capture(&["test/other"]);
    capture.record("test/other", [Ok(finding())]);
    let report = run(capture);
    assert_eq!(report.gate(), Gate::Error);
    assert!(report.artifacts()[0].completed().is_empty());
    assert_eq!(report.artifacts()[0].findings().len(), 1);
}

#[test]
fn planning_does_not_hide_preparation_failures() {
    let mut capture = capture(&[]);
    capture.fail(Failure {
        extension: "input".into(),
        message: "cancelled".into(),
    });
    let report = RunReport::new(vec![capture.finish()], true);
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
}

#[test]
fn native_streamed_findings_validate_identity_and_reset_acceptance() {
    let mut capture = capture(&["test/other"]);
    let mut diagnostic = finding();
    diagnostic.accepted = true;
    capture.push_finding("test/other", diagnostic);
    capture.mark_returned("test/other");
    let report = run(capture);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.completion(), Completion::Partial);
    let artifact = &report.artifacts()[0];
    assert!(artifact.completed().is_empty());
    assert_eq!(artifact.findings().len(), 1);
    assert!(!artifact.findings()[0].accepted);
    assert_eq!(artifact.failures()[0].extension, "test/other");
    assert_eq!(
        artifact.failures()[0].message,
        "finding belongs to a different check"
    );
}

#[test]
fn streamed_findings_allow_multiple_findings_before_returning() {
    let mut capture = capture(&["test/check"]);
    capture.push_finding("test/check", finding());
    capture.push_finding("test/check", finding());
    capture.mark_returned("test/check");
    let report = run(capture);
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.artifacts()[0].findings().len(), 2);
}

#[test]
fn streamed_findings_require_a_selected_returned_check() {
    let mut missing = capture(&["test/check"]);
    missing.push_finding("test/check", finding());
    let report = run(missing);
    assert_eq!(report.gate(), Gate::Error);
    assert!(report.artifacts()[0].completed().is_empty());

    let mut unselected = capture(&[]);
    unselected.push_finding("test/check", finding());
    let report = run(unselected);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures()[0].extension, "test/check");
}

#[test]
fn document_and_run_gates_agree_and_retain_confidence_policy() {
    use crate::finding_management::{FindingMode, FindingPolicy, Presentation, baseline::Baseline};
    use crate::severity::Severity;
    use std::collections::BTreeMap;

    for severity in [Severity::Error, Severity::Warning, Severity::Info] {
        for confidence in [None, Some(0.79), Some(0.8), Some(0.9)] {
            let policy = FindingPolicy::new(
                BTreeMap::from([("test/check".into(), severity)]),
                BTreeMap::from([("test/check".into(), 0.8)]),
            );
            let mut finding = finding();
            finding.severity = severity;
            finding.confidence = confidence;
            let document = policy.finalize(
                [((), "test/check", confidence, false)],
                Presentation {
                    min_severity: Severity::Error,
                    show_low_confidence: false,
                },
                Completion::Complete,
                FindingMode::Report,
            );
            let mut capture = capture(&["test/check"]).with_finding_policy(policy);
            capture.record("test/check", [Ok(finding)]);
            let mut report = run(capture);
            assert_eq!(report.gate(), document.gate);
            assert_eq!(report.artifacts()[0].findings().len(), 1);
            let baseline = Baseline::from_report(&report).unwrap();
            baseline.apply(&mut report).unwrap();
            assert_eq!(report.gate(), Gate::Clean);
            assert_eq!(
                report.artifacts()[0].findings()[0].accepted,
                confidence != Some(0.79)
            );
            report.map_paths(|_| Ok("renamed.md".into())).unwrap();
            assert_eq!(report.gate(), document.gate);
            let report = RunReport::new(report.into_artifacts(), false);
            assert_eq!(report.gate(), document.gate);
            assert_eq!(
                report.exit_code(),
                u8::from(document.gate == Gate::Findings)
            );
        }
    }
}

#[test]
fn confidence_policy_is_scoped_to_each_artifact() {
    use crate::finding_management::FindingPolicy;
    use std::collections::BTreeMap;
    let artifacts: Vec<_> = [0.8, 0.6]
        .into_iter()
        .map(|threshold| {
            let policy = FindingPolicy::new(
                BTreeMap::new(),
                BTreeMap::from([("test/check".into(), threshold)]),
            );
            let mut capture = capture(&["test/check"]).with_finding_policy(policy);
            let mut finding = finding();
            finding.confidence = Some(0.7);
            capture.record("test/check", [Ok(finding)]);
            capture.finish()
        })
        .collect();
    assert_eq!(
        RunReport::new(vec![artifacts[0].clone()], false).gate(),
        Gate::Clean
    );
    assert_eq!(RunReport::new(artifacts, false).gate(), Gate::Findings);
}

#[test]
fn low_confidence_does_not_hide_incomplete_execution() {
    use crate::finding_management::FindingPolicy;
    use std::collections::BTreeMap;
    for planning in [false, true] {
        let policy = FindingPolicy::new(
            BTreeMap::new(),
            BTreeMap::from([("test/check".into(), 0.8)]),
        );
        let mut capture = capture(&["test/check"]).with_finding_policy(policy);
        let mut finding = finding();
        finding.confidence = Some(0.7);
        capture.record("test/check", [Ok(finding)]);
        let artifact = capture.finish();
        let expected = if planning {
            Gate::NotEvaluated
        } else {
            Gate::Clean
        };
        assert_eq!(
            RunReport::new(vec![artifact.clone()], planning).gate(),
            expected
        );
        let artifact = artifact.with_failure(Failure {
            extension: "input".into(),
            message: "unavailable".into(),
        });
        let report = RunReport::new(vec![artifact], planning);
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
}

#[test]
fn capture_keeps_valid_siblings_and_qualified_rule_identity() {
    let source = "word";
    let finding = super::Finding {
        rule_id: crate::rule_id::RuleId::from_static("custom/check"),
        check_id: None,
        message: "valid".into(),
        span: 0..4,
        related: vec![],
        frequency: None,
        confidence: None,
        structured: None,
        fix: None,
    };
    let mut invalid = finding.clone();
    invalid.span = 0..99;
    let report = super::capture::checks(
        source,
        &["custom/check", "test/clean"],
        crate::rules::CheckResult {
            findings: vec![finding, invalid],
            ..Default::default()
        },
        false,
    );
    let artifact = &report.artifacts()[0];
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(artifact.findings().len(), 1);
    assert_eq!(artifact.findings()[0].rule_id, "custom/check");
    assert_eq!(artifact.completed(), &["test/clean"]);
    assert_eq!(artifact.failures().len(), 1);
    assert_eq!(
        artifact.snapshot(),
        &Some(crate::artifacts::evidence::Snapshot::new(source.as_bytes()))
    );
}

#[test]
fn planned_failure_retains_both_states_and_error_attribution() {
    let report = super::capture::checks(
        "",
        &["omnicaliber/no-em-dash"],
        crate::rules::CheckResult {
            errors: vec!["failed prerequisite".into()],
            ..Default::default()
        },
        true,
    );
    assert!(report.planned());
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
    assert!(report.artifacts()[0].completed().is_empty());
    assert!(crate::finding_management::baseline::Baseline::from_report(&report).is_err());
}

#[test]
fn native_selection_is_deduplicated_before_accumulation() {
    let report = super::capture::checks(
        "text",
        &["test/local", "test/local"],
        crate::rules::CheckResult::default(),
        false,
    );
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.artifacts()[0].selected(), &["test/local"]);
    assert_eq!(report.artifacts()[0].completed(), &["test/local"]);
}

#[test]
fn qualified_confidence_policy_survives_report_finalization() {
    use crate::finding_management::{FindingPolicy, baseline::Baseline};
    use std::collections::BTreeMap;
    for (rule_id, policy_id) in [
        ("test/check", "test/check"),
        ("omnicaliber/no-em-dash", "omnicaliber/no-em-dash"),
        ("omnicaliber/no-em-dash", "omnicaliber/no-em-dash"),
    ] {
        let mut finding = finding();
        finding.rule_id = rule_id.into();
        finding.confidence = Some(0.7);
        let mut capture = capture(&[rule_id]);
        capture.record(rule_id, [Ok(finding)]);
        let mut report = run(capture);
        report.apply_policy(&FindingPolicy::new(
            BTreeMap::new(),
            BTreeMap::from([(policy_id.into(), 0.8)]),
        ));
        assert!(!report.artifacts()[0].findings()[0].gates());
        assert!(report.artifacts()[0].findings()[0].low_confidence);
        assert_eq!(report.gate(), Gate::Clean);
        let baseline = Baseline::from_report(&report).unwrap();
        let value = serde_json::to_value(&baseline).unwrap();
        let entry = value["entries"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap();
        assert_eq!(
            entry["revision"]["occurrences"].as_array().unwrap().len(),
            1
        );
        assert!(entry["accepted"].as_array().unwrap().is_empty());
        baseline.apply(&mut report).unwrap();
        assert!(!report.artifacts()[0].findings()[0].accepted);
        let mut report = RunReport::new(report.into_artifacts(), false);
        assert_eq!(report.gate(), Gate::Clean);
        report.apply_policy(&FindingPolicy::new(
            BTreeMap::from([(policy_id.into(), crate::severity::Severity::Info)]),
            BTreeMap::new(),
        ));
        assert_eq!(
            report.artifacts()[0].findings()[0].severity,
            crate::severity::Severity::Info
        );
        assert_eq!(report.gate(), Gate::Clean);
    }
}

#[test]
fn raw_capture_rejects_unqualified_selected_identities() {
    let report = super::capture::checks(
        "text",
        &["no-em-dash"],
        crate::rules::CheckResult::default(),
        false,
    );
    assert_eq!(report.completion(), Completion::Partial);
    assert!(report.artifacts()[0].completed().is_empty());
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("owner/name")
    );
}
