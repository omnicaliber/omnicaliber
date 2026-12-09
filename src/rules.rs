//! Built-in prose rules and source-backed findings.
pub mod catalog;
mod check_result;
pub mod citation_integrity;
pub mod collection;
pub mod email;
pub use check_result::CheckResult;

pub mod html;
pub mod locality;
pub mod pdf;
pub mod record;
pub mod references;
pub mod svg;

mod definitions;
pub use crate::execution::Finding;
pub use crate::rule_definition::ConfiguredRule as Rule;
pub use definitions::{suite, unused_suppression};

/// Smallest independent judgment supported by the incremental runner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locality {
    /// An occurrence and its declared source context, after parsing eligibility.
    Occurrence,
    /// Any document change can affect the result.
    #[default]
    Document,
}

use crate::{
    Document,
    artifacts::{
        prose::{Occurrence, ProseError, ProseView},
        text::ProseArtifact,
    },
    execution::{applicability::Runner, rule_executor::Executor},
    formats::InputKind,
    rule_definition::ProseCheck,
    suppressions::Suppressions,
};

pub(crate) struct OccurrenceGroup {
    pub(crate) policy: &'static crate::registry::OccurrencePolicy,
    pub(crate) occurrences: Result<Vec<Occurrence>, ProseError>,
}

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

/// Canonical identities of the configured selection.
#[must_use]
pub fn rule_ids(rules: &[Rule]) -> Vec<&str> {
    rules.iter().map(Rule::id).collect()
}

/// Run selected synchronous Markdown checks and finalize suppression usage.
///
/// # Errors
/// Rejects unsupported stages and failed source mappings.
pub fn lint(document: &Document<'_>, rules: &[Rule]) -> Result<Vec<Finding>, ProseError> {
    let suppressions = Suppressions::new(document);
    let mut result = CheckResult {
        findings: lint_with(document, rules, &suppressions)?,
        ..CheckResult::default()
    };
    finalize_suppressions(&mut result, document, &suppressions, rules);
    complete(result)
}

pub(crate) fn lint_with(
    document: &Document<'_>,
    rules: &[Rule],
    suppressions: &Suppressions,
) -> Result<Vec<Finding>, ProseError> {
    Runner::synchronous(InputKind::Markdown)
        .validate(rules, false, true)
        .map_err(|error| ProseError(error.reason.into()))?;
    if !suppressions.errors().is_empty() {
        return Err(ProseError("invalid suppression directive".into()));
    }
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    lint_prepared(document, rules, &prose, &prepared, suppressions)
}

pub(crate) fn lint_prepared(
    document: &Document<'_>,
    rules: &[Rule],
    prose: &ProseView,
    prepared: &PreparedOccurrences,
    suppressions: &Suppressions,
) -> Result<Vec<Finding>, ProseError> {
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        let result = match rule.executor() {
            Executor::Prose(check) => check.evaluate(
                document,
                prose,
                prepared.for_check(check.as_ref())?,
                suppressions,
            ),
            Executor::Headings(check) => check(document, document, suppressions),
            Executor::Markdown(check) => check(document, suppressions),
            Executor::SuppressionFinalizer => continue,
            _ => {
                return Err(ProseError(
                    "selected rule requires another execution stage".into(),
                ));
            }
        };
        findings.extend(complete(crate::execution::rule_executor::attribute(
            result,
            document,
            rule.id(),
        ))?);
    }
    crate::execution::order_findings(&mut findings);
    Ok(findings)
}

/// Run selected synchronous prose rules and finalize suppression usage.
///
/// # Errors
/// Rejects unsupported stages and failed source mappings.
pub fn lint_prose(
    document: &dyn ProseArtifact,
    rules: &[Rule],
) -> Result<Vec<Finding>, ProseError> {
    let suppressions = Suppressions::new(document);
    let mut result = CheckResult {
        findings: lint_prose_with(document, rules, &suppressions)?,
        ..CheckResult::default()
    };
    finalize_suppressions(&mut result, document, &suppressions, rules);
    complete(result)
}

pub(crate) fn lint_prose_with(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    suppressions: &Suppressions,
) -> Result<Vec<Finding>, ProseError> {
    Runner::synchronous(InputKind::Prose)
        .validate(rules, false, true)
        .map_err(|error| ProseError(error.reason.into()))?;
    if !suppressions.errors().is_empty() {
        return Err(ProseError("invalid suppression directive".into()));
    }
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        match rule.executor() {
            Executor::Prose(check) => {
                findings.extend(complete(crate::execution::rule_executor::attribute(
                    check.evaluate(
                        document,
                        &prose,
                        prepared.for_check(check.as_ref())?,
                        suppressions,
                    ),
                    document,
                    rule.id(),
                ))?);
            }
            Executor::SuppressionFinalizer => {}
            _ => {
                return Err(ProseError(
                    "selected rule requires another execution stage".into(),
                ));
            }
        }
    }
    crate::execution::order_findings(&mut findings);
    Ok(findings)
}

pub(crate) fn complete(result: CheckResult) -> Result<Vec<Finding>, ProseError> {
    if !result.errors.is_empty() {
        return Err(ProseError(
            result
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    Ok(result.findings)
}

pub(crate) fn merge(result: &mut CheckResult, additional: CheckResult) {
    result.findings.extend(additional.findings);
    result.errors.extend(additional.errors);
    result.claim_analyses.extend(additional.claim_analyses);
}

pub(crate) fn evaluate_prose_with(
    document: &dyn ProseArtifact,
    rules: &[Rule],
    suppressions: &Suppressions,
) -> CheckResult {
    let prose = document.prose();
    let prepared = prepare_occurrences(document, rules, &prose);
    let mut result = CheckResult {
        errors: suppressions
            .errors()
            .iter()
            .cloned()
            .map(Into::into)
            .collect(),
        ..CheckResult::default()
    };
    let mut seen = std::collections::HashSet::new();
    for rule in rules {
        if !seen.insert(rule.id()) {
            continue;
        }
        if let Executor::Prose(check) = rule.executor() {
            let additional = match prepared.for_check(check.as_ref()) {
                Ok(occurrences) => check.evaluate(document, &prose, occurrences, suppressions),
                Err(error) => crate::execution::rule_executor::mapped(Err(error)),
            };
            merge(
                &mut result,
                crate::execution::rule_executor::attribute(additional, document, rule.id()),
            );
        }
    }
    result
}

/// Judge suppression usage only after validating the findings that support completion.
pub(crate) fn finalize_suppressions(
    result: &mut CheckResult,
    document: &(impl crate::artifacts::text::TextSource + ?Sized),
    suppressions: &Suppressions,
    rules: &[Rule],
) {
    if !rules
        .iter()
        .any(|rule| matches!(rule.executor(), Executor::SuppressionFinalizer))
    {
        return;
    }
    // Raw finding APIs need no capture support unless they judge directive usage.
    let mut failures = CheckResult::default();
    result.findings.retain(|finding| {
        match crate::execution::capture::diagnostic_for(
            document,
            finding,
            crate::severity::Severity::Info,
        ) {
            Ok(_) => true,
            Err(message) => {
                merge(
                    &mut failures,
                    crate::execution::rule_executor::attribute(
                        CheckResult {
                            errors: vec![message.into()],
                            ..CheckResult::default()
                        },
                        document,
                        finding.rule_id.as_str(),
                    ),
                );
                false
            }
        }
    });
    merge(result, failures);
    if result.errors.is_empty() {
        crate::unused_suppression::append(
            &mut result.findings,
            document,
            suppressions,
            &rule_ids(rules),
        );
    } else {
        merge(
            result,
            crate::execution::rule_executor::incomplete_finalizer(document, rules),
        );
    }
    crate::execution::order_findings(&mut result.findings);
}
