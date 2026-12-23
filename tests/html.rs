//! HTML and Markdown share prose policy while retaining original evidence.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::{Primary, lint, lint_prose};

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{
        html,
        prose::{ProseBuilder, ProseView},
        text::{ProseArtifact, SourceComment, TextSource},
    },
};

fn evidence(source: &str) -> Vec<String> {
    let document = html::Document::parse(source).unwrap();
    lint_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap()
    .into_iter()
    .map(|finding| source[finding.span()].to_owned())
    .collect()
}

#[test]
fn literal_and_entities_have_exact_evidence() {
    let source = "<p>😀 café—aside &mdash; aside &#8212; aside &#x2014; end</p>";
    assert_eq!(evidence(source), ["—", "&mdash;", "&#8212;", "&#x2014;"]);
    let document = html::Document::parse(source).unwrap();
    let findings = lint_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(
        document.position(findings[0].span().start).unwrap().column,
        14
    );
}

#[test]
fn excludes_nonprose_and_hidden_descendants() {
    assert_eq!(
        evidence(
            r#"<!doctype html><html><head><title>title—text</title></head><body>
    <script>const x = "<p>script—text</p>";</script><style>p::after {content:"—"}</style>
    <pre>pre—text</pre><code>code—text</code><template>template—text</template>
    <textarea>textarea—text</textarea><noscript>noscript—text</noscript>
    <div hidden="false"><p>hidden—text</p></div><!-- comment—text -->
    <img alt="alt—text"><p title="attribute—text">body&mdash;text</p></body></html>"#
        ),
        ["&mdash;"]
    );
}

#[test]
fn numeric_ranges_keep_source_local_semantics() {
    assert_eq!(
        evidence("<p>10—20 10 &mdash; 20 ١&#8212;٢ 1<em>—</em>2</p>"),
        ["—"]
    );
}

#[test]
fn text_moved_before_a_table_keeps_its_own_entities() {
    let source = concat!(
        "<table>before&mdash;row",
        "<tr><td>cell—text</td><td hidden>hidden—text</td></tr>",
        "after&#8212;row</table>",
    );
    assert_eq!(evidence(source), ["&mdash;", "—", "&#8212;"]);
}

#[test]
fn recovered_html_and_comments() {
    assert_eq!(
        evidence("<p>first—aside<p>second&mdash;aside<table><tr><td>cell—aside</table>"),
        ["—", "&mdash;", "—"]
    );
    assert_eq!(
        evidence(
            "<!-- omnicaliber-disable omnicaliber/no-em-dash -->\n<p>hidden—aside</p>\n<!-- omnicaliber-enable -->\n<p>shown&mdash;aside</p>"
        ),
        ["&mdash;"]
    );
    assert_eq!(
        evidence("<script>\"<!-- omnicaliber-disable -->\"</script>\n<p>shown—aside</p>"),
        ["—"]
    );
}

#[test]
fn prose_mapping_preserves_formatting_and_line_endings() {
    let source = "<p>ve<em>ry</em> A&amp;B\r\nnext</p>";
    let document = html::Document::parse(source).unwrap();
    let view = document.prose();
    assert_eq!(view.text().trim(), "very A&B\nnext");
    let occurrence = &view.find("very").unwrap()[0];
    assert_eq!(
        occurrence
            .spans
            .iter()
            .map(|span| &source[span.clone()])
            .collect::<Vec<_>>(),
        ["ve", "ry"]
    );
    assert_eq!(
        view.find("&").unwrap()[0]
            .spans
            .iter()
            .map(|span| &source[span.clone()])
            .collect::<Vec<_>>(),
        ["&amp;"]
    );
}

#[test]
fn same_rule_handles_markdown_html_and_a_custom_adapter() {
    struct Plain<'a>(&'a str);
    impl TextSource for Plain<'_> {
        fn source(&self) -> &str {
            self.0
        }
        fn original_snapshot(
            &self,
        ) -> Result<omnicaliber_core::artifacts::evidence::Snapshot, String> {
            Ok(omnicaliber_core::artifacts::evidence::Snapshot::new(
                self.0.as_bytes(),
            ))
        }
        fn resolve_evidence(
            &self,
            span: std::ops::Range<usize>,
        ) -> Result<omnicaliber_core::artifacts::evidence::Evidence, String> {
            omnicaliber_core::artifacts::evidence::source(self.0, span)
        }
    }
    impl ProseArtifact for Plain<'_> {
        fn prose(&self) -> ProseView {
            let mut prose = ProseBuilder::new(self.0);
            prose.push(self.0, 0..self.0.len()).unwrap();
            prose.finish()
        }
        fn comments(&self) -> Vec<SourceComment> {
            Vec::new()
        }
    }

    let markdown = Document::parse("A **useful**—aside.");
    let html = html::Document::parse("<p>A <strong>useful</strong>—aside.</p>").unwrap();
    let plain = Plain("A useful—aside.");
    for document in [&markdown as &dyn ProseArtifact, &html, &plain] {
        let findings = lint_prose(
            document,
            &[
                common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
                common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            ],
        )
        .unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(document.source_text(findings[0].span().clone()), Some("—"));
    }
    assert_eq!(
        lint(
            &markdown,
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .unwrap()[0]
            .span(),
        lint_prose(
            &markdown,
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .unwrap()[0]
            .span()
    );
}

#[test]
fn multi_character_entities_and_table_recovery_keep_evidence() {
    let source = "<p>&NotEqualTilde;—aside</p>";
    let document = html::Document::parse(source).unwrap();
    assert_eq!(evidence(source), ["—"]);
    assert_eq!(document.prose().text().trim(), "≂\u{338}—aside");
    let view = document.prose();
    let mapped = &view.find("≂\u{338}").unwrap()[0];
    assert_eq!(mapped.spans.len(), 1);
    assert_eq!(&source[mapped.spans[0].clone()], "&NotEqualTilde;");
    assert_eq!(
        evidence("<table>outside—aside<tr><td>inside&mdash;aside</td></tr></table>"),
        ["—", "&mdash;"]
    );
}

#[test]
fn suppression_lines_are_original_lines() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\r\n<p>skip—this</p>\r\n<p>keep&#8212;this</p>";
    let document = html::Document::parse(source).unwrap();
    let findings = lint_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        document.source_text(findings[0].span().clone()),
        Some("&#8212;")
    );
    assert_eq!(document.position(findings[0].span().start).unwrap().line, 3);
    assert_eq!(
        evidence("<p data-x='<!-- omnicaliber-disable -->'>yes—aside</p>"),
        ["—"]
    );
    assert_eq!(
        evidence("<pre><!-- omnicaliber-disable --></pre><p>yes—aside</p>"),
        ["—"]
    );
}

#[test]
fn html_locations_match_markdown_source_conventions() {
    let source = "<p>é\r\nA\rB\nC</p>";
    let html = html::Document::parse(source).unwrap();
    let markdown = Document::parse(source);
    for offset in 0..=source.len() + 1 {
        assert_eq!(
            html.position(offset),
            markdown.position(offset),
            "offset {offset}"
        );
    }
}

#[test]
fn frequency_uses_shared_counts_and_suppressions() {
    let source = "<p>one—two</p>\n<!-- omnicaliber-disable-next-line omnicaliber/em-dash-frequency -->\n<p>three—four</p>";
    let html = html::Document::parse(source).unwrap();
    let findings = lint_prose(&html, &[common::frequency(0.0).unwrap()]).unwrap();
    let result = findings[0].frequency.as_ref().unwrap();
    assert_eq!(result.words, 4);
    assert_eq!(result.count, 1);
    assert!((result.rate - 250.0).abs() < f64::EPSILON);
}

#[test]
fn unsupported_rule_fails_alone_beside_valid_html_findings() {
    let document = html::Document::parse("<p>A useful—aside.</p>").unwrap();
    let report = omnicaliber_core::execution::lint_html(
        &document,
        &[
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
        ],
    );
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 1);
    assert_eq!(artifact.findings()[0].rule_id, "omnicaliber/no-em-dash");
    assert_eq!(
        artifact
            .failures()
            .iter()
            .map(|failure| failure.subject.as_str())
            .collect::<Vec<_>>(),
        ["omnicaliber/unslop-decision-model"]
    );
    assert_eq!(artifact.completed(), ["omnicaliber/no-em-dash"]);
}
