//! Generic PDF rule execution.
use super::Rule;
use crate::{
    artifacts::{pdf::Document, prose::ProseError},
    execution::{Finding, applicability::Runner},
    formats::InputKind,
};

/// Run PDF checks once each, retaining the adapter's evidence order.
///
/// # Errors
/// Rejects rules for other artifact types and required analyses that failed or
/// were not requested. Use `execution::lint_pdf` to retain partial results.
pub fn lint(document: &Document, rules: &[Rule]) -> Result<Vec<Finding>, ProseError> {
    Runner::synchronous(InputKind::Pdf)
        .validate(rules, false, true)
        .map_err(|error| ProseError(error.reason.into()))?;
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        if let crate::execution::rule_executor::Executor::Pdf { capability, check } =
            rule.executor()
        {
            match document.analysis(*capability) {
                Some(Ok(())) => findings.extend(super::complete(check(document))?),
                Some(Err(_)) => {
                    return Err(ProseError(
                        "required PDF analysis failed; use execution::lint_pdf for partial results"
                            .into(),
                    ));
                }
                None => return Err(ProseError("required PDF analysis was not requested".into())),
            }
        }
    }
    crate::execution::order_findings(&mut findings);
    Ok(findings)
}
