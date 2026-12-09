//! Record enumeration keeps source addresses and failures available to callers.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::artifacts::structured::projection::project;
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn records_preserve_exact_numbers_addresses_and_bad_siblings() {
    let source =
        r#"{"rows":[{"id":"a","value":9007199254740993},{"id":"b","value":[]},{"id":"c"}]}"#;
    let result = project(
        "json",
        source,
        "$.rows[*]",
        &BTreeMap::from([
            ("key".into(), "$.id".into()),
            ("value".into(), "$.value".into()),
        ]),
    )
    .unwrap();
    assert_eq!(result.wire["records"].as_array().unwrap().len(), 3);
    let field = result.wire["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "r0/value")
        .unwrap();
    assert_eq!(field["value"]["value"], "9007199254740993");
    let (span, address) = &result.evidence["r0/value"];
    assert_eq!(&source[span.clone()], "9007199254740993");
    assert_eq!(address.record_pointer, "/rows/0");
    assert_eq!(address.field_pointer, "/value");
    assert_eq!(result.wire["errors"].as_array().unwrap().len(), 1);
    assert!(!result.evidence.contains_key("r1/value"));
    assert!(!result.evidence.contains_key("r2/value"));
}

#[test]
fn records_reject_empty_or_oversized_enumerations_without_truncation() {
    let fields = BTreeMap::from([("key".into(), "$.id".into())]);
    for source in [
        "[]".to_owned(),
        json!(vec![json!({"id":"a"}); 257]).to_string(),
    ] {
        assert!(project("json", &source, "$[*]", &fields).is_err());
    }
    let source = json!([{"id": "x".repeat(1_048_577)}]).to_string();
    assert!(project("json", &source, "$[*]", &fields).is_err());
}

#[test]
fn yaml_records_keep_original_locations_and_multiple_matches_are_errors() {
    let source = "rows:\n  - id: a\n    values: [one, two]\n  - id: b\n    values: [three]\n";
    let result = project(
        "yaml",
        source,
        "$.rows[*]",
        &BTreeMap::from([
            ("id".into(), "$.id".into()),
            ("value".into(), "$.values[*]".into()),
        ]),
    )
    .unwrap();
    assert_eq!(result.wire["errors"].as_array().unwrap().len(), 1);
    let (span, address) = &result.evidence["r1/value"];
    assert_eq!(&source[span.clone()], "three");
    assert_eq!(address.record_pointer, "/rows/1");
    assert_eq!(address.field_pointer, "/values/0");
}
