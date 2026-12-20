//! HTML and email runners: format stages plus the shared prose stages.
use super::{
    applicability::Runner,
    rule_executor::{Executor, distinct},
    run_results::RunReport,
};
use crate::{
    artifacts::{
        email, html,
        text::{ProseArtifact, TextSource},
    },
    finding_management::suppressions::Suppressions,
    formats::InputKind,
    rules::{CheckResult, Rule},
};

/// Run HTML structural rules and shared synchronous prose rules together.
/// Failed or unsupported checks remain beside valid findings.
#[must_use]
pub fn lint_html(document: &html::Document<'_>, rules: &[Rule]) -> RunReport {
    let suppressions =
        Suppressions::from_comments(document, document.structure().comments()).for_rules(rules);
    let result = html_checks(document, rules, &suppressions);
    capture(document, rules, result, &suppressions, None)
}

pub(super) async fn lint_html_async(
    document: &html::Document<'_>,
    rules: &[Rule],
    provider: Option<&crate::decisions::OpenRouter>,
) -> RunReport {
    let suppressions =
        Suppressions::from_comments(document, document.structure().comments()).for_rules(rules);
    let (remote, local): (Vec<_>, Vec<_>) = rules
        .iter()
        .cloned()
        .partition(|rule| matches!(rule.executor(), Executor::AsyncProse(_)));
    let mut result = html_checks(document, &local, &suppressions);
    let scoped = provider.map(crate::decisions::OpenRouter::for_artifact);
    let granted = super::Granted::new(super::Services::new(scoped.as_ref()));
    for rule in distinct(&remote) {
        if let Executor::AsyncProse(check) = rule.executor() {
            let output = check(document, granted.to(rule).provider, &suppressions).await;
            result.merge(super::rule_executor::attribute(output, document, rule.id()));
        }
    }
    capture(document, rules, result, &suppressions, provider)
}

fn html_checks(
    document: &html::Document<'_>,
    rules: &[Rule],
    suppressions: &Suppressions,
) -> CheckResult {
    evaluate(
        document,
        InputKind::Html,
        rules,
        suppressions,
        |executor| match executor {
            Executor::Html(check) => Some(check(document, suppressions)),
            Executor::Headings(check) => Some(check(document, document, suppressions)),
            Executor::EmailAddresses(check) => Some(super::rule_executor::email_addresses(
                check.as_ref(),
                document,
                suppressions,
            )),
            _ => None,
        },
    )
}

/// Run selected email policies and synchronous prose rules. Duplicate selections
/// run once; failed checks remain beside valid findings.
#[must_use]
pub fn lint_email(document: &email::Document<'_>, rules: &[Rule]) -> RunReport {
    let suppressions = Suppressions::new(document).for_rules(rules);
    let result = evaluate(
        document,
        InputKind::Email,
        rules,
        &suppressions,
        |executor| match executor {
            Executor::Email(check) => Some(check(document, &suppressions)),
            _ => None,
        },
    );
    capture(document, rules, result, &suppressions, None)
}

/// `stage` evaluates the format's own executors; prose stages are shared.
fn evaluate(
    document: &impl ProseArtifact,
    kind: InputKind,
    rules: &[Rule],
    suppressions: &Suppressions,
    stage: impl Fn(&Executor) -> Option<CheckResult>,
) -> CheckResult {
    let (supported, rejected) = Runner::synchronous(kind).partition(rules);
    let mut output = super::synchronous::evaluate_prose_with(document, &supported, suppressions);
    for (rule, error) in &rejected {
        output.merge(super::rule_executor::attribute(
            super::synchronous::rejected(document, rule, error.to_string()),
            document,
            rule.id(),
        ));
    }
    for rule in distinct(&supported) {
        let result = match rule.executor() {
            // Shared prose stages ran above; the finalizer runs last.
            Executor::Prose(_) | Executor::SuppressionFinalizer(_) => continue,
            executor => {
                stage(executor).unwrap_or_else(|| super::synchronous::unsupported(document, rule))
            }
        };
        output.merge(super::rule_executor::attribute(result, document, rule.id()));
    }

    output
}

fn capture(
    document: &impl TextSource,
    rules: &[Rule],
    mut result: CheckResult,
    suppressions: &Suppressions,
    provider: Option<&crate::decisions::OpenRouter>,
) -> RunReport {
    let planning = provider.is_some_and(crate::decisions::OpenRouter::planning);
    if !planning {
        super::synchronous::finalize_suppressions(&mut result, document, suppressions, rules);
    }
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::identity::run_identities(rules, provider));
    let mut sink = super::capture::CheckSink::new(document, &mut artifact);
    sink.forbidden(suppressions);
    sink.append(result);
    super::capture::finish(artifact, planning)
}
