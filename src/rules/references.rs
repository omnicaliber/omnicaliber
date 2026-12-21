//! Reference existence policy, independent of lookup strategy.
use crate::rules::CheckResult;
use crate::{
    artifacts::markdown::Document,
    execution::Finding,
    finding_management::suppressions::Suppressions,
    references::{ArtifactRef, Reference, ReferenceKind, ReferenceResolver, Resolution},
};

/// Apply existence and uniqueness policy to references using any resolver.
/// Suppressions affect findings and record which directives were used, so
/// pass the document's shared suppressions. Unavailable checks remain
/// execution failures.
#[must_use]
pub fn check_references(
    rule_id: &'static str,
    document: &Document<'_>,
    from: &ArtifactRef,
    references: &[Reference],
    resolver: &dyn ReferenceResolver,
    suppressions: &Suppressions,
) -> CheckResult {
    let mut report = CheckResult::default();
    for reference in references {
        if document.source_text(reference.span.clone()).is_none() {
            report.errors.push("invalid reference source span".into());
            continue;
        }
        let (finding_code, message) = match resolver.resolve(&reference.kind, from) {
            Resolution::Directory { project, path } if reference.image => (
                "missing",
                format!("image target is a directory: {project}:{path}"),
            ),
            Resolution::Resolved(_) | Resolution::Directory { .. } => continue,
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
            Resolution::MissingFragment(reason) => (
                "missing-fragment",
                format!("reference fragment does not exist: {reason}"),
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
                finding_code: Some(finding_code.into()),
                reference_type: match &reference.kind {
                    ReferenceKind::Path { reference_type, .. }
                    | ReferenceKind::Symbol { reference_type, .. } => Some(reference_type.clone()),
                    ReferenceKind::File(_) => None,
                },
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
