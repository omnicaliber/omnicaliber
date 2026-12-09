//! Selection and composition of independent PDF analyses.
use crate::{
    artifacts::pdf::Document,
    execution::{AnalysisStage, ExecutionError, LocalFailureContext},
    rules::Rule,
};

/// Open a PDF and request the capabilities required by selected rules.
///
/// # Errors
/// Rejects unsupported selections and PDFs that cannot be opened. Capability
/// failures remain in the document for `lint_pdf` to compose with findings.
pub fn prepare_pdf(bytes: &[u8], rules: &[Rule]) -> Result<Document, String> {
    super::applicability::Runner::synchronous(crate::formats::InputKind::Pdf)
        .validate(rules, false, true)
        .map_err(|error| error.to_string())?;
    let capabilities: Vec<_> = rules
        .iter()
        .filter_map(|rule| match rule.executor() {
            super::rule_executor::Executor::Pdf { capability, .. } => Some(*capability),
            _ => None,
        })
        .collect();
    Document::inspect(bytes, &capabilities)
}

/// Evaluate completed PDF analyses and retain failures for every affected rule.
/// Missing analyses are errors, including when the selection differs from preparation.
pub fn lint_pdf(document: &Document, rules: &[Rule]) -> super::run_results::RunReport {
    use super::run_results::{ArtifactAccumulator, Failure, RunReport};
    let mut selected = crate::rules::rule_ids(rules);
    selected.sort_unstable();
    selected.dedup();
    let mut report = ArtifactAccumulator::new(
        "<input>".into(),
        format!("builtin-checks-v1:{selected:?}"),
        selected.iter().map(|id| (*id).to_owned()).collect(),
    );
    report = report
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_evaluation_semantics(super::evaluation_identity(rules));
    report.capture_snapshot(document.snapshot().clone());
    if let Err(error) = super::applicability::Runner::synchronous(crate::formats::InputKind::Pdf)
        .validate(rules, false, true)
    {
        report.fail(Failure {
            extension: "selection".into(),
            message: error.to_string(),
        });
        report.extend_execution_errors([error.to_string().into()]);
        return RunReport::new(vec![report.finish()], false);
    }
    let mut completed = Vec::new();
    for capability in crate::artifacts::pdf::Capability::ALL {
        let affected: Vec<_> = rules
            .iter()
            .filter(|rule| matches!(rule.executor(), super::rule_executor::Executor::Pdf { capability: required, .. } if *required == capability))
            .collect();
        if affected.is_empty() {
            continue;
        }
        let message = match document.analysis(capability) {
            Some(Ok(())) => {
                completed.extend(affected.into_iter().cloned());
                continue;
            }
            Some(Err(error)) => error.clone(),
            None => format!("PDF {capability:?} analysis was not requested"),
        };
        let mut rule_ids: Vec<_> = affected.iter().map(|rule| rule.id().to_owned()).collect();
        rule_ids.sort();
        rule_ids.dedup();
        let mut error = ExecutionError::from(format!("{}: {message}", rule_ids.join(", ")));
        for id in &rule_ids {
            report.fail(Failure {
                extension: id.to_owned(),
                message: error.to_string(),
            });
        }
        error.local = Some(LocalFailureContext {
            artifact: document.snapshot().clone(),
            stage: AnalysisStage::Evaluation,
            rule_ids,
        });
        report.extend_execution_errors([error]);
    }
    let mut seen = std::collections::BTreeSet::new();
    for rule in completed {
        if !seen.insert(rule.id().to_owned()) {
            continue;
        }
        let id = rule.id().to_owned();
        let super::rule_executor::Executor::Pdf { check, .. } = rule.executor() else {
            continue;
        };
        let result = super::rule_executor::attribute(check(document), document, rule.id());
        report.record(
            &id,
            result.findings.iter().map(|finding| {
                super::capture::diagnostic_for(
                    document,
                    finding,
                    rule.metadata().default_severity(),
                )
            }),
        );
        super::capture::errors(&mut report, result.errors);
    }
    RunReport::new(vec![report.finish()], false)
}
