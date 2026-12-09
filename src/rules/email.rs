//! Generic email rule execution.
use super::Rule;
use crate::{
    artifacts::{email::Document, prose::ProseError},
    execution::{Finding, applicability::Runner, rule_executor::Executor},
    formats::InputKind,
    suppressions::Suppressions,
};
use std::collections::HashSet;

/// Run selected email policies and synchronous prose rules. Duplicate selections
/// run once; findings sort by original source position and rule ID.
///
/// # Errors
/// Rejects rules requiring other artifact capabilities or a remote evaluator.
pub fn lint(document: &Document<'_>, rules: &[Rule]) -> Result<Vec<Finding>, ProseError> {
    super::complete(evaluate(document, rules))
}

pub(crate) fn evaluate(document: &Document<'_>, rules: &[Rule]) -> super::CheckResult {
    if let Err(error) = Runner::synchronous(InputKind::Email).validate(rules, false, true) {
        return super::CheckResult {
            errors: vec![error.to_string().into()],
            ..super::CheckResult::default()
        };
    }
    let suppressions = Suppressions::new(document);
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
            Executor::Email(check) => check(document, &suppressions),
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
