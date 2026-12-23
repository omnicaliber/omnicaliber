//! Path overrides operate on rule options without changing input discovery.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use common::lint;
use omnicaliber_core::{artifacts::markdown::Document, config::Config};
use std::path::Path;

fn findings(config: &str, path: Option<&str>) -> Vec<String> {
    let config: Config = serde_json::from_str(&common::only_text(config)).unwrap();
    let scoped = config
        .compile(common::registry(), Path::new("/project"))
        .unwrap();
    let rules = scoped.select(path.map(Path::new), &[]).unwrap().builtin;
    lint(&Document::parse("one—two"), &rules)
        .unwrap()
        .into_iter()
        .map(|finding| finding.rule_id.to_string())
        .collect()
}

const CONFIG: &str = r"{
    rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/em-dash-frequency': { options: { max_per_1000_words: 0 } }},
    overrides: [
        {files: ['docs/**/*.md'], rules: {'omnicaliber/no-em-dash': {enabled: false},
            'omnicaliber/em-dash-frequency': { options: { max_per_1000_words: 1000 } }}},
        {files: ['docs/strict/*.md'], exclude: ['**/quoted.md'],
            rules: {'omnicaliber/no-em-dash': {enabled: true}}},
    ],
}";

#[test]
fn matching_order_exclusions_and_lexical_paths() {
    assert_eq!(findings(CONFIG, Some("/project/docs/a.md")), [""; 0]);
    assert_eq!(findings(CONFIG, Some("/project/docs/deep/a.md")), [""; 0]);
    assert_eq!(
        findings(CONFIG, Some("/project/docs/strict/quoted.md")),
        [""; 0]
    );
    assert_eq!(
        findings(CONFIG, Some("/project/docs/strict/a.md")),
        ["omnicaliber/no-em-dash"]
    );
    assert_eq!(
        findings(CONFIG, Some("/project/other/../docs/./a.md")),
        [""; 0]
    );
    assert_eq!(findings(CONFIG, Some("/outside/docs/a.md")).len(), 2);
    assert_eq!(findings(CONFIG, None).len(), 2);
}

#[test]
fn override_exclusions_match_directories_like_discovery() {
    for exclude in ["docs/old", "docs/old/", "docs/old/**"] {
        let source = format!(
            "{{rules: {{}}, overrides: [{{files: ['docs/**/*.md'], exclude: ['{exclude}'],
              rules: {{'omnicaliber/no-em-dash': {{enabled: true}}}}}}]}}"
        );
        assert_eq!(findings(&source, Some("/project/docs/a.md")).len(), 1);
        assert!(
            findings(&source, Some("/project/docs/old/deep/a.md")).is_empty(),
            "{exclude}"
        );
    }
}

#[test]
fn omitted_fields_inherit_and_new_rules_can_be_added() {
    let source = r"{rules: {'omnicaliber/em-dash-frequency': { enabled: false, options: { max_per_1000_words: 0 } }},
      overrides: [{files: ['*.md'], rules: {'omnicaliber/em-dash-frequency': {enabled: true}, 'omnicaliber/no-em-dash': {enabled: true}}}] }";
    assert_eq!(findings(source, Some("/project/a.md")).len(), 2);
    assert_eq!(findings(source, Some("/project/nested/a.md")), [""; 0]);
}

#[test]
fn all_overrides_are_validated_even_when_unmatched() {
    for entry in [
        r"{files: [], rules: {}}",
        r"{files: ['['], rules: {}}",
        r"{files: ['../*.md'], rules: {}}",
        r"{files: ['*.md'], exclude: ['!a.md'], rules: {}}",
        r"{files: ['/docs/*.md'], rules: {}}",
        r"{files: ['docs/*.md'], rules: {typo: {}}}",
        r"{files: ['docs/*.md'], rules: {'omnicaliber/em-dash-frequency': {enabled: false}}}",
        r"{files: ['docs/*.md'], rules: {'omnicaliber/em-dash-frequency': { options: { max_per_1000_words: -1 } }}}",
        r"{files: ['docs/*.md'], rules: {'omnicaliber/no-em-dash': { options: { schema: {} } }}}",
        r"{files: ['docs/*.md'], rules: {'omnicaliber/front-matter-schema': { options: { schema: {type: 'bogus'} } }}}",
    ] {
        let config: Config =
            json5::from_str(&format!("{{rules: {{}}, overrides: [{entry}]}}")).unwrap();
        assert!(
            config
                .compile(common::registry(), Path::new("/project"))
                .is_err(),
            "{entry}"
        );
    }
    for extra in ["typo: true", "decisions: {}"] {
        assert!(
            json5::from_str::<Config>(&format!(
                "{{rules: {{}}, overrides: [{{files: ['*.md'], rules: {{}}, {extra}}}]}}"
            ))
            .is_err()
        );
    }
}

#[test]
fn selection_is_checked_against_each_effective_rule_set() {
    let config: Config = json5::from_str(CONFIG).unwrap();
    let scoped = config
        .compile(common::registry(), Path::new("/project"))
        .unwrap();
    assert!(
        scoped
            .select(
                Some(Path::new("/project/docs/a.md")),
                &["omnicaliber/no-em-dash".into()]
            )
            .is_err()
    );
    assert_eq!(
        scoped
            .select(
                Some(Path::new("/project/a.md")),
                &[
                    "omnicaliber/no-em-dash".into(),
                    "omnicaliber/no-em-dash".into()
                ]
            )
            .unwrap()
            .builtin
            .len(),
        1
    );
    assert!(scoped.select(Some(Path::new("relative.md")), &[]).is_err());
}

#[test]
fn schema_overrides_replace_the_schema_without_affecting_other_inputs() {
    let config: Config = json5::from_str(
        r"{
      rules: {'omnicaliber/front-matter-schema': { options: { schema: {required: ['Title']} } }},
      overrides: [{files: ['docs/**'], rules: {
        'omnicaliber/front-matter-schema': { options: { schema: {required: ['Summary']} } },
      }}],
    }",
    )
    .unwrap();
    let scoped = config
        .compile(common::opt_in_registry(), Path::new("/project"))
        .unwrap();
    let document = Document::parse_with_front_matter("---\nSummary: text\n---\nbody").unwrap();
    for path in [
        "/project/docs/a.md",
        "/project/other.md",
        "/project/docs/b.md",
    ] {
        let rules = scoped.select(Some(Path::new(path)), &[]).unwrap().builtin;
        let findings = lint(&document, &rules).unwrap();
        assert_eq!(findings.len(), usize::from(path == "/project/other.md"));
    }
}

#[test]
fn language_policy_validation_and_override_replacement() {
    use omnicaliber_core::config::Config;
    use serde_json::json;
    let policy = json!({"glossary":"Rule means definition.","threshold":0.9});
    for settings in [
        json!({}),
        json!({"enabled":false}),
        json!({"language":{"glossary":" ","threshold":0.9}}),
        json!({"language":{"glossary":"Terms","threshold":0}}),
        json!({"language":{"glossary":"Terms","threshold":1.1}}),
        json!({"language":policy,"max_chars":3}),
        json!({"language":policy,"max_per_1000_words":1}),
        json!({"language":policy,"schema":true}),
    ] {
        let config: Config = serde_json::from_value(
            json!({"rules":{"omnicaliber/ubiquitous-language-decision-model":{"options":settings}}}),
        )
        .unwrap();
        assert!(config.select(common::registry(), &[]).is_err());
    }
    let invalid: Config = serde_json::from_value(
        json!({"rules":{"omnicaliber/no-em-dash":{ "options": { "language":policy } }}}),
    )
    .unwrap();
    assert!(invalid.select(common::registry(), &[]).is_err());
    let config: Config = serde_json::from_value(json!({
        "rules":{"omnicaliber/ubiquitous-language-decision-model":{ "options": { "language":policy } }},
        "overrides":[{"files":["docs/**"],"rules":{"omnicaliber/ubiquitous-language-decision-model":{ "options": { "language":{"glossary":"Check means execution.","threshold":0.8} } }}}]
    })).unwrap();
    let root = std::env::current_dir().unwrap();
    let compiled = config.compile(common::opt_in_registry(), &root).unwrap();
    let selected = compiled
        .select(Some(&root.join("docs/test.md")), &[])
        .unwrap();
    let policy: rules_standard::evaluation::language::LanguagePolicy =
        serde_json::from_value(selected.builtin[0].options()["language"].clone()).unwrap();
    assert_eq!(policy.glossary, "Check means execution.");
    assert!((policy.threshold - 0.8).abs() < f64::EPSILON);
    let selected = compiled.select(None, &[]).unwrap();
    let policy: rules_standard::evaluation::language::LanguagePolicy =
        serde_json::from_value(selected.builtin[0].options()["language"].clone()).unwrap();
    assert_eq!(policy.glossary, "Rule means definition.");
}

#[test]
fn toggle_selection_preserves_identity_and_rejects_frequency_options() {
    for id in [
        "omnicaliber/heading-increment",
        "omnicaliber/no-em-dash",
        "omnicaliber/unslop-decision-model",
        "omnicaliber/svg-viewbox",
        "omnicaliber/svg-aspect-ratio",
        "omnicaliber/svg-unique-ids",
        "omnicaliber/svg-visual-decision-model",
        "omnicaliber/repeated-sentence",
        "omnicaliber/prose-placeholder",
        "omnicaliber/unused-suppression",
        "omnicaliber/image-visual-decision-model",
        "omnicaliber/image-alt-decision-model",
    ] {
        let config: Config =
            serde_json::from_value(serde_json::json!({"rules": {id: {}}})).unwrap();
        let selected = config.select(common::registry(), &[]).unwrap();
        assert_eq!(selected.len(), 1, "{id}");
        assert_eq!(selected[0].id(), id);

        for enabled in [true, false] {
            let config: Config = serde_json::from_value(serde_json::json!({
                "rules": {id: {"options": {"max_per_1000_words": 1}, "enabled": enabled}}
            }))
            .unwrap();
            let error = config.select(common::registry(), &[]).unwrap_err();
            assert!(error.contains(id), "{error}");
            assert!(error.contains("max_per_1000_words"), "{error}");
        }
    }
}

#[test]
fn repeated_keys_fail_in_json_and_json5() {
    for config in [
        r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/no-em-dash":{"enabled":false}}}"#,
        r#"{"rules":{},"overrides":[{"files":["a"],"rules":{"a/b":{},"a/b":{}}}]}"#,
        r#"{"rules":{},"sources":{"a":"one","a":"two"}}"#,
    ] {
        let json = serde_json::from_str::<Config>(config).unwrap_err();
        assert!(json.to_string().contains("duplicate key"), "{json}");
        let json5 = json5::from_str::<Config>(config).unwrap_err();
        assert!(json5.to_string().contains("duplicate key"), "{json5}");
    }
}

#[test]
fn hosts_without_manifests_reject_only_enabled_worker_rules() {
    let config = |enabled| -> Config {
        serde_json::from_value(serde_json::json!({
            "rules": {"omnicaliber/no-em-dash": {}, "phrases/avoid": {"enabled": enabled}}
        }))
        .unwrap()
    };
    let error = config(true).select(common::registry(), &[]).unwrap_err();
    assert!(error.starts_with("phrases/avoid: "), "{error}");
    assert_eq!(
        config(false).select(common::registry(), &[]).unwrap().len(),
        1
    );
}

#[test]
fn unmatched_overrides_name_each_pattern_without_a_selected_file() {
    use omnicaliber_core::config::{UnmatchedOverride, UnmatchedPattern};
    let config: Config = json5::from_str(
        r"{rules: {}, overrides: [
            {files: ['docs/**'], rules: {}},
            {files: ['docs/**', 'old-docs/**'], rules: {}},
            {files: ['docs/old/*', 'docs/a.md'], exclude: ['docs/old'], rules: {}},
            {files: ['nope/**'], rules: {}},
        ]}",
    )
    .unwrap();
    let scoped = config
        .compile(common::registry(), Path::new("/project"))
        .unwrap();
    let pattern = |pattern: &str, excluded| UnmatchedPattern {
        pattern: pattern.into(),
        excluded,
    };
    // A file outside the project can't match, whatever its name.
    let files = [
        "/project/docs/a.md",
        "/project/docs/old/b.md",
        "/outside/nope/a.md",
    ];
    assert_eq!(
        scoped.unmatched_overrides(files.map(Path::new), []),
        [
            UnmatchedOverride {
                index: 1,
                applies: true,
                patterns: vec![pattern("old-docs/**", false)],
            },
            UnmatchedOverride {
                index: 2,
                applies: true,
                patterns: vec![pattern("docs/old/*", true)],
            },
            UnmatchedOverride {
                index: 3,
                applies: false,
                patterns: vec![pattern("nope/**", false)],
            },
        ]
    );
}

#[test]
fn a_configuration_adds_to_the_default_rules() {
    use omnicaliber_core::rule_definition::Registry;
    let selected = |registry: &Registry, rules: &str, path: &str| -> Vec<(String, bool)> {
        let config: Config = json5::from_str(rules).unwrap();
        let scoped = config.compile(registry, Path::new("/project")).unwrap();
        let rules = scoped.select(Some(Path::new(path)), &[]).unwrap().builtin;
        rules
            .iter()
            .map(|rule| (rule.id().to_owned(), rule.unrequested()))
            .collect()
    };
    let rule = |id: &str, unrequested| (format!("omnicaliber/{id}"), unrequested);
    let source = r"{
        rules: {'omnicaliber/heading-increment': {}, 'omnicaliber/suppression-reason': {enabled: false}},
        overrides: [{files: ['docs/*.md'], rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}],
    }";
    assert_eq!(
        selected(common::registry(), source, "/project/a.md"),
        [
            rule("front-matter-truncated-value", true),
            rule("heading-increment", false),
            rule("unused-suppression", true)
        ]
    );
    // The override activates an opt-in rule for matching paths only.
    assert_eq!(
        selected(common::registry(), source, "/project/docs/a.md")[2],
        rule("no-em-dash", false)
    );
    // Each default comes with the suite that declares it.
    let core = Registry::new(omnicaliber_core::rules::suite()).unwrap();
    assert_eq!(
        selected(&core, "{rules: {}}", "/project/a.md"),
        [
            rule("suppression-reason", true),
            rule("unused-suppression", true)
        ]
    );
}
