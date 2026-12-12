//! Shared original-source diagnostic cases for Rust and native SDKs.
#![allow(
    clippy::unwrap_used,
    reason = "test failures should identify invalid fixtures"
)]

use omnicaliber_core::{artifacts::markdown::Document, artifacts::text::SourceSnapshot};
use serde::Deserialize;

#[derive(Deserialize)]
struct Cases {
    valid: Vec<Valid>,
    invalid: Vec<Invalid>,
}
#[derive(Deserialize)]
struct Valid {
    name: String,
    source: String,
    start: usize,
    end: usize,
    line: usize,
    column: usize,
    context: String,
    prefix: String,
    source_text: String,
}
#[derive(Deserialize)]
struct Invalid {
    source: String,
    start: usize,
    end: usize,
}

#[test]
fn shared_original_source_locations() {
    let cases: Cases =
        serde_json::from_str(include_str!("fixtures/source-locations.json")).unwrap();
    for case in cases.valid {
        let snapshot = SourceSnapshot::new(case.source.clone());
        let document = Document::parse(&case.source);
        for _ in 0..3 {
            let span = case.start..case.end;
            let location = snapshot.location(span.clone()).unwrap();
            assert_eq!(
                location,
                document.location(span.clone()).unwrap(),
                "{}",
                case.name
            );
            assert_eq!(
                (location.position.line, location.position.column),
                (case.line, case.column),
                "{}",
                case.name
            );
            assert_eq!(location.context, case.context, "{}", case.name);
            assert_eq!(location.prefix, case.prefix, "{}", case.name);
            assert_eq!(location.source_text, case.source_text, "{}", case.name);
            assert_eq!(snapshot.source_text(span), Some(case.source_text.as_str()));
        }
    }
    for case in cases.invalid {
        let snapshot = SourceSnapshot::new(case.source.clone());
        let document = Document::parse(&case.source);
        assert!(snapshot.location(case.start..case.end).is_none());
        assert!(snapshot.source_text(case.start..case.end).is_none());
        assert!(document.location(case.start..case.end).is_none());
    }
}
