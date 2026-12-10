//! Explicit full-suite composition for integration tests.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of these helpers"
)]

use omnicaliber_core::{
    Document,
    artifacts::text::ProseArtifact,
    execution::run_results::{Diagnostic, RunReport},
    rule_definition::Registry,
    rules::Rule,
};

/// Findings of a run with no failures, or every failure message.
pub(crate) type Findings = Result<Vec<Diagnostic>, Vec<String>>;

/// Split a report for tests that assert either findings or failures.
pub(crate) fn findings(report: RunReport) -> Findings {
    let failures: Vec<String> = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|failure| format!("{}: {}", failure.extension, failure.message))
        .collect();
    if !failures.is_empty() {
        return Err(failures);
    }
    Ok(report
        .into_artifacts()
        .into_iter()
        .flat_map(|artifact| artifact.findings().to_vec())
        .collect())
}

pub(crate) fn lint(document: &Document<'_>, rules: &[Rule]) -> Findings {
    findings(omnicaliber_core::execution::lint_document_sync(
        document, rules,
    ))
}

pub(crate) fn lint_prose(document: &dyn ProseArtifact, rules: &[Rule]) -> Findings {
    findings(omnicaliber_core::execution::lint_prose_sync(
        document, rules,
    ))
}

pub(crate) fn lint_html(
    document: &omnicaliber_core::artifacts::html::Document<'_>,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_html(document, rules))
}

pub(crate) fn lint_email(
    document: &omnicaliber_core::artifacts::email::Document<'_>,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_email(document, rules))
}

pub(crate) fn lint_pdf(
    document: &omnicaliber_core::artifacts::pdf::Document,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_pdf(document, rules))
}

/// Local SVG checks complete without awaiting any service.
pub(crate) fn lint_svg(
    document: &omnicaliber_core::artifacts::svg::Document<'_>,
    rules: &[Rule],
) -> Findings {
    let mut run = std::pin::pin!(omnicaliber_core::execution::lint_svg(document, rules, None));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(report) = std::future::Future::poll(run.as_mut(), &mut context)
    else {
        panic!("local SVG checks do not await");
    };
    findings(report)
}

/// Uncaptured findings from shared prose checks, for tests of APIs that consume
/// rule-local `Finding`s (baselines, grounding, reporting). Panics on failures.
pub(crate) fn raw_prose(
    document: &dyn ProseArtifact,
    rules: &[Rule],
) -> Vec<omnicaliber_core::execution::Finding> {
    use omnicaliber_core::{
        execution::rule_executor::Executor, finding_management::suppressions::Suppressions,
    };
    let prose = document.prose();
    let suppressions = Suppressions::new(document);
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rule in rules.iter().filter(|rule| seen.insert(rule.id())) {
        let Executor::Prose(check) = rule.executor() else {
            panic!("{} is not a shared prose check", rule.id());
        };
        let occurrences: Vec<_> = check.occurrence_policy().map_or_else(Vec::new, |policy| {
            prose
                .find(policy.pattern)
                .unwrap_or_else(|error| panic!("{error}"))
                .into_iter()
                .filter(|occurrence| policy.eligible(document, occurrence))
                .collect()
        });
        let result = check.evaluate(document, &prose, &occurrences, &suppressions);
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        findings.extend(result.findings);
    }
    omnicaliber_core::execution::order_findings(&mut findings);
    findings
}

/// Primary source-byte span of a diagnostic.
pub(crate) trait Primary {
    fn span(&self) -> std::ops::Range<usize>;
}
impl Primary for omnicaliber_core::execution::Finding {
    fn span(&self) -> std::ops::Range<usize> {
        self.span.clone()
    }
}
impl Primary for Diagnostic {
    fn span(&self) -> std::ops::Range<usize> {
        self.fragments[0].span.clone()
    }
}

pub(crate) fn registry() -> &'static Registry {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        Registry::new(
            omnicaliber_core::rules::suite()
                .into_iter()
                .chain(rules_standard::suite())
                .chain(rules_unslop::suite()),
        )
        .unwrap_or_else(|error| panic!("invalid test suite: {error}"))
    })
}

pub(crate) fn rule(id: &str, options: serde_json::Value) -> Rule {
    registry()
        .configure(id, options)
        .unwrap_or_else(|error| panic!("invalid test rule {id}: {error}"))
}

pub(crate) fn frequency(maximum: f64) -> Result<Rule, String> {
    registry().configure(
        "omnicaliber/em-dash-frequency",
        serde_json::json!({"max_per_1000_words": maximum}),
    )
}

pub(crate) fn html(rule: rules_standard::evaluation::html::HtmlRule) -> Rule {
    use rules_standard::evaluation::html::HtmlRule;
    let options = match rule {
        HtmlRule::TitleLength(limit) | HtmlRule::DescriptionLength(limit) => {
            serde_json::json!({"max_chars": limit.maximum()})
        }
        _ => serde_json::json!({}),
    };
    self::rule(rule.id(), options)
}

pub(crate) fn email(rule: rules_standard::evaluation::email::EmailRule) -> Rule {
    self::rule(rule.id(), serde_json::json!({}))
}
