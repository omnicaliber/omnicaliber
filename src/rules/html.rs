//! Generic HTML rule execution.
use super::Rule;
use crate::{
    artifacts::{html::Document, prose::ProseError},
    execution::{Finding, applicability::Runner, rule_executor::Executor},
    formats::InputKind,
    suppressions::Suppressions,
};
use std::collections::HashSet;

/// Run HTML structural rules and shared synchronous prose rules together.
///
/// # Errors
/// Rejects selected rules requiring other artifact capabilities.
pub fn lint(document: &Document<'_>, rules: &[Rule]) -> Result<Vec<Finding>, ProseError> {
    super::complete(evaluate(document, rules))
}

pub(crate) fn evaluate(document: &Document<'_>, rules: &[Rule]) -> super::CheckResult {
    if let Err(error) = Runner::synchronous(InputKind::Html).validate(rules, false, true) {
        return super::CheckResult {
            errors: vec![error.to_string().into()],
            ..super::CheckResult::default()
        };
    }
    let suppressions = Suppressions::from_comments(document, document.structure().comments());
    let prose: Vec<_> = rules
        .iter()
        .filter(|rule| {
            matches!(
                rule.executor(),
                crate::execution::rule_executor::Executor::Prose(_)
                    | crate::execution::rule_executor::Executor::SuppressionFinalizer
            )
        })
        .cloned()
        .collect();
    let mut output = super::evaluate_prose_with(document, &prose, &suppressions);
    let mut seen = HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Html(check) => check(document, &suppressions),
            Executor::Headings(check) => check(document, document, &suppressions),
            _ => continue,
        };
        super::merge(
            &mut output,
            crate::execution::rule_executor::attribute(result, document, rule.id()),
        );
    }
    super::finalize_suppressions(&mut output, document, &suppressions, rules);
    crate::execution::order_findings(&mut output.findings);
    output
}
