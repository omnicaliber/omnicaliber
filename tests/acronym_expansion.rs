//! `omnicaliber/acronym-expansion`: expand an acronym once, before its first bare use.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use common::Primary;
use omnicaliber_core::{
    artifacts::markdown::Document, execution::run_results::Diagnostic as Finding,
};

fn lint(source: &str, options: serde_json::Value) -> Vec<Finding> {
    common::lint(
        &Document::parse(source),
        &[common::rule("omnicaliber/acronym-expansion", options)],
    )
    .unwrap()
}

fn summary<'a>(source: &'a str, finding: &'a Finding) -> (Option<&'a str>, &'a str) {
    (finding.finding_code.as_deref(), &source[finding.span()])
}

#[test]
fn expansion_before_use_and_once_is_clean() {
    let source =
        "A Fast Fourier Transform (FFT) is fast.\n\nThe FFT runs per frame, and FFTs repeat.";
    assert!(lint(source, serde_json::json!({})).is_empty());
}

#[test]
fn use_before_expansion_and_repeated_expansion_are_reported() {
    let source = "The FFT runs first.\n\nA Fast Fourier Transform (FFT) is fast.\n\nThe FFT runs again.\n\nLater, the Fast Fourier Transform (FFT) is described again.";
    let findings = lint(source, serde_json::json!({}));
    let found: Vec<_> = findings.iter().map(|f| summary(source, f)).collect();
    assert_eq!(
        found,
        [
            (Some("expand-before-use"), "FFT"),
            (Some("expand-once"), "(FFT)"),
        ]
    );
    assert!(findings[0].message.contains("used before its expansion"));
}

#[test]
fn a_never_expanded_acronym_is_one_finding_with_every_use_related() {
    let source = "Results use SARIF.\n\nSARIF output is stable.";
    let findings = lint(source, serde_json::json!({}));
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("never expanded"));
    assert_eq!(&source[findings[0].span().clone()], "SARIF");
    assert_eq!(findings[0].related.len(), 1);
}

#[test]
fn known_acronyms_code_and_emphasized_expansions_are_not_reported() {
    let source = "Call the API with `SIMD` flags.\n\n```sh\nexport PCM=1\n```\n\n**Pulse Code Modulation** (PCM) follows, and PCM is stored.";
    assert!(lint(source, serde_json::json!({ "known": ["API"] })).is_empty());
}

#[test]
fn suppression_hides_an_occurrence() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/acronym-expansion -->\nUse SARIF.";
    assert!(lint(source, serde_json::json!({})).is_empty());
}

#[test]
fn invalid_known_entries_are_rejected() {
    for known in ["api", "A", "API1"] {
        let rule = common::registry().configure(
            "omnicaliber/acronym-expansion",
            serde_json::json!({ "known": [known] }),
        );
        assert!(rule.is_err(), "{known}");
    }
}

#[test]
fn capitals_inside_or_before_a_long_form_are_still_checked() {
    let source = "The CI emits Static Analysis (SA) output.\n\nUse JSON Web Tokens (JWTs).";
    let findings = lint(source, serde_json::json!({}));
    let found: Vec<_> = findings.iter().map(|f| summary(source, f)).collect();
    assert_eq!(
        found,
        [
            (Some("expand-before-use"), "CI"),
            (Some("expand-before-use"), "JSON"),
        ]
    );
}

#[test]
fn the_reverse_form_expands_and_unrelated_remarks_do_not() {
    let source = "SARIF (Static Analysis Results Interchange Format) is stable. SARIF output follows.\n\nThe API (see below) changed.";
    let findings = lint(source, serde_json::json!({}));
    let found: Vec<_> = findings.iter().map(|f| summary(source, f)).collect();
    assert_eq!(found, [(Some("expand-before-use"), "API")]);
}

#[test]
fn plural_and_wrapped_expansions_and_alert_markers_are_handled() {
    let source = "> [!WARNING]\n> Open two pull\n> requests (PRs) first.\n\nThen merge the PRs.";
    assert!(lint(source, serde_json::json!({})).is_empty());
}

#[test]
fn a_suppressed_first_use_moves_the_finding_to_the_next_use() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/acronym-expansion -->\nUse SARIF.\n\nSARIF again.";
    let findings = lint(source, serde_json::json!({}));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span().start, source.rfind("SARIF").unwrap());
    assert!(findings[0].related.is_empty());
}
