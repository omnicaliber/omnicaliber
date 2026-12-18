//! Leaves out rules that can't check a file, and remembers what was left out.
//!
//! A run covers many files with one configuration, so most configurations
//! select some rule that has nothing to check in some file. Skipping that pair
//! keeps the rest of the run. Every host reports the skips, so a skipped rule
//! is never mistaken for a passing one.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::{
    config::Selected,
    execution::{
        file_sets::{DueFileSets, NO_MEMBERS},
        run_input::RunInput,
        run_results::{RunReport, SkippedRule},
        target_rules::CheckRules,
    },
    plugins::Host,
    rule_id::RuleId,
    rule_services::RuleServices,
};

use super::SelectedInput;
use crate::formats::Format;

/// A selected rule that did not run on one file.
#[derive(Clone, Debug)]
struct Skip {
    path: String,
    /// The file's name in reports.
    key: String,
    format: Format,
    rule: String,
    reason: String,
    requested: bool,
}

/// Files of one kind that skipped the same rules for the same reason.
pub struct SkipGroup<'a, K> {
    /// What the files have in common, such as their format.
    pub kind: K,
    /// Why the rules didn't run.
    pub reason: &'a str,
    /// The rules that didn't run.
    pub rules: Vec<&'a str>,
    /// The files, by display name. Empty when the rules skipped the whole run.
    pub paths: Vec<&'a str>,
}

/// Collects the rules that can't check a file, across a run.
#[derive(Default)]
pub struct Applicability {
    skips: Vec<Skip>,
    applied: HashSet<String>,
    /// The files where a rule needs a service that the host doesn't offer, by the
    /// rule and what it needs. Only [`Self::summary`] lists them, not the report.
    unoffered: BTreeMap<(String, String), Vec<String>>,
    /// The files where a file-set rule is on, for a host that runs none. Listed like
    /// `unoffered`.
    uncompared: BTreeMap<String, Vec<String>>,
    /// File-set rules whose sets hold none of the inputs, to report when no checked
    /// file records the skip.
    skipped_by_run: Vec<RuleId>,
    unreadable: Vec<(String, Vec<String>)>,
}

impl Applicability {
    /// For a run that needs the file-set rules in `due`.
    #[must_use]
    pub fn for_run(due: &DueFileSets) -> Self {
        Self {
            skipped_by_run: due.skipped.clone(),
            ..Self::default()
        }
    }

    /// The selection for a file whose format is unknown. Its check fails, so the
    /// run can't pass.
    pub(super) fn unreadable(&mut self, input: &RunInput, ids: Vec<String>) -> Selected {
        self.unreadable.push((input.key().into(), ids));
        Selected::default()
    }

    /// Rule IDs selected before format detection failed, once per affected input.
    pub fn unreadable_rules(&self) -> impl Iterator<Item = &String> {
        self.unreadable.iter().flat_map(|(_, ids)| ids)
    }

    /// Input names and their intended rules when format detection failed.
    pub fn unreadable_inputs(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.unreadable
            .iter()
            .map(|(path, ids)| (path.as_str(), ids.as_slice()))
    }

    /// Note the rules that can't check `input`, and return those that can.
    pub fn keep(
        &mut self,
        input: &RunInput,
        CheckRules {
            format,
            rules,
            skipped,
        }: CheckRules,
    ) -> Selected {
        self.skips.extend(skipped.into_iter().map(|skip| Skip {
            path: input.display().into(),
            key: input.key().into(),
            format,
            rule: skip.rule.to_string(),
            requested: !skip.unrequested && !self.skipped_by_run.contains(&skip.rule),
            reason: skip.reason,
        }));
        self.applied.extend(rules.ids());
        rules
    }

    /// Note that `input` alone wouldn't make the file-set rule run.
    pub(super) fn note_no_members(&mut self, input: &RunInput, format: Format, rule: &RuleId) {
        self.skips.push(Skip {
            path: input.display().into(),
            key: input.key().into(),
            format,
            rule: rule.to_string(),
            reason: NO_MEMBERS.into(),
            requested: false,
        });
    }

    /// Drop the rules that need a service outside `offered`, and the file-set rules
    /// unless the host runs them, so that a directive that they use stays.
    ///
    /// # Errors
    /// Reports a worker rule that the host can't look up.
    pub fn leave_unoffered(
        &mut self,
        host: &Host,
        selected: &mut SelectedInput,
        offered: RuleServices,
        runs_file_sets: bool,
    ) -> Result<(), String> {
        let SelectedInput { input, rules, .. } = selected;
        let mut left_out = Vec::new();
        let mut served = |rule: &RuleId, needed: RuleServices| {
            let missing = needed.missing_from(offered);
            if !missing.is_empty() {
                self.unoffered
                    .entry((rule.to_string(), missing.to_string()))
                    .or_default()
                    .push(input.display().into());
                left_out.push(rule.clone());
            }
            missing.is_empty()
        };
        for rule in std::mem::take(&mut rules.builtin) {
            if served(rule.rule_id(), rule.metadata().services()) {
                rules.builtin.push(rule);
            } else {
                rules.still_needs_view_of(&rule);
            }
        }
        let mut workers = Vec::new();
        for rule in std::mem::take(&mut rules.workers) {
            if served(rule.id(), host.services(&rule)?) {
                workers.push(rule);
            }
        }
        rules.workers = workers;
        if !runs_file_sets {
            for rule in std::mem::take(&mut rules.file_sets) {
                let files = self.uncompared.entry(rule.id().to_string()).or_default();
                files.push(input.display().into());
                left_out.push(rule.id().clone());
            }
        }
        rules.left_out.extend(left_out);
        Ok(())
    }

    /// The rules that the host can't run for any input, each with the reason.
    #[must_use]
    pub fn unserved(&self) -> Vec<(&str, String)> {
        let unoffered = self.unoffered.keys();
        let uncompared = self.uncompared.keys();
        unoffered
            .map(|(rule, missing)| (rule.as_str(), format!("needs {missing}")))
            .chain(uncompared.map(|rule| (rule.as_str(), COMPARES.into())))
            .collect()
    }

    /// Reject a rule that the caller named but that no input can use. Running
    /// nothing for it would look like a pass. An unreadable file already fails
    /// the run, so it hides this case.
    ///
    /// # Errors
    /// Names the first such rule and why it didn't run.
    pub fn require(&self, selected: &[String]) -> Result<(), String> {
        self.skips
            .iter()
            .filter(|_| self.unreadable.is_empty())
            .find(|skip| selected.contains(&skip.rule) && !self.applied.contains(&skip.rule))
            .map_or(Ok(()), |skip| {
                Err(format!(
                    "{}: {} can't check any input: {}",
                    skip.path, skip.rule, skip.reason
                ))
            })
    }

    /// Add the skips to each artifact of the finished report.
    pub fn record(&self, report: &mut RunReport) {
        let mut by_path: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
        for skip in &self.skips {
            by_path
                .entry(&skip.key)
                .or_default()
                .insert((&skip.rule, &skip.reason));
        }
        for (path, skips) in by_path {
            report.record_skipped(
                path,
                skips.into_iter().map(|(rule, reason)| SkippedRule {
                    rule: rule.to_owned(),
                    reason: reason.to_owned(),
                }),
            );
        }
    }

    /// Every rule that didn't run on a file: those left out for the file's
    /// format, and those that `report` left out once the file's type was known.
    /// Files that skipped the same rules for the same reason share a group.
    #[must_use]
    pub fn groups<'a>(&'a self, report: &'a RunReport) -> Vec<SkipGroup<'a, ()>> {
        let by_format = self
            .skips
            .iter()
            .map(|skip| ((), &*skip.path, &*skip.rule, &*skip.reason));
        let by_type = report.artifacts().iter().flat_map(|artifact| {
            let path = artifact.path().as_str();
            let skipped = artifact.skipped().iter();
            skipped.map(move |skip| ((), path, &*skip.rule, &*skip.reason))
        });
        let mut groups = group(by_format.chain(by_type));
        let rules = self.skipped_without_files();
        if !rules.is_empty() {
            groups.push(SkipGroup {
                kind: (),
                reason: NO_MEMBERS,
                rules,
                paths: Vec::new(),
            });
        }
        groups
    }

    /// The skipped file-set rules that no file's skips name.
    fn skipped_without_files(&self) -> Vec<&str> {
        self.skipped_by_run
            .iter()
            .map(RuleId::as_str)
            .filter(|rule| !self.skips.iter().any(|skip| skip.rule == *rule))
            .collect()
    }

    /// One line for each group of skips.
    #[must_use]
    pub fn summary(&self) -> Vec<String> {
        let without_files = self.skipped_without_files();
        self.lines(|_| true)
            .into_iter()
            .chain(self.unoffered.iter().map(|((rule, missing), paths)| {
                let subject = subject(paths);
                format!("{subject}: skipped {rule}: this run offers no {missing}")
            }))
            .chain(
                self.uncompared
                    .iter()
                    .map(|(rule, paths)| format!("{}: skipped {rule}: {COMPARES}", subject(paths))),
            )
            .chain(
                (!without_files.is_empty())
                    .then(|| format!("skipped {}: {NO_MEMBERS}", without_files.join(", "))),
            )
            .collect()
    }

    /// Group skips for configured or explicitly selected rules on the input
    /// keys that `include` accepts. Omit file-set rules with no members.
    #[must_use]
    pub fn requested_summary(&self, mut include: impl FnMut(&str) -> bool) -> Vec<String> {
        self.lines(|skip| skip.requested && include(&skip.key))
    }

    fn lines(&self, mut include: impl FnMut(&Skip) -> bool) -> Vec<String> {
        let skips = self
            .skips
            .iter()
            .filter(|skip| include(skip))
            .map(|skip| (skip.format.name(), &*skip.path, &*skip.rule, &*skip.reason));
        group(skips)
            .into_iter()
            .map(|group| {
                let subject = match group.paths.as_slice() {
                    [path] => (*path).to_owned(),
                    paths => format!("{} {} files", paths.len(), group.kind),
                };
                let rules = group.rules.join(", ");
                format!("{subject}: skipped {rules}: {}", group.reason)
            })
            .collect()
    }
}

/// Why a host that checks one file leaves out a file-set rule.
const COMPARES: &str = "compares several files";

fn subject(paths: &[String]) -> String {
    match paths {
        [path] => path.clone(),
        paths => format!("{} files", paths.len()),
    }
}

/// Group skips, given as a file's kind and path, then the rule and reason.
fn group<'a, K: Copy + Ord>(
    skips: impl Iterator<Item = (K, &'a str, &'a str, &'a str)>,
) -> Vec<SkipGroup<'a, K>> {
    let mut files: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
    for (kind, path, rule, reason) in skips {
        files.entry((path, kind, reason)).or_default().insert(rule);
    }
    let mut groups: BTreeMap<_, Vec<&str>> = BTreeMap::new();
    for ((path, kind, reason), rules) in files {
        groups.entry((kind, reason, rules)).or_default().push(path);
    }
    groups
        .into_iter()
        .map(|((kind, reason, rules), paths)| SkipGroup {
            kind,
            reason,
            rules: rules.into_iter().collect(),
            paths,
        })
        .collect()
}
