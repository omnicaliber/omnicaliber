//! SVG markup policies and optional rendered-image judgments.
use super::{
    applicability::Runner,
    capture::CheckSink,
    rule_executor::{Executor, distinct},
    run_results::RunReport,
};
use crate::{
    artifacts::svg::Document, decisions::OpenRouter,
    finding_management::suppressions::Suppressions, formats::InputKind, rules::Rule,
};

/// Run markup and extracted-text rules, retaining local findings if vision fails.
/// Planning remains explicit in the shared run result.
pub async fn lint_svg(
    document: &Document<'_>,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> RunReport {
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::identity::run_identities(rules, provider));
    let mut sink = CheckSink::new(document, &mut artifact);
    let planning = provider.is_some_and(OpenRouter::planning);
    let (supported, rejected) = Runner::asynchronous(InputKind::Svg).partition(rules);
    for (rule, error) in &rejected {
        sink.append(super::rule_executor::attribute(
            super::synchronous::rejected(document, rule, error.to_string()),
            document,
            rule.id(),
        ));
    }
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let granted = super::Granted::new(super::Services::new(provider));
    let prose: Vec<_> = supported
        .iter()
        .filter(|rule| {
            matches!(
                rule.executor(),
                Executor::Prose(_) | Executor::AsyncProse(_) | Executor::SuppressionFinalizer(_)
            )
        })
        .cloned()
        .collect();
    let suppressions = Suppressions::new(document).for_rules(rules);
    sink.forbidden(&suppressions);
    let mut complete = crate::semantic::lint_prose_async_with(
        document,
        &prose,
        provider,
        &suppressions,
        &mut sink,
    )
    .await
        && !planning
        && rejected.is_empty();
    for rule in distinct(&supported) {
        let result = match rule.executor() {
            Executor::Svg(check) => check(document, &suppressions),
            Executor::AsyncSvg(check) => {
                check(document, granted.to(rule).provider, &suppressions).await
            }
            _ => continue,
        };
        complete &=
            sink.append_complete(super::rule_executor::attribute(result, document, rule.id()));
    }
    let mut unused = Vec::new();
    if complete {
        crate::finding_management::unused_suppression::append(
            &mut unused,
            document,
            &suppressions,
            &crate::rules::rule_ids(rules),
            crate::execution::rule_executor::other_stage(rules),
        );
    }
    sink.findings(unused);
    if !complete && !planning {
        sink.append(super::rule_executor::incomplete_finalizer(document, rules));
    }
    super::capture::finish(artifact, planning)
}
