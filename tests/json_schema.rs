//! Schema validation preserves coordinates in standalone structured sources.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::artifacts::{
    structured::{Document, StructuredData},
    text::TextSource,
};
use rules_standard::evaluation::front_matter::JsonSchema;
use serde_json::json;

#[test]
fn nested_values_and_escaped_names_have_original_spans() {
    let schema =
        JsonSchema::new(&json!({"properties": {"é/a~b": {"items": {"type": "integer"}}}})).unwrap();
    for document in [
        Document::parse_json("{\r\n  \"é/a~b\": [1, \"\\u00e9😀\"]\r\n}").unwrap(),
        Document::parse_yaml("é/a~b:\r\n  - 1\r\n  - \"\\u00e9😀\"\r\n").unwrap(),
    ] {
        let findings = schema.validate(&document);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.starts_with("/é~1a~0b/1:"));
        assert_eq!(
            document.source_text(findings[0].span.clone()),
            Some("\"\\u00e9😀\"")
        );
        assert!(document.position(findings[0].span.start).is_some());
    }
}

#[test]
fn missing_fields_point_to_parents_and_arrays_and_scalars_are_supported() {
    let document = Document::parse_json(r#"{"nested": {"": false}}"#).unwrap();
    let schema =
        JsonSchema::new(&json!({"properties": {"nested": {"required": ["missing"]}}})).unwrap();
    let findings = schema.validate(&document);
    assert_eq!(
        document.source_text(findings[0].span.clone()),
        Some(r#"{"": false}"#)
    );
    assert_eq!(
        document.source_text(document.location("/nested/")),
        Some("false")
    );
    assert_eq!(
        document.location("/nested/missing"),
        document.location("/nested")
    );
    for source in [
        "[1, true, null]",
        "123",
        "null",
        "\"text\"",
        "18446744073709551615",
    ] {
        let document = Document::parse_json(source).unwrap();
        assert_eq!(
            document.value(),
            &serde_json::from_str::<serde_json::Value>(source).unwrap()
        );
        assert!(
            JsonSchema::new(&json!(true))
                .unwrap()
                .validate(&document)
                .is_empty()
        );
        assert_eq!(
            JsonSchema::new(&json!(false))
                .unwrap()
                .validate(&document)
                .len(),
            1
        );
    }
}

#[test]
fn yaml_aliases_and_block_strings_use_decoded_values() {
    let document =
        Document::parse_yaml("base: &name long\ntitle: *name\nsummary: >-\n  hello\n  world\n")
            .unwrap();
    let schema = JsonSchema::new(
        &json!({"properties": {"title": {"maxLength": 2}, "summary": {"const": "hello world"}}}),
    )
    .unwrap();
    let findings = schema.validate(&document);
    assert_eq!(findings.len(), 1);
    assert_eq!(
        document.source_text(findings[0].span.clone()),
        Some("*name")
    );
    assert_eq!(Document::parse_yaml("").unwrap().value(), &json!(null));
    assert_eq!(
        Document::parse_yaml("- true\n- 42").unwrap().value(),
        &json!([true, 42])
    );
}

#[test]
fn invalid_inputs_and_schemas_fail() {
    for source in ["{", "{unquoted: 1}", "[1,]", "true false", "", "01"] {
        assert!(Document::parse_json(source).is_err(), "{source}");
    }
    for source in [
        "a: [",
        "a: .nan",
        "a: .inf",
        "1: value",
        "---\na: 1\n---\nb: 2",
    ] {
        assert!(Document::parse_yaml(source).is_err(), "{source}");
    }
    assert!(JsonSchema::new(&json!({"maxLength": -1})).is_err());
    assert!(JsonSchema::new(&json!({"$ref": "https://example.com/schema.json"})).is_err());
}

#[test]
fn duplicate_json_keys_keep_the_last_values_evidence() {
    let document = Document::parse_json(r#"{"a": {"old": 1}, "a": {"new": false}}"#).unwrap();
    assert_eq!(document.value(), &json!({"a": {"new": false}}));
    assert_eq!(document.location("/a/old"), document.location("/a"));
    let schema = JsonSchema::new(
        &json!({"properties": {"a": {"properties": {"new": {"type": "integer"}}}}}),
    )
    .unwrap();
    assert_eq!(
        document.source_text(schema.validate(&document)[0].span.clone()),
        Some("false")
    );
}

#[test]
fn schema_configuration_validates_disabled_rules_and_replaces_scoped_schemas() {
    use omnicaliber_core::config::Config;
    for settings in [
        json!({}),
        json!({"schema": {"maxLength": -1}, "enabled": false}),
        json!({"schema": {}, "max_per_1000_words": 1}),
        json!({"schema": {}, "max_chars": 10}),
    ] {
        let config: Config = serde_json::from_value(
            json!({"rules": {"omnicaliber/json-schema": {"options": settings}}}),
        )
        .unwrap();
        assert!(config.select(common::registry(), &[]).is_err());
    }
    let config: Config = serde_json::from_value(json!({
        "rules": {"omnicaliber/json-schema": { "options": { "schema": {"type": "object"} } }},
        "overrides": [{"files": ["*.yaml"], "rules": {"omnicaliber/json-schema": { "options": { "schema": {"type": "array"} } }}}]
    })).unwrap();
    let root = std::env::current_dir().unwrap();
    let config = config.compile(common::registry(), &root).unwrap();
    for (file, source) in [("data.json", "{}"), ("data.yaml", "[]")] {
        let selected = config.select(Some(&root.join(file)), &[]).unwrap();
        let rule = selected
            .builtin
            .iter()
            .find(|rule| rule.id() == "omnicaliber/json-schema")
            .unwrap();
        let schema = JsonSchema::new(&rule.options()["schema"]).unwrap();
        assert!(
            schema
                .validate(&Document::parse_json(source).unwrap())
                .is_empty()
        );
    }
}

#[test]
fn collection_alias_descendants_point_to_each_alias_occurrence() {
    let source = "base: &base\n  name: long\nitems: &items\n  - name: long\ntitle: *base\nlist: *items\nsecond: *base\n";
    let document = Document::parse_yaml(source).unwrap();
    let schema = JsonSchema::new(&json!({"properties": {
        "base": {"properties": {"name": {"maxLength": 2}}},
        "title": {"properties": {"name": {"maxLength": 2}}},
        "list": {"items": {"properties": {"name": {"maxLength": 2}}}},
        "second": {"type": "string"}
    }}))
    .unwrap();
    let findings = schema.validate(&document);
    let evidence: Vec<_> = findings
        .iter()
        .map(|finding| {
            (
                document.source_text(finding.span.clone()).unwrap(),
                document.position(finding.span.start).unwrap().line,
            )
        })
        .collect();
    assert_eq!(
        evidence,
        vec![("long", 2), ("*base", 5), ("*items", 6), ("*base", 7)]
    );
}

#[test]
fn yaml_schema_ranges_exclude_neighboring_records() {
    let source = "- id: missing\r\n- id: valid\r\n  tags: [ok]\r\n- id: extra\r\n  tags: [ok]\r\n  typo: true\r\n- id: empty\r\n  tags: []\r\n";
    let document = Document::parse_yaml(source).unwrap();
    let schema = JsonSchema::new(&json!({"items": {
        "required": ["tags"], "additionalProperties": false,
        "properties": {"id": true, "tags": {"minItems": 1}}
    }}))
    .unwrap();
    let spans: Vec<_> = schema
        .validate(&document)
        .into_iter()
        .map(|finding| finding.span)
        .collect();
    assert_eq!(
        spans,
        ["id: missing", "typo", "[]"].map(|text| {
            let start = source.find(text).unwrap();
            start..start + text.len()
        })
    );
}

#[test]
fn additional_property_uses_the_original_escaped_key() {
    let document = Document::parse_json(r#"[{"\u00e9/~":false}]"#).unwrap();
    let schema = JsonSchema::new(&json!({"items": {"additionalProperties": false}})).unwrap();
    let findings = schema.validate(&document);
    assert_eq!(
        document.source_text(findings[0].span.clone()),
        Some(r#""\u00e9/~""#)
    );
}

#[test]
fn grouped_keys_keep_the_object_and_single_keys_keep_their_quotes() {
    let document = Document::parse_yaml("- {a: 1, b: 2}\n- 'é/~' : 3\n").unwrap();
    let schema = JsonSchema::new(&json!({"items": {"additionalProperties": false}})).unwrap();
    let findings = schema.validate(&document);
    let excerpts: Vec<_> = findings
        .iter()
        .map(|finding| document.source_text(finding.span.clone()).unwrap())
        .collect();
    assert_eq!(excerpts, ["{a: 1, b: 2}", "'é/~'"]);
    assert_eq!(findings[1].structured.as_ref().unwrap().field_pointer, "/1");
}
