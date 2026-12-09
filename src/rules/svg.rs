//! SVG markup policies and optional rendered-image judgments.
use crate::execution::applicability::Runner;
use crate::execution::rule_executor::Executor;
use crate::formats::InputKind;
use crate::{
    artifacts::svg::Document, decisions::OpenRouter, execution::Finding, rules::Rule,
    suppressions::Suppressions,
};
use std::collections::HashSet;

/// Run markup and extracted-text rules, retaining local findings if vision fails.
/// Planning remains explicit in the shared run result.
pub async fn lint_async(
    document: &Document<'_>,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> crate::execution::run_results::RunReport {
    let mut artifact = crate::execution::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = crate::execution::capture::CheckSink::new(document, &mut artifact);
    if let Err(error) = Runner::asynchronous(InputKind::Svg).validate(rules, false, true) {
        sink.error(error.to_string().into());
        return crate::execution::capture::finish(
            artifact,
            provider.is_some_and(OpenRouter::planning),
        );
    }
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let prose: Vec<_> = rules
        .iter()
        .filter(|rule| {
            matches!(
                rule.executor(),
                crate::execution::rule_executor::Executor::Prose(_)
                    | crate::execution::rule_executor::Executor::AsyncProse(_)
                    | crate::execution::rule_executor::Executor::SuppressionFinalizer
            )
        })
        .cloned()
        .collect();
    let suppressions = Suppressions::new(document);
    let mut complete = crate::semantic::lint_prose_async_with(
        document,
        &prose,
        provider,
        &suppressions,
        &mut sink,
    )
    .await
        && !provider.is_some_and(OpenRouter::planning);
    let mut seen = HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Svg(check) => check(document, &suppressions),
            Executor::AsyncSvg(check) => check(document, provider, &suppressions).await,
            _ => continue,
        };
        complete &= sink.append_complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ));
    }
    let mut unused = Vec::new();
    if complete {
        crate::unused_suppression::append(
            &mut unused,
            document,
            &suppressions,
            &crate::rules::rule_ids(rules),
        );
    }
    sink.findings(unused);
    if !complete && !provider.is_some_and(OpenRouter::planning) {
        sink.append(crate::execution::rule_executor::incomplete_finalizer(
            document, rules,
        ));
    }
    crate::execution::capture::finish(artifact, provider.is_some_and(OpenRouter::planning))
}

/// Evaluate selected markup policies with source spans and comment suppressions.
///
/// # Errors
/// Rejects unsupported stages or failed evaluations.
pub fn lint_markup(
    document: &Document<'_>,
    rules: &[Rule],
) -> Result<Vec<Finding>, crate::ProseError> {
    Runner::svg_markup()
        .validate(rules, false, true)
        .map_err(|error| crate::ProseError(error.reason.into()))?;
    let suppressions = Suppressions::new(document);
    if !suppressions.errors().is_empty() {
        return Err(crate::ProseError("invalid suppression directive".into()));
    }
    let mut findings = Vec::new();
    let mut seen = HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        if let crate::execution::rule_executor::Executor::Svg(check) = rule.executor() {
            findings.extend(super::complete(
                crate::execution::rule_executor::attribute(
                    check(document, &suppressions),
                    document,
                    rule.id(),
                ),
            )?);
        }
    }
    let mut result = super::CheckResult {
        findings,
        ..super::CheckResult::default()
    };
    super::finalize_suppressions(&mut result, document, &suppressions, rules);
    crate::execution::order_findings(&mut result.findings);
    super::complete(result)
}
