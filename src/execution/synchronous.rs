//! Synchronous text runners retain each independent check's findings and failures.
use super::{capture::CheckSink, rule_executor::Executor, run_results::RunReport};
use crate::{Document, artifacts::text::ProseArtifact, rules::Rule, suppressions::Suppressions};

/// Evaluate local Markdown rules and retain failures for unsupported selections.
pub fn lint_document_sync(document: &Document<'_>, rules: &[Rule]) -> RunReport {
    let suppressions = Suppressions::new(document);
    let prose = document.prose();
    let prepared = crate::rules::prepare_occurrences(document, rules, &prose);
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = CheckSink::new(document, &mut artifact);
    for error in suppressions.errors() {
        sink.error(error.clone().into());
    }
    let mut complete = suppressions.errors().is_empty();
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Prose(check) => match prepared.for_check(check.as_ref()) {
                Ok(occurrences) => check.evaluate(document, &prose, occurrences, &suppressions),
                Err(error) => super::rule_executor::mapped(Err(error)),
            },
            Executor::Headings(check) => check(document, document, &suppressions),
            Executor::Markdown(check) => check(document, &suppressions),
            Executor::SuppressionFinalizer => continue,
            _ => unsupported(document, rule),
        };
        complete &= sink.append_complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ));
    }
    if complete {
        let mut unused = Vec::new();
        crate::unused_suppression::append(
            &mut unused,
            document,
            &suppressions,
            &crate::rules::rule_ids(rules),
        );
        sink.findings(unused);
    } else {
        sink.append(super::rule_executor::incomplete_finalizer(document, rules));
    }
    super::capture::finish(artifact, false)
}

/// Evaluate local prose rules against an adapter's original evidence.
pub fn lint_prose_sync(document: &impl ProseArtifact, rules: &[Rule]) -> RunReport {
    let suppressions = Suppressions::new(document);
    let prose = document.prose();
    let prepared = crate::rules::prepare_occurrences(document, rules, &prose);
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = CheckSink::new(document, &mut artifact);
    for error in suppressions.errors() {
        sink.error(error.clone().into());
    }
    let mut complete = suppressions.errors().is_empty();
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Prose(check) => match prepared.for_check(check.as_ref()) {
                Ok(occurrences) => check.evaluate(document, &prose, occurrences, &suppressions),
                Err(error) => super::rule_executor::mapped(Err(error)),
            },
            Executor::SuppressionFinalizer => continue,
            _ => unsupported(document, rule),
        };
        complete &= sink.append_complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ));
    }
    if complete {
        let mut unused = Vec::new();
        crate::unused_suppression::append(
            &mut unused,
            document,
            &suppressions,
            &crate::rules::rule_ids(rules),
        );
        sink.findings(unused);
    } else {
        sink.append(super::rule_executor::incomplete_finalizer(document, rules));
    }
    super::capture::finish(artifact, false)
}

fn unsupported(
    document: &impl crate::artifacts::text::TextSource,
    rule: &Rule,
) -> crate::rules::CheckResult {
    let mut error = super::ExecutionError::from(format!(
        "{} requires a different execution capability or asynchronous service",
        rule.id()
    ));
    if let Ok(artifact) = document.original_snapshot() {
        error.local = Some(super::LocalFailureContext {
            artifact,
            stage: super::AnalysisStage::Configuration,
            rule_ids: vec![rule.id().into()],
        });
    }
    crate::rules::CheckResult {
        errors: vec![error],
        ..crate::rules::CheckResult::default()
    }
}
