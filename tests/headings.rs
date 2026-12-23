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
            text: "Title".into(),
            top_level: true,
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

struct Partial;
impl HeadingArtifact for Partial {
    fn heading_facts(&self) -> Result<HeadingFacts, HeadingError> {
        Err(HeadingError::Incomplete("selected fragment omits headings"))
    }
}

#[test]
fn unsupported_and_incomplete_extraction_are_errors() {
    struct Unsupported;
    impl HeadingArtifact for Unsupported {}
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

#[test]
fn required_sections_use_top_level_decoded_names_at_the_requested_level() {
    let rule =
        rules_standard::required_sections(vec!["Behavior".into(), "Out  of scope".into()], 2)
            .unwrap();
    for source in [
        "",
        "---\ntitle: Widget\n---\n# Widget\n",
        "## behavior\n### Behavior\n\n> ## Behavior\n\n- ## Out of scope\n\n```md\n## Behavior\n```\n",
    ] {
        let document = Document::parse_with_front_matter(source).unwrap();
        let findings = common::lint(&document, std::slice::from_ref(&rule)).unwrap();
        assert_eq!(
            findings
                .iter()
                .map(|f| f.message.as_str())
                .collect::<Vec<_>>(),
            [
                "Missing required H2 section “Behavior”.",
                "Missing required H2 section “Out of scope”."
            ]
        );
    }
    for source in [
        "### Behavior\n## behavior\n## Behavior\n## Out of scope",
        "## Behavior\n## Examples\n## Out of scope",
        "Out &nbsp; of\n`scope`\n---\n\n## Examples\n## [**Behav**ior](url)\n## Behavior",
    ] {
        assert!(
            common::lint(&Document::parse(source), std::slice::from_ref(&rule))
                .unwrap()
                .is_empty()
        );
    }
    let html =
        html::Document::parse("<h2><em>Behav</em>ior</h2><h2>Out&nbsp; of scope</h2>").unwrap();
    assert!(common::lint_html(&html, &[rule]).unwrap().is_empty());
    let rule = rules_standard::required_sections(vec!["Behavior".into()], 3).unwrap();
    assert!(
        common::lint(&Document::parse("### Behavior"), &[rule])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn required_sections_point_only_to_a_unique_top_level_candidate() {
    let rule = rules_standard::required_sections(vec!["Decision".into()], 2).unwrap();
    for (heading, observed) in [
        ("### Decision", "H3 “Decision”"),
        ("## decision", "H2 “decision”"),
        ("### **DECISION**", "H3 “DECISION”"),
    ] {
        let source = format!("# Café\n\n> ## Decision\n\n- ## Decision\n\n{heading}");
        let findings =
            common::lint(&Document::parse(&source), std::slice::from_ref(&rule)).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(&source[findings[0].span().clone()], heading);
        assert_eq!(
            findings[0].message,
            format!("Expected H2 section “Decision”. Found {observed}.")
        );
    }
    for source in [
        "# Title\n\n> ## Decision\n\n- ## Decision",
        "# Title\n### Decision\n## decision",
        "# Title\n### Decision\n### Decision",
    ] {
        let findings = common::lint(&Document::parse(source), std::slice::from_ref(&rule)).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].span(), 0..0);
        assert_eq!(
            findings[0].message,
            "Missing required H2 section “Decision”."
        );
    }
}

#[test]
fn required_sections_respect_suppression_at_the_heading() {
    let rule =
        rules_standard::required_sections(vec!["Decision".into(), "Context".into()], 2).unwrap();
    let source = "# Title\n\n<!-- omnicaliber-disable-next-line omnicaliber/required-sections -->\n### Decision";
    let findings = common::lint(&Document::parse(source), &[rule]).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].message,
        "Missing required H2 section “Context”."
    );
}

#[test]
fn required_sections_preserve_incomplete_extraction() {
    use omnicaliber_core::{
        execution::rule_executor::Executor, finding_management::suppressions::Suppressions,
    };
    let rule = rules_standard::required_sections(vec!["Decision".into()], 2).unwrap();
    let Executor::Headings(check) = rule.executor() else {
        unreachable!()
    };
    let document = Document::parse("# Title");
    let result = check(&Partial, &document, &Suppressions::new(&document));
    assert!(result.findings.is_empty());
    assert_eq!(result.errors.len(), 1);
    assert!(
        result.errors[0]
            .message
            .contains("selected fragment omits headings")
    );
}

#[test]
fn section_codes_use_level_and_normalized_utf8_name() {
    let codes = |names: &[&str], level| {
        let rule = rules_standard::required_sections(
            names.iter().map(|name| (*name).to_owned()).collect(),
            level,
        )
        .unwrap();
        common::lint(&Document::parse(""), &[rule])
            .unwrap()
            .iter()
            .map(|finding| finding.finding_code.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(&[" É  A ", "A"], 2), ["h2-41", "h2-c3892041"]);
    assert_eq!(codes(&["É A"], 2), ["h2-c3892041"]);
    assert_eq!(codes(&["É A"], 3), ["h3-c3892041"]);
}

#[test]
fn required_sections_reject_invalid_policies() {
    for (names, level) in [
        (vec![], 2),
        (vec![" "], 2),
        (vec!["A", " A "], 2),
        (vec!["A"], 0),
        (vec!["A"], 7),
    ] {
        assert!(
            rules_standard::required_sections(names.into_iter().map(String::from).collect(), level)
                .is_err()
        );
    }
}

#[test]
fn project_selects_separate_requirements_for_specs_adrs_and_audits() {
    use omnicaliber_core::config::Config;
    use std::path::Path;
    let config: Config =
        serde_json::from_str(include_str!("../examples/required-sections.json")).unwrap();
    let scoped = config
        .compile(common::opt_in_registry(), Path::new("/project"))
        .unwrap();
    let document =
        Document::parse_with_front_matter("---\ntitle: Example\n---\n# Example").unwrap();
    for (path, expected) in [
        (
            "specs/a.md",
            vec!["H2 section “Behavior”", "H2 section “Out of scope”"],
        ),
        (
            "docs/adrs/b.md",
            vec![
                "H2 section “Context”",
                "H2 section “Decision”",
                "H2 section “Consequences”",
            ],
        ),
        ("audits/annual/c.md", vec!["H3 section “Findings”"]),
        ("other.md", vec![]),
    ] {
        let path = Path::new("/project").join(path);
        let rules = scoped.select(Some(&path), &[]).unwrap().builtin;
        let findings = common::lint(&document, &rules).unwrap();
        assert_eq!(findings.len(), expected.len());
        for name in expected {
            assert!(
                findings
                    .iter()
                    .any(|finding| finding.message.contains(name)),
                "{name}: {findings:?}"
            );
        }
    }
}

#[test]
fn required_bodies_ignore_comments_and_heading_titles() {
    let rule = common::rule(
        "omnicaliber/required-sections",
        serde_json::json!({"level":2,"names":["A","B","C"],"require_body":true}),
    );
    let source = "## A\n## B\n  \n<!-- template -->\n## C\n### Child\n# Stop\nText\n## A\n### Child\nBody\n## B\nText\n## C\nTODO\n";
    let findings = common::lint(&Document::parse(source), std::slice::from_ref(&rule)).unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|f| source[f.span()].trim())
            .collect::<Vec<_>>(),
        ["## A", "## B", "## C"]
    );
    let mdx = Document::parse_mdx("## A\n{/* template */}\n## B\nText\n## C\n  ").unwrap();
    assert_eq!(
        common::lint(&mdx, std::slice::from_ref(&rule))
            .unwrap()
            .len(),
        2
    );
    assert!(common::lint_html(&html::Document::parse("<h2>A</h2>").unwrap(), &[rule]).is_err());
}

#[test]
fn required_bodies_distinguish_mdx_comments_from_expressions() {
    let rule = common::rule(
        "omnicaliber/required-sections",
        serde_json::json!({"level":2,"names":["A","B","C"],"require_body":true}),
    );
    let source =
        "## A\n{// template\n}\n## B\n{/* note */ // template\n}\n## C\n{// note\nvalue}\n";
    let mdx = Document::parse_mdx(source).unwrap();
    let findings = common::lint(&mdx, &[rule]).unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|f| source[f.span()].trim())
            .collect::<Vec<_>>(),
        ["## A", "## B"]
    );
}

#[test]
fn required_bodies_ignore_empty_mdx_list_items() {
    let rule = common::rule(
        "omnicaliber/required-sections",
        serde_json::json!({"level":2,"names":["A","B","C"],"require_body":true}),
    );
    let source = "## A\n\n1.\n\n## B\n\n- {/* instructions */}\n\n## C\n\n- Content\n";
    let mdx = Document::parse_mdx(source).unwrap();
    let findings = common::lint(&mdx, &[rule]).unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|f| source[f.span()].trim())
            .collect::<Vec<_>>(),
        ["## A", "## B"]
    );
}
