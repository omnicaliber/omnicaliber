//! Async dispatch over prepared rule capabilities.
use crate::artifacts::text::ProseArtifact;
use crate::cancellation::Cancellation;
use crate::execution::applicability::Runner;
use crate::execution::rule_executor::Executor;
use crate::formats::InputKind;
use crate::{Document, decisions::OpenRouter, rules::Rule, suppressions::Suppressions};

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
    services: crate::execution::Services<'_>,
    cancel: &Cancellation,
    sink: &mut CheckSink<'_>,
) {
    if let Err(error) = Runner::asynchronous(InputKind::Markdown).validate(rules, false, true) {
        sink.error(error.to_string().into());
        return;
    }
    let scoped = services.provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let suppressions = Suppressions::new(document);
    for error in suppressions.errors() {
        sink.error(error.clone().into());
    }
    let prose = document.prose();
    let prepared = crate::rules::prepare_occurrences(document, rules, &prose);
    let mut complete =
        suppressions.errors().is_empty() && !provider.is_some_and(OpenRouter::planning);
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Prose(check) => match prepared.for_check(check.as_ref()) {
                Ok(occurrences) => check.evaluate(document, &prose, occurrences, &suppressions),
                Err(error) => crate::execution::rule_executor::mapped(Err(error)),
            },
            Executor::Headings(check) => check(document, document, &suppressions),
            Executor::Markdown(check) => check(document, &suppressions),
            Executor::AsyncProse(check) => check(document, provider, &suppressions).await,
            Executor::AsyncMarkdown(check) => {
                check(
                    document,
                    crate::execution::Services {
                        provider,
                        #[cfg(not(target_arch = "wasm32"))]
                        urls: services.urls,
                    },
                    cancel,
                    &suppressions,
                )
                .await
            }
            Executor::SuppressionFinalizer => continue,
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
    if !complete {
        if !provider.is_some_and(OpenRouter::planning) {
            sink.append(crate::execution::rule_executor::incomplete_finalizer(
                document, rules,
            ));
        }
        return;
    }
    let mut unused = Vec::new();
    crate::unused_suppression::append(
        &mut unused,
        document,
        &suppressions,
        &crate::rules::rule_ids(rules),
    );
    sink.findings(unused);
}

/// Run shared local prose rules and optional sentence judgments on any prose artifact.
pub(crate) async fn evaluate_prose(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
    sink: &mut CheckSink<'_>,
) {
    if let Err(error) = Runner::asynchronous(InputKind::Prose).validate(rules, false, true) {
        sink.error(error.to_string().into());
        return;
    }
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let suppressions = Suppressions::new(document);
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
    crate::unused_suppression::append(
        &mut unused,
        document,
        &suppressions,
        &crate::rules::rule_ids(rules),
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
    let prose = document.prose();
    let prepared = crate::rules::prepare_occurrences(document, rules, &prose);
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
                Ok(occurrences) => check.evaluate(document, &prose, occurrences, suppressions),
                Err(error) => crate::execution::rule_executor::mapped(Err(error)),
            },
            Executor::AsyncProse(check) => check(document, provider, suppressions).await,
            Executor::SuppressionFinalizer => continue,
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
    services: crate::execution::Services<'_>,
    cancel: &crate::cancellation::Cancellation,
) -> crate::execution::run_results::RunReport {
    crate::execution::lint_document(document, rules, services, None, cancel).await
}

/// Evaluate prose and retain mapped evidence, failures, and planning state.
pub async fn lint_prose_async(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    provider: Option<&OpenRouter>,
) -> crate::execution::run_results::RunReport {
    let mut artifact = crate::execution::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    evaluate_prose(
        document,
        rules,
        provider,
        &mut CheckSink::new(document, &mut artifact),
    )
    .await;
    crate::execution::capture::finish(artifact, provider.is_some_and(OpenRouter::planning))
}
