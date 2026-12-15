//! Async dispatch over prepared rule capabilities.
use crate::artifacts::text::ProseArtifact;
use crate::cancellation::Cancellation;
use crate::execution::applicability::Runner;
use crate::execution::rule_executor::{Executor, ProjectRelationshipsCheck};
use crate::execution::{Granted, ProjectRelationships, Services};
use crate::formats::InputKind;
use crate::rules::CheckResult;
use crate::{
    artifacts::markdown::Document, decisions::OpenRouter,
    finding_management::suppressions::Suppressions, rules::Rule,
};

use crate::execution::capture::CheckSink;

/// Run local rules and await sentence judgments with bounded pending work.
/// Share one client across documents and rules to coordinate provider traffic.
/// All completed findings survive failures in other sentences.
///
/// `cancel` reaches the network-performing `omnicaliber/url-reachability` rule so a cancelled
/// run drops its in-flight fetches (ADR 0011, ADR 0028); the model-backed checks
/// manage their own provider cancellation.
pub(crate) async fn evaluate_markdown(
    document: &Document<'_>,
    rules: &[Rule],
    services: Services<'_>,
    cancel: &Cancellation,
    sink: &mut CheckSink<'_>,
    body: Option<Suppressions>,
) {
    if let Err(error) = Runner::asynchronous(InputKind::Markdown).validate(rules, true) {
        sink.error(error.to_string().into());
        return;
    }
    let scoped = services.provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let planning = provider.is_some_and(OpenRouter::planning);
    let granted = Granted::new(Services {
        provider,
        ..services
    });
    let embedded = body.is_some();
    let suppressions =
        body.unwrap_or_else(|| crate::execution::markdown_suppressions(document, rules));
    if !embedded {
        sink.forbidden(&suppressions);
    }
    let mistakes = crate::execution::capture::mistakes_for(document, &suppressions, rules);
    let mut complete = mistakes.is_empty() && !planning;
    for error in mistakes {
        sink.error(error);
    }
    let prose = document.prose();
    sink.unread(&prose, rules);
    let prepared = crate::execution::synchronous::prepare_occurrences(document, rules, &prose);
    for rule in crate::execution::rule_executor::distinct(rules) {
        let result = match rule.executor() {
            Executor::Prose(check) => crate::execution::synchronous::evaluate_prose_check(
                check.as_ref(),
                document,
                &prose,
                &prepared,
                &suppressions,
            ),
            Executor::Headings(check) => check(document, document, &suppressions),
            Executor::EmailAddresses(check) => crate::execution::rule_executor::email_addresses(
                check.as_ref(),
                document,
                &suppressions,
            ),
            Executor::Markdown(check) => check(document, &suppressions),
            Executor::AsyncProse(check) => {
                check(document, granted.to(rule).provider, &suppressions).await
            }
            Executor::AsyncMarkdown(_) if granted.unplanned(rule) => CheckResult::default(),
            Executor::AsyncMarkdown(check) => {
                check(
                    document,
                    Services {
                        // Only the project stage may read other files (ADR 0059).
                        project: None,
                        ..granted.to(rule)
                    },
                    cancel,
                    &suppressions,
                )
                .await
            }
            Executor::ProjectRelationships(check) => relationships(
                check.as_ref(),
                document,
                granted.to(rule).project,
                &suppressions,
            ),
            Executor::SuppressionFinalizer(_) => continue,
            _ => {
                complete = false;
                sink.error(format!("{}: missing Markdown execution stage", rule.id()).into());
                continue;
            }
        };
        complete &= sink.append_complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ));
    }
    if embedded {
        return;
    }
    if !complete {
        if !planning {
            sink.append(crate::execution::rule_executor::incomplete_finalizer(
                document, rules,
            ));
        }
        return;
    }
    let mut unused = Vec::new();
    crate::finding_management::unused_suppression::append(
        &mut unused,
        document,
        &suppressions,
        &crate::rules::rule_ids(rules),
        crate::execution::rule_executor::other_stage(rules),
    );
    sink.findings(unused);
}

/// Run a project-relationship check, or report why its inputs are unusable.
fn relationships(
    check: &ProjectRelationshipsCheck,
    document: &Document<'_>,
    project: Option<Result<ProjectRelationships<'_>, &str>>,
    suppressions: &Suppressions,
) -> CheckResult {
    let error = match project {
        Some(Ok(project)) if project.references.describes(document.source()) => {
            return check(document, project, suppressions);
        }
        Some(Ok(_)) => "the reference overlay describes a different snapshot".into(),
        Some(Err(reason)) => crate::execution::unavailable_project(reason),
        None => crate::execution::unavailable_project(
            "the host supplied no project inputs, or none of their projects contains this document",
        ),
    };
    CheckResult {
        errors: vec![error.into()],
        ..CheckResult::default()
    }
}

/// Run shared local prose rules and optional sentence judgments on any prose artifact.
pub(crate) async fn evaluate_prose(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
    sink: &mut CheckSink<'_>,
) {
    if let Err(error) = Runner::asynchronous(InputKind::Prose).validate(rules, true) {
        sink.error(error.to_string().into());
        return;
    }
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let suppressions = Suppressions::new(document).for_rules(rules);
    sink.forbidden(&suppressions);
    let complete = lint_prose_async_with(document, rules, provider, &suppressions, sink).await;
    if !complete && !provider.is_some_and(OpenRouter::planning) {
        sink.append(crate::execution::rule_executor::incomplete_finalizer(
            document, rules,
        ));
    }
    if !complete || provider.is_some_and(OpenRouter::planning) {
        return;
    }
    let mut unused = Vec::new();
    crate::finding_management::unused_suppression::append(
        &mut unused,
        document,
        &suppressions,
        &crate::rules::rule_ids(rules),
        crate::execution::rule_executor::other_stage(rules),
    );
    sink.findings(unused);
}

/// Evaluate prose stages against shared invocation state without finalizing suppressions.
pub(crate) async fn lint_prose_async_with(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
    suppressions: &Suppressions,
    sink: &mut CheckSink<'_>,
) -> bool {
    let granted = Granted::new(Services::new(provider));
    let prose = document.prose();
    sink.unread(&prose, rules);
    let prepared = crate::execution::synchronous::prepare_occurrences(document, rules, &prose);
    let mistakes = crate::execution::capture::mistakes_for(document, suppressions, rules);
    let mut complete = mistakes.is_empty();
    for error in mistakes {
        sink.error(error);
    }
    for rule in crate::execution::rule_executor::distinct(rules) {
        let result = match rule.executor() {
            Executor::Prose(check) => crate::execution::synchronous::evaluate_prose_check(
                check.as_ref(),
                document,
                &prose,
                &prepared,
                suppressions,
            ),
            Executor::AsyncProse(check) => {
                check(document, granted.to(rule).provider, suppressions).await
            }
            Executor::SuppressionFinalizer(_) => continue,
            _ => {
                complete = false;
                sink.error(format!("{}: missing prose execution stage", rule.id()).into());
                continue;
            }
        };
        complete &= sink.append_complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ));
    }
    complete
}

/// Evaluate Markdown rules and finalize evidence and execution state.
pub async fn lint_async(
    document: &Document<'_>,
    rules: &[Rule],
    services: Services<'_>,
    cancel: &crate::cancellation::Cancellation,
) -> crate::execution::run_results::RunReport {
    crate::execution::lint_document(document, rules, services, cancel).await
}

/// Evaluate prose and retain mapped evidence, failures, and planning state.
pub async fn lint_prose_async(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> crate::execution::run_results::RunReport {
    let mut artifact = crate::execution::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(crate::execution::identity::run_identities(rules, provider));
    evaluate_prose(
        document,
        rules,
        provider,
        &mut CheckSink::new(document, &mut artifact),
    )
    .await;
    crate::execution::capture::finish(artifact, provider.is_some_and(OpenRouter::planning))
}
