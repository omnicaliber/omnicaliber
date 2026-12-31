//! Browser navigation fields projected from the finalized core report.
use omnicaliber_core::{
    execution::{
        RelatedLocation,
        input::one_front_matter_failure,
        run_results::{ArtifactReport, Diagnostic, Producer, RunReport},
    },
    finding_management::FindingPolicy,
    rules::Rule,
};
use serde_json::{Value, json};

pub(super) fn serialize(
    source: &str,
    mut report: RunReport,
    rules: &[Rule],
    policy: &FindingPolicy,
    options: &super::RunOptions,
) -> Result<Value, String> {
    let path = options.path.as_deref().unwrap_or("<input>");
    if path.is_empty() {
        return Err("an artifact path is required".into());
    }
    let format = super::stages::format(options, rules);
    report = one_front_matter_failure(report, format, source, []);
    report.identify(path);
    RunReport::enforce_selector_requirements(std::slice::from_mut(&mut report));
    report.apply_policy(policy);
    report.set_producer(&Producer::Browser);
    let finalized = omnicaliber_core::execution::sdk::finish_report(
        report,
        options.baseline.as_deref(),
        options.generate_baseline,
    )?;
    let report = &finalized.report;
    let utf16 = |source: &str, span: &std::ops::Range<usize>| {
        json!({
            "start": source[..span.start].encode_utf16().count(),
            "end": source[..span.end].encode_utf16().count(),
        })
    };
    let range = |span: &std::ops::Range<usize>| utf16(source, span);
    let findings: Vec<_> = report.artifacts().iter().flat_map(ArtifactReport::findings).map(|finding| {
        let primary = finding.primary();
        let text = match primary.path.as_deref() {
            Some(peer) => options.files.get(peer).ok_or_else(|| format!("missing evidence for {peer}"))?.as_str(),
            None => source,
        };
        let related: Vec<_> = finding.related.iter().filter_map(|location| match location {
            RelatedLocation::SameArtifact(span) | RelatedLocation::Structured { span, .. } => Some(range(span)),
            RelatedLocation::CrossArtifact { .. } | RelatedLocation::ExternalCitation { .. } => None,
        }).collect();
        Ok::<_, String>(json!({
            "path": primary.path.as_deref().unwrap_or(path),
            "producer": finding.producer,
            "rule_id": finding.rule_id.as_str(),
            "finding_code": finding.finding_code, "message": finding.message,
            "severity": finding.severity().to_string(), "confidence": finding.confidence,
            "accepted": finding.accepted(), "low_confidence": finding.low_confidence(),
            "span": primary.span, "utf16": utf16(text, &primary.span),
            "line": primary.line, "column": primary.column,
            "evidence": {"primary": primary.evidence, "related": finding.related, "fragments": finding.fragments()},
            "related": related, "related_locations": finding.related, "structured": primary.structured,
        }))
    }).collect::<Result<_, _>>()?;
    let errors = errors(report);
    // The same failures with the check, status, and position a host needs to
    // show each one beside the findings. `errors` is their text alone.
    let unresolved: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(ArtifactReport::failures)
        .map(|failure| {
            let rule = failure
                .rule_id()
                .map(omnicaliber_core::rule_id::RuleId::as_str);
            let message = rule
                .and_then(|id| failure.message.strip_prefix(id))
                .map_or(failure.message.as_str(), |rest| {
                    rest.trim_start_matches(':').trim_start()
                });
            json!({
                "rule_id": rule, "stage": failure.subject, "status": failure.status,
                "message": message, "detail": failure.detail, "related_locations": failure.related,
                "location": failure.location.as_ref().map(|location| json!({
                    "line": location.line, "column": location.column,
                    "utf16": range(&location.span),
                })),
            })
        })
        .collect();
    let coverage: Vec<_> = rules
        .iter()
        .map(|rule| {
            let id = rule.rule_id();
            let status = if report.planned() {
                "planned"
            } else if report
                .artifacts()
                .iter()
                .any(|artifact| artifact.completed().contains(id))
            {
                "completed"
            } else {
                "incomplete"
            };
            json!({"rule_id": rule.id(), "status": status})
        })
        .collect();
    let descriptions: Vec<_> = rules
        .iter()
        .map(|rule| omnicaliber_core::describe::RuleDescription::new(rule, policy))
        .collect();
    Ok(
        json!({"engine_version": env!("CARGO_PKG_VERSION"), "report": report,
        "baseline": finalized.baseline, "baseline_error": finalized.baseline_error,
        "evidence": report.artifacts().iter().flat_map(ArtifactReport::findings).map(Diagnostic::fragments).collect::<Vec<_>>(),
        "findings": findings, "errors": errors, "unresolved": unresolved, "coverage": coverage, "rules": descriptions}),
    )
}

/// Distinct failure messages. A located one names its check and line, because
/// its own text relies on them.
fn errors(report: &RunReport) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    report
        .artifacts()
        .iter()
        .flat_map(ArtifactReport::failures)
        .map(|failure| match &failure.location {
            Some(location) => {
                format!("{}: line {}: {failure}", failure.subject, location.line)
            }
            None => failure.to_string(),
        })
        .filter(|message| seen.insert(message.clone()))
        .collect()
}
