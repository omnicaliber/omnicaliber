//! Semantic overlays retain each adapter's original coordinate system.
use omnicaliber_core::{
    artifacts::{
        audio,
        evidence::{Location, Snapshot},
        html, image,
        revisions::{DocumentId, Evaluation},
        text::ProseArtifact,
    },
    execution::revision_capture::{self, Operand, SemanticFinding},
    finding_management::{baseline::Baseline, revisions::State},
};

fn finding(span: std::ops::Range<usize>) -> SemanticFinding {
    SemanticFinding {
        id: "finding".into(),
        severity: omnicaliber_core::Severity::Warning,
        message: "review this".into(),
        operands: vec![Operand {
            role: "requirement".into(),
            span,
        }],
    }
}

fn capture(
    artifact: &impl ProseArtifact,
    bytes: &[u8],
    findings: &[SemanticFinding],
) -> revision_capture::CapturedRevision {
    capture_check(artifact, bytes, findings, "rule/check")
}

fn capture_check(
    artifact: &impl ProseArtifact,
    bytes: &[u8],
    findings: &[SemanticFinding],
    check: &str,
) -> revision_capture::CapturedRevision {
    revision_capture::capture(
        artifact,
        &Snapshot::new(bytes),
        DocumentId {
            namespace: "test".into(),
            id: "document".into(),
        },
        Evaluation {
            check: check.into(),
            semantics: "v1".into(),
            extraction: "fixture-v1".into(),
            scope: "eligible prose".into(),
            complete: true,
            absence_complete: false,
        },
        findings,
        Vec::new(),
    )
}

#[test]
fn decoded_markup_maps_all_operands_and_preserves_valid_findings_on_failure() -> Result<(), String>
{
    let source = "<p>respond <b>promptly</b> &amp; safely</p>";
    let document = html::Document::parse(source).map_err(|e| e.to_string())?;
    let prose = document.prose();
    let valid = finding(0..prose.text().len());
    let mut invalid = finding(1..usize::MAX);
    invalid.id = "invalid".into();
    let result = capture(&document, source.as_bytes(), &[valid.clone(), invalid]);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(
        result.findings[0].severity(),
        omnicaliber_core::Severity::Warning
    );
    assert_eq!(result.revision.failures.len(), 1);
    assert!(result.findings[0].fragments().len() > 1);
    assert!(result.findings[0].fragments().iter().all(|f| {
        f.evidence
            .locations()
            .iter()
            .all(|l| matches!(l, Location::Text(_)))
    }));
    assert!(result.revision.occurrences[0].anchors[0].text.contains('&'));
    let mut baseline = Baseline::empty();
    assert!(
        baseline
            .insert_revision("file", result.revision, ["finding".into()].into())
            .is_err()
    );
    let wrong = capture(&document, b"different original", &[valid]);
    assert!(wrong.findings.is_empty());
    assert!(wrong.revision.failures[0].contains("different original snapshot"));
    Ok(())
}

#[test]
fn audio_and_ocr_share_matching_without_losing_timeline_or_pixel_locations() -> Result<(), String> {
    let audio = |bytes: &[u8], start| {
        audio::Document::from_snapshot(
            bytes,
            audio::Transcription {
                complete: None,
                omissions: Vec::new(),
                duration: 10.0,
                provider: "fixture-v1".into(),
                language: None,
                cues: vec![audio::Cue {
                    confidence: None,
                    text: "respond promptly".into(),
                    start,
                    end: start + 1.0,
                    speaker: None,
                }],
            },
        )
    };
    let before = audio(b"old recording", 1.0)?;
    let after = audio(b"new recording", 3.0)?;
    let old = capture(&before, b"old recording", &[finding(0..16)]);
    let current = capture(&after, b"new recording", &[finding(0..16)]);
    let mut baseline = Baseline::empty();
    baseline.insert_revision("audio", old.revision, ["finding".into()].into())?;
    let matched = baseline.apply_revision(&current.revision)?;
    assert_eq!(matched.matches[0].state, State::Exact);
    assert!(matched.matches[0].accepted);
    assert!(matches!(
        current.findings[0].primary().evidence.locations()[0],
        Location::Audio { start: 3.0, .. }
    ));

    let raster = |bytes: &[u8], y| {
        image::Document::from_recognition(image::Recognition {
            width: 400,
            height: 200,
            words: vec![image::RecognizedWord {
                text: "respond promptly".into(),
                bounds: image::BoundingBox {
                    x: 10,
                    y,
                    width: 180,
                    height: 20,
                },
                confidence: None,
                line: 1,
            }],
        })?
        .with_snapshot(bytes, "fixture-v1")
    };
    let before = raster(b"old image", 10)?;
    let after = raster(b"new image", 50)?;
    let old = capture(&before, b"old image", &[finding(0..16)]);
    let current = capture(&after, b"new image", &[finding(0..16)]);
    let mut baseline = Baseline::empty();
    baseline.insert_revision("image", old.revision, ["finding".into()].into())?;
    assert!(baseline.apply_revision(&current.revision)?.matches[0].accepted);
    assert!(matches!(
        current.findings[0].primary().evidence.locations()[0],
        Location::Pixels {
            bounds: image::BoundingBox { y: 50, .. },
            ..
        }
    ));
    let encoded = String::from_utf8(baseline.to_json()?).map_err(|e| e.to_string())?;
    assert!(
        Baseline::from_json(&encoded)?
            .apply_revision(&current.revision)?
            .matches[0]
            .accepted
    );
    Ok(())
}

#[test]
fn encoded_email_envelopes_do_not_identify_decoded_duplicates() -> Result<(), String> {
    let source = "Content-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: base64\n\ncmVzcG9uZCBwcm9tcHRseQpyZXNwb25kIHByb21wdGx5";
    let document = omnicaliber_core::artifacts::email::Document::parse(source)?;
    let prose = document.prose();
    let starts: Vec<_> = prose
        .text()
        .match_indices("respond promptly")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(starts.len(), 2);
    let first = capture(
        &document,
        source.as_bytes(),
        &[finding(starts[0]..starts[0] + 16)],
    );
    let second = capture(
        &document,
        source.as_bytes(),
        &[finding(starts[1]..starts[1] + 16)],
    );
    assert_eq!(
        first.findings[0].primary().span,
        second.findings[0].primary().span
    );
    let mut baseline = Baseline::empty();
    baseline.insert_revision("email", first.revision, ["finding".into()].into())?;
    let result = baseline.apply_revision(&second.revision)?;
    assert_eq!(result.matches[0].state, State::Ambiguous);
    assert!(!result.matches[0].accepted);
    Ok(())
}

#[test]
fn caller_check_identities_attribute_findings_to_their_rule() -> Result<(), String> {
    let source = "<p>respond promptly</p>";
    let document = html::Document::parse(source).map_err(|e| e.to_string())?;
    let span = 0..document.prose().text().len();
    for check in ["rule/check", "10:rule/check-", "10:rule/check+sentences"] {
        let result = capture_check(
            &document,
            source.as_bytes(),
            &[finding(span.clone())],
            check,
        );
        assert!(result.revision.failures.is_empty(), "{check}");
        assert_eq!(result.findings[0].rule_id, "rule/check", "{check}");
    }
    let malformed = capture_check(
        &document,
        source.as_bytes(),
        &[finding(span)],
        "unqualified",
    );
    assert!(malformed.findings.is_empty());
    assert_eq!(malformed.revision.failures.len(), 1);
    Ok(())
}
