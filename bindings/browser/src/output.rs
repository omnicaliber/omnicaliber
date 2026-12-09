//! Browser navigation fields projected from the finalized core report.
use omnicaliber_core::{
    execution::{
        RelatedLocation,
        run_results::{ArtifactReport, Producer, RunReport},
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
    report.identify(
        path,
        &omnicaliber_core::execution::evaluation_identity(rules),
    );
    report.apply_policy(policy);
    report.set_producer(&Producer::Browser);
    let finalized = omnicaliber_core::execution::sdk::finish_report(
        report,
        options.baseline.as_deref(),
        options.generate_baseline,
    )?;
    let report = &finalized.report;
    let range = |span: &std::ops::Range<usize>| {
        json!({
            "start": source[..span.start].encode_utf16().count(),
            "end": source[..span.end].encode_utf16().count(),
        })
    };
    let findings: Vec<_> = report.artifacts().iter().flat_map(ArtifactReport::findings).map(|finding| {
        let primary = &finding.fragments[0];
        let related: Vec<_> = finding.related.iter().filter_map(|location| match location {
            RelatedLocation::SameArtifact(span) | RelatedLocation::Structured { span, .. } => Some(range(span)),
            RelatedLocation::CrossArtifact { .. } | RelatedLocation::ExternalCitation { .. } => None,
        }).collect();
        json!({
            "producer": finding.producer,
            "rule_id": finding.rule_id.as_str(),
            "check_id": finding.check_id, "message": finding.message,
            "severity": finding.severity.to_string(), "confidence": finding.confidence,
            "accepted": finding.accepted, "low_confidence": finding.low_confidence,
            "span": primary.span, "utf16": range(&primary.span),
            "line": primary.line, "column": primary.column,
            "evidence": {"primary": primary.evidence, "related": finding.related, "fragments": finding.fragments},
            "related": related, "related_locations": finding.related, "structured": primary.structured,
        })
    }).collect();
    let mut seen = std::collections::BTreeSet::new();
    let errors: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(ArtifactReport::failures)
        .map(|failure| failure.message.as_str())
        .filter(|message| seen.insert(*message))
        .collect();
    let coverage: Vec<_> = rules
        .iter()
        .map(|rule| {
            let id = rule.id().to_owned();
            let status = if report.planned() {
                "planned"
            } else if report
                .artifacts()
                .iter()
                .any(|artifact| artifact.completed().contains(&id))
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
        "evidence": report.artifacts().iter().flat_map(ArtifactReport::findings).map(|finding| &finding.fragments).collect::<Vec<_>>(),
        "findings": findings, "errors": errors, "coverage": coverage, "rules": descriptions}),
    )
}
