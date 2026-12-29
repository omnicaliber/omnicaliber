//! Dogfood the source-backed schema validator against our configuration files.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use rules_standard::evaluation::front_matter::JsonSchema;
use std::{fs, path::Path};

use omnicaliber_core::{
    artifacts::{structured::Document, text::TextSource},
    config::Config,
};
use serde_json::{Value, json};

fn schema() -> JsonSchema {
    JsonSchema::new(
        &serde_json::from_str(include_str!("../schemas/omnicaliber.schema.json")).unwrap(),
    )
    .unwrap()
}

#[test]
fn cache_scope_agrees_with_the_schema_and_cannot_grant_storage() {
    let validator = schema();
    for (policy, valid) in [
        (json!({}), true),
        (json!({"scope":"repository"}), true),
        (json!({"scope":"worktree"}), true),
        (json!({"remote":"docs-route-1"}), true),
        (json!({"remote":"docs","scope":"repository"}), false),
        (json!({"remote":"docs","publish":true}), false),
        (json!({"remote":"https://example.org"}), false),
        (json!({"remote":"-flag"}), false),
        (json!({"remote":""}), false),
        (json!({"remote":null}), false),
        (json!({"scope":"global"}), false),
        (json!({"scope":null}), false),
        (
            json!({"scope":"repository","worker_cache_scope":"dev"}),
            false,
        ),
        (json!({"directory":"/tmp/cache"}), false),
    ] {
        let value = json!({"rules": {}, "cache": policy});
        let source = value.to_string();
        let document = Document::parse_json(&source).unwrap();
        assert_eq!(validator.validate(&document).is_empty(), valid, "{value}");
        assert_eq!(serde_json::from_value::<Config>(value).is_ok(), valid);
    }
}

#[test]
fn bounds_schema_and_runtime_accept_null_inheritance_and_reject_bad_policies() {
    let validator = schema();
    let valid = json!({"rules":{"omnicaliber/numeric-bound":{ "options": { "bounds":{"lower":"$.a","upper":"$.b"} } }},"overrides":[{"files":["*.json"],"rules":{"omnicaliber/numeric-bound":{ "options": null }}}]});
    let source = valid.to_string();
    assert!(
        validator
            .validate(&Document::parse_json(&source).unwrap())
            .is_empty()
    );
    assert!(
        serde_json::from_value::<Config>(valid.clone())
            .unwrap()
            .compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
            .is_ok()
    );
    let mut invalid = valid;
    invalid["rules"]["omnicaliber/numeric-bound"]["options"]["bounds"]["missing"] = json!("pass");
    let source = invalid.to_string();
    assert!(
        !validator
            .validate(&Document::parse_json(&source).unwrap())
            .is_empty()
    );
    assert!(
        serde_json::from_value::<Config>(invalid)
            .unwrap()
            .select(common::registry(), &[])
            .is_err()
    );
}

#[test]
fn an_editor_schema_reference_is_accepted_only_as_a_top_level_string() {
    let validator = schema();
    for (config, valid) in [
        (
            json!({"$schema": "https://example.com/any.json", "rules": {}}),
            true,
        ),
        (json!({"$schema": null, "rules": {}}), false),
        (json!({"$schema": {}, "rules": {}}), false),
        (json!({"schema": "x.json", "rules": {}}), false),
        (
            json!({"rules": {"omnicaliber/no-em-dash": {"$schema": "x.json"}}}),
            false,
        ),
    ] {
        let source = config.to_string();
        let document = Document::parse_json(&source).unwrap();
        assert_eq!(validator.validate(&document).is_empty(), valid, "{source}");
        assert_eq!(
            serde_json::from_str::<Config>(&source).is_ok(),
            valid,
            "{source}"
        );
    }
}

fn check_config(path: &Path, validator: &JsonSchema) {
    let source = fs::read_to_string(path).unwrap();
    // JSON5 configuration is already supported by the host. Validate its decoded
    // data here; coordinates in this serialization are not original JSON5 spans.
    let normalized;
    let source = if path
        .extension()
        .is_some_and(|extension| extension == "json5")
    {
        let value: Value = json5::from_str(&source).unwrap();
        normalized = serde_json::to_string_pretty(&value).unwrap();
        &normalized
    } else {
        &source
    };
    let document = Document::parse_json(source).unwrap();
    let findings = validator.validate(&document);
    for finding in &findings {
        eprintln!("{}: {}", path.display(), finding.message);
        assert!(document.source_text(finding.span.clone()).is_some());
    }
    assert!(findings.is_empty(), "invalid config: {}", path.display());
    let config: Config = serde_json::from_str(source).unwrap();
    config
        .compile(common::registry(), path.parent().unwrap())
        .unwrap();
    println!("validated {}", path.display());
}

#[test]
fn example_configs_match_schema() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let validator = schema();
    check_config(&root.join("omnicaliber.json5"), &validator);
    let mut paths: Vec<_> = fs::read_dir(root.join("examples"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            matches!(path.extension().and_then(|value| value.to_str()), Some("json" | "json5"))
                // These are data fixtures for separate formats, not rule configs.
                && !matches!(path.file_name().and_then(|value| value.to_str()), Some("adr-scope-suite.json" | "frequency-cases.json" | "reference-types.json" | "budget.json5" | "model-fix-proposals.json" | "model-fix-budget.json5" | "verification-budget.json"))
        })
        .collect();
    paths.sort();
    assert_ne!(paths.len(), 0);
    for path in paths {
        check_config(&path, &validator);
    }
}

#[test]
fn plugin_configs_match_schema() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let validator = schema();
    for file in [
        "examples/plugins/glossary-policy.json",
        "plugins/code-comments/semantic-policy.json",
        "plugins/dependencies/python-policy.json",
        "plugins/dependencies/typescript-policy.json",
        "examples/docs/adr-references/omnicaliber.json",
        "examples/docs/adr-sections/omnicaliber.json",
        "examples/docs/glossary/policy.json",
        "examples/docs/glossary/section.json",
        "examples/docs/javascript-worker/policy.json",
        "examples/docs/pangram/policy.json",
        "examples/docs/path-references/omnicaliber.json",
        "examples/docs/project-links/omnicaliber.json",
        "examples/docs/python-worker/policy.json",
        "examples/docs/spec-driven-text-status/omnicaliber.json",
        "examples/docs/spec-driven/omnicaliber.json",
        "examples/docs/unslop/policy.json",
        "examples/file-sets/consistency.json",
        "examples/file-sets/mixed-consistency.json",
        "examples/file-sets/omnicaliber.json",
        "examples/file-sets/roles.json",
        "examples/file-sets/typescript-consistency.json",
        "examples/live-website/website.json",
        "examples/live-website/website-semantic.json",
        "examples/spec-driven/policy.json",
    ] {
        check_config(&root.join(file), &validator);
    }
    let mut checked = 0;
    for entry in fs::read_dir(root.join("examples/plugins")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.ends_with("policy.json") {
            check_config(&path, &validator);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn worker_rules_are_open_outside_the_first_party_scope() {
    let validator = schema();
    let accepts = |value: &Value| {
        validator
            .validate(&Document::parse_json(&value.to_string()).unwrap())
            .is_empty()
    };
    assert!(accepts(&json!({
        "plugins": [{"manifest": "phrases.json", "version": "1.0.0", "timeout_seconds": 60}],
        "formats": {"notes": {"id": "notes/text", "options": {}}},
        "adapters": {"omnicaliber/code-dependencies@1": {"id": "grimp/imports", "options": {}}},
        "sources": {"terms": "terms.json"},
        "rules": {"phrases/avoid": {
            "severity": "warning",
            "allow_inline_suppression": false,
            "options": {"anything": [1]},
            "projections": {"document": {"lower": "$.lower"}}
        }},
        "overrides": [{"files": ["legal/**"], "rules": {"phrases/avoid": {"enabled": false}}}]
    })));
    for rejected in [
        json!({"rules": {"omnicaliber/unknown": {}}}),
        json!({"rules": {"omnicaliber/no-em-dash": {"allow_inline_suppression": "false"}}}),
        json!({"rules": {"phrases/avoid": {"allow_inline_suppression": 1}}}),
        json!({"rules": {}, "overrides": [{"files": ["a"], "rules": {"omnicaliber/unknown": {}}}]}),
        json!({"rules": {"omnicaliber/no-em-dash": {"projections": {}}}}),
        json!({"rules": {"phrases/avoid": {"phrase": "synergy"}}}),
        json!({"rules": {"phrases/avoid": {"sets": {"all": {"files": []}}}}}),
        json!({"rules": {"phrases/avoid": {"sets": {"all": {"files": ["!a"]}}}}}),
        json!({"rules": {"omnicaliber/no-em-dash": {"sets": {"all": {"files": ["a"]}}}}}),
        json!({"rules": {"phrases/avoid": {"confidence_threshold": 0.5}}}),
        json!({"rules": {"phrases/avoid": {"derivations": ["pdf-text"]}}}),
        json!({"rules": {}, "plugins": [{"manifest": "phrases.json"}]}),
        json!({"rules": {}, "plugins": [{"manifest": "phrases.json", "version": "1.0"}]}),
        json!({"rules": {}, "plugins": [{"manifest": "a.json", "version": "1.0.0", "timeout_seconds": 0}]}),
        json!({"rules": {}, "adapters": {"prose": {"id": "notes/text", "options": {}}}}),
        json!({"rules": {}, "sources": {"primary": "terms.json"}}),
    ] {
        assert!(!accepts(&rejected), "{rejected}");
    }
}

#[test]
fn optional_base_rules_and_disabled_options_match_runtime() {
    let validator = schema();
    for value in [
        json!({}),
        json!({"overrides":[{"files":["*.md"],"rules":{"omnicaliber/required-sections":{"enabled":false}}}]}),
        json!({"rules":{"omnicaliber/required-sections":{"enabled":false}}}),
    ] {
        let source = value.to_string();
        assert!(
            validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            "{value}"
        );
        serde_json::from_value::<Config>(value)
            .unwrap()
            .compile(common::registry(), Path::new("/project"))
            .unwrap();
    }
}

#[test]
fn rejects_unknown_fields_and_invalid_rule_specific_options() {
    let validator = schema();
    for value in [
        json!({"rulse": {}}),
        json!({"rules": {}, "typo": true}),
        json!({"rules": {}, "exclude": "vendor/**"}),
        json!({"rules": {}, "exclude": ["/vendor/**"]}),
        json!({"rules": {}, "exclude": ["!vendor/keep.md"]}),
        json!({"rules": {"typo": {}}}),
        json!({"rules": {"omnicaliber/no-em-dash": { "options": { "schema": {} } }}}),
        json!({"rules": {"omnicaliber/em-dash-frequency": {"enabled": false, "options": {}}}}),
        json!({"rules": {"omnicaliber/em-dash-frequency": { "options": { "max_per_1000_words": -1 } }}}),
        json!({"rules": {"omnicaliber/json-schema": { "options": { "schema": "file.json" } }}}),
        json!({"rules": {"omnicaliber/front-matter-schema": {}}}),
        json!({"rules": {"omnicaliber/html-title-length": { "options": { "max_chars": 1.5 } }}}),
        json!({"rules": {"omnicaliber/html-description-length": { "options": { "max_chars": -1 } }}}),
        json!({"rules": {}, "overrides": [{"files": [], "rules": {}}]}),
        json!({"rules": {}, "overrides": [{"files": ["../*.md"], "rules": {}}]}),
        json!({"rules": {}, "overrides": [{"files": ["*.md"], "rules": {"unknown": {}}}]}),
        json!({"rules": {}, "decisions": {"concurrency": 0}}),
        json!({"rules": {}, "decisions": {"max_retries": 11}}),
        json!({"rules": {}, "decisions": {"timeout_seconds": 3601}}),
        json!({"rules": {}, "decisions": {"model": "  "}}),
        json!({"rules": {}, "decisions": {"api_key": "not-a-config-option"}}),
    ] {
        let source = value.to_string();
        assert!(
            !validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn partial_overrides_inherit_required_options_and_boolean_schemas_work() {
    let value = json!({
        "rules": {
            "omnicaliber/em-dash-frequency": { "options": { "max_per_1000_words": 0 } },
            "omnicaliber/json-schema": { "options": { "schema": false } },
            "omnicaliber/front-matter-schema": { "options": { "schema": true } },
            "omnicaliber/html-title-length": { "options": { "max_chars": 0 } }
        },
        "overrides": [{
            "files": ["drafts/**/*.md"],
            "rules": {
                "omnicaliber/em-dash-frequency": {"enabled": false},
                "omnicaliber/json-schema": { "enabled": null, "options": null },
                "omnicaliber/html-title-length": { "options": null }
            }
        }],
        "decisions": {}
    });
    assert!(
        schema()
            .validate(&Document::parse_json(&value.to_string()).unwrap())
            .is_empty()
    );
    serde_json::from_value::<Config>(value)
        .unwrap()
        .compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
        .unwrap();
}

#[test]
fn config_schema_findings_point_to_invalid_values_in_original_json() {
    let document =
        Document::parse_json("{\r\n  \"rules\": {\"omnicaliber/html-title-length\": {\"options\": {\"max_chars\": -1}}}\r\n}")
            .unwrap();
    let findings = schema().validate(&document);
    assert_eq!(findings.len(), 1);
    assert_eq!(document.source_text(findings[0].span.clone()), Some("-1"));
    assert!(
        findings[0]
            .message
            .starts_with("/rules/omnicaliber~1html-title-length/options/max_chars:")
    );
    assert_eq!(document.position(findings[0].span.start).unwrap().line, 2);
}

#[test]
fn compilation_checks_constraints_beyond_the_authoring_schema() {
    for value in [
        json!({"rules": {"omnicaliber/json-schema": { "options": { "schema": {"maxLength": -1} } }}}),
        json!({"rules": {}, "overrides": [{"files": ["*.md"], "rules": {"omnicaliber/em-dash-frequency": {"enabled": true}}}]}),
        json!({"rules": {}, "overrides": [{"files": ["["], "rules": {}}]}),
    ] {
        assert!(
            schema()
                .validate(&Document::parse_json(&value.to_string()).unwrap())
                .is_empty()
        );
        assert!(
            serde_json::from_value::<Config>(value)
                .unwrap()
                .compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
                .is_err()
        );
    }
}

#[test]
fn ubiquitous_language_example_reads_the_adopted_glossary() {
    let config: Value =
        serde_json::from_str(include_str!("../examples/ubiquitous-language.json")).unwrap();
    assert_eq!(
        config["rules"]["omnicaliber/ubiquitous-language-decision-model"]["options"]["language"]["glossary"],
        json!({"source":"terms"})
    );
    assert_eq!(config["sources"]["terms"], "../UBIQUITOUS_LANGUAGE.md");
}

#[test]
fn url_cache_ttl_schema_and_runtime_agree_even_when_disabled() {
    let validator = schema();
    for (ttl, valid) in [
        (json!(0), true),
        (json!(300), true),
        (json!(31_536_000), true),
        (json!(31_536_001), false),
        (json!(-1), false),
        (json!(0.5), false),
    ] {
        let value = json!({"rules": {"omnicaliber/url-reachability": { "enabled": false, "options": { "url_reachability": {"cache_ttl_seconds": ttl} } }}});
        let source = value.to_string();
        assert_eq!(
            validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            valid,
            "{source}"
        );
        let compiled = serde_json::from_str::<Config>(&source)
            .map_err(|error| error.to_string())
            .and_then(|config| {
                config.compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
            });
        assert_eq!(compiled.is_ok(), valid, "{source}");
    }
}

#[test]
fn disabled_url_rules_still_validate_ignore_patterns() {
    let value = json!({"rules": {"omnicaliber/url-reachability": { "enabled": false, "options": { "url_reachability": {"ignore_patterns": ["["]} } }}});
    let error = serde_json::from_value::<Config>(value)
        .unwrap()
        .compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
        .err()
        .unwrap();
    assert!(error.contains("ignore_patterns"));
}

#[test]
fn url_retry_count_schema_and_runtime_agree_even_when_disabled() {
    let validator = schema();
    for (retries, valid) in [
        (json!(0), true),
        (json!(1), true),
        (json!(10), true),
        (json!(11), false),
        (json!(-1), false),
        (json!(0.5), false),
    ] {
        let value = json!({"rules": {"omnicaliber/url-reachability": { "enabled": false, "options": { "url_reachability": {"retry_count": retries} } }}});
        let source = value.to_string();
        assert_eq!(
            validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            valid,
            "{source}"
        );
        let compiled = serde_json::from_str::<Config>(&source)
            .map_err(|error| error.to_string())
            .and_then(|config| {
                config.compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
            });
        assert_eq!(compiled.is_ok(), valid, "{source}");
    }
}

#[test]
fn url_timeout_schema_and_runtime_agree_even_when_disabled() {
    let validator = schema();
    for (timeout, valid) in [
        (json!(0), false),
        (json!(1), true),
        (json!(3600), true),
        (json!(3601), false),
        (json!(-1), false),
        (json!(0.5), false),
    ] {
        let value = json!({"rules": {"omnicaliber/url-reachability": { "enabled": false, "options": { "url_reachability": {"timeout_seconds": timeout} } }}});
        let source = value.to_string();
        assert_eq!(
            validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            valid,
            "{source}"
        );
        let compiled = serde_json::from_str::<Config>(&source)
            .map_err(|error| error.to_string())
            .and_then(|config| {
                config.compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
            });
        assert_eq!(compiled.is_ok(), valid, "{source}");
    }
}

#[test]
fn url_strict_schema_and_runtime_agree_even_when_disabled() {
    let validator = schema();
    for (strict, valid) in [
        (json!(true), true),
        (json!(false), true),
        (json!("true"), false),
        (json!(null), false),
    ] {
        let value = json!({"rules": {"omnicaliber/url-reachability": { "enabled": false, "options": { "url_reachability": {"strict": strict} } }}});
        let source = value.to_string();
        assert_eq!(
            validator
                .validate(&Document::parse_json(&source).unwrap())
                .is_empty(),
            valid
        );
        let compiled = serde_json::from_str::<Config>(&source)
            .map_err(|error| error.to_string())
            .and_then(|config| {
                config.compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
            });
        assert_eq!(compiled.is_ok(), valid, "{source}");
    }
}

#[test]
fn local_provider_examples_parse_and_unknown_settings_fail() {
    for source in [
        include_str!("../examples/unslop-ollama.json"),
        include_str!("../examples/unslop-kev.json"),
    ] {
        let config: Config = serde_json::from_str(source).unwrap();
        assert!(config.decisions.credential_variable().is_none());
        assert!(config.decisions.build("").is_ok());
        assert!(
            schema()
                .validate(&Document::parse_json(source).unwrap())
                .is_empty()
        );
    }
    for value in [
        json!({"rules":{}, "openrouter":{}}),
        json!({"rules":{}, "decisions":{"provider":"unknown"}}),
        json!({"rules":{}, "decisions":{"api_key":"secret"}}),
    ] {
        assert!(serde_json::from_value::<Config>(value.clone()).is_err());
        assert!(
            !schema()
                .validate(&Document::parse_json(&value.to_string()).unwrap())
                .is_empty()
        );
    }
}

#[test]
fn system_one_requires_an_endpoint_in_schema_and_client() {
    let value = json!({"rules":{}, "decisions":{"provider":"system-one","model":"tev1:4b"}});
    assert!(
        !schema()
            .validate(&Document::parse_json(&value.to_string()).unwrap())
            .is_empty()
    );
    let config: Config = serde_json::from_value(value).unwrap();
    assert!(
        config
            .decisions
            .build("")
            .err()
            .unwrap()
            .contains("endpoint")
    );
}

#[test]
fn language_reporting_threshold_agrees_with_schema_and_keeps_aggregate_rules_unsupported() {
    let validator = schema();
    for threshold in [json!(0.0), json!(0.99), json!(1.0)] {
        let config = json!({"rules":{"omnicaliber/ubiquitous-language-decision-model":{ "confidence_threshold":threshold, "options": { "language":{"glossary":"Use precise terms.","threshold":0.9} } }},"overrides":[{"files":["*.md"],"rules":{"omnicaliber/ubiquitous-language-decision-model":{"confidence_threshold":null}}}]});
        assert!(
            validator
                .validate(&Document::parse_json(&config.to_string()).unwrap())
                .is_empty()
        );
        assert!(
            serde_json::from_value::<Config>(config)
                .unwrap()
                .compile(common::registry(), Path::new(env!("CARGO_MANIFEST_DIR")))
                .is_ok()
        );
    }
    for (id, options) in [
        (
            "omnicaliber/unslop-decision-model",
            json!({"confidence_threshold":0.9}),
        ),
        (
            "omnicaliber/no-em-dash",
            json!({"confidence_threshold":0.9}),
        ),
        (
            "omnicaliber/ubiquitous-language-decision-model",
            json!({"options":{"language":{"glossary":"Use precise terms.","threshold":0.9}},"confidence_threshold":1.1}),
        ),
    ] {
        let config = json!({"rules":{id:options}});
        assert!(
            !validator
                .validate(&Document::parse_json(&config.to_string()).unwrap())
                .is_empty()
        );
        assert!(
            serde_json::from_value::<Config>(config)
                .unwrap()
                .select(common::registry(), &[])
                .is_err()
        );
    }
}
