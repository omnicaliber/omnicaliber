//! Leaves out rules that can't check a file, and remembers what was left out.
//!
//! A run covers many files with one configuration, so most configurations
//! select some rule that has nothing to check in some file. Skipping that pair
//! keeps the rest of the run. Every host reports the skips, so a skipped rule
//! is never mistaken for a passing one.
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use omnicaliber_core::{
    config::Selected,
    describe::{FacetDescription, RuleDescription},
    execution::{
        file_sets::{DueFileSets, NO_MEMBERS},
        run_results::{RunReport, SkippedRule},
        views,
    },
    plugins::{FileSetRule, Host, Requested},
    rule_id::RuleId,
    rules::Rule,
};

use crate::inputs::Format;

/// A selected rule that did not run on one file.
#[derive(Clone, Debug)]
pub(crate) struct Skip {
    pub path: String,
    pub format: Format,
    pub rule: String,
    pub reason: String,
}

/// Files of one kind that skipped the same rules for the same reason.
pub(crate) struct SkipGroup<'a, K> {
    pub kind: K,
    pub reason: &'a str,
    pub rules: Vec<&'a str>,
    pub paths: Vec<&'a str>,
}

/// Narrows each file's rules and collects the skips across a run.
#[derive(Default)]
pub(crate) struct Applicability {
    skips: Vec<Skip>,
    applied: HashSet<String>,
    /// File-set rules whose sets hold none of the inputs.
    without_members: HashSet<RuleId>,
    /// The same rules for a whole run, to report when no checked file records the skip.
    skipped_by_run: Vec<RuleId>,
    unreadable: bool,
}

impl Applicability {
    /// For a run that needs the file-set rules in `due`.
    pub(crate) fn for_run(due: &DueFileSets) -> Self {
        Self {
            without_members: due.skipped.iter().cloned().collect(),
            skipped_by_run: due.skipped.clone(),
            ..Self::default()
        }
    }

    /// The selection for a file whose format is unknown. Its check fails, so the
    /// run can't pass.
    pub(crate) fn unreadable(&mut self) -> Selected {
        self.unreadable = true;
        Selected::default()
    }

    /// Keep the rules that can check `path`.
    ///
    /// # Errors
    /// Reports a rule whose `derivations` name a route from this format that
    /// can't run, because the configuration asked for that route. Also reports
    /// a worker rule that its named `sources` or `adapters` can't supply.
    pub(crate) fn narrow(
        &mut self,
        host: &Host,
        path: &Path,
        input: Option<&Path>,
        format: Format,
        Selected {
            builtin: rules,
            workers,
            file_sets,
            left_out,
        }: Selected,
    ) -> Result<Selected, String> {
        let config = host.configuration();
        let named = (path.as_os_str() != "-").then_some(path);
        let fields = config.structured(input)?.has_fields();
        let mut skipped = views::inapplicable(format, named, &rules, fields)?;
        for rule in &workers {
            if let Some(reason) = host.worker_rejection(input.unwrap_or(path), rule.id())? {
                skipped.push(views::Inapplicable {
                    rule: rule.id().clone(),
                    reason,
                });
            }
        }
        let without_members = file_sets
            .iter()
            .filter(|rule| self.without_members.contains(rule.id()));
        skipped.extend(without_members.map(|rule| views::Inapplicable {
            rule: rule.id().clone(),
            reason: NO_MEMBERS.into(),
        }));
        let ids: HashSet<String> = skipped.iter().map(|skip| skip.rule.to_string()).collect();
        self.skips.extend(skipped.into_iter().map(|skip| Skip {
            path: path.display().to_string(),
            format,
            rule: skip.rule.to_string(),
            reason: skip.reason,
        }));
        let kept: Vec<Rule> = rules
            .into_iter()
            .filter(|rule| !ids.contains(rule.id()))
            .collect();
        let [workers, file_sets] = [workers, file_sets].map(|mut rules| {
            rules.retain(|rule| !ids.contains(rule.id().as_str()));
            rules
        });
        self.applied.extend(
            kept.iter().map(|rule| rule.id().to_owned()).chain(
                workers
                    .iter()
                    .chain(&file_sets)
                    .map(|rule| rule.id().to_string()),
            ),
        );
        Ok(Selected {
            builtin: kept,
            workers,
            file_sets,
            left_out,
        })
    }

    /// Describe the rules that would run on `path`, and their facets. `named`
    /// overrides format detection. `file_sets` holds the enabled file-set rules.
    ///
    /// # Errors
    /// Reports invalid selections, as [`Self::narrow`] does.
    pub(crate) fn describe(
        &mut self,
        host: &Host,
        file_sets: &[FileSetRule],
        (path, absolute): (&Path, &Path),
        named: Option<&str>,
        selected: &[String],
    ) -> Result<(Vec<RuleDescription>, Vec<FacetDescription>), String> {
        let config = host.configuration();
        let name = |error| format!("{}: {error}", path.display());
        let input = Some(absolute);
        let rules = config.select(input, selected).map_err(name)?;
        let requested = [Requested::File(absolute.to_path_buf())];
        self.without_members = file_sets
            .iter()
            .filter(|rule| !rule.due(&requested))
            .map(|rule| rule.id().clone())
            .collect();
        let kept = match config.format(named, path) {
            Ok(format) => self
                .narrow(host, path, input, format, rules)
                .map_err(name)?,
            // Only a file-set rule can read a member with an unknown extension.
            Err(_) if file_sets.iter().any(|rule| rule.holds(absolute)) => {
                let file_sets: Vec<_> = rules
                    .file_sets
                    .into_iter()
                    .filter(|rule| !self.without_members.contains(rule.id()))
                    .collect();
                self.applied
                    .extend(file_sets.iter().map(|rule| rule.id().to_string()));
                Selected {
                    file_sets,
                    ..Selected::default()
                }
            }
            Err(error) => return Err(name(error)),
        };
        let ids = kept.ids();
        // An empty selection means every rule, so it can't stand for none.
        if ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        Ok((
            host.describe(input, &ids).map_err(name)?,
            config.describe_facets(input, &ids).map_err(name)?,
        ))
    }

    /// Reject a rule that the caller named but that no input can use. Running
    /// nothing for it would look like a pass. An unreadable file already fails
    /// the run, so it hides this case.
    ///
    /// # Errors
    /// Names the first such rule and why it didn't run.
    pub(crate) fn require(&self, selected: &[String]) -> Result<(), String> {
        self.skips
            .iter()
            .filter(|_| !self.unreadable)
            .find(|skip| selected.contains(&skip.rule) && !self.applied.contains(&skip.rule))
            .map_or(Ok(()), |skip| {
                Err(format!(
                    "{}: {} can't check any input: {}",
                    skip.path, skip.rule, skip.reason
                ))
            })
    }

    /// Add the skips to each artifact of the finished report. `key` gives the
    /// report's name for an input path.
    ///
    /// # Errors
    /// Reports a path that `key` can't name.
    pub(crate) fn record(
        &self,
        report: &mut RunReport,
        key: impl Fn(&Path) -> Result<String, String>,
    ) -> Result<(), String> {
        let mut by_path: BTreeMap<String, BTreeSet<(&str, &str)>> = BTreeMap::new();
        for skip in &self.skips {
            by_path
                .entry(key(Path::new(&skip.path))?)
                .or_default()
                .insert((&skip.rule, &skip.reason));
        }
        for (path, skips) in by_path {
            report.record_skipped(
                &path,
                skips.into_iter().map(|(rule, reason)| SkippedRule {
                    rule: rule.to_owned(),
                    reason: reason.to_owned(),
                }),
            );
        }
        Ok(())
    }

    /// Every rule that didn't run on a file: those left out for the file's
    /// format, and those that `report` left out once the file's type was known.
    /// Files that skipped the same rules for the same reason share a group.
    pub(crate) fn groups<'a>(&'a self, report: &'a RunReport) -> Vec<SkipGroup<'a, ()>> {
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
    pub(crate) fn summary(&self) -> Vec<String> {
        let without_files = self.skipped_without_files();
        let skips = self
            .skips
            .iter()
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
            .chain(
                (!without_files.is_empty())
                    .then(|| format!("skipped {}: {NO_MEMBERS}", without_files.join(", "))),
            )
            .collect()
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
