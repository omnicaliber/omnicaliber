//! SEO checks preserve metadata structure, decoded values, and source evidence.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;

use omnicaliber_core::{
    artifacts::{
        html::Document,
        text::{ProseArtifact, TextSource},
    },
    config::Config,
    execution::run_results::Diagnostic,
};
use rules_standard::evaluation::html::HtmlRule;
use rules_standard::evaluation::text::{CharacterLimit, Whitespace};

fn check(source: &str, selected: &[HtmlRule]) -> Vec<Diagnostic> {
    let document = Document::parse(source).unwrap();
    common::lint_html(
        &document,
        &selected
            .iter()
            .copied()
            .map(common::html)
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

fn title_limit(maximum: usize) -> HtmlRule {
    HtmlRule::TitleLength(CharacterLimit::new(maximum, Whitespace::CollapseHtml))
}

#[test]
fn title_counts_decoded_unicode_with_explicit_normalization() {
    let rules = [HtmlRule::TitleRequired, title_limit(60)];
    for title in ["a".repeat(60), "😀".repeat(60)] {
        assert!(check(&format!("<title>{title}</title>"), &rules).is_empty());
        assert_eq!(check(&format!("<title>{title}x</title>"), &rules).len(), 1);
    }
    let source = "<title>  A &amp;\r\n B  </title>";
    assert!(check(source, &[title_limit(5)]).is_empty());
    let findings = check(source, &[title_limit(4)]);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "  A &amp;\r\n B  ");
    assert!(findings[0].message.contains("5 characters"));
    assert_eq!(
        CharacterLimit::new(10, Whitespace::Preserve).measure(" A\n B "),
        6
    );
    assert_eq!(
        CharacterLimit::new(10, Whitespace::CollapseHtml).measure("a\u{000b}b"),
        3
    );
}

#[test]
fn missing_empty_and_multiple_metadata_remain_distinct() {
    let required = [HtmlRule::TitleRequired, title_limit(1)];
    for source in [
        "",
        "<p>hello</p>",
        "<title> </title>",
        "<title>&nbsp;</title>",
    ] {
        let findings = check(source, &required);
        assert_eq!(findings.len(), 1, "{source}");
        assert_eq!(findings[0].rule_id, "omnicaliber/html-title-required");
    }
    assert_eq!(check("<p>hello</p>", &required)[0].span(), 0..0);
    let source = "<head><title>A</title><title>B</title></head>";
    let findings = check(source, &[HtmlRule::TitleRequired, HtmlRule::TitleSingle]);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "<title>B</title>");
    let source = "<head></head><body></body>";
    assert_eq!(check(source, &required)[0].span(), 0..0);
}

#[test]
fn namespaces_and_inert_content_do_not_supply_page_metadata() {
    for source in [
        "<svg><title>SVG title</title></svg>",
        "<!-- <title>Comment</title> -->",
        "<template><title>Template</title><img></template>",
        "<script>const x = '<title>Script</title>'</script>",
        "<body><title>Misplaced</title></body>",
    ] {
        assert_eq!(
            check(source, &[HtmlRule::TitleRequired]).len(),
            1,
            "{source}"
        );
    }
}

#[test]
fn description_attributes_are_decoded_and_case_insensitive() {
    let rules = [
        HtmlRule::DescriptionRequired,
        HtmlRule::DescriptionSingle,
        HtmlRule::DescriptionLength(CharacterLimit::new(5, Whitespace::CollapseHtml)),
    ];
    assert!(check("<META NAME='DESCRIPTION' CONTENT='A &amp; B'>", &rules).is_empty());
    for content in ["", "content", "content=''", "content='&nbsp;'"] {
        assert_eq!(
            check(&format!("<meta name=description {content}>"), &rules).len(),
            1
        );
    }
    let source = "<meta name=description content='A &amp; BC'>";
    let findings = check(source, &rules);
    assert_eq!(&source[findings[0].span().clone()], "content='A &amp; BC'");
    assert_eq!(
        check(
            "<meta name=description content=x><meta name=description content=x>",
            &rules
        )
        .len(),
        1
    );
}

#[test]
fn image_alt_presence_allows_decorative_images_and_excludes_hidden_templates() {
    let source =
        "<img alt=''><img alt=Logo><div hidden><img></div><template><img></template><img src=x>";
    let findings = check(source, &[HtmlRule::ImageAlt]);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "<img src=x>");
}

#[test]
fn structural_suppressions_include_head_without_changing_prose_scope() {
    let source = "<head>\n<!-- omnicaliber-disable-next-line omnicaliber/html-title-length -->\n<title>Long</title>\n</head><body><p>body—text</p></body>";
    let document = Document::parse(source).unwrap();
    let findings = common::lint_html(
        &document,
        &[
            common::html(title_limit(1)),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule_id, "omnicaliber/no-em-dash");
    assert!(document.comments().is_empty());
    assert_eq!(document.structure().comments().len(), 1);
    assert!(document.prose().text().contains("body—text"));
    assert!(!document.prose().text().contains("Long"));
    assert_eq!(
        check(
            "<head><script>'<!-- omnicaliber-disable -->'</script><title>Long</title></head>",
            &[title_limit(1)]
        )
        .len(),
        1
    );
}

#[test]
fn findings_deduplicate_and_relocate_with_source() {
    let source = "<title>😀&amp;long</title>";
    let rules = [title_limit(1), title_limit(1)];
    let first = check(source, &rules);
    let changed = format!("\r\n{source}");
    let second = check(&changed, &rules);
    assert_eq!(first.len(), 1);
    assert_eq!(second[0].span().start, first[0].span().start + 2);
    let document = Document::parse(&changed).unwrap();
    assert_eq!(document.position(second[0].span().start).unwrap().line, 2);
    assert!(common::lint_prose(&document, &[common::html(title_limit(1))]).is_err());
    assert!(
        common::lint(
            &omnicaliber_core::artifacts::markdown::Document::parse("text"),
            &[common::html(title_limit(1))]
        )
        .is_err()
    );
}

#[test]
fn configuration_rejects_invalid_options_and_inherits_length_overrides() {
    for settings in [
        r#"{"rules":{"omnicaliber/html-title-length":{}}}"#,
        r#"{"rules":{"omnicaliber/html-title-length":{"enabled":false,"options":{}}}}"#,
        r#"{"rules":{"omnicaliber/html-title-required":{ "options": { "max_chars":60 } }}}"#,
        r#"{"rules":{"omnicaliber/html-title-length":{ "options": { "max_chars":60, "schema":{} } }}}"#,
        r#"{"rules":{"omnicaliber/html-title-length":{ "options": { "max_chars":60, "max_per_1000_words":1 } }}}"#,
    ] {
        assert!(
            serde_json::from_str::<Config>(settings)
                .unwrap()
                .select(common::registry(), &[])
                .is_err()
        );
    }
    for maximum in ["-1", "1.5", "\"60\""] {
        assert!(
            serde_json::from_str::<Config>(&format!(
                r#"{{"rules":{{"omnicaliber/html-title-length":{{"max_chars":{maximum}}}}}}}"#
            ))
            .is_err()
        );
    }
    let root = std::env::current_dir().unwrap();
    let config: Config = serde_json::from_str(r#"{"rules":{"omnicaliber/html-title-length":{ "options": { "max_chars":60 } }},"overrides":[{"files":["short/*.html"],"rules":{"omnicaliber/html-title-length":{ "options": { "max_chars":3 } }}}]}"#).unwrap();
    let config = config.compile(common::opt_in_registry(), &root).unwrap();
    let document = Document::parse("<title>Long</title>").unwrap();
    assert!(
        common::lint_html(
            &document,
            &config
                .select(Some(&root.join("index.html")), &[])
                .unwrap()
                .builtin
        )
        .unwrap()
        .is_empty()
    );
    assert_eq!(
        common::lint_html(
            &document,
            &config
                .select(Some(&root.join("short/index.html")), &[])
                .unwrap()
                .builtin
        )
        .unwrap()
        .len(),
        1
    );
}
