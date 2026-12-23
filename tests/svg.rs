//! SVG source evidence, markup rules, and offline render contracts.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::{Primary, lint_prose, lint_svg as lint_markup};

use omnicaliber_core::{
    artifacts::{
        svg::Document,
        text::{ProseArtifact, TextSource},
    },
    execution::lint_svg as lint_async,
    visual::render_svg,
};

fn svg(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{body}</svg>"#)
}

#[test]
fn drawing_text_and_metadata_have_distinct_exact_source_maps() {
    let source = svg(
        "<title>Chart &amp; caption</title><desc>Summary</desc><text>😀 café<tspan>—aside</tspan> &#x2014; <![CDATA[— &amp;]]>\r\nend</text><text>other</text>",
    );
    let document = Document::parse(&source).unwrap();
    assert_eq!(
        document.prose().text().trim(),
        "😀 café—aside — — &amp;\nend other"
    );
    assert_eq!(
        document.descriptions().text().trim(),
        "Chart & caption Summary"
    );
    let findings = lint_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|finding| &source[finding.span().clone()])
            .collect::<Vec<_>>(),
        ["—", "&#x2014;", "—"]
    );
    let view = document.prose();
    let occurrence = &view.find("café—aside").unwrap()[0];
    assert_eq!(
        occurrence
            .spans
            .iter()
            .map(|span| &source[span.clone()])
            .collect::<Vec<_>>(),
        ["café", "—aside"]
    );
    assert_eq!(
        &source[view.find("\n").unwrap()[0].spans[0].clone()],
        "\r\n"
    );
    assert!(document.position(source.find('😀').unwrap() + 1).is_none());
    assert_eq!(
        document.position(source.find("end").unwrap()).unwrap().line,
        2
    );
}

#[test]
fn namespace_aware_traversal_excludes_definitions_and_code() {
    let source = r#"<s:svg xmlns:s="http://www.w3.org/2000/svg"><s:defs><s:text>definition</s:text></s:defs><s:symbol><s:text>symbol</s:text></s:symbol><s:script><![CDATA[<text>script</text>]]></s:script><s:foreignObject><text xmlns="other">foreign</text></s:foreignObject><s:text>some<s:tspan>thing</s:tspan><s:textPath> world</s:textPath></s:text></s:svg>"#;
    let document = Document::parse(source).unwrap();
    assert_eq!(document.prose().text().trim(), "something world");
    assert_eq!(document.tree().root_element().tag_name().name(), "svg");
}

#[test]
fn invalid_xml_and_non_svg_roots_fail_without_recovery() {
    for source in [
        "<svg/>",
        "<html/>",
        "<svg xmlns='http://www.w3.org/2000/svg'><text></svg>",
    ] {
        assert!(Document::parse(source).is_err(), "{source}");
    }
    assert!(Document::parse(&svg("<text>&mdash;</text>")).is_err());
}

#[test]
fn content_entities_report_the_reference_even_when_they_introduce_markup() {
    for body in ["<text>&label;</text>", "<title>&label;</title>", "&label;"] {
        let source = format!(
            r#"<!DOCTYPE svg [<!ENTITY label "<tspan>caption</tspan>">]>
<svg xmlns="http://www.w3.org/2000/svg">
{body}</svg>"#
        );
        let error = Document::parse(&source).unwrap_err();
        assert!(error.contains("&label;") && error.contains("3:"), "{error}");
    }
}

#[test]
fn external_entities_remain_unresolved() {
    for uri in ["file:///missing.svg", "https://example.invalid/label"] {
        let source = format!(
            r#"<!DOCTYPE svg [<!ENTITY label SYSTEM "{uri}">]>
<svg xmlns="http://www.w3.org/2000/svg"><text>&label;</text></svg>"#
        );
        let error = Document::parse(&source).unwrap_err();
        assert!(
            error.contains("unknown entity reference 'label'"),
            "{error}"
        );
    }
}

#[test]
fn nested_attribute_entities_obey_expansion_limits() {
    use std::fmt::Write;

    let mut declarations = String::from("<!ENTITY e0 'x'>");
    for i in 1..=12 {
        let previous = i - 1;
        write!(declarations, "<!ENTITY e{i} '&e{previous};&e{previous};'>").unwrap();
    }
    let source = format!(
        r#"<!DOCTYPE svg [{declarations}]><svg xmlns="http://www.w3.org/2000/svg" id="&e12;"/>"#
    );
    let error = Document::parse(&source).unwrap_err();
    assert!(error.contains("entity reference loop"), "{error}");
}

#[test]
fn viewbox_checks_full_grammar_and_dimensions() {
    for value in ["0 0 10 20", "-1.5, +2, 1e2, .5", "0\t0\n10 20"] {
        let source = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{value}"/>"#);
        assert!(
            lint_markup(
                &Document::parse(&source).unwrap(),
                &[common::rule(
                    "omnicaliber/svg-viewbox",
                    serde_json::json!({})
                )]
            )
            .unwrap()
            .is_empty(),
            "{value}"
        );
    }
    for value in [
        "0 0 0 10",
        "0 0 -1 10",
        "0 0 10",
        "0 0 10 20 30",
        "0 0 1e999 1",
        "0,,0,10,20",
        "0 0 10 20junk",
        "0 0 10 20,",
    ] {
        let source = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{value}"/>"#);
        let findings = lint_markup(
            &Document::parse(&source).unwrap(),
            &[common::rule(
                "omnicaliber/svg-viewbox",
                serde_json::json!({}),
            )],
        )
        .unwrap();
        assert_eq!(findings.len(), 1, "{value}");
        assert!(source[findings[0].span().clone()].starts_with("viewBox="));
    }
    let source = "<svg xmlns='http://www.w3.org/2000/svg'/>";
    assert_eq!(
        lint_markup(
            &Document::parse(source).unwrap(),
            &[common::rule(
                "omnicaliber/svg-viewbox",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn aspect_ratio_and_duplicate_ids_respect_suppressions() {
    let source = svg(
        r#"<image preserveAspectRatio="none"/><svg preserveAspectRatio="xMidYMid"/><g id="same"/><g id="same"/><svg viewBox="0 0 1 1" preserveAspectRatio="xMidYMid meet junk"/>"#,
    );
    let findings = lint_markup(
        &Document::parse(&source).unwrap(),
        &[
            common::rule("omnicaliber/svg-aspect-ratio", serde_json::json!({})),
            common::rule("omnicaliber/svg-unique-ids", serde_json::json!({})),
            common::rule("omnicaliber/svg-unique-ids", serde_json::json!({})),
        ],
    )
    .unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|finding| finding.rule_id.clone())
            .collect::<Vec<_>>(),
        [
            "omnicaliber/svg-aspect-ratio",
            "omnicaliber/svg-unique-ids",
            "omnicaliber/svg-aspect-ratio"
        ]
    );
    let source = svg(
        "<!-- omnicaliber-disable omnicaliber/no-em-dash omnicaliber/svg-unique-ids -->\n<text>a—b</text><g id='x'/><g id='x'/>\n<!-- omnicaliber-enable -->\n<text>c—d</text><g id='x'/>",
    );
    let document = Document::parse(&source).unwrap();
    assert_eq!(
        lint_prose(
            &document,
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
    assert_eq!(
        lint_markup(
            &document,
            &[common::rule(
                "omnicaliber/svg-unique-ids",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
}

#[tokio::test]
async fn visual_failure_preserves_local_findings_and_suppression_avoids_provider() {
    let source = svg("<text>a—b</text>");
    let report = lint_async(
        &Document::parse(&source).unwrap(),
        &[
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::rule(
                "omnicaliber/svg-visual-decision-model",
                serde_json::json!({}),
            ),
        ],
        None,
    )
    .await;
    let report = evaluated_report(report);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.execution_errors().len(), 1);
    let source = format!(
        "<!-- omnicaliber-disable omnicaliber/svg-visual-decision-model -->\n{}",
        svg("")
    );
    let report = lint_async(
        &Document::parse(&source).unwrap(),
        &[common::rule(
            "omnicaliber/svg-visual-decision-model",
            serde_json::json!({}),
        )],
        None,
    )
    .await;
    let report = evaluated_report(report);
    assert!(report.execution_errors().is_empty());
}

#[test]
fn rendering_is_bounded_and_rejects_unsupported_resources() {
    let source = r#"<!DOCTYPE svg SYSTEM "https://example.invalid/svg.dtd" [
        <!ENTITY ns "http://www.w3.org/2000/svg">
    ]>
    <svg xmlns="&ns;" viewBox="0 0 100 100">
        <rect width="100" height="100" fill="red"/>
    </svg>"#;
    let png = render_svg(
        &Document::parse(source).unwrap(),
        resvg::usvg::fontdb::Database::new(),
    )
    .unwrap();
    let image = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert_eq!((image.width(), image.height()), (1024, 1024));
    assert_eq!(image.pixel(500, 500).unwrap().red(), 255);
    assert_eq!(image.pixel(500, 500).unwrap().green(), 0);
    for body in [
        "<image href='/etc/passwd'/>",
        "<feImage href='/etc/passwd'/>",
        "<use href='external.svg#icon'/>",
        "<foreignObject/>",
        "<script/>",
        "<animate/>",
        "<text>needs fonts</text>",
    ] {
        assert!(
            render_svg(
                &Document::parse(&svg(body)).unwrap(),
                resvg::usvg::fontdb::Database::new()
            )
            .is_err(),
            "{body}"
        );
    }
}

#[test]
fn rendering_clips_to_viewport_before_padding() {
    let source = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50'><rect x='-50' y='-50' width='200' height='200' fill='red'/></svg>";
    let png = render_svg(
        &Document::parse(source).unwrap(),
        resvg::usvg::fontdb::Database::new(),
    )
    .unwrap();
    let image = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert_eq!(image.pixel(500, 200).unwrap().green(), 255);
    assert_eq!(image.pixel(500, 500).unwrap().green(), 0);
    assert_eq!(image.pixel(500, 800).unwrap().green(), 255);
}

fn evaluated_report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    assert!(!outcome.planned(), "expected evaluated results");
    outcome.into_artifacts().remove(0)
}
