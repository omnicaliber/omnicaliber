//! Original locations survive decoding, aggregation, serialization, and composition.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::rules::CheckResult;
mod common;

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{
        audio::{Cue, Transcription},
        evidence::{Location, Precision, Snapshot},
        text::TextSource,
    },
    execution::{Finding, GroundedFinding, RelatedLocation},
};

fn finding(span: std::ops::Range<usize>) -> Finding {
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static("test/check"),
        finding_code: None,
        reference_type: None,
        structured: None,
        message: "review".into(),
        span,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
    }
}
fn transcript() -> Transcription {
    Transcription {
        complete: None,
        omissions: Vec::new(),
        duration: 70.0,
        provider: "fixture/v1; clip offset=60s".into(),
        language: Some("en".into()),
        cues: vec![
            Cue {
                confidence: None,
                text: "you".into(),
                start: 62.0,
                end: 64.0,
                speaker: Some("a".into()),
            },
            Cue {
                confidence: None,
                text: "guys".into(),
                start: 63.0,
                end: 65.0,
                speaker: Some("b".into()),
            },
        ],
    }
}
#[test]
fn audio_keeps_cue_precision_overlap_speakers_and_original_identity() {
    let document = omnicaliber_core::artifacts::audio::Document::from_snapshot(
        b"original recording",
        transcript(),
    )
    .unwrap();
    let evidence = document.resolve_evidence(1..5).unwrap();
    assert_eq!(evidence.precision(), Precision::Coarse);
    assert_eq!(
        evidence.locations(),
        &[
            Location::Audio {
                start: 62.0,
                end: 64.0,
                speaker: Some("a".into())
            },
            Location::Audio {
                start: 63.0,
                end: 65.0,
                speaker: Some("b".into())
            },
        ]
    );
    for span in [3..4, 0..0, 0..99, std::ops::Range { start: 5, end: 2 }] {
        assert!(document.resolve_evidence(span).is_err());
    }
    let grounded = GroundedFinding::capture(&document, finding(0..8)).unwrap();
    let other = omnicaliber_core::artifacts::audio::Document::from_snapshot(
        b"different recording",
        transcript(),
    )
    .unwrap();
    assert!(grounded.validate(&other).is_err());
    let mut changed = transcript();
    changed.cues[0].end = 63.5;
    let other =
        omnicaliber_core::artifacts::audio::Document::from_snapshot(b"original recording", changed)
            .unwrap();
    assert!(grounded.validate(&other).is_err());
    let unbound =
        omnicaliber_core::artifacts::audio::Document::from_transcription(transcript()).unwrap();
    assert!(GroundedFinding::capture(&unbound, finding(0..3)).is_err());
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_grounded_finding(
        &mut output,
        "recording.wav",
        omnicaliber_core::severity::Severity::Warning,
        &grounded,
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("AudioTranscript"));
    assert!(output.contains("clip offset=60s"));
    assert!(!output.contains("original recording"));
}
#[test]
fn decoded_fragments_and_related_evidence_survive_composition() {
    let document = Document::parse("a &amp; **b**");
    let occurrence = document.prose().find("& b").unwrap().remove(0);
    assert!(occurrence.spans.len() > 1);
    let mut diagnostic = finding(occurrence.spans[0].clone());
    diagnostic.related = occurrence.spans[1..]
        .iter()
        .cloned()
        .map(RelatedLocation::SameArtifact)
        .collect();
    let report = omnicaliber_core::execution::capture::checks(
        &document,
        &["test/check"],
        CheckResult {
            findings: vec![diagnostic, finding(999..1000)],
            ..Default::default()
        },
        false,
    );
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
    let second = Document::parse("é");
    let additional = omnicaliber_core::execution::capture::checks(
        &second,
        &["test/check"],
        CheckResult {
            findings: vec![finding(0..2)],
            ..Default::default()
        },
        false,
    );
    let combined = report.merge(additional);
    assert_eq!(combined.artifacts().len(), 2);
    for (artifact, source) in combined.artifacts().iter().zip([&document, &second]) {
        assert_eq!(
            artifact.snapshot(),
            &Some(source.original_snapshot().unwrap())
        );
        for fragment in artifact.findings()[0].fragments() {
            assert_eq!(
                fragment.evidence.representation().original(),
                &source.original_snapshot().unwrap()
            );
        }
    }
    assert!(combined.artifacts()[0].findings()[0].fragments().len() > 1);
    assert!(second.resolve_evidence(0..1).is_err());
    assert_eq!(
        second.resolve_evidence(0..2).unwrap().precision(),
        Precision::Exact
    );
}
#[test]
fn frequency_retains_every_occurrence_and_whole_artifact_is_explicit() {
    let document = Document::parse("a—b c—d");
    let findings = common::raw_prose(&document, &[common::frequency(0.0).unwrap()]);
    let grounded = GroundedFinding::capture(&document, findings[0].clone()).unwrap();
    let json = serde_json::to_value(grounded.evidence()).unwrap();
    assert_eq!(json["occurrences"].as_array().unwrap().len(), 2);
    let empty = Document::parse("");
    assert_eq!(
        empty.resolve_evidence(0..0).unwrap().locations(),
        &[Location::WholeArtifact]
    );
    assert_ne!(Snapshot::new(b"first"), Snapshot::new(b"second"));
}
#[test]
fn ocr_keeps_boxes_confidence_and_rejects_separators() {
    use omnicaliber_core::artifacts::image::*;
    let bounds = BoundingBox {
        x: 1,
        y: 2,
        width: 10,
        height: 5,
    };
    let document = Document::from_recognition(Recognition {
        width: 100,
        height: 100,
        words: vec![
            RecognizedWord {
                text: "one".into(),
                bounds,
                confidence: Some(42.0),
                line: 0,
            },
            RecognizedWord {
                text: "two".into(),
                bounds,
                confidence: None,
                line: 0,
            },
        ],
    })
    .unwrap()
    .with_snapshot(b"original pixels", "fixture/v1")
    .unwrap();
    assert_eq!(
        document.resolve_evidence(1..2).unwrap().locations(),
        &[Location::Pixels {
            bounds,
            confidence: Some(42.0)
        }]
    );
    assert!(document.resolve_evidence(3..4).is_err());
    assert_eq!(
        document.resolve_evidence(0..7).unwrap().locations().len(),
        2
    );
    assert!(
        document
            .with_snapshot(b"other pixels", "fixture/v1")
            .is_err()
    );
}

#[test]
fn grounding_preserves_empty_plans_and_evaluated_partial_failures() {
    use omnicaliber_core::execution::{
        capture,
        run_results::{Completion, Gate},
    };
    let document = Document::parse("text");
    let planned = capture::checks(&document, &[], CheckResult::default(), true);
    assert!(planned.planned());
    assert_eq!(planned.gate(), Gate::NotEvaluated);
    let report = capture::checks(
        &document,
        &["test/check"],
        CheckResult {
            target_selections: Vec::new(),
            claim_analyses: Vec::new(),
            unread: Vec::new(),
            findings: vec![finding(0..4)],
            errors: vec!["independent failure".into()],
        },
        false,
    );
    assert!(!report.planned());
    assert_eq!(report.completion(), Completion::Partial);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
}

#[test]
fn decoded_mime_envelopes_remain_coarse() {
    let document = omnicaliber_core::artifacts::email::Document::parse(
        "Subject: =?UTF-8?Q?hello?=\r\nContent-Type: text/plain\r\n\r\nbody",
    )
    .unwrap();
    let subject = &document.headers()[0].value;
    assert_eq!(subject.text, "hello");
    let evidence = document.resolve_evidence(subject.span.clone()).unwrap();
    assert_eq!(evidence.precision(), Precision::Coarse);
    assert_eq!(
        evidence.locations(),
        &[Location::Text(subject.span.clone())]
    );
}
