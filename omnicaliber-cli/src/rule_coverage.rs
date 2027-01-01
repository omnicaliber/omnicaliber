//! Summarize this invocation before display filters hide findings.
use omnicaliber_core::execution::{
    run::RunPlan,
    run_results::{RunReport, SelectionFailure},
};
use omnicaliber_core::rule_id::RuleId;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Default, Serialize)]
pub(crate) struct Row {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    worker_targets: Option<WorkerTargets>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    target_selections: Vec<omnicaliber_core::execution::run_results::TargetSelection>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    unstarted_comparisons: BTreeSet<UnstartedComparison>,
    #[serde(skip)]
    unavailable: BTreeSet<(usize, String, String, String)>,
    completed: usize,
    empty: usize,
    incomplete: usize,
    skipped: usize,
    reasons: BTreeSet<String>,
    advice: &'static str,
}

#[derive(Default, Serialize)]
struct WorkerTargets {
    examined: u64,
    reports: usize,
    zero_reports: usize,
}

impl Row {
    fn describe(&mut self, id: &str) {
        (self.status, self.advice) = if self.incomplete > 0 {
            (
                "incomplete",
                "Inspect input and rule failures before drawing conclusions.",
            )
        } else if !self.unstarted_comparisons.is_empty() {
            (
                if self.completed == 0 {
                    "unstarted"
                } else {
                    "partial"
                },
                "Check exclusions and overrides. Select name-sets and pass a member of each missing pair.",
            )
        } else if self.completed > 0 {
            if id.starts_with("omnicaliber/") {
                ("checked", "")
            } else {
                (
                    "unknown",
                    "The host cannot verify which targets the worker examined.",
                )
            }
        } else if self.empty > 0 {
            (
                "empty",
                "Check the input content, selectors and extraction settings.",
            )
        } else {
            (
                "skipped",
                "Check formats, types and configured fields. Use --rule to require an eligible input.",
            )
        };
    }

    fn record_unstarted(&mut self, mut expected: BTreeSet<UnstartedComparison>) {
        let started: BTreeSet<_> = self
            .target_selections
            .iter()
            .filter_map(|selection| Some((selection.comparison?.index, &selection.configuration)))
            .chain(
                self.unavailable
                    .iter()
                    .map(|(index, config, _, _)| (*index, config)),
            )
            .collect();
        expected.retain(|pair| !started.contains(&(pair.index, &pair.configuration)));
        self.unstarted_comparisons = expected;
    }

    fn report_targets(&mut self, count: Option<u32>) {
        if let Some(count) = count {
            let totals = self.worker_targets.get_or_insert_default();
            totals.examined += u64::from(count);
            totals.reports += 1;
            totals.zero_reports += usize::from(count == 0);
        }
    }
}

pub(crate) type Summary = BTreeMap<String, Row>;

#[derive(Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct UnstartedComparison {
    index: usize,
    configuration: String,
    left: String,
    right: String,
}

fn expected_comparisons(plan: &RunPlan) -> Result<BTreeSet<UnstartedComparison>, String> {
    let mut expected = BTreeSet::new();
    let config = plan.host().configuration();
    for (_, options) in config.rule_option_sources("omnicaliber/name-sets") {
        let (_, pairs) = rules_engineering::comparison_paths(options)?;
        for (index, pair) in pairs.into_iter().enumerate() {
            let [left, right] = pair.paths;
            expected.insert(UnstartedComparison {
                index,
                configuration: pair.configuration,
                left,
                right,
            });
        }
    }
    Ok(expected)
}

pub(crate) struct Expected {
    comparisons: BTreeSet<UnstartedComparison>,
    files: BTreeMap<String, BTreeSet<String>>,
    unreadable: Vec<String>,
    sets: Summary,
}

fn record_unavailable(
    rows: &mut Summary,
    artifact: &omnicaliber_core::execution::run_results::ArtifactReport,
) {
    for failure in artifact.failures() {
        if let Some(SelectionFailure::Unavailable {
            index,
            configuration,
            selector,
            file,
        }) = failure.selection_failure.as_deref()
            && let Some(id) = failure.rule_id()
        {
            rows.entry(id.to_string()).or_default().unavailable.insert((
                *index,
                configuration.clone(),
                selector.clone(),
                file.clone(),
            ));
        }
    }
}

impl Expected {
    pub(crate) fn new(plan: &RunPlan) -> Result<Self, String> {
        let files = plan
            .inputs()
            .iter()
            .map(|input| {
                (
                    input.input.key().to_owned(),
                    input.rules.ids().into_iter().collect(),
                )
            })
            .collect();
        let mut sets = Summary::new();
        for id in &plan.file_sets().skipped {
            sets.insert(id.to_string(), Row {
                status: "no_members",
                advice: "No requested file belongs to the sets. Check the patterns or pass a member. Use --rule to require an eligible input.",
                ..Row::default()
            });
        }
        for rule in &plan.file_sets().rules {
            sets.insert(
                rule.id().to_string(),
                Row {
                    status: "incomplete",
                    incomplete: 1,
                    advice: "Check file-set failures and missing members.",
                    ..Row::default()
                },
            );
        }
        Ok(Self {
            comparisons: expected_comparisons(plan)?,
            files,
            sets,
            unreadable: plan.skips().unreadable_rules().cloned().collect(),
        })
    }

    pub(crate) fn summarize(mut self, report: &RunReport) -> Summary {
        let mut rows = Summary::new();
        for artifact in report.artifacts() {
            record_unavailable(&mut rows, artifact);
            let mut pending = self.files.remove(artifact.path()).unwrap_or_default();
            for skip in artifact.skipped() {
                pending.remove(&skip.rule);
                if !self.sets.contains_key(&skip.rule) {
                    let row = rows.entry(skip.rule.clone()).or_default();
                    row.skipped += 1;
                    row.reasons.insert(skip.reason.clone());
                }
            }
            for id in artifact.selected() {
                pending.remove(id.as_str());
                if self.sets.contains_key(id.as_str()) {
                    continue;
                }
                let row = rows.entry(id.to_string()).or_default();
                row.report_targets(artifact.worker_targets(id));
                if !artifact.completed().contains(id) {
                    row.incomplete += 1;
                } else if artifact
                    .target_selections()
                    .iter()
                    .any(|s| &s.rule == id && s.selector == "sentences")
                    && !artifact
                        .target_selections()
                        .iter()
                        .any(|s| &s.rule == id && s.selected > 0)
                {
                    row.reasons.insert("no sentences selected".into());
                    row.empty += 1;
                } else if let Some(reason) = artifact.empty_targets(id) {
                    row.reasons.insert(reason.to_owned());
                    row.empty += 1;
                } else {
                    row.completed += 1;
                }
            }
            self.files.insert(artifact.path().clone(), pending);
        }
        // A read failure can leave an artifact without any selected IDs.
        for id in self.files.into_values().flatten().chain(self.unreadable) {
            if !self.sets.contains_key(&id) {
                rows.entry(id).or_default().incomplete += 1;
            }
        }
        for selection in report.selection_totals() {
            rows.entry(selection.rule.to_string())
                .or_default()
                .target_selections
                .push(selection);
        }
        if !self.comparisons.is_empty() {
            rows.entry("omnicaliber/name-sets".into())
                .or_default()
                .record_unstarted(self.comparisons);
        }
        for (id, row) in &mut rows {
            row.describe(id);
        }
        for record in report.file_sets() {
            if record.failures.is_empty() && record.sets.values().all(|set| set.complete) {
                self.sets.insert(
                    record.rule.to_string(),
                    Row {
                        status: "compared",
                        completed: 1,
                        advice: "One comparison completed. Inspect file_sets for membership.",
                        ..Row::default()
                    },
                );
            }
            if let Some(row) = self.sets.get_mut(record.rule.as_str()) {
                row.report_targets(record.worker_targets);
            }
        }
        rows.extend(self.sets);
        rows
    }
}

pub(crate) fn parse_rule(value: &str) -> Result<RuleId, String> {
    RuleId::new(value)
}

#[derive(Clone, Debug)]
pub(crate) struct Minimum {
    rule: RuleId,
    count: std::num::NonZeroU64,
}

pub(crate) fn minimum(value: &str) -> Result<Minimum, String> {
    let (id, count) = value.split_once('=').ok_or("expected owner/rule=COUNT")?;
    Ok(Minimum {
        rule: RuleId::external(id)?,
        count: count
            .parse()
            .map_err(|_| "expected a positive target count")?,
    })
}

pub(crate) fn enforce(
    args: &crate::Arguments,
    rows: &Summary,
    inputs: usize,
    notes: &mut crate::DiscoveryNotes,
) {
    let mut fail = |rule: &str, requirement, detail: String| {
        let message = crate::escape_line(&format!("{rule}: {detail}"));
        eprintln!("{message}");
        notes.notifications.push(crate::Notification {
            level: crate::NotificationLevel::Error,
            message,
            condition: crate::Condition::RuleCoverage {
                rule: rule.into(),
                requirement,
            },
        });
    };
    if args
        .error_on
        .contains(&crate::DiscoveryWarning::IneligibleRule)
    {
        for (id, row) in rows {
            if row.completed == 0
                && row.empty == 0
                && row.incomplete == 0
                && (row.skipped > 0 || row.status == "no_members")
            {
                let mut reasons = String::new();
                for reason in &row.reasons {
                    let _ = write!(reasons, "{reason}. ");
                }
                fail(
                    id,
                    "eligible_input",
                    format!("no eligible input. {reasons}{}", row.advice),
                );
            }
        }
    }
    for rule in &args.require_complete {
        let id = rule.as_str();
        let Some(row) = rows.get(id) else {
            fail(
                id,
                "complete",
                "no checks recorded. Check the rule ID, inputs and overrides.".into(),
            );
            continue;
        };
        if matches!(row.status, "compared" | "no_members") {
            fail(id, "complete", "file sets compare once per run. Use --error-on ineligible-rule to require a member.".into());
        } else if inputs == 0
            || row.completed != inputs
            || row.skipped + row.incomplete + row.empty > 0
        {
            fail(
                id,
                "complete",
                format!(
                    "completed on {} of {inputs} selected inputs ({} skipped, {} empty, {} incomplete). Check --rule-coverage and overrides.",
                    row.completed, row.skipped, row.empty, row.incomplete
                ),
            );
        }
    }
    for Minimum { rule, count } in &args.min_worker_targets {
        let id = rule.as_str();
        let reported = rows.get(id).and_then(|row| row.worker_targets.as_ref());
        if reported.is_none_or(|targets| targets.examined < count.get()) {
            let actual = reported.map_or_else(
                || "no count".into(),
                |targets| format!("a count of {}", targets.examined),
            );
            fail(
                id,
                "worker_targets",
                format!(
                    "worker reported {actual}, required at least {count}. Check the selection and report targets_examined."
                ),
            );
        }
    }
}

pub(crate) fn unstarted(rows: &Summary) -> impl Iterator<Item = String> + '_ {
    rows.get("omnicaliber/name-sets").into_iter()
        .flat_map(|row| &row.unstarted_comparisons)
        .map(|pair| format!("omnicaliber/name-sets comparisons[{}] (configuration {:.12}) never started: {:?} and {:?}. Check exclusions and overrides, then run the rule on a member.", pair.index, pair.configuration, pair.left, pair.right))
}

pub(crate) fn print(rows: &Summary, report: &RunReport) {
    let missed = rows
        .values()
        .map(|row| row.unstarted_comparisons.len())
        .sum::<usize>();
    eprintln!(
        "Rule coverage for this run (execution: {:?}, unstarted comparisons: {missed})",
        report.completion()
    );
    for (id, row) in rows {
        let names = id == "omnicaliber/name-sets";
        let counts = [
            (row.completed, "completed"),
            (if names { 0 } else { row.empty }, "empty"),
            (row.incomplete, "incomplete"),
            (row.skipped, "skipped"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}"))
        .collect::<Vec<_>>();
        let mut line = format!("{id}: {}", row.status);
        if !counts.is_empty() {
            line.push_str(" (");
            if names || !row.target_selections.is_empty() {
                line.push_str("paths: ");
            }
            line.push_str(&counts.join(", "));
            line.push(')');
        }
        if let Some(targets) = &row.worker_targets {
            let _ = write!(
                line,
                " Worker reported {} targets (reports {}/{}, zero counts {}).",
                targets.examined,
                targets.reports,
                row.completed + row.incomplete,
                targets.zero_reports
            );
        }
        for reason in &row.reasons {
            if names && reason == "no comparisons for this path" {
                continue;
            }
            if row.completed > 0 {
                line.push_str("\n  Empty or skipped paths: ");
            } else {
                line.push(' ');
            }
            line.push_str(&crate::escape_lines(reason));
            line.push('.');
        }
        if !(row.advice.is_empty() || names && row.status == "empty") {
            line.push(' ');
            line.push_str(row.advice);
        }
        eprintln!("{line}");
        print_selections(row);
        for pair in &row.unstarted_comparisons {
            eprintln!(
                "  Comparison {} (unstarted, configuration {:.12})",
                pair.index, pair.configuration
            );
            eprintln!("    left ({})", crate::escape_lines(&pair.left));
            eprintln!("    right ({})", crate::escape_lines(&pair.right));
        }
        if names && row.empty > 0 {
            eprintln!("  Paths outside all comparison patterns: {}", row.empty);
            if row.target_selections.is_empty() && row.unavailable.is_empty() {
                eprintln!("  No comparison ran. Pass a file matching a left or right path.");
            }
        }
    }
}

#[derive(Default)]
struct Comparison {
    incomplete: bool,
    sides: BTreeMap<String, String>,
}

fn print_selections(row: &Row) {
    let mut pairs = BTreeMap::<_, Comparison>::new();
    for selection in &row.target_selections {
        if let (Some(pair), Some(file)) = (selection.comparison, &selection.file) {
            let group = pairs
                .entry((pair.index, &selection.configuration))
                .or_default();
            group.incomplete |= !pair.completed;
            group.sides.insert(
                selection.selector.clone(),
                format!(
                    "({}): {} names selected. require_match={}",
                    crate::escape_lines(file),
                    selection.selected,
                    selection.require_match
                ),
            );
        } else if let Some(excluded) = selection.excluded {
            eprintln!(
                "  [configuration {:.12}, require_match={}] {} {} selected, {excluded} excluded, {} suppressed.",
                selection.configuration,
                selection.require_match,
                selection.selector,
                selection.selected,
                selection.suppressed
            );
        } else {
            eprintln!(
                "  [configuration {:.12}, require_match={}] {}: {} action steps selected.",
                selection.configuration,
                selection.require_match,
                selection.selector,
                selection.selected
            );
        }
    }
    for (index, config, selector, file) in &row.unavailable {
        let group = pairs.entry((*index, config)).or_default();
        group.incomplete = true;
        group
            .sides
            .entry(selector.clone())
            .or_insert_with(|| format!("({}): count unavailable.", crate::escape_lines(file)));
    }
    for ((index, config), group) in pairs {
        let status = if group.incomplete {
            "incomplete"
        } else {
            "completed"
        };
        eprintln!("  Comparison {index} ({status}, configuration {config:.12})");
        for (selector, details) in group.sides {
            eprintln!("    {selector} {details}");
        }
    }
}
