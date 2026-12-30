//! Completion invariants shared by every execution adapter.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[allow(clippy::wildcard_imports, reason = "test fixtures")]
use super::run_results::*;
use crate::rule_id::RuleId;

fn id(value: &str) -> RuleId {
    RuleId::new(value).unwrap()
}

fn capture(selected: &[&str]) -> ArtifactAccumulator {
    ArtifactAccumulator::new(
        "example.md".into(),
        "test",
        selected.iter().map(|value| id(value)).collect(),
    )
}

fn finding() -> Diagnostic {
    Diagnostic::new(
        super::run_results::Producer::Native,
        id("test/check"),
        "finding",
        vec![super::capture::fragment("x", 0..1).unwrap()],
    )
    .unwrap()
}

fn run(capture: ArtifactAccumulator) -> RunReport {
    RunReport::new(vec![capture.finish()], false)
}

#[test]
fn valid_findings_survive_failed_checks() {
    let mut capture = capture(&["test/check", "test/clean"]);
    capture.record(
        &id("test/check"),
        [Ok(finding()), Err("invalid evidence".into())],
    );
    capture.record(&id("test/clean"), []);
    let report = run(capture);
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
    assert_eq!(report.artifacts()[0].completed(), &["test/clean"]);
}

#[test]
fn late_target_uncertainty_prevents_completion() {
    for status in [OutcomeStatus::Failed, OutcomeStatus::Inconclusive] {
        let mut capture = capture(&["test/check"]);
        capture.record(&id("test/check"), [Ok(finding())]);
        capture.record_outcome(TargetOutcome {
            rule: id("test/check"),
            input: "primary".into(),
            target: "unknown".into(),
            status,
            reason: "incomplete target".into(),
        });
        let report = run(capture);
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
}

#[test]
fn unresolved_work_groups_rules_and_keeps_distinct_reasons() {
    let mut capture = capture(&["test/a", "test/b"]);
    for (rule, reason) in [
        ("test/a", "unknown coverage"),
        ("test/b", "unknown coverage"),
        ("test/b", "other"),
    ] {
        capture.record_outcome(TargetOutcome {
            rule: id(rule),
            input: "docx-text".into(),
            target: "coverage".into(),
            status: OutcomeStatus::Inconclusive,
            reason: reason.into(),
        });
    }
    let messages: Vec<_> = run(capture).artifacts()[0]
        .unresolved()
        .into_iter()
        .map(|unresolved| unresolved.message)
        .collect();
    assert_eq!(
        messages,
        [
            "test/a, test/b: inconclusive docx-text coverage: unknown coverage",
            "test/b: inconclusive docx-text coverage: other",
        ]
    );
}

#[test]
fn failed_input_and_host_cancellation_prevent_clean_results() {
    let mut capture = capture(&["test/check"]);
    capture.record(&id("test/check"), []);
    capture.set_dependencies(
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
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    let mut cancelled = self::capture(&[]);
    cancelled.fail(Failure::stage(FailureSubject::Input, "cancelled"));
    assert_eq!(run(cancelled).completion(), Completion::Partial);
}

#[test]
fn missing_duplicate_and_unselected_results_are_incomplete() {
    assert_eq!(run(capture(&["test/check"])).gate(), Gate::Error);
    let mut duplicate = capture(&["test/check"]);
    duplicate.record(&id("test/check"), []);
    duplicate.record(&id("test/check"), []);
    assert_eq!(run(duplicate).gate(), Gate::Error);
    let mut unselected = capture(&[]);
    unselected.record(&id("test/check"), [Ok(finding())]);
    let report = run(unselected);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    let mut selection = capture(&["test/check", "test/check"]);
    selection.record(&id("test/check"), []);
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
    clean.record(&id("test/check"), []);
    assert_eq!(run(clean).gate(), Gate::Clean);
    let mut found = capture(&["test/check"]);
    found.record(&id("test/check"), [Ok(finding())]);
    let report = run(found);
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.gate(), Gate::Findings);
    let artifact = report
        .into_artifacts()
        .remove(0)
        .with_failure(Failure::stage(FailureSubject::Output, "write failed"));
    assert_eq!(artifact.completed(), &["test/check"]);
    assert_eq!(RunReport::new(vec![artifact], false).gate(), Gate::Error);
}

#[test]
fn baseline_updates_are_atomic_and_recompute_policy() {
    use crate::finding_management::baseline::Baseline;
    let mut capture = capture(&["test/check"]);
    capture.record(&id("test/check"), [Ok(finding())]);
    let mut report = run(capture);
    let baseline = Baseline::from_report(&report).unwrap();
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert!(report.artifacts()[0].findings()[0].accepted());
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
    assert!(!report.artifacts()[0].findings()[0].accepted());
}

#[test]
fn incomplete_checks_neither_inherit_acceptance_nor_resolve_missing_findings() {
    use crate::finding_management::baseline::Baseline;
    let mut complete = capture(&["test/check"]);
    complete.record(&id("test/check"), [Ok(finding())]);
    let baseline = Baseline::from_report(&run(complete)).unwrap();

    for present in [true, false] {
        let mut partial = capture(&["test/check"]);
        if present {
            partial.push_finding(&id("test/check"), finding());
        }
        let mut report = run(partial);
        baseline.apply(&mut report).unwrap();
        let artifact = &report.artifacts()[0];
        let comparison = artifact.comparison().as_ref().unwrap();
        assert!(!comparison.previous[0].resolved);
        if present {
            assert!(!comparison.matches[0].accepted);
            assert!(!artifact.findings()[0].accepted());
        }
    }
}

#[test]
fn only_selected_rule_failures_allow_independent_matches() {
    use crate::finding_management::baseline::Baseline;
    let mut complete = capture(&["test/check", "test/other"]);
    complete.record(&id("test/check"), [Ok(finding())]);
    complete.record(&id("test/other"), []);
    let baseline = Baseline::from_report(&run(complete)).unwrap();
    for (failure, accepted) in [
        (Failure::rule(id("test/other"), "worker exited"), true),
        (Failure::rule(id("test/check"), "check failed"), false),
        (Failure::rule(id("test/unknown"), "unknown rule"), false),
        (Failure::stage(FailureSubject::Input, "input failed"), false),
    ] {
        for present in [true, false] {
            let mut partial = capture(&["test/check", "test/other"]);
            partial.record(&id("test/check"), present.then(|| Ok(finding())));
            partial.record(&id("test/other"), []);
            partial.fail(failure.clone());
            let mut report = run(partial);
            baseline.apply(&mut report).unwrap();
            let comparison = report.artifacts()[0].comparison().as_ref().unwrap();
            assert_eq!(comparison.previous[0].resolved, accepted && !present);
            if present {
                assert_eq!(comparison.matches[0].accepted, accepted);
            }
        }
    }
}

#[test]
fn baseline_cannot_hide_uncertainty() {
    use crate::finding_management::baseline::Baseline;
    let mut complete = capture(&["test/check"]);
    complete.record(&id("test/check"), [Ok(finding())]);
    let baseline = Baseline::from_report(&run(complete)).unwrap();
    let mut partial = capture(&["test/check"]);
    partial.record(&id("test/check"), [Ok(finding()), Err("cancelled".into())]);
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
    capture.record(&id("test/other"), [Ok(finding())]);
    let report = run(capture);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
}

#[test]
fn planning_does_not_hide_preparation_failures() {
    let mut capture = capture(&[]);
    capture.fail(Failure::stage(FailureSubject::Input, "cancelled"));
    let report = RunReport::new(vec![capture.finish()], true);
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.gate(), Gate::Error);
}

#[test]
fn native_streamed_findings_validate_identity() {
    let mut capture = capture(&["test/other"]);
    capture.push_finding(&id("test/other"), finding());
    capture.mark_returned(&id("test/other"));
    let report = run(capture);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.completion(), Completion::Partial);
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.completed(), [""; 0]);
    assert_eq!(artifact.findings().len(), 1);
    assert!(!artifact.findings()[0].accepted());
    assert_eq!(artifact.failures()[0].subject.as_str(), "test/other");
    assert_eq!(
        artifact.failures()[0].message,
        "finding belongs to a different check"
    );
}

#[test]
fn diagnostics_require_a_primary_fragment() {
    let error = Diagnostic::new(Producer::Native, id("test/check"), "finding", vec![]).unwrap_err();
    assert!(error.contains("test/check"));
}

#[test]
fn streamed_findings_reset_baseline_acceptance() {
    let mut first = capture(&["test/check"]);
    first.push_finding(&id("test/check"), finding());
    first.mark_returned(&id("test/check"));
    let mut report = run(first);
    crate::finding_management::baseline::Baseline::from_report(&report)
        .unwrap()
        .apply(&mut report)
        .unwrap();
    let accepted = report.artifacts()[0].findings()[0].clone();
    assert!(accepted.accepted());

    let mut second = capture(&["test/check"]);
    second.push_finding(&id("test/check"), accepted);
    second.mark_returned(&id("test/check"));
    let report = run(second);
    assert!(!report.artifacts()[0].findings()[0].accepted());
}

#[test]
fn streamed_findings_allow_multiple_findings_before_returning() {
    let mut capture = capture(&["test/check"]);
    capture.push_finding(&id("test/check"), finding());
    capture.push_finding(&id("test/check"), finding());
    capture.mark_returned(&id("test/check"));
    let report = run(capture);
    assert_eq!(report.completion(), Completion::Complete);
    assert_eq!(report.artifacts()[0].findings().len(), 2);
}

#[test]
fn streamed_findings_require_a_selected_returned_check() {
    let mut missing = capture(&["test/check"]);
    missing.push_finding(&id("test/check"), finding());
    let report = run(missing);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);

    let mut unselected = capture(&[]);
    unselected.push_finding(&id("test/check"), finding());
    let report = run(unselected);
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].failures()[0].subject.as_str(),
        "test/check"
    );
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
            let mut finding = finding().with_severity(severity);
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
            capture.record(&id("test/check"), [Ok(finding)]);
            let mut report = run(capture);
            assert_eq!(report.gate(), document.gate);
            assert_eq!(report.artifacts()[0].findings().len(), 1);
            let baseline = Baseline::from_report(&report).unwrap();
            baseline.apply(&mut report).unwrap();
            assert_eq!(report.gate(), Gate::Clean);
            assert_eq!(
                report.artifacts()[0].findings()[0].accepted(),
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
            capture.record(&id("test/check"), [Ok(finding)]);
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
        capture.record(&id("test/check"), [Ok(finding)]);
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
        let artifact = artifact.with_failure(Failure::stage(FailureSubject::Input, "unavailable"));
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
        finding_code: None,
        reference_type: None,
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
fn stopped_targets_keep_their_status_and_position() {
    let check = |error| {
        let report = super::capture::checks(
            "first\nsecond\n",
            &["test/check"],
            crate::rules::CheckResult {
                errors: vec![error],
                ..Default::default()
            },
            false,
        );
        assert_eq!(report.completion(), Completion::Partial);
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        report.artifacts()[0].failures()[0].clone()
    };
    let unsure = check(super::ExecutionError::inconclusive(
        "unsure",
        6..12,
        "score 0.5",
    ));
    assert_eq!(unsure.status, OutcomeStatus::Inconclusive);
    assert_eq!(unsure.to_string(), "unsure (score 0.5)");
    assert_eq!(unsure.anchor("a.md"), "a.md:2:1");
    let failed = check(super::ExecutionError::from("failed").at(6..12));
    assert_eq!(failed.status, OutcomeStatus::Failed);
    assert_eq!(failed.anchor("a.md"), "a.md:2:1");
    // A position outside the document is dropped; the status stays.
    let outside = check(super::ExecutionError::inconclusive("unsure", 0..99, "x"));
    assert_eq!(outside.status, OutcomeStatus::Inconclusive);
    assert_eq!(outside.location, None);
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
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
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
        finding.rule_id = id(rule_id);
        finding.confidence = Some(0.7);
        let mut capture = capture(&[rule_id]);
        capture.record(&id(rule_id), [Ok(finding)]);
        let mut report = run(capture);
        report.apply_policy(&FindingPolicy::new(
            BTreeMap::new(),
            BTreeMap::from([(policy_id.into(), 0.8)]),
        ));
        assert!(!report.artifacts()[0].findings()[0].gates());
        assert!(report.artifacts()[0].findings()[0].low_confidence());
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
        assert_eq!(entry["accepted"], serde_json::json!([]));
        baseline.apply(&mut report).unwrap();
        assert!(!report.artifacts()[0].findings()[0].accepted());
        let mut report = RunReport::new(report.into_artifacts(), false);
        assert_eq!(report.gate(), Gate::Clean);
        report.apply_policy(&FindingPolicy::new(
            BTreeMap::from([(policy_id.into(), crate::severity::Severity::Info)]),
            BTreeMap::new(),
        ));
        assert_eq!(
            report.artifacts()[0].findings()[0].severity(),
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
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("owner/name")
    );
}

#[test]
fn failure_subjects_keep_the_report_spelling() {
    let failures = [
        Failure::rule(id("acme.lint/plugin_check"), "worker exited"),
        Failure::rule(id("omnicaliber/no-em-dash"), "unavailable"),
        Failure::stage(FailureSubject::Input, "cancelled"),
    ];
    assert_eq!(
        serde_json::to_value(&failures).unwrap(),
        serde_json::json!([
            {"extension": "acme.lint/plugin_check", "message": "worker exited", "status": "failed"},
            {"extension": "omnicaliber/no-em-dash", "message": "unavailable", "status": "failed"},
            {"extension": "input", "message": "cancelled", "status": "failed"},
        ])
    );
}

#[test]
fn outcome_statuses_keep_the_report_spelling() {
    assert_eq!(
        serde_json::to_value([OutcomeStatus::Failed, OutcomeStatus::Inconclusive]).unwrap(),
        serde_json::json!(["failed", "inconclusive"])
    );
}

#[test]
fn malformed_identities_from_any_source_fail_selection() {
    let artifact = ArtifactAccumulator::select(
        "example.md".into(),
        "test",
        ["acme.lint/plugin_check", "unqualified"],
    )
    .finish();
    assert_eq!(artifact.selected(), &["acme.lint/plugin_check"]);
    assert_eq!(artifact.failures()[0].subject, FailureSubject::Selection);
    assert!(artifact.failures()[0].message.contains("unqualified"));
}

#[test]
fn contributed_rule_failures_withdraw_only_that_rule() {
    let plugin = id("acme.lint/plugin_check");
    let mut capture = capture(&["acme.lint/plugin_check", "test/clean"]);
    capture.record(&plugin, []);
    capture.record(&id("test/clean"), []);
    let artifact = capture
        .finish()
        .with_failure(Failure::rule(plugin, "late worker failure"));
    assert_eq!(artifact.completed(), &["test/clean"]);
    let artifact = artifact.with_failure(Failure::stage(FailureSubject::Output, "write failed"));
    assert_eq!(artifact.completed(), &["test/clean"]);
}

#[test]
fn malformed_selections_fail_without_being_selected() {
    let report = super::capture::checks(
        "text",
        &["builtin/no-em-dash", "omnicaliber/no-em-dash"],
        crate::rules::CheckResult::default(),
        false,
    );
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.selected(), &["omnicaliber/no-em-dash"]);
    assert_eq!(artifact.failures().len(), 1);
    assert_eq!(artifact.failures()[0].subject, FailureSubject::Selection);
    assert!(
        artifact.failures()[0]
            .message
            .contains("builtin/no-em-dash")
    );
}

#[test]
fn applying_a_partial_baseline_reveals_the_unaccepted_group_member() {
    use crate::{artifacts::evidence::Snapshot, finding_management::baseline::Baseline};
    let member = |path: &str, peer: &str| {
        let mut capture = capture(&["test/check"]);
        let snapshot = Snapshot::new(b"x");
        capture.capture_snapshot(snapshot.clone());
        capture.record(&id("test/check"), [Ok(finding())]);
        let input = InputSource {
            evaluation: None,
            source: "linked".into(),
            path: peer.into(),
            snapshot: Some(snapshot),
            error: None,
        };
        capture.record_inputs([("test/check".into(), [(peer.into(), input)].into())].into());
        capture.group_findings("test/check", path);
        let mut report = run(capture);
        report.identify(path);
        report
    };
    let first = member("a.md", "b.md");
    let partial = Baseline::from_report(&first).unwrap();
    let mut report = first.merge(member("b.md", "a.md"));
    ReportedGroups::default().retain_first(&mut report);
    assert!(report.artifacts()[1].findings().is_empty());
    let complete = Baseline::from_report(&report).unwrap();
    partial.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Findings);
    assert!(report.artifacts()[0].findings()[0].accepted());
    assert!(!report.artifacts()[1].findings()[0].accepted());
    complete.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert!(report.artifacts()[1].findings().is_empty());
}
