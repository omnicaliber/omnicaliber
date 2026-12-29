//! Opt-in quality checks and source-backed relational evidence.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{html, text::ProseArtifact},
    config::Config,
    execution::RelatedLocation,
    finding_management::baseline::Baseline,
};
use rules_standard::evaluation::html::HtmlRule;

const SENTENCE: &str = "These eight ordinary words make this sentence long enough.";

/// The source span of a same-artifact related location, which repetition
/// findings always produce.
fn same_span(location: &RelatedLocation) -> std::ops::Range<usize> {
    match location {
        RelatedLocation::SameArtifact(span) | RelatedLocation::Structured { span, .. } => {
            span.clone()
        }
        RelatedLocation::CrossArtifact { .. } | RelatedLocation::ExternalCitation { .. } => {
            panic!("expected a same-artifact related span")
        }
    }
}

#[test]
fn repetition_retains_both_passages_and_markup_fragments() {
    let source =
        format!("{SENTENCE}\n\nThese eight **ordinary** words make this sentence long enough.");
    let document = Document::parse(&source);
    let findings = common::raw_prose(
        &document,
        &[
            common::rule("omnicaliber/repeated-sentence", serde_json::json!({})),
            common::rule("omnicaliber/repeated-sentence", serde_json::json!({})),
        ],
    );
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(&source[finding.span().clone()], "These eight ");
    assert_eq!(
        &source[same_span(finding.related.last().unwrap())],
        SENTENCE
    );
    assert_eq!(finding.related.len(), 3);
    // The duplicate is split across markup into several source fragments, so no
    // single contiguous deletion exists; the finding reports without a fix.
    assert!(finding.fix.is_none());
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_finding(
        &mut output,
        "test.md",
        &document,
        omnicaliber_core::severity::Severity::Warning,
        finding,
    )
    .unwrap();
    assert!(String::from_utf8(output).unwrap().contains(SENTENCE));
    let mut baseline = Baseline::empty();
    baseline.record("test.md", &document, finding, "source-check-v1");
    let mut changed = finding.clone();
    changed.related.pop();
    assert_eq!(
        baseline
            .match_findings("test.md", &document, &[changed], "source-check-v1")
            .unwrap(),
        vec![false]
    );
    assert_eq!(
        baseline
            .match_findings(
                "test.md",
                &document,
                std::slice::from_ref(finding),
                "source-check-v1"
            )
            .unwrap(),
        vec![true]
    );
}

#[test]
fn repetition_normalizes_case_whitespace_and_entities_across_formats() {
    let a = "Café birds drink fresh water near the old tree.";
    let b = "CAFÉ birds drink fresh water near the old tree.";
    let markdown = format!("{a}\n\n{b}");
    let html = format!(
        "<p>{a}</p><p>C&#65;F&Eacute; birds drink fresh <b>water</b> near the old tree.</p>"
    );
    for document in [
        &Document::parse(&markdown) as &dyn ProseArtifact,
        &html::Document::parse(&html).unwrap(),
    ] {
        let findings = common::lint_prose(
            document,
            &[common::rule(
                "omnicaliber/repeated-sentence",
                serde_json::json!({}),
            )],
        )
        .unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(
            same_span(findings[0].related.last().unwrap()).start,
            if document.source().starts_with('<') {
                3
            } else {
                0
            }
        );
    }
    assert_eq!(
        common::lint(
            &Document::parse(&format!("{a}\n\n{}", b.replace(' ', "  "))),
            &[common::rule(
                "omnicaliber/repeated-sentence",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn repetition_emits_an_unsafe_deletion_fix_for_a_contiguous_duplicate() {
    use omnicaliber_core::execution::fix::FixSafety;
    use omnicaliber_core::execution::fix::{self, Tier};

    let source = format!("{SENTENCE}\n\n{SENTENCE}");
    let document = Document::parse(&source);
    let findings = common::lint(
        &document,
        &[common::rule(
            "omnicaliber/repeated-sentence",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    let fix = findings[0].fix.as_ref().unwrap();

    // Deleting prose is conservative, so the fix is unsafe: a single edit that
    // removes the later copy and nothing else.
    assert_eq!(fix.safety, FixSafety::Unsafe);
    assert_eq!(fix.edits.len(), 1);
    assert_eq!(fix.edits[0].replacement, "");
    assert_eq!(&source[fix.edits[0].span.clone()], SENTENCE);

    // Applying it leaves one copy, and re-linting the result is clean: the fix
    // validates against its own rule and converges.
    let pass = fix::apply_pass(&source, std::slice::from_ref(fix), Tier::Unsafe);
    assert_eq!(pass.applied, 1);
    assert_eq!(pass.output, format!("{SENTENCE}\n\n"));
    assert!(
        common::lint(
            &Document::parse(&pass.output),
            &[common::rule(
                "omnicaliber/repeated-sentence",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn short_distinct_excluded_and_suppressed_sentences_pass() {
    for source in [
        "Short refrain. Short refrain.".to_owned(),
        format!("{SENTENCE}\n\nA different sentence with enough words to avoid matching."),
        format!("{SENTENCE}\n\n```text\n{SENTENCE}\n```"),
        format!(
            "{SENTENCE}\n\n<!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\n{SENTENCE}"
        ),
        format!(
            "<!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\n{SENTENCE}\n\n{SENTENCE}"
        ),
        String::new(),
    ] {
        assert!(
            common::lint(
                &Document::parse(&source),
                &[common::rule(
                    "omnicaliber/repeated-sentence",
                    serde_json::json!({})
                )]
            )
            .unwrap()
            .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn placeholder_links_preserve_attribute_evidence_and_exceptions() {
    let source = r##"<a href="&#35;">Buy</a><a href=" ">More</a><a href="#details">Details</a><a href="/">Home</a><a>Named anchor</a><div hidden><a href="#">Hidden</a></div><template><a href="#">Template</a></template><script>"<a href='#'>"</script>"##;
    let findings = common::lint_html(
        &html::Document::parse(source).unwrap(),
        &[common::html(HtmlRule::PlaceholderLink)],
    )
    .unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(&source[findings[0].span().clone()], "href=\"&#35;\"");
    let source =
        "<!-- omnicaliber-disable omnicaliber/html-placeholder-link -->\n<a href='#'>Top</a>";
    assert!(
        common::lint_html(
            &html::Document::parse(source).unwrap(),
            &[common::html(HtmlRule::PlaceholderLink)]
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn new_rules_validate_even_when_disabled_and_are_not_defaults() {
    let ids = [
        "omnicaliber/repeated-sentence",
        "omnicaliber/html-placeholder-link",
        "omnicaliber/image-visual-decision-model",
    ];
    for id in ids {
        let config: Config =
            serde_json::from_value(serde_json::json!({"rules": {id: {}}})).unwrap();
        assert_eq!(config.select(common::registry(), &[]).unwrap()[0].id(), id);
        let config: Config = serde_json::from_value(
            serde_json::json!({"rules": {id: {"enabled": false, "options":{"max_chars": 20}}}}),
        )
        .unwrap();
        assert!(config.select(common::registry(), &[]).is_err());
    }
    // The rules above remain opt-in.
    let defaults = Config::default()
        .with_defaults(common::registry())
        .select(common::registry(), &[])
        .unwrap();
    assert_eq!(
        defaults
            .iter()
            .map(omnicaliber_core::rules::Rule::id)
            .collect::<Vec<_>>(),
        [
            "omnicaliber/front-matter-truncated-value",
            "omnicaliber/suppression-reason",
            "omnicaliber/unused-suppression"
        ]
    );
    assert!(
        common::lint(
            &Document::parse(""),
            &[common::rule(
                "omnicaliber/image-visual-decision-model",
                serde_json::json!({})
            )]
        )
        .is_err()
    );
}

#[test]
fn repetition_uses_svg_and_ocr_evidence_without_format_specific_matching() {
    use omnicaliber_core::artifacts::{image, svg};

    let source = format!(
        "<svg xmlns='http://www.w3.org/2000/svg'><text>{SENTENCE}</text><text>{SENTENCE}</text></svg>"
    );
    let svg = svg::Document::parse(&source).unwrap();
    assert_eq!(
        common::lint_prose(
            &svg,
            &[common::rule(
                "omnicaliber/repeated-sentence",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
    let document = image::Document::from_recognition(image::Recognition {
        width: 100,
        height: 50,
        words: (0..2)
            .map(|line| image::RecognizedWord {
                text: SENTENCE.into(),
                bounds: image::BoundingBox {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 20,
                },
                line,
                confidence: None,
            })
            .collect(),
    })
    .unwrap();
    let document = document.with_snapshot(b"image", "fixture").unwrap();
    let findings = common::raw_prose(
        &document,
        &[common::rule(
            "omnicaliber/repeated-sentence",
            serde_json::json!({}),
        )],
    );
    assert_eq!(findings.len(), 1);
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_image_finding(
        &mut output,
        "test.png",
        &document,
        omnicaliber_core::severity::Severity::Warning,
        &findings[0],
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(output)
            .unwrap()
            .matches("OCR confidence=unavailable")
            .count(),
        2
    );
}

#[test]
fn repetition_compares_sentences_across_cells_without_joining_labels() {
    let source = format!(
        "| Release | Summary |\n| --- | --- |\n| First four ordinary words | followed by four more. |\n| First four ordinary words | followed by four more. |\n| A | {SENTENCE} |\n| B | {SENTENCE} |"
    );
    let findings = common::raw_prose(
        &Document::parse(&source),
        &[common::rule(
            "omnicaliber/repeated-sentence",
            serde_json::json!({}),
        )],
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span().start, source.rfind(SENTENCE).unwrap());
    assert_eq!(
        same_span(&findings[0].related[0]).start,
        source.find(SENTENCE).unwrap()
    );
}
