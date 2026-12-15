//! Image transcript evidence and reusable prose policy.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::{Primary, lint_prose};

use omnicaliber_core::artifacts::{
    image::{Document, contrast_ratio},
    text::{ProseArtifact, TextSource},
};
const HEADER: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";
fn fixture() -> String {
    format!(
        "{HEADER}1\t1\t0\t0\t0\t0\t0\t0\t200\t100\t-1\t\n5\t1\t1\t1\t1\t1\t10\t20\t40\t15\t95.5\tcafé—tea\n5\t1\t1\t1\t2\t1\t10\t50\t30\t15\t70\tNext\n"
    )
}
#[test]
fn unicode_findings_map_to_word_rectangles() {
    let document = Document::from_tesseract_tsv(&fixture())
        .unwrap()
        .with_snapshot(b"image", "fixture")
        .unwrap();
    assert_eq!(document.dimensions(), (200, 100));
    assert_eq!(document.source(), "café—tea\nNext");
    let findings = common::raw_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(document.source_text(findings[0].span().clone()), Some("—"));
    let evidence = document.evidence(findings[0].span().clone());
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].bounds.x, 10);
    assert_eq!(evidence[0].bounds.y, 20);
    assert!((evidence[0].confidence.unwrap() - 95.5).abs() < f64::EPSILON);
    assert_eq!(document.evidence(0..document.source().len()).len(), 2);
    assert!(document.evidence(11..12).is_empty()); // Synthetic newline.
    assert!(document.evidence(4..5).is_empty()); // Splits é.
    assert!(document.comments().is_empty());
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_image_finding(
        &mut output,
        "image.png",
        &document,
        omnicaliber_core::severity::Severity::Info,
        &findings[0],
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("pixels x=10 y=20 width=40 height=15"));
    assert!(output.contains("transcript UTF-8 bytes"));
}
#[test]
fn frequency_evidence_preserves_both_word_boxes() {
    let tsv = fixture().replace("Next", "Next—word");
    let document = Document::from_tesseract_tsv(&tsv)
        .unwrap()
        .with_snapshot(b"image", "fixture")
        .unwrap();
    let findings = lint_prose(&document, &[common::frequency(0.0).unwrap()]).unwrap();
    assert_eq!(findings.len(), 1);
    let result = findings[0].frequency.as_ref().unwrap();
    assert_eq!(result.count, 2);
    for occurrence in result.occurrences.iter().flatten() {
        assert_eq!(document.evidence(occurrence.spans[0].clone()).len(), 1);
    }
}
#[test]
fn invalid_ocr_is_an_error_and_empty_page_is_valid() {
    for tsv in [
        String::new(),
        HEADER.to_owned(),
        fixture().replace("95.5", "NaN"),
        fixture().replace("95.5", "101"),
        fixture().replace("40\t15", "400\t15"),
        fixture().replace("5\t1\t", "5\t2\t"),
        fixture().replace("10\t20", "4294967295\t20"),
        fixture().replace("40\t15", "0\t15"),
    ] {
        assert!(Document::from_tesseract_tsv(&tsv).is_err(), "{tsv}");
    }
    let empty =
        Document::from_tesseract_tsv(&format!("{HEADER}1\t1\t0\t0\t0\t0\t0\t0\t20\t10\t-1\t\n"))
            .unwrap()
            .with_snapshot(b"image", "fixture")
            .unwrap();
    assert_eq!(empty.source(), "");
    assert!(
        lint_prose(
            &empty,
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .is_empty()
    );
}
#[test]
fn wcag_color_pair_ratios() {
    assert!((contrast_ratio([0; 3], [255; 3]) - 21.0).abs() < 1e-10);
    assert!((contrast_ratio([77; 3], [77; 3]) - 1.0).abs() < 1e-10);
    assert!(contrast_ratio([118; 3], [255; 3]) >= 4.5);
    assert!(contrast_ratio([119; 3], [255; 3]) < 4.5);
    assert!(
        (contrast_ratio([10, 20, 30], [100, 200, 250])
            - contrast_ratio([100, 200, 250], [10, 20, 30]))
        .abs()
            < f64::EPSILON
    );
}

/// A prose rule whose OCR extractor is absent or disabled fails with its route
/// named.
#[tokio::test]
async fn a_missing_ocr_extractor_fails_its_route_by_name() {
    use omnicaliber_core::{
        artifacts::structured::Selection,
        cancellation::Cancellation,
        execution::views::{FileInput, FileRequest, HostServices, lint_file},
        extractors::ExtractorConfig,
        formats::Format,
    };
    let disabled: ExtractorConfig =
        serde_json::from_value(serde_json::json!({"image-ocr": null})).unwrap();
    let disabled = disabled
        .resolve(
            std::path::Path::new("/"),
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )
        .unwrap();
    let rules = [common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let selection = Selection::default().compile().unwrap();
    for (extractors, reason) in [
        (None, "the host runs no extractors"),
        (Some(&disabled), "no extractor is configured for image-ocr"),
    ] {
        let report = lint_file(
            FileRequest {
                format: Format::Image,
                input: FileInput::Bytes(b"not an image"),
                rules: &rules,
                selection: &selection,
                types: None,
                project: None,
                workers: None,
                left_out: &[],
                unread_is_reported: false,
                file_sets: None,
                linked: None,
            },
            HostServices {
                extractors,
                ..HostServices::default()
            },
            &Cancellation::default(),
        )
        .await
        .unwrap();
        let failures: Vec<_> = report
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
            .map(|failure| failure.message.clone())
            .collect();
        assert_eq!(
            failures,
            [format!(
                "image -[image-ocr]-> text: mapped-prose unavailable: {reason}"
            )]
        );
    }
}
