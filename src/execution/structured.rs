//! Schema and prose checks over selected structured records.
use super::applicability::Runner;
use crate::formats::InputKind;
use crate::{
    artifacts::{
        evidence::Snapshot,
        structured::{CompiledSelection, Input},
        text::TextSource,
    },
    decisions::OpenRouter,
    execution::{AnalysisStage, ExecutionError, LocalFailureContext},
    finding_management::suppressions::Suppressions,
    rules::{CheckResult, Rule, collection::CollectionCheck, record::RecordCheck},
};

/// Run schema checks per record and prose checks per selected string.
/// Selection/identity errors are checked before any remote judgments run.
/// So is a record selector whose path isn't in the input.
/// A field selector that matches nothing in the input fails any prose rules, but
/// keeps findings from the other selectors and rules.
/// A planning provider returns a planned outcome, never evaluated success.
pub async fn lint_structured(
    input: &Input<'_>,
    selection: &CompiledSelection,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> super::run_results::RunReport {
    lint_structured_with(input, selection, rules, &[], provider).await
}

/// Run built-in checks and trusted, code-written record rules over one selection.
/// Shared selection failures prevent all checks; per-record errors preserve other results.
pub async fn lint_structured_with(
    input: &Input<'_>,
    selection: &CompiledSelection,
    rules: &[Rule],
    checks: &[&dyn RecordCheck],
    provider: Option<&OpenRouter>,
) -> super::run_results::RunReport {
    lint_structured_with_collection(input, selection, rules, checks, &[], provider).await
}

/// Run checks over individual records and the entire selected population.
/// Every invocation recomputes collection results; errors never certify uniqueness.
pub async fn lint_structured_with_collection(
    input: &Input<'_>,
    selection: &CompiledSelection,
    rules: &[Rule],
    checks: &[&dyn RecordCheck],
    collection_checks: &[&dyn CollectionCheck],
    provider: Option<&OpenRouter>,
) -> super::run_results::RunReport {
    use super::capture::{CheckSink, Fragments};

    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let snapshot = Snapshot::new(input.source().as_bytes());
    let selected: Vec<_> = crate::rules::rule_ids(rules)
        .into_iter()
        .chain(checks.iter().map(|check| check.id()))
        .chain(collection_checks.iter().map(|check| check.id()))
        .collect();
    let mut artifact = super::capture::begin(input, &selected)
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(super::identity::structured_identities(
            rules, provider, selection,
        ));
    let checks: Vec<_> = checks
        .iter()
        .copied()
        .filter(|check| external_callback(check.id(), &mut artifact))
        .collect();
    let collection_checks: Vec<_> = collection_checks
        .iter()
        .copied()
        .filter(|check| external_callback(check.id(), &mut artifact))
        .collect();
    let local_error = |message: String, stage| {
        let mut error = ExecutionError::from(message);
        error.local = Some(LocalFailureContext {
            artifact: snapshot.clone(),
            stage,
            rule_ids: selected.iter().map(|id| (*id).to_owned()).collect(),
        });
        error
    };
    super::capture::errors(
        &mut artifact,
        input
            .errors()
            .iter()
            .cloned()
            .map(|message| local_error(message, AnalysisStage::Parsing)),
    );
    if let Err(error) =
        Runner::asynchronous(InputKind::Structured).validate(rules, selection.has_fields())
    {
        super::capture::errors(
            &mut artifact,
            [local_error(error.to_string(), AnalysisStage::Configuration)],
        );
        return super::capture::finish(artifact, provider.is_some_and(OpenRouter::planning));
    }
    let suppressions = directives(input, rules, &mut artifact);
    let filter = |result| filter_findings(input, &suppressions, result);
    match input.records_at_existing_path(selection) {
        Err(error) => super::capture::errors(
            &mut artifact,
            [local_error(error, AnalysisStage::Selection)],
        ),
        Ok(records) => {
            let fragments = std::sync::Arc::new(Fragments::new(input.source()));
            let prose_rules = field_rules(rules);
            record_targets(&mut artifact, rules, &prose_rules, &records);
            super::capture::errors(
                &mut artifact,
                unmatched_fields(input, selection, &records, &prose_rules, &snapshot),
            );
            collection_results(
                &records,
                rules,
                &collection_checks,
                &snapshot,
                &filter,
                &mut CheckSink::sharing(input, &mut artifact, &fragments),
            );
            for record in records {
                record_results(
                    &record,
                    rules,
                    &checks,
                    &snapshot,
                    &filter,
                    &mut CheckSink::sharing(input, &mut artifact, &fragments),
                );
                for field in &record.fields {
                    field_prose(
                        field,
                        &prose_rules,
                        &suppressions,
                        provider,
                        &snapshot,
                        &mut artifact,
                        &fragments,
                    )
                    .await;
                }
            }
        }
    }
    super::capture::finish(artifact, provider.is_some_and(OpenRouter::planning))
}

fn record_targets(
    artifact: &mut super::run_results::ArtifactAccumulator,
    rules: &[Rule],
    prose_rules: &[Rule],
    records: &[crate::artifacts::structured::Record<'_>],
) {
    if records.iter().all(|record| record.fields.is_empty()) {
        for rule in prose_rules {
            artifact
                .empty_targets
                .insert(rule.rule_id().clone(), "no selected fields");
        }
    }
    if records.is_empty() {
        for rule in rules {
            if matches!(rule.executor(), super::rule_executor::Executor::Record(_)) {
                artifact
                    .empty_targets
                    .insert(rule.rule_id().clone(), "no selected records");
            }
        }
    }
}

fn field_rules(rules: &[Rule]) -> Vec<Rule> {
    rules
        .iter()
        .filter(|rule| rule.metadata().analysis() == crate::rules::catalog::Analysis::Prose)
        .cloned()
        .collect()
}

fn filter_findings(
    input: &Input<'_>,
    suppressions: &Suppressions,
    mut result: CheckResult,
) -> CheckResult {
    result.findings.retain(|finding| {
        !suppressions.suppressed(input, finding.rule_id.as_str(), finding.span.start)
    });
    result
}

fn directives(
    input: &Input<'_>,
    rules: &[Rule],
    artifact: &mut super::run_results::ArtifactAccumulator,
) -> Suppressions {
    use super::capture::CheckSink;
    let comments = if input.is_yaml() && input.source().contains("omnicaliber-") {
        match super::source_text::native_comments(crate::formats::Format::Yaml, input.source()) {
            Ok(comments) => comments.all(),
            Err(error) => {
                CheckSink::new(input, artifact).error(error.into());
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let suppressions = Suppressions::from_comments(input, comments).for_rules(rules);
    for error in super::capture::mistakes_for(input, &suppressions, rules) {
        CheckSink::new(input, artifact).error(error);
    }
    CheckSink::new(input, artifact).forbidden(&suppressions);
    suppressions.for_embedded(Vec::new())
}

/// Only prose rules read fields, so an unmatched selector leaves the other rules
/// complete, and means nothing when no prose rule runs.
fn unmatched_fields(
    input: &Input<'_>,
    selection: &CompiledSelection,
    records: &[crate::artifacts::structured::Record<'_>],
    prose_rules: &[Rule],
    snapshot: &Snapshot,
) -> Vec<ExecutionError> {
    if prose_rules.is_empty() {
        return Vec::new();
    }
    input
        .unmatched_fields(selection, records)
        .into_iter()
        .map(|message| {
            let mut error = ExecutionError::from(message);
            error.local = Some(LocalFailureContext {
                artifact: snapshot.clone(),
                stage: AnalysisStage::Selection,
                rule_ids: prose_rules
                    .iter()
                    .map(|rule| rule.id().to_owned())
                    .collect(),
            });
            error
        })
        .collect()
}

/// Run prose rules over one selected field.
async fn field_prose<'a>(
    field: &'a crate::artifacts::structured::Field<'_>,
    rules: &[Rule],
    suppressions: &Suppressions,
    provider: Option<&OpenRouter>,
    snapshot: &Snapshot,
    artifact: &mut super::run_results::ArtifactAccumulator,
    fragments: &std::sync::Arc<super::capture::Fragments<'a>>,
) {
    for rule in rules {
        let mut sink = super::capture::CheckSink::sharing(field, artifact, fragments).for_field(
            &field.address,
            snapshot,
            rule.id(),
        );
        crate::semantic::lint_prose_async_with(
            field,
            std::slice::from_ref(rule),
            provider,
            suppressions,
            &mut sink,
        )
        .await;
    }
}

fn external_callback(id: &str, artifact: &mut super::run_results::ArtifactAccumulator) -> bool {
    match crate::rule_id::RuleId::external(id) {
        Ok(_) => true,
        Err(message) => {
            // Capture already records malformed IDs; reserved scope needs its own failure.
            if let Ok(id) = crate::rule_id::RuleId::new(id) {
                artifact.fail(super::run_results::Failure::rule(id, message));
            }
            false
        }
    }
}

fn collection_results(
    records: &[crate::artifacts::structured::Record<'_>],
    rules: &[Rule],
    checks: &[&dyn CollectionCheck],
    artifact: &Snapshot,
    filter: &impl Fn(CheckResult) -> CheckResult,
    sink: &mut super::capture::CheckSink<'_>,
) {
    for rule in rules {
        if let super::rule_executor::Executor::Collection(check) = rule.executor() {
            let mut report = super::rule_executor::bind_identity(check(records), rule.id());
            for error in &mut report.errors {
                error.local = Some(LocalFailureContext {
                    artifact: artifact.clone(),
                    stage: AnalysisStage::Evaluation,
                    rule_ids: vec![rule.id().to_owned()],
                });
            }
            sink.append(filter(report));
        }
    }
    for check in checks {
        let mut report = super::rule_executor::bind_identity(check.check(records), check.id());
        for error in &mut report.errors {
            error.local = Some(LocalFailureContext {
                artifact: artifact.clone(),
                stage: AnalysisStage::Evaluation,
                rule_ids: vec![check.id().to_owned()],
            });
        }
        sink.append(filter(report));
    }
}

fn record_results(
    record: &crate::artifacts::structured::Record<'_>,
    rules: &[Rule],
    checks: &[&dyn RecordCheck],
    artifact: &Snapshot,
    filter: &impl Fn(CheckResult) -> CheckResult,
    sink: &mut super::capture::CheckSink<'_>,
) {
    for rule in rules {
        if let Some(result) = builtin_record(rule, record) {
            sink.append(filter(record_result(result, rule.id(), record, artifact)));
        }
    }
    for check in checks {
        sink.append(filter(record_result(
            check.check(record),
            check.id(),
            record,
            artifact,
        )));
    }
}

/// Attribute a check's output to its rule, and name the record in each error.
fn record_result(
    report: CheckResult,
    id: &str,
    record: &crate::artifacts::structured::Record<'_>,
    artifact: &Snapshot,
) -> CheckResult {
    let mut report = super::rule_executor::bind_identity(report, id);
    for error in &mut report.errors {
        error.message = format!("{}: {}", record.label(), error.message);
        error.local = Some(LocalFailureContext {
            artifact: artifact.clone(),
            stage: AnalysisStage::Evaluation,
            rule_ids: vec![id.to_owned()],
        });
    }
    report
}

fn builtin_record(
    rule: &Rule,
    record: &crate::artifacts::structured::Record<'_>,
) -> Option<CheckResult> {
    match rule.executor() {
        super::rule_executor::Executor::Record(check) => Some(check(record)),
        _ => None,
    }
}
