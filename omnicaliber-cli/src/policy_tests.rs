//! Shared captured results keep policy independent of CLI presentation.
use super::*;
use omnicaliber_core::execution::{Finding, capture};
use omnicaliber_core::rules::CheckResult;

fn finding(confidence: Option<f64>) -> Finding {
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static(
            "omnicaliber/image-visual-decision-model",
        ),
        finding_code: None,
        reference_type: None,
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
        &["omnicaliber/image-visual-decision-model"],
        CheckResult {
            findings,
            errors: if failed {
                vec!["independent failure".into()]
            } else {
                vec![]
            },
            target_selections: Vec::new(),
            claim_analyses: Vec::new(),
            unread: Vec::new(),
        },
        planned,
    )
}

/// The options of one command, and the configuration that its run resolves reports with.
struct Command {
    presentation: Presentation,
    config: omnicaliber_core::config::ScopedConfig,
    baseline: Option<Baseline>,
}

fn command(severity: &str) -> Result<Command, String> {
    let config: Config = serde_json::from_value(serde_json::json!({"rules": {
        "omnicaliber/image-visual-decision-model": {"severity": severity, "confidence_threshold": 0.8}
    }}))
    .map_err(|error| error.to_string())?;
    Ok(Command {
        presentation: Presentation {
            filter: FindingFilter {
                show_accepted: false,
                show_low_confidence: false,
                ..FindingFilter::default()
            },
            format: None,
            verbose: false,
            generates_baseline: false,
        },
        config: config.compile(&crate::composition::registry()?, std::path::Path::new("/"))?,
        baseline: None,
    })
}

impl Command {
    /// Resolve `report` as core's run does. `key` is the file's name in reports.
    fn finish(&self, key: &str, mut report: RunReport) -> Result<RunReport, String> {
        let policy = self
            .config
            .finding_policy(Some(std::path::Path::new("/input")))?;
        let baseline = self.baseline.as_ref();
        omnicaliber_core::execution::sdk::resolve_report(&mut report, key, &policy, baseline);
        Ok(report)
    }
}

fn text(command: &Command, report: &mut RunReport) -> Vec<u8> {
    let input = RunInput::file(std::path::Path::new("/"), std::path::Path::new("input"));
    command.presentation.render(&input, report)
}

fn visible_count(command: &Command, report: &RunReport) -> Result<usize, String> {
    let mut bytes = Vec::new();
    let filter = FindingFilter {
        quiet: command.presentation.generates_baseline || report.planned(),
        ..command.presentation.filter
    };
    output_format::write_run(OutputFormat::Json, &mut bytes, report, filter, None, None)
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
            let mut command = command(severity)?;
            command.presentation.filter.show_low_confidence = show_low;
            command.presentation.filter.minimum = minimum;
            let mut result = command.finish(
                "input",
                captured(vec![finding(Some(confidence))], failed, planning),
            )?;
            assert_eq!(
                result.exit_code(),
                status,
                "{severity}, {confidence}, structured={structured}: {:?}",
                crate::escaped_errors(&result, false)
            );
            let reported = if structured {
                visible_count(&command, &result)? > 0
            } else {
                !text(&command, &mut result).is_empty()
            };
            assert_eq!(reported, visible);
            assert_eq!(
                crate::escaped_errors(&result, false).len(),
                usize::from(failed)
            );
        }
    }
    Ok(())
}

#[test]
fn failed_capture_preserves_valid_siblings_and_error_gate() -> Result<(), String> {
    let command = command("error")?;
    let mut invalid = finding(None);
    invalid.span = 100..101;
    let result = command.finish(
        "input",
        captured(vec![invalid, finding(None)], false, false),
    )?;
    assert_eq!(result.exit_code(), 2);
    assert_eq!(crate::escaped_errors(&result, false).len(), 1);
    assert_eq!(visible_count(&command, &result)?, 1);
    Ok(())
}

#[test]
fn renderer_boundary_excludes_policy_and_exit_status_owners() {
    let source = include_str!("rendering.rs");
    for forbidden in [
        "FindingPolicy",
        "GateEffect",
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

/// Hosts hand files to core's routing (ADR 0055) and resolve policy in one
/// place, so behavior cannot drift between the CLI, LSP, and MCP surfaces.
/// Every CLI source file is scanned, so a new host module is covered too.
#[test]
fn hosts_route_files_through_core_views_and_one_policy_step() -> Result<(), String> {
    // Format selection, and `suggest`, which only supports Markdown and MDX files.
    const EXEMPT: [&str; 3] = ["inputs.rs", "suggest.rs", "policy_tests.rs"];
    const VARIANTS: [&str; 15] = [
        "Markdown", "Mdx", "Html", "Json", "Yaml", "Jsonl", "Csv", "Pdf", "Docx", "Email", "Svg",
        "Image", "Website", "Text", "Audio",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root.clone()];
    let mut policy_steps = 0;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).map_err(|error| error.to_string())? {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let name = path
                .strip_prefix(&root)
                .map_err(|error| error.to_string())?;
            let name = name.to_string_lossy();
            if !name.ends_with(".rs") || EXEMPT.contains(&name.as_ref()) {
                continue;
            }
            let source = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
            let source = source
                .split("#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(&source);
            for (index, _) in source.match_indices("Format::") {
                let before = &source[..index];
                let qualified = before.ends_with("image_extraction::");
                let other_enum = before
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
                let after = &source[index + "Format::".len()..];
                let variant = VARIANTS.iter().find(|variant| {
                    after.starts_with(**variant)
                        && !after[variant.len()..]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphanumeric() || c == '_')
                });
                if let Some(variant) = variant
                    && !qualified
                    && !other_enum
                {
                    return Err(format!(
                        "{name} chooses a pipeline by format: Format::{variant}"
                    ));
                }
            }
            for forbidden in [
                "matches!(format",
                ".views() ==",
                ".name() ==",
                "low_confidence(",
                "InputDocument",
                "prepare_pdf(",
                "lint_pdf(",
                "lint_image(",
                "lint_extracted_images(",
            ] {
                if source.contains(forbidden) {
                    return Err(format!(
                        "{name} bypasses core's routing or display filter: {forbidden}"
                    ));
                }
            }
            policy_steps += source.matches(".apply_policy(").count();
        }
    }
    assert_eq!(policy_steps, 0, "core applies finding policy");
    Ok(())
}

#[test]
fn baseline_acceptance_hides_complete_findings_but_never_execution_failures() -> Result<(), String>
{
    for failed in [false, true] {
        let mut command = command("error")?;
        let mut accepted = captured(vec![finding(None)], false, false);
        accepted.identify("input");
        command.baseline = Some(Baseline::from_report(&accepted)?);
        let result = command.finish("input", captured(vec![finding(None)], failed, false))?;
        assert_eq!(result.exit_code(), if failed { 2 } else { 0 });
        assert_eq!(
            crate::escaped_errors(&result, false).len(),
            usize::from(failed)
        );
        assert_eq!(visible_count(&command, &result)?, usize::from(failed));
    }
    Ok(())
}

#[test]
fn baseline_generation_records_eligible_findings_without_blocking() -> Result<(), String> {
    let mut command = command("error")?;
    command.presentation.generates_baseline = true;
    command.presentation.filter.show_low_confidence = true;
    let mut low_confidence = finding(Some(0.7));
    low_confidence.span = 0..1;
    let result = command.finish(
        "input",
        captured(vec![finding(Some(0.8)), low_confidence], false, false),
    )?;
    assert_eq!(visible_count(&command, &result)?, 0);
    let finalized = omnicaliber_core::execution::sdk::finish_report(result, None, true)?;
    assert_eq!(finalized.exit_code(), 0);
    let mut current = captured(vec![finding(Some(0.8))], false, false);
    current.identify("input");
    finalized
        .baseline
        .ok_or("missing baseline")?
        .apply(&mut current)?;
    assert!(current.artifacts()[0].findings()[0].accepted());
    Ok(())
}

#[test]
fn baseline_comparison_failure_preserves_valid_findings() -> Result<(), String> {
    let mut command = command("error")?;
    command.baseline = Some(Baseline::empty());
    let result = command.finish(
        "", // A revision can't name an artifact without a path.
        captured(vec![finding(None)], false, false),
    )?;
    assert_eq!(result.exit_code(), 2);
    assert_eq!(crate::escaped_errors(&result, false).len(), 1);
    assert!(crate::escaped_errors(&result, false)[0].contains("baseline:"));
    assert_eq!(visible_count(&command, &result)?, 1);
    Ok(())
}
