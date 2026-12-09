//! Reference existence policy, independent of lookup strategy.
use crate::rules::CheckResult;
use crate::{
    Document,
    execution::Finding,
    references::{Reference, ReferenceResolver, Resolution, Target},
    suppressions::Suppressions,
};

/// Apply existence and uniqueness policy to references using any resolver.
/// Suppressions affect findings; unavailable checks remain execution failures.
#[must_use]
pub fn check_references(
    rule_id: &'static str,
    document: &Document<'_>,
    from: &Target,
    references: &[Reference],
    resolver: &dyn ReferenceResolver,
) -> CheckResult {
    let mut report = CheckResult::default();
    let suppressions = Suppressions::new(document);
    for reference in references {
        if document.source_text(reference.span.clone()).is_none() {
            report.errors.push("invalid reference source span".into());
            continue;
        }
        let (check_id, message) = match resolver.resolve(&reference.kind, from) {
            Resolution::Resolved(_) => continue,
            Resolution::Unavailable(reason) => {
                report
                    .errors
                    .push(format!("reference at byte {}: {reason}", reference.span.start).into());
                continue;
            }
            Resolution::Missing(target) => (
                "missing",
                format!("reference target does not exist: {target}"),
            ),
            Resolution::Ambiguous(targets) => (
                "ambiguous",
                format!(
                    "reference has multiple targets: {}",
                    targets
                        .iter()
                        .map(|t| format!("{}:{}@{}", t.project, t.path, t.revision))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
        };
        if !suppressions.suppressed(document, rule_id, reference.span.start) {
            report.findings.push(Finding {
                rule_id: crate::rule_id::RuleId::from_static(rule_id),
                check_id: Some(check_id),
                structured: None,
                message,
                span: reference.span.clone(),
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    }
    crate::execution::order_findings(&mut report.findings);
    report
}
