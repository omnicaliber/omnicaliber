//! Shared captured results keep policy independent of CLI presentation.
use super::*;
use omnicaliber_core::execution::{Finding, capture};
use omnicaliber_core::rules::CheckResult;

fn finding(confidence: Option<f64>) -> Finding {
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/image-visual-jev"),
        check_id: None,
        structured: None,
        message: "punctuation".into(),
        span: 1..4,
        related: Vec::new(),
        frequency: None,
        confidence,
        fix: None,
    }
}

fn captured(findings: Vec<Finding>, failed: bool, planned: bool) -> RunReport {
    capture::checks(
        "a—b",
        &["omnicaliber/image-visual-jev"],
        CheckResult {
            findings,
            errors: if failed {
                vec!["independent failure".into()]
            } else {
                vec![]
            },
            claim_analyses: Vec::new(),
        },
        planned,
    )
}

fn context(severity: &str, structured: bool) -> Result<FileContext, String> {
    let config: Config = serde_json::from_value(serde_json::json!({"rules": {
        "omnicaliber/image-visual-jev": {"severity": severity, "confidence_threshold": 0.8}
    }}))
    .map_err(|error| error.to_string())?;
    let mut context = server_context::structured_context(
        config.compile(&crate::composition::registry()?, std::path::Path::new("/"))?,
        None,
        None,
        Severity::Info,
    );
    if !structured {
        context.output_format = OutputFormat::Text;
    }
    Ok(context)
}

fn visible_count(context: &FileContext, result: &FileResult) -> Result<usize, String> {
    let mut bytes = Vec::new();
    output_format::write_run(
        OutputFormat::Json,
        &mut bytes,
        &result.report,
        omnicaliber_core::reporting::FindingFilter {
            minimum: context.display.minimum,
            quiet: context.generate_baseline || result.report.planned(),
            show_accepted: false,
            show_low_confidence: context.display.show_low_confidence,
        },
    )
    .map_err(|error| error.to_string())?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    Ok(value["artifacts"]
        .as_array()
        .ok_or("missing artifacts")?
        .iter()
        .map(|artifact| artifact["findings"].as_array().map_or(0, Vec::len))
        .sum())
}

#[test]
fn reporting_applies_shared_policy_before_text_or_structured_output() -> Result<(), String> {
    let cases = [
        ("error", 0.9, false, Severity::Info, false, false, 1, true),
        ("error", 0.7, false, Severity::Info, false, false, 0, false),
        ("error", 0.7, true, Severity::Info, false, false, 0, true),
        (
            "warning",
            0.9,
            false,
            Severity::Error,
            false,
            false,
            0,
            false,
        ),
        ("info", 0.9, false, Severity::Info, false, false, 0, true),
        ("error", 0.8, false, Severity::Error, true, false, 2, true),
        ("error", 0.9, false, Severity::Info, false, true, 0, false),
        ("error", 0.9, false, Severity::Info, true, true, 2, false),
    ];
    for (severity, confidence, show_low, minimum, failed, planning, status, visible) in cases {
        for structured in [false, true] {
            let mut context = context(severity, structured)?;
            context.display.show_low_confidence = show_low;
            context.display.minimum = minimum;
            let result = context.finalize_run(
                std::path::Path::new("/input"),
                "input",
                captured(vec![finding(Some(confidence))], failed, planning),
                None,
                "test",
            )?;
            assert_eq!(
                result.report.exit_code(),
                status,
                "{severity}, {confidence}, structured={structured}: {:?}",
                result.errors()
            );
            let reported = if structured {
                visible_count(&context, &result)? > 0
            } else {
                !result.output.is_empty()
            };
            assert_eq!(reported, visible);
            assert_eq!(result.errors().len(), usize::from(failed));
        }
    }
    Ok(())
}

#[test]
fn failed_capture_preserves_valid_siblings_and_error_gate() -> Result<(), String> {
    let context = context("error", true)?;
    let mut invalid = finding(None);
    invalid.span = 100..101;
    let result = context.finalize_run(
        std::path::Path::new("/input"),
        "input",
        captured(vec![invalid, finding(None)], false, false),
        None,
        "test",
    )?;
    assert_eq!(result.report.exit_code(), 2);
    assert_eq!(result.errors().len(), 1);
    assert_eq!(visible_count(&context, &result)?, 1);
    Ok(())
}

#[test]
fn renderer_boundary_excludes_policy_and_exit_status_owners() {
    let source = include_str!("rendering.rs");
    for forbidden in [
        "FindingPolicy",
        "Disposition",
        "FileContext",
        "FileResult",
        "Gate",
        "Severity::",
        ".classify(",
        ".finalize(",
    ] {
        assert!(
            !source.contains(forbidden),
            "renderer must consume finalized decisions: {forbidden}"
        );
    }
}

#[test]
fn baseline_acceptance_hides_complete_findings_but_never_execution_failures() -> Result<(), String>
{
    for failed in [false, true] {
        let context = context("error", true)?;
        let mut accepted = captured(vec![finding(None)], false, false);
        accepted.identify("input", "test");
        *context.baseline.lock().map_err(|error| error.to_string())? =
            Some(Baseline::from_report(&accepted)?);
        let result = context.finalize_run(
            std::path::Path::new("/input"),
            "input",
            captured(vec![finding(None)], failed, false),
            None,
            "test",
        )?;
        assert_eq!(result.report.exit_code(), if failed { 2 } else { 0 });
        assert_eq!(result.errors().len(), usize::from(failed));
        assert_eq!(visible_count(&context, &result)?, usize::from(failed));
    }
    Ok(())
}

#[test]
fn baseline_generation_records_eligible_findings_without_blocking() -> Result<(), String> {
    let mut context = context("error", true)?;
    context.generate_baseline = true;
    context.display.show_low_confidence = true;
    let mut low_confidence = finding(Some(0.7));
    low_confidence.span = 0..1;
    let result = context.finalize_run(
        std::path::Path::new("/input"),
        "input",
        captured(vec![finding(Some(0.8)), low_confidence], false, false),
        None,
        "test",
    )?;
    assert_eq!(visible_count(&context, &result)?, 0);
    let finalized = omnicaliber_core::execution::sdk::finish_report(result.report, None, true)?;
    assert_eq!(finalized.exit_code(), 0);
    let mut current = captured(vec![finding(Some(0.8))], false, false);
    current.identify("input", "test");
    finalized
        .baseline
        .ok_or("missing baseline")?
        .apply(&mut current)?;
    assert!(current.artifacts()[0].findings()[0].accepted);
    Ok(())
}

#[test]
fn baseline_comparison_failure_preserves_valid_findings() -> Result<(), String> {
    let context = context("error", true)?;
    *context.baseline.lock().map_err(|error| error.to_string())? = Some(Baseline::empty());
    let result = context.finalize_run(
        std::path::Path::new("/input"),
        "input",
        captured(vec![finding(None)], false, false),
        None,
        "",
    )?;
    assert_eq!(result.report.exit_code(), 2);
    assert_eq!(result.errors().len(), 1);
    assert!(result.errors()[0].contains("baseline:"));
    assert_eq!(visible_count(&context, &result)?, 1);
    Ok(())
}
