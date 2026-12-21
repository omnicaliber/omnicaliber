//! TODOs that wait on a GitHub issue or pull request whose state has changed
//! (ADR 0054).
//!
//! A TODO names its blocker as `TODO(owner/repo#123)` or with a GitHub issue or
//! pull request URL anywhere in its text. Every distinct reference in the file
//! is looked up once through the host's issue-state service.
use std::{collections::BTreeMap, ops::Range, sync::LazyLock};

use futures_util::{StreamExt, stream};
use omnicaliber_core::{
    cancellation::Cancellation,
    execution::{Finding, Services, linked_source::SourceFile},
    finding_management::suppressions::Suppressions,
    issue_state::{IssueLookup, IssueOutcome, IssueReference},
    rules::CheckResult,
};
use regex::Regex;

use super::todo::{Day, tag_items, todos};

const ID: &str = "omnicaliber/todo-issue";
/// Concurrent lookups per file; the service already shares a cache and
/// rate-limit state across them.
const LOOKUPS: usize = 4;

static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[^\w.-])((?:https?://)?(?:www\.)?github\.com/[^/\s]+/[^/\s]+/(?:issues|pull)/\d+(?:[/?#][^\s<>()\[\]`*]*)?)",
    )
    .unwrap_or_else(|error| panic!("invalid GitHub URL pattern: {error}"))
});

/// A reference as written in one TODO.
enum Written {
    Valid(IssueReference),
    Malformed(String),
}

/// The references each TODO names, deduplicated within the TODO.
fn references(tag: Option<&str>, text: &str) -> Vec<Written> {
    let mut written = Vec::new();
    // A tag can also hold names, dates, and other trackers' keys (`JIRA#12`);
    // only `owner/repo#n` and GitHub URLs are references. Same-repository
    // `#123` needs the git remote, which isn't read yet.
    for item in tag_items(tag).filter(|item| {
        item.contains("github.com")
            || item
                .find('/')
                .zip(item.find('#'))
                .is_some_and(|(slash, hash)| slash < hash)
    }) {
        let parsed = if item.contains("github.com") {
            IssueReference::parse_url(item)
        } else {
            IssueReference::parse_shorthand(item)
        };
        written.push(parsed.map_err(|error| error.to_string()));
    }
    // A URL in the text is a reference only when it names an issue number, so
    // `.../issues/new` in prose stays prose.
    for found in URL
        .captures_iter(text)
        .filter_map(|captures| captures.get(1))
    {
        let url = found
            .as_str()
            .trim_end_matches(['.', ',', ':', ';', '!', '?', '\'', '"']);
        written.push(IssueReference::parse_url(url).map_err(|error| error.to_string()));
    }
    let mut seen = Vec::new();
    written
        .into_iter()
        .filter_map(|parsed| {
            let key = match &parsed {
                Ok(reference) => reference.key(),
                Err(message) => message.clone(),
            };
            (!seen.contains(&key)).then(|| {
                seen.push(key);
                match parsed {
                    Ok(reference) => Written::Valid(reference),
                    Err(message) => Written::Malformed(message),
                }
            })
        })
        .collect()
}

/// Whether this TODO names an issue, even a malformed one; such a TODO waits
/// on the issue, so this rule owns it.
pub(crate) fn names_issue(tag: Option<&str>, text: &str) -> bool {
    !references(tag, text).is_empty()
}

/// Look up every referenced issue and report the TODOs whose blocker resolved,
/// won't be fixed, or moved. A lookup that GitHub didn't answer leaves its TODO
/// not checked, which is an execution failure, never a pass.
pub(crate) async fn check(
    file: &SourceFile<'_>,
    services: Services<'_>,
    cancel: &Cancellation,
    suppressions: &Suppressions,
) -> CheckResult {
    let mut report = CheckResult::default();
    let mut pending: BTreeMap<String, (IssueReference, Vec<Range<usize>>)> = BTreeMap::new();
    for todo in todos(file.source, &file.facts.comments) {
        let references = references(todo.tag, &todo.text);
        // Asking marks the directive as used, so ask only where there is something
        // to look up, and before the lookup.
        if references.is_empty() || suppressions.suppressed(file.source, ID, todo.span.start) {
            continue;
        }
        for written in references {
            match written {
                Written::Valid(reference) => {
                    pending
                        .entry(reference.key())
                        .or_insert_with(|| (reference, Vec::new()))
                        .1
                        .push(todo.span.clone());
                }
                Written::Malformed(message) => report.findings.push(finding(
                    "malformed-reference",
                    format!("This TODO's issue reference is malformed: {message}."),
                    todo.span.clone(),
                )),
            }
        }
    }
    if pending.is_empty() {
        return report;
    }
    let Some(issues) = services.issues else {
        report.errors.push(
            format!(
                "{ID} requires an issue-state service; {} reference(s) were not checked",
                pending.len()
            )
            .into(),
        );
        return report;
    };
    let mut lookups = stream::iter(pending.into_values().map(|(reference, spans)| async move {
        let lookup = issues.lookup(&reference, cancel).await;
        (reference, spans, lookup)
    }))
    .buffer_unordered(LOOKUPS);
    while let Some((reference, spans, lookup)) = lookups.next().await {
        match describe(&reference, &lookup) {
            Ok(Some((finding_code, message))) => {
                for span in spans {
                    report
                        .findings
                        .push(finding(finding_code, message.clone(), span));
                }
            }
            Ok(None) => {}
            Err(reason) => report
                .errors
                .push(format!("{ID}: {reference} was not checked: {reason}").into()),
        }
    }
    report.findings.sort_by_key(|finding| finding.span.start);
    report
}

fn finding(finding_code: &'static str, message: String, span: Range<usize>) -> Finding {
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
        finding_code: Some(finding_code.into()),
        reference_type: None,
        structured: None,
        message,
        span,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
    }
}

/// The finding a lookup produces, `None` for a blocker that is still open, or
/// why GitHub gave no answer.
fn describe(
    reference: &IssueReference,
    lookup: &IssueLookup,
) -> Result<Option<(&'static str, String)>, String> {
    let observed = lookup.observed.map_or_else(String::new, |time| {
        format!(" (GitHub, observed {})", Day::of(time))
    });
    let state = match &lookup.outcome {
        IssueOutcome::Moved { to, state } => {
            let destination = to
                .as_ref()
                .map_or_else(|| "another location".to_owned(), ToString::to_string);
            let there = state
                .as_deref()
                .and_then(|state| closed(state).map(|(_, said)| format!(", where it {said}")))
                .unwrap_or_default();
            return Ok(Some((
                "moved",
                format!(
                    "{reference} moved to {destination}{there}{observed}; update this TODO's reference."
                ),
            )));
        }
        other => other,
    };
    if !state.checked() {
        return Err(not_checked(state));
    }
    Ok(closed(state).map(|(finding_code, said)| {
        let advice = match finding_code {
            "resolved" => "the blocker is resolved, so this TODO is ready to do",
            "not-planned" => "the blocker won't be fixed, so rethink this TODO",
            "duplicate" => "point this TODO at the issue it duplicates",
            _ => "check whether the blocker is resolved",
        };
        (
            finding_code,
            format!("{reference} {said}{observed}; {advice}."),
        )
    }))
}

/// How a closed issue or pull request ended, or `None` while it is open.
fn closed(state: &IssueOutcome) -> Option<(&'static str, String)> {
    Some(match state {
        IssueOutcome::Completed => ("resolved", "was closed as completed".into()),
        IssueOutcome::Merged => ("resolved", "was merged".into()),
        IssueOutcome::NotPlanned => ("not-planned", "was closed as not planned".into()),
        IssueOutcome::ClosedUnmerged => ("not-planned", "was closed without merging".into()),
        IssueOutcome::Duplicate => ("duplicate", "was closed as a duplicate".into()),
        IssueOutcome::ClosedOther { reason } => (
            "closed",
            reason.as_ref().map_or_else(
                || "was closed without a reason".into(),
                |reason| format!("was closed ({reason})"),
            ),
        ),
        _ => return None,
    })
}

fn not_checked(outcome: &IssueOutcome) -> String {
    match outcome {
        IssueOutcome::NotFound => {
            "GitHub returned 404, so the issue is deleted or private to this token".into()
        }
        IssueOutcome::Gone => {
            "GitHub returned 410, so the issue was deleted or its repository disabled issues".into()
        }
        IssueOutcome::RateLimited { .. } => "GitHub's rate limit was reached".into(),
        IssueOutcome::Transport(reason) => format!("the request failed: {reason}"),
        IssueOutcome::UnexpectedStatus(status) => format!("GitHub returned HTTP {status}"),
        IssueOutcome::InvalidResponse(reason) => format!("GitHub's response was invalid: {reason}"),
        IssueOutcome::Cancelled => "the run was cancelled".into(),
        _ => "GitHub gave no answer".into(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests;
