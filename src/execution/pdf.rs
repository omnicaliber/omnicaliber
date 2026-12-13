//! Selection and composition of independent PDF analyses.
use crate::{
    artifacts::pdf::Document,
    execution::{AnalysisStage, ExecutionError, LocalFailureContext},
    rules::Rule,
};

/// Open a PDF and request the capabilities required by selected rules.
///
/// # Errors
/// Rejects PDFs that cannot be opened. Capability failures remain in the
/// document, and `lint_pdf` fails unsupported rules individually.
pub fn prepare_pdf(bytes: &[u8], rules: &[Rule]) -> Result<Document, String> {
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
        "builtin-checks-v1",
        rules
            .iter()
            .map(|rule| rule.rule_id().clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    );
    report = report
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::evaluation_identities(rules));
    report.capture_snapshot(document.snapshot().clone());
    let (supported, rejected) =
        super::applicability::Runner::synchronous(crate::formats::InputKind::Pdf).partition(rules);
    for (rule, error) in rejected {
        report.fail(Failure::rule(rule.rule_id().clone(), error.to_string()));
        let mut error = ExecutionError::from(error.to_string());
        error.local = Some(LocalFailureContext {
            artifact: document.snapshot().clone(),
            stage: AnalysisStage::Configuration,
            rule_ids: vec![rule.id().to_owned()],
        });
        report.extend_execution_errors([error]);
    }
    let mut completed = Vec::new();
    for capability in crate::artifacts::pdf::Capability::ALL {
        let affected: Vec<_> = supported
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
        let mut rule_ids: Vec<_> = affected.iter().map(|rule| rule.rule_id().clone()).collect();
        rule_ids.sort();
        rule_ids.dedup();
        let names: Vec<_> = rule_ids.iter().map(ToString::to_string).collect();
        let mut error = ExecutionError::from(format!("{}: {message}", names.join(", ")));
        for id in rule_ids {
            report.fail(Failure::rule(id, error.to_string()));
        }
        error.local = Some(LocalFailureContext {
            artifact: document.snapshot().clone(),
            stage: AnalysisStage::Evaluation,
            rule_ids: names,
        });
        report.extend_execution_errors([error]);
    }
    for rule in super::rule_executor::distinct(&completed) {
        let id = rule.rule_id().clone();
        let super::rule_executor::Executor::Pdf { check, .. } = rule.executor() else {
            continue;
        };
        let result = super::rule_executor::attribute(check(document), document, rule.id());
        let fragments =
            super::capture::Fragments::new(crate::artifacts::text::TextSource::source(document));
        report.record(
            &id,
            result.findings.iter().map(|finding| {
                super::capture::diagnostic_from(
                    &fragments,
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
