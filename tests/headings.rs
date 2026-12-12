//! Cross-format policy, extraction boundaries, and non-text evidence.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;
use omnicaliber_core::execution::Services;
use rules_standard::evaluation::headings::evaluate;
use std::{fmt::Write, num::NonZeroU32};

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{
        evidence::Snapshot,
        headings::{Heading, HeadingArtifact, HeadingError, HeadingFacts, HeadingLocation},
        html,
    },
};

#[test]
fn equivalent_sequences_have_equivalent_findings() {
    for (levels, expected) in [
        (vec![], vec![]),
        (vec![3], vec![]),
        (vec![1, 2, 2, 3], vec![]),
        (vec![1, 3, 3, 4], vec![(1, 3)]),
        (vec![1, 4, 2, 4], vec![(1, 4), (2, 4)]),
        (vec![6, 1, 2, 1], vec![]),
    ] {
        let mut markdown = String::new();
        let mut html = String::new();
        for level in levels {
            writeln!(markdown, "{} Title\n", "#".repeat(level)).unwrap();
            writeln!(html, "<h{level}>Title</h{level}>").unwrap();
        }
        let md = Document::parse(&markdown);
        let html = html::Document::parse(&html).unwrap();
        for artifact in [&md as &dyn HeadingArtifact, &html] {
            let facts = artifact.heading_facts().unwrap();
            let actual: Vec<_> = evaluate(&facts)
                .iter()
                .map(|f| (f.previous.level.get(), f.current.level.get()))
                .collect();
            assert_eq!(actual, expected);
        }
        assert_eq!(
            common::lint(
                &md,
                &[common::rule(
                    "omnicaliber/heading-increment",
                    serde_json::json!({})
                )]
            )
            .unwrap()
            .len(),
            expected.len()
        );
        assert_eq!(
            common::lint_html(
                &html,
                &[common::rule(
                    "omnicaliber/heading-increment",
                    serde_json::json!({})
                )]
            )
            .unwrap()
            .len(),
            expected.len()
        );
    }
}

#[test]
fn markdown_extracts_atx_setext_and_container_headings_with_original_evidence() {
    let source = "---\ntitle: Metadata\n---\n\nTitle é\n=======\n\n```md\n###### code\n```\n\n    ##### indented\n\n<h5>raw HTML</h5>\n\n> ### Quoted\n\n- #### Listed\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let facts = document.heading_facts().unwrap();
    assert_eq!(
        facts
            .headings()
            .iter()
            .map(|h| h.level.get())
            .collect::<Vec<_>>(),
        [1, 3, 4]
    );
    assert_eq!(facts.snapshot(), &Snapshot::new(source.as_bytes()));
    let findings = common::lint(
        &document,
        &[common::rule(
            "omnicaliber/heading-increment",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert!(source[findings[0].span().clone()].contains("### Quoted"));
    assert!(source[related_span(&findings[0])].contains("Title é\n======="));
    assert!(findings[0].fix.is_none());
    let setext = Document::parse("Top\n===\n\nSub\n---\n\n#### Jump\n");
    assert_eq!(
        common::lint(
            &setext,
            &[common::rule(
                "omnicaliber/heading-increment",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn html_eligibility_is_static_and_sections_do_not_reset() {
    let source = "<h1>Top</h1><script>\"<h2>script</h2>\"</script><style>/* <h2>style</h2> */</style><noscript><h2>noscript</h2></noscript><template><h2>template</h2></template><div hidden><h2>hidden</h2></div><div role='heading' aria-level='2'>ARIA</div><section><h3>é &amp; jump</h3></section><h4 aria-hidden='true'>included</h4><h5 style='display:none'>included</h5>";
    let document = html::Document::parse(source).unwrap();
    let facts = document.heading_facts().unwrap();
    assert_eq!(
        facts
            .headings()
            .iter()
            .map(|h| h.level.get())
            .collect::<Vec<_>>(),
        [1, 3, 4, 5]
    );
    let findings = common::lint_html(
        &document,
        &[common::rule(
            "omnicaliber/heading-increment",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "<h3>é &amp; jump</h3>");
    assert_eq!(&source[related_span(&findings[0])], "<h1>Top</h1>");
}

struct Package;
impl HeadingArtifact for Package {
    fn heading_facts(&self) -> Result<HeadingFacts, HeadingError> {
        let headings = [
            ("main", 1),
            ("aside", 4),
            ("main", 3),
            ("aside", 5),
            ("reset", 6),
            ("main", 5),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (scope, level))| Heading {
            id: format!("paragraph-{index}"),
            scope: scope.into(),
            level: NonZeroU32::new(level).unwrap(),
            location: HeadingLocation::PackagePart {
                part: "word/document.xml".into(),
                selector: format!("/document/body/p[{}]", index + 1),
            },
        })
        .collect();
        HeadingFacts::new(Snapshot::new(b"PK\x00\xff"), headings)
    }
}

#[test]
fn custom_binary_adapter_resumes_scopes_and_resets_with_new_scope_ids() {
    let facts = Package.heading_facts().unwrap();
    let findings = evaluate(&facts);
    assert_eq!(
        findings
            .iter()
            .map(|f| f.current.id.as_str())
            .collect::<Vec<_>>(),
        ["paragraph-2", "paragraph-5"]
    );
    assert_eq!(findings[0].previous.id, "paragraph-0");
    assert_eq!(
        findings[0].current.location,
        HeadingLocation::PackagePart {
            part: "word/document.xml".into(),
            selector: "/document/body/p[3]".into()
        }
    );
    assert_eq!(facts.snapshot(), &Snapshot::new(b"PK\x00\xff"));
}

#[test]
fn unsupported_and_incomplete_extraction_are_errors() {
    struct Unsupported;
    impl HeadingArtifact for Unsupported {}
    struct Partial;
    impl HeadingArtifact for Partial {
        fn heading_facts(&self) -> Result<HeadingFacts, HeadingError> {
            Err(HeadingError::Incomplete("selected fragment omits headings"))
        }
    }
    assert_eq!(
        Unsupported.heading_facts().unwrap_err(),
        HeadingError::Unsupported
    );
    assert!(matches!(
        Partial.heading_facts(),
        Err(HeadingError::Incomplete(_))
    ));
    let facts = Package.heading_facts().unwrap();
    assert!(
        HeadingFacts::new(
            facts.snapshot().clone(),
            vec![facts.headings()[0].clone(); 2]
        )
        .is_err()
    );
    assert!(
        common::lint_prose(
            &Document::parse("# Top"),
            &[common::rule(
                "omnicaliber/heading-increment",
                serde_json::json!({})
            )]
        )
        .is_err()
    );
}

#[test]
fn suppressions_do_not_remove_heading_context() {
    let source = "# Top\n\n<!-- omnicaliber-disable-next-line omnicaliber/heading-increment -->\n### Suppressed\n\n##### Still invalid\n";
    let document = Document::parse(source);
    let findings = common::lint(
        &document,
        &[common::rule(
            "omnicaliber/heading-increment",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("3 to 5"));
}

#[tokio::test]
async fn async_markdown_runner_dispatches_shared_heading_policy() {
    let document = Document::parse("# Top\n\n### Jump\n");
    let outcome = omnicaliber_core::semantic::lint_async(
        &document,
        &[common::rule(
            "omnicaliber/heading-increment",
            serde_json::json!({}),
        )],
        Services::new(None),
        &omnicaliber_core::cancellation::Cancellation::default(),
    )
    .await;
    assert!(!outcome.planned());
    let report = outcome.into_artifacts().remove(0);
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.findings()[0].rule_id,
        "omnicaliber/heading-increment"
    );
}

fn related_span(
    finding: &omnicaliber_core::execution::run_results::Diagnostic,
) -> std::ops::Range<usize> {
    let omnicaliber_core::execution::RelatedLocation::SameArtifact(span) = &finding.related[0]
    else {
        panic!("expected same artifact")
    };
    span.clone()
}
