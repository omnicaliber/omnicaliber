//! Normal rule execution over captured image alternatives and verified pixels.
use super::applicability::Runner;
use crate::formats::InputKind;
use crate::{artifacts::website::Document, decisions::OpenRouter, rules::Rule};

/// Run selected website rules with the shared decision provider.
/// Omissions stay in the input inventory; uncertainty and capture failures remain errors.
/// Planning returns no evaluated semantic judgments.
pub async fn lint(
    document: &Document,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> super::run_results::RunReport {
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(crate::execution::identity::run_identities(rules, provider));
    let mut sink = super::capture::CheckSink::new(document, &mut artifact);
    let planned = provider.is_some_and(OpenRouter::planning);
    if let Err(error) = Runner::asynchronous(InputKind::Website).validate(rules, false) {
        sink.error(error.to_string().into());
    } else {
        let granted = super::Granted::new(super::Services::new(provider));
        for rule in super::rule_executor::distinct(rules) {
            if let super::rule_executor::Executor::Website(check) = rule.executor() {
                sink.append(super::rule_executor::attribute(
                    check(document, granted.to(rule).provider).await,
                    document,
                    rule.id(),
                ));
            }
        }
    }
    super::capture::finish(artifact, planned)
}
