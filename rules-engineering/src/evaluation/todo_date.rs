//! TODOs that expire on a date: `TODO(2027-03-01): remove the legacy endpoint`.
use omnicaliber_core::{
    execution::{Finding, linked_source::SourceFile},
    finding_management::suppressions::Suppressions,
    rules::CheckResult,
};

use super::todo::{Day, tag_items, todos};

const ID: &str = "omnicaliber/todo-date";

/// Report TODOs with a tag item that is a date on or before `today`, and
/// date-shaped tag items that aren't calendar dates.
pub(crate) fn check(file: &SourceFile<'_>, today: Day, suppressions: &Suppressions) -> CheckResult {
    let mut report = CheckResult::default();
    for todo in todos(file.source, &file.facts.comments) {
        for tag in tag_items(todo.tag).filter(|item| date_shaped(item)) {
            let (finding_code, message) = match Day::parse(tag) {
                None => (
                    "malformed-date",
                    format!(
                        "This TODO's date `{tag}` is not a calendar date; write it as YYYY-MM-DD."
                    ),
                ),
                Some(due) if due <= today => (
                    "expired",
                    format!(
                        "This TODO was due on {due} and it is now {today}; do it or set a new date."
                    ),
                ),
                Some(_) => continue,
            };
            // Ask only about a finding, because asking marks the directive as used.
            if suppressions.suppressed(file.source, ID, todo.span.start) {
                continue;
            }
            report.findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
                finding_code: Some(finding_code.into()),
                reference_type: None,
                structured: None,
                message,
                span: todo.span.clone(),
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    }
    report
}

/// `NNNN-NN-NN`, the shape this rule claims; other tags belong to other rules.
pub(crate) fn date_shaped(tag: &str) -> bool {
    tag.len() == 10
        && tag.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests {
    use super::*;
    use omnicaliber_core::execution::linked_source::source_facts;

    #[test]
    fn reports_due_and_malformed_dates_against_a_fixed_day() {
        let source = "# TODO(2026-12-09): past\n# TODO(2026-12-10): today\n# TODO(2026-12-11): future\n# FIXME(2027-02-30): impossible\n# TODO(alice): not a date\n# TODO(alice, acme/api#1, 2026-01-01): tag items\n# omnicaliber-disable-next-line omnicaliber/todo-date\n# TODO(2020-01-01): suppressed\nx = '# TODO(2020-01-01)'\n";
        let facts = source_facts("a.py", source).unwrap().unwrap();
        let file = SourceFile {
            format: omnicaliber_core::formats::Format::from_path("a.py").unwrap(),
            path: "a.py",
            source,
            facts: &facts,
        };
        let suppressions = Suppressions::from_comments(source, facts.comments.iter().cloned());
        let report = check(&file, Day::parse("2026-12-10").unwrap(), &suppressions);
        let found: Vec<_> = report
            .findings
            .iter()
            .map(|finding| {
                (
                    finding.finding_code.as_deref().unwrap(),
                    &source[finding.span.clone()],
                    finding.message.as_str(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                (
                    "expired",
                    "TODO(2026-12-09): past",
                    "This TODO was due on 2026-12-09 and it is now 2026-12-10; do it or set a new date."
                ),
                (
                    "expired",
                    "TODO(2026-12-10): today",
                    "This TODO was due on 2026-12-10 and it is now 2026-12-10; do it or set a new date."
                ),
                (
                    "malformed-date",
                    "FIXME(2027-02-30): impossible",
                    "This TODO's date `2027-02-30` is not a calendar date; write it as YYYY-MM-DD."
                ),
                (
                    "expired",
                    "TODO(alice, acme/api#1, 2026-01-01): tag items",
                    "This TODO was due on 2026-01-01 and it is now 2026-12-10; do it or set a new date."
                ),
            ]
        );
        assert!(report.errors.is_empty());
    }
}
