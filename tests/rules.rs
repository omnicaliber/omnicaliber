//! Rust rule parity, configuration validation, and frequency boundaries.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;

use common::lint;
use omnicaliber_core::{artifacts::markdown::Document, config::Config};

#[test]
fn shared_fixtures() {
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../examples/frequency-cases.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let document = Document::parse(case["source"].as_str().unwrap());
        let findings = lint(
            &document,
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
        )
        .unwrap();
        assert_eq!(
            findings.len() as u64,
            case["count"].as_u64().unwrap(),
            "{}",
            case["name"]
        );
        let aggregate = lint(&document, &[common::frequency(0.0).unwrap()]).unwrap();
        let frequency = aggregate[0].frequency.as_ref().unwrap();
        assert_eq!(frequency.words as u64, case["words"].as_u64().unwrap());
        assert_eq!(frequency.count, findings.len());
    }
}

#[test]
fn source_spans_and_unicode_ranges() {
    let document = Document::parse("😀 café&mdash;tea\r\n١\u{a0}—\t٢ 𝟙—𝟚 1\n—2 &#49;—2");
    let findings = lint(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 3);
    assert_eq!(
        document.source_text(findings[0].span().clone()),
        Some("&mdash;")
    );
    assert_eq!(
        document.position(findings[0].span().start).unwrap().column,
        11
    );
}

#[test]
fn frequency_boundaries_and_order() {
    let doc = Document::parse("one—two");
    assert!(
        lint(&doc, &[common::frequency(500.0).unwrap()])
            .unwrap()
            .is_empty()
    );
    let findings = lint(
        &doc,
        &[
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::frequency(499.0).unwrap(),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
    )
    .unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].rule_id, "omnicaliber/em-dash-frequency");
    for source in ["", "—", "`one—two`"] {
        assert!(
            lint(&Document::parse(source), &[common::frequency(0.0).unwrap()])
                .unwrap()
                .is_empty()
        );
    }
    for limit in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(common::frequency(limit).is_err());
    }
}

#[test]
fn config_selection_and_validation() {
    let config: Config = serde_json::from_str(
        r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/em-dash-frequency":{ "options": { "max_per_1000_words":5 } }}}"#,
    )
    .unwrap();
    assert_eq!(config.select(common::registry(), &[]).unwrap().len(), 2);
    assert_eq!(
        config
            .select(
                common::registry(),
                &[
                    "omnicaliber/em-dash-frequency".into(),
                    "omnicaliber/em-dash-frequency".into()
                ]
            )
            .unwrap()
            .len(),
        1
    );
    for source in [
        r#"{"rules":{"typo":{}}}"#,
        r#"{"rules":{"omnicaliber/em-dash-frequency":{}}}"#,
        r#"{"rules":{"omnicaliber/em-dash-frequency":{ "options": { "max_per_1000_words":-1 } }}}"#,
        r#"{"rules":{"omnicaliber/no-em-dash":{ "options": { "max_per_1000_words":5 } }}}"#,
    ] {
        assert!(
            serde_json::from_str::<Config>(source)
                .unwrap()
                .select(common::registry(), &[])
                .is_err()
        );
    }
    for source in [
        r#"{"rule":{}}"#,
        r#"{"rules":{"omnicaliber/no-em-dash":{"enable":true}}}"#,
    ] {
        assert!(serde_json::from_str::<Config>(source).is_err());
    }
    let disabled: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/no-em-dash":{"enabled":false}}}"#).unwrap();
    assert!(disabled.select(common::registry(), &[]).unwrap().is_empty());
    assert!(
        disabled
            .select(common::registry(), &["omnicaliber/no-em-dash".into()])
            .is_err()
    );
    assert!(
        config
            .select(common::registry(), &["unknown".into()])
            .is_err()
    );
}
