//! Every provider-gated prose rule must be wired into the async dispatch stage.
//!
//! `semantic::lint_async` hand-dispatches the rules that run after the shared
//! local prose pass. A rule added to the catalog but forgotten in that dispatch
//! would silently produce nothing. This guard runs each capability-gated prose
//! rule without model or retrieval services and asserts it records an
//! error rather than certifying the document clean.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::execution::Services;
use rules_standard::evaluation::fact_check::FactCheckPolicy;
use rules_standard::evaluation::language::LanguagePolicy;
use rules_standard::evaluation::url_reachability::UrlReachabilityPolicy;
use std::collections::BTreeSet;

use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::rules::Rule;
use omnicaliber_core::rules::catalog::Analysis;
use omnicaliber_core::{artifacts::markdown::Document, semantic::lint_async};

#[test]
fn every_provider_gated_prose_rule_fails_loud_without_its_capability() {
    // Each capability-gated prose rule with a minimal config. Running one with no
    // provider and no fetcher must record an error, proving lint_async dispatches
    // it: a forgotten dispatch would leave the report clean and empty instead.
    let gated: &[(&str, Rule)] = &[
        (
            "omnicaliber/unslop-jev",
            common::rule("omnicaliber/unslop-jev", serde_json::json!({})),
        ),
        (
            "omnicaliber/ubiquitous-language-jev",
            common::rule(
                "omnicaliber/ubiquitous-language-jev",
                serde_json::json!({"language": LanguagePolicy {
                    glossary: "Use customer for a buyer.".into(),
                    threshold: 0.5,
                }}),
            ),
        ),
        (
            "omnicaliber/fact-check",
            common::rule(
                "omnicaliber/fact-check",
                serde_json::json!({"fact_check": FactCheckPolicy::default()}),
            ),
        ),
        (
            "omnicaliber/url-reachability",
            common::rule(
                "omnicaliber/url-reachability",
                serde_json::json!({"url_reachability": UrlReachabilityPolicy::default()}),
            ),
        ),
    ];

    // Completeness: the list is exactly the requires_provider prose rules, so a
    // new one cannot reach the catalog without this guard (and its dispatch) growing.
    let expected: BTreeSet<&str> = common::registry()
        .definitions()
        .map(omnicaliber_core::rule_definition::Descriptor::metadata)
        .filter(|rule| {
            rule.requires_provider()
                && (rule.analysis() == Analysis::Prose
                    || rule.id() == "omnicaliber/url-reachability")
        })
        .map(omnicaliber_core::rule_definition::Metadata::id)
        .collect();
    let covered: BTreeSet<&str> = gated.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        covered, expected,
        "a provider-gated prose rule changed; update this guard and its lint_async dispatch"
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for (id, rule) in gated {
        let outcome = runtime.block_on(lint_async(
            &Document::parse("A sentence with a [link](https://example.com)."),
            std::slice::from_ref(rule),
            Services::new(None),
            &Cancellation::default(),
        ));
        let report = outcome;
        assert!(!report.planned());
        let report = report.into_artifacts().remove(0);
        assert!(
            !report.execution_errors().is_empty(),
            "{id}: produced no error without its host capability; is it dispatched in lint_async?"
        );
    }
}

#[test]
fn remote_but_not_model_rules_are_pinned() {
    // The CLI's `--plan` drop and the `needs_decision_model` gate both target the
    // "remote but not a model" set (ADR 0028). Pin the set so a new member forces a
    // review of both sites. omnicaliber/references-exist and
    // omnicaliber/stale-adr-reference need the host's project relationships, not a
    // model: `--plan` may drop them and they need no model key.
    // omnicaliber/todo-issue needs the issue-state service, likewise.
    let remote_not_model: Vec<&str> = common::registry()
        .definitions()
        .map(omnicaliber_core::rule_definition::Descriptor::metadata)
        .filter(|rule| rule.requires_provider() && !rule.needs_decision_model())
        .map(omnicaliber_core::rule_definition::Metadata::id)
        .collect();
    assert_eq!(
        remote_not_model,
        [
            "omnicaliber/references-exist",
            "omnicaliber/stale-adr-reference",
            "omnicaliber/todo-issue",
            "omnicaliber/url-reachability"
        ]
    );
}
