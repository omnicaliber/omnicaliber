//! Shared semantic overlay and rule for the extraction examples.
use std::ops::Range;

use omnicaliber_core::{
    artifacts::{
        evidence::Snapshot,
        revisions::{DocumentId, Evaluation},
        text::ProseArtifact,
    },
    execution::revision_capture::{self, CapturedRevision, Operand, SemanticFinding},
};
use serde::Serialize;

#[derive(Serialize)]
struct Requirement {
    id: String,
    statement: Range<usize>,
    verification: Range<usize>,
}

pub(super) fn evaluate(
    artifact: &(impl ProseArtifact + ?Sized),
    original: &Snapshot,
    extraction: String,
    mut failures: Vec<String>,
) -> Result<(CapturedRevision, serde_json::Value), String> {
    let prose = artifact.prose();
    let records = regex::Regex::new(r"(Requirement|Verification) ([^ :]+): [^.]+\.")
        .map_err(|e| e.to_string())?;
    let all: Vec<_> = records.captures_iter(prose.text()).collect();
    let mut overlay = Vec::new();
    for record in &all {
        if &record[1] != "Requirement" {
            continue;
        }
        let supporting: Vec<_> = all
            .iter()
            .filter(|support| &support[1] == "Verification" && support[2] == record[2])
            .collect();
        let [support] = supporting.as_slice() else {
            failures.push(format!("{} needs one verification record", &record[2]));
            continue;
        };
        overlay.push(Requirement {
            id: record[2].into(),
            statement: record.get(0).ok_or("missing statement")?.range(),
            verification: support.get(0).ok_or("missing verification")?.range(),
        });
    }
    if overlay.is_empty() {
        failures.push("no complete requirement records extracted".into());
    }
    let findings: Vec<_> = overlay
        .iter()
        .enumerate()
        .filter(|(_, concept)| prose.text()[concept.statement.clone()].contains("promptly"))
        .map(|(i, concept)| SemanticFinding {
            id: format!("{}:{i}", original.digest()),
            severity: omnicaliber_core::Severity::Error,
            message: format!("{} uses promptly without a measurable deadline", concept.id),
            operands: vec![
                Operand {
                    role: "requirement".into(),
                    span: concept.statement.clone(),
                },
                Operand {
                    role: "verification".into(),
                    span: concept.verification.clone(),
                },
            ],
        })
        .collect();
    let captured = revision_capture::capture(
        artifact,
        original,
        DocumentId {
            namespace: "example".into(),
            id: "service-requirements".into(),
        },
        Evaluation {
            check: "example/requirement-deadline".into(),
            semantics: "requirement-grammar-v1:reject-promptly".into(),
            extraction,
            scope: "eligible prose requirement and verification records".into(),
            complete: true,
            // These examples establish positive findings, not full original coverage.
            absence_complete: false,
        },
        &findings,
        failures,
    );
    let pipeline = serde_json::json!({
        "extracted_prose": prose.text(), "overlay": overlay,
        "findings": captured.findings, "rule_result": captured.revision,
    });
    Ok((captured, pipeline))
}

pub(super) fn report(
    before: &(CapturedRevision, serde_json::Value),
    after: &(CapturedRevision, serde_json::Value),
) -> Result<(), Box<dyn std::error::Error>> {
    let mut baseline = omnicaliber_core::finding_management::baseline::Baseline::empty();
    if let Err(error) = baseline.insert_revision(
        "previous",
        before.0.revision.clone(),
        before
            .0
            .revision
            .occurrences
            .iter()
            .map(|o| o.id.clone())
            .collect(),
    ) {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "pipeline": [before.1, after.1], "baseline_error":error
            }))?
        );
        return Err(error.into());
    }
    let comparison = baseline.apply_revision(&after.0.revision)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "pipeline": [before.1, after.1], "baseline":baseline, "comparison":comparison
        }))?
    );
    if !after.0.revision.failures.is_empty() {
        return Err("incomplete extraction; findings and comparison retained in JSON".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_overlay_keeps_valid_siblings_and_extraction_failures() -> Result<(), String> {
        let source = "Requirement R1: respond promptly. Verification R1: check latency. Requirement R2: respond promptly.";
        let artifact = omnicaliber_core::artifacts::markdown::Document::parse(source);
        let (captured, _) = evaluate(
            &artifact,
            &Snapshot::new(source.as_bytes()),
            "fixture-v1".into(),
            vec!["page extraction failed".into()],
        )?;
        assert_eq!(captured.findings.len(), 1);
        assert_eq!(captured.revision.failures.len(), 2);
        assert!(captured.revision.failures.iter().any(|f| f.contains("R2")));
        Ok(())
    }
}
