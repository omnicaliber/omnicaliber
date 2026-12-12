//! Shared em-dash findings across Rust and the native SDKs.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;

use omnicaliber_core::artifacts::markdown::Document;
use omnicaliber_core::artifacts::markdown::ProseView;
use omnicaliber_core::artifacts::text::{ProseArtifact, SourceComment, TextSource};
use serde_json::{Value, json};

struct Unsuppressed<'a>(&'a Document<'a>);

impl TextSource for Unsuppressed<'_> {
    fn source(&self) -> &str {
        self.0.source()
    }
    fn original_snapshot(&self) -> Result<omnicaliber_core::artifacts::evidence::Snapshot, String> {
        self.0.original_snapshot()
    }
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<omnicaliber_core::artifacts::evidence::Evidence, String> {
        self.0.resolve_evidence(span)
    }
}

impl ProseArtifact for Unsuppressed<'_> {
    fn prose(&self) -> ProseView {
        self.0.prose()
    }

    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

#[test]
fn shared_sdk_em_dash_findings_match_rust_rules() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/em-dash-rules.json")).unwrap();
    for case in cases {
        let document = Document::parse(case["source"].as_str().unwrap());
        let rules = [
            common::frequency(case["maximum"].as_f64().unwrap()).unwrap(),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ];
        let mut actual = Vec::new();
        for finding in common::lint_prose(&Unsuppressed(&document), &rules).unwrap() {
            let span = finding.span();
            let frequency = finding.frequency.map(|stats| {
                json!({
                    "count": stats.count,
                    "words": stats.words,
                    "rate": stats.rate,
                    "maximum": stats.maximum,
                    "spans": stats.occurrences.iter().flatten().map(|item| {
                        [item.spans[0].start, item.spans[0].end]
                    }).collect::<Vec<_>>(),
                })
            });
            actual.push(json!({
                "rule_id": finding.rule_id,
                "message": finding.message,
                "span": [span.start, span.end],
                "frequency": frequency,
            }));
        }
        assert_eq!(json!(actual), case["findings"], "{}", case["name"]);
    }
}
