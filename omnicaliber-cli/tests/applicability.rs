//! Agreement between the compiled catalog, configuration, CLI, and runners.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;
use omnicaliber_core::execution::Services;
use omnicaliber_core::formats::InputKind;

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{html, structured},
    config::Config,
    execution::{self, applicability::Runner, lint_image},
    rule_services::{RuleService, RuleServices},
    rules::Rule,
};
use serde_json::json;
use std::{collections::BTreeSet, process::Command};

fn configured(id: &str) -> Rule {
    let settings = match id {
        "omnicaliber/fact-check-with-approved-sources" => {
            json!({"references":["contract.md"],"scope":"Enterprise"})
        }
        "omnicaliber/documentation" | "omnicaliber/documentation-decision-model" => {
            json!({"documentation":{"edition":"ASD-STE100 Issue 9","document_type":"technical","mode":"descriptive"}})
        }
        "omnicaliber/preferred-terms" => json!({"terms":{"utilize":"use"}}),
        "omnicaliber/link-text-matches-destination" => json!({
            "patterns": [{"name":"record","label":"(?<id>.+)","destination":"(?<id>.+)"}]
        }),
        "omnicaliber/workflow-pins" => json!({"pins":[{
            "action":"oven-sh/setup-bun","input":"bun-version","file":".bun-version"
        }]}),
        "omnicaliber/name-sets" => json!({"comparisons":[{
            "left":{"file":"rules.ts","select":{"keys":"RULES"}},
            "relation":"equal",
            "right":{"file":"rules.py","select":{"keys":"INDEX"}}
        }]}),
        "omnicaliber/unique-values" => json!({"unique":{"key":"$.key"}}),
        "omnicaliber/numeric-bound" | "omnicaliber/date-interval" => {
            json!({"bounds":{"lower":"$.lower","upper":"$.upper"}})
        }
        "omnicaliber/email-address-policy" => json!({"allowlist": ["example.com"]}),
        "omnicaliber/em-dash-frequency" => json!({"max_per_1000_words": 1}),
        "omnicaliber/front-matter-schema" | "omnicaliber/json-schema" => json!({"schema": {}}),
        "omnicaliber/html-title-length" | "omnicaliber/html-description-length" => {
            json!({"max_chars": 100})
        }
        "omnicaliber/required-sections" => json!({"names":["Behavior"],"level":2}),
        "omnicaliber/max-lines" => json!({"max": 100}),
        "omnicaliber/ubiquitous-language-decision-model" => {
            json!({"language": {"glossary": "Use customer for a buyer.", "threshold": 0.9}})
        }
        _ => json!({}),
    };
    let config: Config =
        serde_json::from_value(json!({"rules": {id: {"options": settings}}})).unwrap();
    config
        .select(common::registry(), &[id.into()])
        .unwrap()
        .remove(0)
}

#[test]
fn catalog_configuration_schema_and_cli_agree() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../schemas/omnicaliber.schema.json")).unwrap();
    let schema_ids: BTreeSet<_> = schema["$defs"]["rules"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let ids: BTreeSet<_> = common::registry()
        .definitions()
        .map(|r| r.metadata().id())
        .collect();
    assert_eq!(ids.len(), common::registry().definitions().count());
    assert_eq!(ids, schema_ids);
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["rule", "list"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .collect::<BTreeSet<_>>(),
        ids
    );
    for descriptor in common::registry().definitions() {
        let identity = descriptor.metadata();
        let rule = configured(identity.id());
        assert_eq!(rule.metadata().id(), identity.id());
        assert_eq!(rule.id(), identity.id());
        assert_eq!(rule.locality(), identity.locality());
        assert!(common::registry().get(rule.id()).is_some());
    }
}

/// Every rule declares a trigger, a rationale, and a fix: the guardrail the
/// per-rule-docs research recommends so a rule can never ship undocumented.
#[test]
fn catalog_documents_every_rule() {
    for descriptor in common::registry().definitions() {
        let identity = descriptor.metadata();
        let docs = identity.docs();
        let limitations = docs.limitations.iter().map(|&text| ("limitation", text));
        for (field, text) in [
            ("summary", docs.summary),
            ("rationale", docs.rationale),
            ("fix", docs.fix),
        ]
        .into_iter()
        .chain(limitations)
        {
            assert!(
                !text.trim().is_empty(),
                "{} has a blank {field}",
                identity.id()
            );
            // A doc that restates the forbidden pattern is the most common gap the
            // research names; an em dash in the corpus would also break self-linting.
            assert!(
                !text.contains('\u{2014}'),
                "{} {field} contains an em dash",
                identity.id()
            );
        }
        // Rationale must say more than the trigger: it is the field the field
        // research found most often missing.
        assert_ne!(
            docs.rationale,
            docs.summary,
            "{} rationale merely restates its trigger",
            identity.id()
        );
    }
}

fn expected_services(id: &str) -> &'static [RuleService] {
    match id {
        "omnicaliber/fact-check-with-approved-sources" => {
            &[RuleService::DecisionModel, RuleService::DocumentReview]
        }
        "omnicaliber/documentation-decision-model"
        | "omnicaliber/unslop-decision-model"
        | "omnicaliber/ubiquitous-language-decision-model"
        | "omnicaliber/image-pie-chart-decision-model"
        | "omnicaliber/image-visual-decision-model"
        | "omnicaliber/image-alt-decision-model"
        | "omnicaliber/svg-pie-chart-decision-model"
        | "omnicaliber/svg-visual-decision-model"
        | "omnicaliber/fact-check"
        | "omnicaliber/ai-generated-image"
        | "omnicaliber/ai-generated-prose"
        | "omnicaliber/member-names"
        | "omnicaliber/sync-consistency" => &[RuleService::DecisionModel],
        "omnicaliber/todo-world-claim" => &[RuleService::DecisionModel, RuleService::WebSearch],
        "omnicaliber/todo-issue" => &[RuleService::IssueStates],
        "omnicaliber/url-reachability" => &[RuleService::UrlRetrieval],
        "omnicaliber/link-text-matches-destination"
        | "omnicaliber/stale-adr-reference"
        | "omnicaliber/valid-adr-replacement"
        | "omnicaliber/references-exist" => &[RuleService::ProjectFiles],
        _ => &[],
    }
}

#[test]
fn every_builtin_has_the_expected_input_and_execution_contract() {
    use InputKind::{Email, Html, Image, Markdown, Pdf, Prose, Structured, Svg, Website};
    for descriptor in common::registry().definitions() {
        let identity = descriptor.metadata();
        let id = identity.id();
        // Independent expectations protect against accidental widening of format support.
        let expected: &[InputKind] = if id.starts_with("omnicaliber/pdf-") {
            &[Pdf]
        } else if matches!(
            id,
            "omnicaliber/heading-increment"
                | "omnicaliber/required-sections"
                | "omnicaliber/email-address-policy"
        ) {
            &[Markdown, Html]
        } else if id.starts_with("omnicaliber/email-") {
            &[Email]
        } else if id.starts_with("omnicaliber/html-") {
            &[Html]
        } else if id.starts_with("omnicaliber/svg-") {
            &[Svg]
        } else if id == "omnicaliber/image-alt-decision-model" {
            &[Website]
        } else if matches!(
            id,
            "omnicaliber/image-visual-decision-model"
                | "omnicaliber/image-pie-chart-decision-model"
                | "omnicaliber/ai-generated-image"
        ) {
            &[Image]
        } else if matches!(
            id,
            "omnicaliber/fact-check-with-approved-sources"
                | "omnicaliber/name-sets"
                | "omnicaliber/sync"
                | "omnicaliber/sync-consistency"
                | "omnicaliber/version-pins"
                | "omnicaliber/workflow-pins"
                | "omnicaliber/todo-issue"
                | "omnicaliber/todo-date"
                | "omnicaliber/member-names"
                | "omnicaliber/todo-world-claim"
                | "omnicaliber/max-lines"
                | "omnicaliber/suppression-reason"
        ) {
            // Source stages run alongside the format views.
            &[]
        } else if matches!(
            id,
            "omnicaliber/front-matter-schema"
                | "omnicaliber/front-matter-truncated-value"
                | "omnicaliber/documentation"
                | "omnicaliber/documentation-decision-model"
                | "omnicaliber/url-reachability"
                | "omnicaliber/link-text-matches-destination"
                | "omnicaliber/stale-adr-reference"
                | "omnicaliber/valid-adr-replacement"
                | "omnicaliber/references-exist"
        ) {
            &[Markdown]
        } else if matches!(
            id,
            "omnicaliber/json-schema"
                | "omnicaliber/numeric-bound"
                | "omnicaliber/date-interval"
                | "omnicaliber/unique-values"
        ) {
            &[Structured]
        } else if matches!(
            id,
            "omnicaliber/unslop-decision-model"
                | "omnicaliber/ubiquitous-language-decision-model"
                | "omnicaliber/fact-check"
                | "omnicaliber/ai-generated-prose"
        ) {
            &[Markdown, Prose, Structured, Html, Svg, Image]
        } else {
            &[Markdown, Prose, Structured, Html, Email, Svg, Image]
        };
        let services = expected_services(id);
        assert_eq!(identity.services(), RuleServices::of(services), "{id}");
        let rule = configured(id);
        for input in [
            Markdown, Prose, Structured, Html, Email, Pdf, Svg, Image, Website,
        ] {
            assert_eq!(
                Runner::asynchronous(input)
                    .validate(std::slice::from_ref(&rule), true)
                    .is_ok(),
                expected.contains(&input),
                "{id} {input:?}"
            );
            assert_eq!(
                Runner::synchronous(input)
                    .validate(std::slice::from_ref(&rule), true)
                    .is_ok(),
                expected.contains(&input) && services.is_empty(),
                "{id} {input:?} sync"
            );
        }
    }
}

/// `supports` reads the derived `InputKind::provides` table; `validate` decides
/// accept/reject through `supports` and owns the hand-written rejection strings.
/// Over every input-kind and configured-rule pair under both runner modes this pins
/// the half `supports` does not: `validate` must agree with `supports` on
/// accept/reject (so a later precondition can't start over-rejecting a supported
/// pair), and every rejection must carry a nonblank reason attributed to the
/// rule. A new input kind or analysis that reaches `provides` but not the
/// rejection-string map then trips here, with a blank or unattributed error,
/// instead of shipping.
#[test]
fn validate_rejects_every_unsupported_pair_with_an_attributed_reason() {
    for descriptor in common::registry().definitions() {
        let identity = descriptor.metadata();
        let rule = configured(identity.id());
        for &input in &InputKind::ALL {
            for (mode, runner) in [
                ("sync", Runner::synchronous(input)),
                ("async", Runner::asynchronous(input)),
            ] {
                assert_rejection_is_explicit(runner, identity, &rule, &format!("{input:?} {mode}"));
            }
        }
    }
}

/// Asserts a single runner classifies one rule consistently with `supports` and,
/// when it rejects, explains why with a reason attributed to that rule. The
/// reference and structured-fields preconditions are satisfied so they do not
/// mask the analysis/provider matrix under test.
fn assert_rejection_is_explicit(
    runner: Runner,
    identity: &omnicaliber_core::rule_definition::Metadata,
    rule: &Rule,
    label: &str,
) {
    let id = identity.id();
    match runner.validate(std::slice::from_ref(rule), true) {
        Ok(()) => assert!(
            runner.supports(identity),
            "{id} {label}: validate accepted a pair supports rejects"
        ),
        Err(err) => {
            assert!(
                !runner.supports(identity),
                "{id} {label}: validate rejected a pair supports accepts"
            );
            assert!(
                !err.reason.trim().is_empty(),
                "{id} {label}: blank rejection reason"
            );
            assert_eq!(
                err.rule, identity.id,
                "{id} {label}: rejection not attributed to the rule"
            );
            assert!(
                !err.to_string().trim().is_empty(),
                "{id} {label}: blank rendered rejection"
            );
        }
    }
}

#[tokio::test]
async fn entry_points_reject_before_remote_work_or_ocr() {
    let schema = configured("omnicaliber/json-schema");
    let invalid = [
        schema,
        common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
    ];
    let report = omnicaliber_core::semantic::lint_async(
        &Document::parse("A sentence."),
        &invalid,
        Services::new(None),
        &omnicaliber_core::cancellation::Cancellation::default(),
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        report.execution_errors()[0]
            .to_string()
            .contains("structured input")
    );
    let report = omnicaliber_core::semantic::lint_prose_async(
        &Document::parse("A sentence."),
        &invalid,
        None,
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        common::lint_html(
            &html::Document::parse("<p>Hi</p>").unwrap(),
            &[common::rule(
                "omnicaliber/unslop-decision-model",
                serde_json::json!({})
            )]
        )
        .is_err()
    );
    let report = lint_image(vec![], &invalid, Some((&NoOcr, "eng")), None).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
}

#[tokio::test]
async fn structured_prose_requires_fields_even_without_records() {
    let selection = structured::Selection::default().compile().unwrap();
    let input = structured::Input::parse_jsonl("");
    let report = execution::lint_structured(
        &input,
        &selection,
        &[common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({}),
        )],
        None,
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        report.execution_errors()[0]
            .to_string()
            .contains("explicit fields")
    );
    let report = execution::lint_structured(
        &input,
        &selection,
        &[configured("omnicaliber/json-schema")],
        None,
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.execution_errors().is_empty());
}

#[test]
fn cli_skips_rules_without_fields_before_credentials() {
    let dir = std::env::temp_dir().join(format!("lint-contract-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("config.json");
    std::fs::write(
        &config,
        r#"{"rules":{"omnicaliber/unslop-decision-model":{}}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("data.json"), "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["check", "--verbose"])
        .args([
            "--config",
            config.to_str().unwrap(),
            "--format",
            "json",
            "data.json",
        ])
        .current_dir(&dir)
        .env_remove("OPENROUTER_API_KEY")
        .env_remove("TYPESAFE_API_KEY")
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("explicit fields"));
}

#[test]
fn synchronous_entry_points_agree_with_preflight_for_every_rule() {
    // Registry-dispatched rules (omnicaliber/no-em-dash et al.) only succeed once their
    // provider is installed; otherwise the entry point fails loudly (internal/183)
    // and would disagree with `supports`. The CLI installs at startup; mirror it.

    let markdown = Document::parse_with_front_matter("---\ntitle: Example\n---\nHello.").unwrap();
    let html = html::Document::parse(
        "<html><head><title>Example</title></head><body>Hello.</body></html>",
    )
    .unwrap();
    let email = omnicaliber_core::artifacts::email::Document::parse(
        "Subject: Example\r\nFrom: a@example.com\r\nTo: b@example.com\r\n\r\nHello.",
    )
    .unwrap();
    for descriptor in common::registry().definitions() {
        let identity = descriptor.metadata();
        let rules = [configured(identity.id())];
        for (kind, result) in [
            (InputKind::Markdown, common::lint(&markdown, &rules)),
            (InputKind::Prose, common::lint_prose(&markdown, &rules)),
            (InputKind::Html, common::lint_html(&html, &rules)),
            (InputKind::Email, common::lint_email(&email, &rules)),
        ] {
            assert_eq!(
                result.is_ok(),
                Runner::synchronous(kind).supports(identity),
                "{} {kind:?}: {result:?}",
                identity.id()
            );
        }
    }
}

struct NoOcr;
impl omnicaliber_core::ocr::OcrBackend for NoOcr {
    fn recognize(
        &self,
        _: &[u8],
        _: &str,
    ) -> Result<omnicaliber_core::artifacts::image::Document, String> {
        panic!("unsupported selection must fail before OCR")
    }
}
