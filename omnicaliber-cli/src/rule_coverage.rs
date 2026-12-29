//! Summarize this invocation before display filters hide findings.
use omnicaliber_core::execution::{run::RunPlan, run_results::RunReport};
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

pub(crate) struct Expected {
    files: BTreeMap<String, BTreeSet<String>>,
    unreadable: Vec<String>,
    sets: Summary,
}

impl Expected {
    pub(crate) fn new(plan: &RunPlan) -> Self {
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
                advice: "No requested file belongs to the sets. Check the patterns or pass a member.",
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
        Self {
            files,
            sets,
            unreadable: plan.skips().unreadable_rules().cloned().collect(),
        }
    }

    pub(crate) fn summarize(mut self, report: &RunReport) -> Summary {
        let mut rows = Summary::new();
        for artifact in report.artifacts() {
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
        for (id, row) in &mut rows {
            (row.status, row.advice) = if row.incomplete > 0 {
                (
                    "incomplete",
                    "Inspect input and rule failures before drawing conclusions.",
                )
            } else if row.completed > 0 {
                if id.starts_with("omnicaliber/") {
                    ("checked", "")
                } else {
                    (
                        "unknown",
                        "The host cannot verify which targets the worker examined.",
                    )
                }
            } else if row.empty > 0 {
                (
                    "empty",
                    "Check the input content, selectors and extraction settings.",
                )
            } else {
                ("skipped", "Check formats, types and configured fields.")
            };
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

pub(crate) fn print(rows: &Summary, report: &RunReport) {
    eprintln!("Rule coverage for this run ({:?})", report.completion());
    for (id, row) in rows {
        let counts = [
            (row.completed, "completed"),
            (row.empty, "empty"),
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
        for selection in &row.target_selections {
            let _ = write!(
                line,
                " [configuration {:.12}, require_match={}] {} ",
                selection.configuration, selection.require_match, selection.selector
            );
            if let Some(file) = &selection.file {
                let _ = write!(
                    line,
                    "({}): {} names selected.",
                    crate::escape_lines(file),
                    selection.selected
                );
            } else if let Some(excluded) = selection.excluded {
                let _ = write!(
                    line,
                    "{} selected, {excluded} excluded, {} suppressed.",
                    selection.selected, selection.suppressed
                );
            }
        }
        for reason in &row.reasons {
            line.push(' ');
            line.push_str(&crate::escape_lines(reason));
            line.push('.');
        }
        if !row.advice.is_empty() {
            line.push(' ');
            line.push_str(row.advice);
        }
        eprintln!("{line}");
    }
}
