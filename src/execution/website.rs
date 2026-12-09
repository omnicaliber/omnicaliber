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
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = super::capture::CheckSink::new(document, &mut artifact);
    let planned = provider.is_some_and(OpenRouter::planning);
    if let Err(error) = Runner::asynchronous(InputKind::Website).validate(rules, false, false) {
        sink.error(error.to_string().into());
    } else {
        let mut seen = std::collections::HashSet::new();
        for rule in rules {
            if !seen.insert(rule.id()) {
                continue;
            }
            if let super::rule_executor::Executor::Website(check) = rule.executor() {
                sink.append(super::rule_executor::attribute(
                    check(document, provider).await,
                    document,
                    rule.id(),
                ));
            }
        }
    }
    super::capture::finish(artifact, planned)
}
