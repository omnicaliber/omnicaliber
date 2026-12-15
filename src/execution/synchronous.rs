//! Synchronous text runners retain each independent check's findings and failures.
use super::{
    capture::CheckSink,
    rule_executor::{Executor, distinct},
    run_results::RunReport,
};
use crate::{
    artifacts::markdown::Document,
    artifacts::{
        prose::{Occurrence, ProseError, ProseView},
        text::{ProseArtifact, TextSource},
    },
    finding_management::suppressions::Suppressions,
    rule_definition::ProseCheck,
    rules::{CheckResult, Rule},
};

pub(crate) struct OccurrenceGroup {
    pub(crate) policy: &'static crate::registry::OccurrencePolicy,
    pub(crate) occurrences: Result<Vec<Occurrence>, ProseError>,
}

/// Eligible occurrences shared by every selected check declaring the same policy.
pub(crate) struct PreparedOccurrences {
    pub(crate) groups: Vec<OccurrenceGroup>,
}

impl PreparedOccurrences {
    pub(crate) fn for_check(&self, check: &dyn ProseCheck) -> Result<&[Occurrence], ProseError> {
        let Some(policy) = check.occurrence_policy() else {
            return Ok(&[]);
        };
        self.groups
            .iter()
            .find(|group| std::ptr::eq(group.policy, policy))
            .ok_or(ProseError(
                "declared occurrence policy was not prepared".into(),
            ))?
            .occurrences
            .as_deref()
            .map_err(Clone::clone)
    }
}

pub(crate) fn prepare_occurrences(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    prose: &ProseView,
) -> PreparedOccurrences {
    let mut groups: Vec<OccurrenceGroup> = Vec::new();
    for rule in rules {
        let Executor::Prose(check) = rule.executor() else {
            continue;
        };
        let Some(policy) = check.occurrence_policy() else {
            continue;
        };
        if groups
            .iter()
            .any(|group| std::ptr::eq(group.policy, policy))
        {
            continue;
        }
        let occurrences = prose.find(policy.pattern).map(|occurrences| {
            occurrences
                .into_iter()
                .filter(|occurrence| policy.eligible(document, occurrence))
                .collect()
        });
        groups.push(OccurrenceGroup {
            policy,
            occurrences,
        });
    }
    PreparedOccurrences { groups }
}

/// Evaluate a shared prose stage against prepared occurrences.
pub(crate) fn evaluate_prose_check(
    check: &dyn ProseCheck,
    document: &dyn ProseArtifact,
    prose: &ProseView,
    prepared: &PreparedOccurrences,
    suppressions: &Suppressions,
) -> CheckResult {
    match prepared.for_check(check) {
        Ok(occurrences) => check.evaluate(document, prose, occurrences, suppressions),
        Err(error) => super::rule_executor::mapped(Err(error)),
    }
}

/// Evaluate local Markdown rules and retain failures for unsupported selections.
pub fn lint_document_sync(document: &Document<'_>, rules: &[Rule]) -> RunReport {
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    lint_document_prepared(document, rules, &prose, &prepared)
}

/// Evaluate local Markdown rules against occurrences the caller already prepared.
pub(crate) fn lint_document_prepared(
    document: &Document<'_>,
    rules: &[Rule],
    prose: &ProseView,
    prepared: &PreparedOccurrences,
) -> RunReport {
    run_local(
        document,
        rules,
        prose,
        prepared,
        &super::markdown_suppressions(document, rules),
        |executor, suppressions| match executor {
            Executor::Headings(check) => Some(check(document, document, suppressions)),
            Executor::EmailAddresses(check) => Some(super::rule_executor::email_addresses(
                check.as_ref(),
                document,
                suppressions,
            )),
            Executor::Markdown(check) => Some(check(document, suppressions)),
            _ => None,
        },
    )
}

/// Evaluate local prose rules against an adapter's original evidence.
pub fn lint_prose_sync(document: &dyn ProseArtifact, rules: &[Rule]) -> RunReport {
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    run_local(
        document,
        rules,
        &prose,
        &prepared,
        &Suppressions::new(document).for_rules(rules),
        |_, _| None,
    )
}

/// The one synchronous local runner. `stage` evaluates the input's own executors and
/// returns `None` for stages that need another capability; shared prose and the
/// suppression finalizer are handled here.
fn run_local(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    prose: &ProseView,
    prepared: &PreparedOccurrences,
    suppressions: &Suppressions,
    stage: impl Fn(&Executor, &Suppressions) -> Option<CheckResult>,
) -> RunReport {
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::evaluation_identities(rules));
    let mut sink = CheckSink::new(document, &mut artifact);
    sink.forbidden(suppressions);
    sink.unread(prose, rules);
    let mistakes = super::capture::mistakes_for(document, suppressions, rules);
    let mut complete = mistakes.is_empty();
    for error in mistakes {
        sink.error(error);
    }
    for rule in distinct(rules) {
        let result = match rule.executor() {
            Executor::Prose(check) => {
                evaluate_prose_check(check.as_ref(), document, prose, prepared, suppressions)
            }
            Executor::SuppressionFinalizer(_) => continue,
            executor => {
                stage(executor, suppressions).unwrap_or_else(|| unsupported(document, rule))
            }
        };
        complete &=
            sink.append_complete(super::rule_executor::attribute(result, document, rule.id()));
    }
    if complete {
        let mut unused = Vec::new();
        crate::finding_management::unused_suppression::append(
            &mut unused,
            document,
            suppressions,
            &crate::rules::rule_ids(rules),
            crate::execution::rule_executor::other_stage(rules),
        );
        sink.findings(unused);
    } else {
        sink.append(super::rule_executor::incomplete_finalizer(document, rules));
    }
    super::capture::finish(artifact, false)
}

pub(crate) fn unsupported(document: &(impl TextSource + ?Sized), rule: &Rule) -> CheckResult {
    rejected(
        document,
        rule,
        format!(
            "{} requires a different execution capability or asynchronous service",
            rule.id()
        ),
    )
}

/// A configuration failure attributed to one selected rule.
pub(crate) fn rejected(
    document: &(impl TextSource + ?Sized),
    rule: &Rule,
    message: String,
) -> CheckResult {
    let mut error = super::ExecutionError::from(message);
    if let Ok(artifact) = document.original_snapshot() {
        error.local = Some(super::LocalFailureContext {
            artifact,
            stage: super::AnalysisStage::Configuration,
            rule_ids: vec![rule.id().into()],
        });
    }
    CheckResult {
        errors: vec![error],
        ..CheckResult::default()
    }
}

/// Evaluate shared prose stages for a markup runner without finalizing suppressions.
pub(crate) fn evaluate_prose_with(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    suppressions: &Suppressions,
) -> CheckResult {
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    let mut result = CheckResult {
        errors: super::capture::mistakes_for(document, suppressions, rules),
        ..CheckResult::default()
    };
    for rule in distinct(rules) {
        if let Executor::Prose(check) = rule.executor() {
            result.merge(super::rule_executor::attribute(
                evaluate_prose_check(check.as_ref(), document, &prose, &prepared, suppressions),
                document,
                rule.id(),
            ));
        }
    }
    result
}

/// Judge suppression usage only after validating the findings that support completion.
pub(crate) fn finalize_suppressions(
    result: &mut CheckResult,
    document: &(impl TextSource + ?Sized),
    suppressions: &Suppressions,
    rules: &[Rule],
) {
    if !rules
        .iter()
        .any(|rule| matches!(rule.executor(), Executor::SuppressionFinalizer(_)))
    {
        return;
    }
    // Raw finding APIs need no capture support unless they judge directive usage.
    let mut failures = CheckResult::default();
    let fragments = super::capture::Fragments::new(document.source());
    result.findings.retain(|finding| {
        match super::capture::diagnostic_from(
            &fragments,
            document,
            finding,
            crate::severity::Severity::Info,
        ) {
            Ok(_) => true,
            Err(message) => {
                failures.merge(super::rule_executor::attribute(
                    CheckResult {
                        errors: vec![message.into()],
                        ..CheckResult::default()
                    },
                    document,
                    finding.rule_id.as_str(),
                ));
                false
            }
        }
    });
    result.merge(failures);
    if result.errors.is_empty() {
        crate::finding_management::unused_suppression::append(
            &mut result.findings,
            document,
            suppressions,
            &crate::rules::rule_ids(rules),
            crate::execution::rule_executor::other_stage(rules),
        );
    } else {
        result.merge(super::rule_executor::incomplete_finalizer(document, rules));
    }
    super::order_findings(&mut result.findings);
}
