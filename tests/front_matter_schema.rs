//! JSON Schema findings point into the original YAML, not serialized JSON.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;
use common::{Primary, lint};

use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    artifacts::markdown::Document, cancellation::Cancellation, config::Config, rules::Rule,
};
use rules_standard::evaluation::front_matter::JsonSchema;
use serde_json::json;

fn rule(schema: &serde_json::Value) -> Rule {
    common::rule(
        "omnicaliber/front-matter-schema",
        serde_json::json!({"schema": (JsonSchema::new(schema).unwrap()).source()}),
    )
}

#[test]
fn additional_properties_highlight_keys_regardless_of_value_type() {
    let rules = [rule(
        &json!({"properties": {"name": {}}, "additionalProperties": false}),
    )];
    for (entry, key) in [
        ("scope: true", "scope"),
        ("settings:\n  nested: yes", "settings"),
    ] {
        let source = format!("---\nname: example\n{entry}\n---\n");
        let document = Document::parse_with_front_matter(&source).unwrap();
        let findings = lint(&document, &rules).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(document.source_text(findings[0].span()), Some(key));
    }
}

#[test]
fn additional_properties_resolve_the_exact_mapping_and_preserve_key_spelling() {
    let source = "---\nextra: allowed\n'a/b~c':\n  - 'extra': true\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let findings = lint(
        &document,
        &[rule(&json!({
            "properties": {"a/b~c": {"items": {"additionalProperties": false}}}
        }))],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("/a~1b~0c/0:"));
    assert_eq!(document.source_text(findings[0].span()), Some("'extra'"));
}

#[test]
fn grouped_additional_properties_keep_the_object_anchor() {
    let source = "---\nname: example\nscope: true\nInstall: local\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let findings = lint(
        &document,
        &[rule(&json!({
            "properties": {"name": {}}, "additionalProperties": false
        }))],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("scope"));
    assert!(findings[0].message.contains("Install"));
    assert_eq!(findings[0].span(), 4..4);
}

#[test]
fn length_limits_count_decoded_unicode_and_only_selected_fields() {
    let source =
        "---\nTitle: \"é😀\"\nSummary: \"\\u00e9😀x\"\nIgnored: A much longer string\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let findings = lint(
        &document,
        &[rule(&json!({
            "type": "object",
            "properties": {
                "Title": {"type": "string", "maxLength": 2},
                "Summary": {"type": "string", "maxLength": 2}
            }
        }))],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.starts_with("/Summary:"));
    assert_eq!(
        document.source_text(findings[0].span().clone()),
        Some("\"\\u00e9😀x\"")
    );
    assert_eq!(document.position(findings[0].span().start).unwrap().line, 3);
}

#[test]
fn nested_arrays_and_escaped_property_names_map_to_original_values() {
    let source = "---\nSocial:\n  CardHeadlines:\n    - short\n    - too long\n'a/b~c':\n  '~1': too long\n'': too long\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let findings = lint(
        &document,
        &[rule(&json!({
            "properties": {
                "Social": {"properties": {"CardHeadlines": {"items": {"maxLength": 5}}}},
                "a/b~c": {"properties": {"~1": {"maxLength": 5}}},
                "": {"maxLength": 5}
            }
        }))],
    )
    .unwrap();
    assert_eq!(findings.len(), 3);
    for finding in &findings {
        assert_eq!(
            document.source_text(finding.span().clone()),
            Some("too long")
        );
    }
    assert!(findings[0].message.starts_with("/Social/CardHeadlines/1:"));
    assert!(findings[1].message.starts_with("/a~1b~0c/~01:"));
    assert!(findings[0].span().start < findings[1].span().start);
    assert!(findings[1].span().start < findings[2].span().start);
}

#[test]
fn folded_values_use_decoded_length_and_full_value_source_envelopes() {
    let source = "---\r\nSummary: >-\r\n  Hello\r\n  world\r\n---\r\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let schema = |limit| rule(&json!({"properties": {"Summary": {"maxLength": limit}}}));
    assert!(lint(&document, &[schema(11)]).unwrap().is_empty());
    let findings = lint(&document, &[schema(10)]).unwrap();
    let original = document.source_text(findings[0].span().clone()).unwrap();
    assert!(original.contains("Hello\r\n  world"));
}

#[test]
fn missing_fields_anchor_at_their_parent_and_absent_metadata_is_an_empty_object() {
    let schema = rule(&json!({
        "required": ["Title"],
        "properties": {"Social": {"required": ["Summary"]}}
    }));
    for source in ["Body only", "", "---\n---\nBody"] {
        let document = Document::parse_with_front_matter(source).unwrap();
        let findings = lint(&document, std::slice::from_ref(&schema)).unwrap();
        assert_eq!(findings.len(), 1);
        assert!(document.source_text(findings[0].span().clone()).is_some());
        assert!(findings[0].message.contains("Title"));
    }
    let source = "---\nTitle: Present\nSocial:\n  Image: card.png\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let findings = lint(&document, &[schema]).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].span(),
        document.front_matter().unwrap().get("Social").unwrap().span
    );
    assert!(findings[0].message.starts_with("/Social:"));
}

#[test]
fn plain_snapshots_still_validate_metadata_and_reject_non_json_numbers() {
    let schema = rule(&json!({"properties": {"Title": {"type": "string"}}}));
    let findings = lint(&Document::parse("---\nTitle: 42\n---\n"), &[schema]).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span(), 11..13);
    for source in ["---\nTitle: .nan\n---\n", "---\nTitle: [broken\n---\n"] {
        assert!(lint(&Document::parse(source), &[rule(&json!(true))]).is_err());
    }
}

#[test]
fn config_validates_schemas_and_rule_specific_options_even_when_disabled() {
    let config: Config = serde_json::from_value(json!({"rules": {
        "omnicaliber/front-matter-schema": { "options": { "schema": {"properties": {"Title": {"maxLength": 60}}} } }
    }}))
    .unwrap();
    assert_eq!(
        config.select(common::registry(), &[]).unwrap()[0].id(),
        "omnicaliber/front-matter-schema"
    );
    for rules in [
        json!({"omnicaliber/front-matter-schema": {}}),
        json!({"omnicaliber/front-matter-schema": { "enabled": false, "options": { "schema": {"maxLength": -1} } }}),
        json!({"omnicaliber/front-matter-schema": { "options": { "schema": {}, "max_per_1000_words": 1 } }}),
        json!({"omnicaliber/no-em-dash": { "options": { "schema": {} } }}),
        json!({"omnicaliber/em-dash-frequency": { "options": { "schema": {}, "max_per_1000_words": 1 } }}),
    ] {
        let config: Config = serde_json::from_value(json!({"rules": rules})).unwrap();
        assert!(config.select(common::registry(), &[]).is_err());
    }
}

#[test]
fn internal_refs_work_and_external_refs_fail_without_io() {
    let schema = rule(&json!({
        "$defs": {"short": {"maxLength": 2}},
        "properties": {"Title": {"$ref": "#/$defs/short"}}
    }));
    assert_eq!(
        lint(&Document::parse("---\nTitle: long\n---\n"), &[schema])
            .unwrap()
            .len(),
        1
    );
    for reference in [
        "https://example.com/schema.json",
        "file:///missing-schema.json",
    ] {
        assert!(JsonSchema::new(&json!({"$ref": reference})).is_err());
    }
}

#[tokio::test]
async fn async_runner_keeps_prose_findings_when_schema_conversion_fails() {
    let document =
        Document::parse_with_front_matter("---\nValue: .nan\n---\nBody—text.\n").unwrap();
    let report = omnicaliber_core::semantic::lint_async(
        &document,
        &[
            rule(&json!(true)),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    let report = evaluated_report(report);
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/no-em-dash");
}

#[test]
fn alias_findings_point_to_the_alias_and_duplicate_rules_run_once() {
    let document =
        Document::parse_with_front_matter("---\nBase: &title Long title\nTitle: *title\n---\n")
            .unwrap();
    let schema = rule(&json!({"properties": {"Title": {"maxLength": 2}}}));
    let findings = lint(&document, &[schema.clone(), schema]).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        document.source_text(findings[0].span().clone()),
        Some("*title")
    );
}

#[tokio::test]
async fn yaml_text_cannot_suppress_schema_findings_in_plain_snapshots() {
    let document = Document::parse(
        "---\nNote: '<!-- omnicaliber-disable omnicaliber/front-matter-schema -->'\nTitle: long\n---\n",
    );
    let schema = rule(&json!({"properties": {"Title": {"maxLength": 2}}}));
    let rules = [
        schema,
        common::rule("omnicaliber/unused-suppression", json!({})),
    ];
    let report = omnicaliber_core::semantic::lint_async(
        &document,
        &rules,
        Services::new(None),
        &Cancellation::default(),
    )
    .await;
    for findings in [lint(&document, &rules), common::findings(report)] {
        let findings = findings.unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].rule_id, "omnicaliber/front-matter-schema");
    }
}

#[test]
fn a_markdown_directive_can_suppress_a_missing_front_matter_finding() {
    let document =
        Document::parse("<!-- omnicaliber-disable-line omnicaliber/front-matter-schema -->\n");
    let schema = rule(&json!({"required": ["Title"]}));
    assert!(lint(&document, &[schema]).unwrap().is_empty());
}

fn evaluated_report(
    outcome: omnicaliber_core::execution::run_results::RunReport,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    assert!(!outcome.planned(), "expected evaluated results");
    outcome.into_artifacts().remove(0)
}

#[test]
fn comments_cut_off_plain_values_in_markdown_and_mdx() {
    let source = concat!(
        "---\r\n",
        "description: Examples - \"fix conflicts on #42\". NOT for new PRs.\r\n",
        "nested: &base\r\n",
        "  items:\r\n",
        "    - café  #482.\r\n",
        "    - status: accepted\t# see notes\r\n",
        "copy: *base\r\n",
        "count: 2 # units\r\n",
        "---\r\nBody #ignored\r\n",
    );
    let rules = [rules_standard::front_matter_truncated_value().unwrap()];
    for document in [
        Document::parse(source),
        Document::parse_with_front_matter(source).unwrap(),
        Document::parse_mdx(source).unwrap(),
    ] {
        let findings = lint(&document, &rules).unwrap();
        let comments = ["#42\". NOT for new PRs.", "#482.", "# see notes", "# units"];
        assert_eq!(findings.len(), comments.len(), "{findings:?}");
        for (finding, comment) in findings.iter().zip(comments) {
            let start = source.find(comment).unwrap();
            assert_eq!(finding.span().clone(), start..start + 1);
            assert!(finding.message.contains(&format!("{comment:?}")));
            assert!(finding.message.contains("Quote"));
            assert!(finding.message.contains("own line"));
            assert!(finding.fix.is_none());
        }
    }
}

#[test]
fn comments_after_other_yaml_forms_are_unambiguous() {
    let source = r#"---
single: 'Fix #42' # note
double: "issue" # note
empty: # note
literal: | # note
  Fix #42
folded: >
  Fix #42
joined: issue#42
# own line
list: [one, two] # note
anchor: &a 'quoted' # note
alias: *a # note
---
"#;
    let rules = [rules_standard::front_matter_truncated_value().unwrap()];
    assert!(lint(&Document::parse(source), &rules).unwrap().is_empty());
    assert!(lint(&Document::parse("---\nbroken: [\n---\n"), &rules).is_err());
}
