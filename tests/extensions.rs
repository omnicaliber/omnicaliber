//! Public composition contracts, including compatibility import paths.
mod common;

use omnicaliber_core::execution::Services;
use std::io;

use omnicaliber_core::{
    artifacts::markdown::Document,
    cancellation::Cancellation,
    execution::{Finding, ProjectRelationships, lint_document},
    finding_management::baseline::Baseline,
    references::{
        ArtifactRef, ReferenceKind, ReferenceOverlay, ReferenceResolver, Resolution,
        extract_references,
    },
    reporting::write_finding,
    severity::Severity,
};

struct Unavailable;
impl ReferenceResolver for Unavailable {
    fn resolve(&self, _: &ReferenceKind, _: &ArtifactRef) -> Resolution {
        Resolution::Unavailable("inventory incomplete".into())
    }
}

#[tokio::test]
async fn custom_resolution_failure_preserves_local_findings() {
    let document = Document::parse("A — B [link](other.md)");
    let references = ReferenceOverlay::new(document.source(), extract_references(&document, &[]));
    let from = ArtifactRef {
        project: "test".into(),
        path: "doc.md".into(),
        revision: "1".into(),
    };
    let report = lint_document(
        &document,
        &[
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::rule("omnicaliber/references-exist", serde_json::json!({})),
        ],
        Services {
            project: Some(Ok(ProjectRelationships {
                from: &from,
                references: &references,
                resolver: &Unavailable,
                supersession: None,
            })),
            ..Services::new(None)
        },
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/no-em-dash");
    assert_eq!(report.execution_errors().len(), 1);
    assert!(report.execution_errors()[0].contains("inventory incomplete"));
}

#[tokio::test]
async fn project_relationship_rules_reject_an_overlay_from_another_snapshot() {
    let document = Document::parse("[link](other.md)");
    let references = ReferenceOverlay::new("[link](other.md)\n", Vec::new());
    let from = ArtifactRef {
        project: "test".into(),
        path: "doc.md".into(),
        revision: "1".into(),
    };
    let report = lint_document(
        &document,
        &[common::rule(
            "omnicaliber/references-exist",
            serde_json::json!({}),
        )],
        Services {
            project: Some(Ok(ProjectRelationships {
                from: &from,
                references: &references,
                resolver: &Unavailable,
                supersession: None,
            })),
            ..Services::new(None)
        },
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert!(report.findings().is_empty());
    assert_eq!(report.execution_errors().len(), 1);
    assert!(report.execution_errors()[0].contains("describes a different snapshot"));
}

#[tokio::test]
async fn references_exist_without_project_inputs_is_an_evaluation_error() {
    let document = Document::parse("[link](missing.md)");
    let report = lint_document(
        &document,
        &[common::rule(
            "omnicaliber/references-exist",
            serde_json::json!({}),
        )],
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert!(report.findings().is_empty());
    assert_eq!(report.execution_errors().len(), 1);
    assert!(report.execution_errors()[0].contains("project relationships are unavailable"));
}

fn finding() -> Finding {
    omnicaliber_core::rules::Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static("test/test"),
        finding_code: None,
        reference_type: None,
        structured: None,
        message: "message".into(),
        span: 0..2,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
    }
}

#[test]
fn reporter_uses_original_utf8_evidence() -> io::Result<()> {
    let document = omnicaliber_core::artifacts::markdown::Document::parse("é.");
    let mut output = Vec::new();
    write_finding(
        &mut output,
        "doc.md",
        &document,
        Severity::Error,
        &finding(),
    )?;
    assert!(String::from_utf8_lossy(&output).starts_with(
        "doc.md:1:1: error: test/test: message\n  doc.md:1:1: UTF-8 bytes [0, 2): \"é\"\n"
    ));
    assert!(String::from_utf8_lossy(&output).contains("\"original\""));
    Ok(())
}

struct BrokenWriter;
impl io::Write for BrokenWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn reporter_propagates_output_failure_and_rejects_invalid_spans() {
    let document = Document::parse("é.");
    let Err(error) = write_finding(
        &mut BrokenWriter,
        "doc.md",
        &document,
        Severity::Error,
        &finding(),
    ) else {
        panic!("broken writer must fail");
    };
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    let mut invalid = finding();
    invalid.span = 0..1;
    assert!(
        write_finding(
            &mut Vec::new(),
            "doc.md",
            &document,
            Severity::Error,
            &invalid
        )
        .is_err()
    );
}

#[test]
fn baseline_roundtrip_rejects_ambiguous_duplicates_and_old_versions() -> Result<(), String> {
    let document = Document::parse("é.");
    let mut baseline = Baseline::empty();
    baseline.record("doc.md", &document, &finding(), "source-check-v1");
    let encoded = String::from_utf8(baseline.to_json()?).map_err(|error| error.to_string())?;
    let restored = Baseline::from_json(&encoded)?;
    assert_eq!(
        restored.match_findings("doc.md", &document, &[finding()], "source-check-v1")?,
        vec![true]
    );
    assert_eq!(
        restored.match_findings(
            "doc.md",
            &document,
            &[finding(), finding()],
            "source-check-v1"
        )?,
        vec![false, false]
    );
    assert!(Baseline::from_json("{\"version\":1,\"entries\":{}}").is_err());
    Ok(())
}

#[test]
fn source_baseline_keeps_supporting_addresses_and_overlapping_duplicates() -> Result<(), String> {
    use omnicaliber_core::execution::RelatedLocation;
    let document = Document::parse("é.\nsupport\nsupport");
    let mut prior = finding();
    prior.related.push(RelatedLocation::SameArtifact(4..11));
    let mut baseline = Baseline::empty();
    baseline.record("doc.md", &document, &prior, "test-v1");
    assert_eq!(
        baseline.match_findings("doc.md", &document, &[prior.clone()], "test-v1")?,
        vec![true]
    );
    prior.related = vec![RelatedLocation::SameArtifact(12..19)];
    assert_eq!(
        baseline.match_findings("doc.md", &document, &[prior], "test-v1")?,
        vec![false]
    );

    let mut prior = finding();
    prior.span = 0..3;
    let mut baseline = Baseline::empty();
    baseline.record("doc.md", &Document::parse("a\na\na"), &prior, "test-v1");
    assert_eq!(
        baseline.match_findings("doc.md", &Document::parse("a\na"), &[prior], "test-v1")?,
        vec![false]
    );
    Ok(())
}

fn evaluated_report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    assert!(!outcome.planned(), "expected evaluated results");
    outcome.into_artifacts().remove(0)
}
