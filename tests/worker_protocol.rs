//! The worker-protocol serde types are generated from the published schema
//! (ADR 0009). These checks confirm the runtime contract matches that schema:
//! valid payloads round-trip and unknown fields are rejected, so protocol drift
//! fails at the host boundary rather than passing silently.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::plugins::protocol::{Adapted, Checked, FindingLocation};
use serde_json::json;

#[test]
fn check_result_round_trips_and_rejects_unknown_fields() {
    let checked: Checked = serde_json::from_value(json!({"findings": [
        {"location": {"kind": "prose", "span": {"start": 0, "end": 4}}, "message": "avoid"},
        {"location": {"kind": "file"}, "message": "missing"},
    ]}))
    .unwrap();
    let locations: Vec<_> = checked.findings.iter().map(|f| &f.location).collect();
    let [
        FindingLocation::ProseLocation(prose),
        FindingLocation::FileLocation(_),
    ] = locations[..]
    else {
        panic!("{locations:?}");
    };
    assert_eq!((prose.span.start, prose.span.end), (0, 4));

    // A finding that loses its location is an error. It isn't a whole-file finding.
    assert!(serde_json::from_value::<Checked>(json!({"findings": [{"message": "x"}]})).is_err());

    // deny_unknown_fields is generated from the schema's additionalProperties:false.
    assert!(serde_json::from_value::<Checked>(json!({"findings": [], "extra": true})).is_err());
    assert!(
        serde_json::from_value::<Checked>(json!({
            "findings": [{"location": {"kind": "file"}, "message": "x", "oops": 1}]
        }))
        .is_err()
    );
}

#[test]
fn adapt_result_round_trips_and_preserves_the_opaque_snapshot() {
    let adapted: Adapted = serde_json::from_value(json!({
        "snapshot": {"digest": "abc", "byte_length": 2},
        "fragments": [{"text": "hi", "span": {"start": 0, "end": 2}}, null]
    }))
    .unwrap();
    // The snapshot is echoed back verbatim for identity; the host does not
    // reinterpret its shape, so it stays an opaque JSON value.
    assert_eq!(adapted.snapshot, json!({"digest": "abc", "byte_length": 2}));
    assert_eq!(adapted.fragments.len(), 2);
    assert!(adapted.fragments[1].is_none());

    assert!(
        serde_json::from_value::<Adapted>(json!({"snapshot": {}, "fragments": [], "x": 1}))
            .is_err()
    );
}

#[test]
fn structural_payloads_require_typed_complete_facts_and_explicit_evidence() {
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../schemas/worker-protocol/worker-protocol-v2.json"
    ))
    .unwrap();
    let validate = |name: &str, value: &serde_json::Value| {
        let mut schema = schema.clone();
        schema["$ref"] = json!(format!("#/$defs/{name}"));
        jsonschema::validator_for(&schema).unwrap().is_valid(value)
    };
    let valid = json!({"source":{"role":"primary","path":"input.md"},"identity":"set", "capability":"omnicaliber/headings@1", "snapshot":{"digest":"abc","byte_length":10},
        "complete":true,"headings":[{"id":"h","scope":"document","text":"Title","top_level":true,"level":1,"span":{"start":0,"end":4}}]});
    assert!(validate("HeadingFacts", &valid));
    for field in ["text", "top_level"] {
        let mut invalid = valid.clone();
        invalid["headings"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(!validate("HeadingFacts", &invalid));
    }
    for (field, value) in [
        ("complete", json!(false)),
        ("capability", json!("headings@2")),
        ("headings", json!(null)),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert!(!validate("HeadingFacts", &invalid));
    }
    let mut invalid = valid.clone();
    invalid.as_object_mut().unwrap().remove("headings");
    assert!(!validate("HeadingFacts", &invalid));
    invalid = valid.clone();
    invalid["headings"][0]["level"] = json!(0);
    assert!(!validate("HeadingFacts", &invalid));
    invalid = valid;
    invalid["headings"][0]["span"]["start"] = json!(-1);
    assert!(!validate("HeadingFacts", &invalid));
    assert!(!validate(
        "ScalarField",
        &json!({"id":"x","selector":"$.x","value":{"kind":"string","value":12}})
    ));
    assert!(!validate(
        "InputFinding",
        &json!({"message":"missing evidence", "facts":[]})
    ));
    assert!(serde_json::from_value::<omnicaliber_core::plugins::protocol::InputsChecked>(json!({
        "capability":"omnicaliber/headings@1","snapshot":{"digest":"a","byte_length":1},"findings":[],"extra":true
    })).is_err());
}

#[test]
fn named_input_maps_validate_values_in_generated_types_and_schema() {
    use omnicaliber_core::plugins::protocol::InputsChecked;
    let mut schema: serde_json::Value = serde_json::from_str(include_str!(
        "../schemas/worker-protocol/worker-protocol-v2.json"
    ))
    .unwrap();
    schema["$ref"] = json!("#/$defs/InputsChecked");
    let validator = jsonschema::validator_for(&schema).unwrap();
    let valid = json!({"inputs":{"price":{"identity":"projection","capability":"omnicaliber/structured-fields@1","snapshot":{"digest":"abc","byte_length":10}}},"findings":[]});
    assert!(validator.is_valid(&valid));
    assert!(serde_json::from_value::<InputsChecked>(valid.clone()).is_ok());
    for (field, value) in [
        ("capability", json!("structured-fields@1")),
        ("snapshot", json!(null)),
        ("identity", json!(123)),
        ("extra", json!(true)),
    ] {
        let mut invalid = valid.clone();
        invalid["inputs"]["price"][field] = value;
        assert!(!validator.is_valid(&invalid), "{field}");
        assert!(
            serde_json::from_value::<InputsChecked>(invalid).is_err(),
            "{field}"
        );
    }
}
