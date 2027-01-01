//! Explain the file evidence from one check without evaluating any rule again.
use omnicaliber_core::{
    execution::{
        run::RunPlan,
        run_results::{FailureSubject, LinkOutcome, RunReport},
    },
    plugins::Host,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub(super) struct Options {
    /// Write dependency evidence to a new FILE. Use a .json suffix for JSON.
    /// Conflicts with --watch, --plan.
    #[arg(long = "dependency-report", value_name = "FILE", conflicts_with_all = ["enabled", "plan"])]
    pub(super) report: Option<PathBuf>,
    /// Show only this exact rule ID in the dependency report.
    #[arg(long, value_name = "ID", requires = "report")]
    dependency_rule: Option<String>,
    /// Show only checks of this path, including comparisons that contain it.
    #[arg(long, value_name = "PATH", requires = "report")]
    dependency_target: Option<String>,
}

type Key = (String, Option<String>);

pub(super) struct Inspection<'a> {
    options: &'a Options,
    file: &'a Path,
    base: PathBuf,
    checks: BTreeMap<Key, Check>,
}

#[derive(Default, Serialize)]
struct Check {
    complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    worker_reads: Option<&'static str>,
    inputs: BTreeSet<Input>,
}

#[derive(Serialize, PartialOrd, Ord, PartialEq, Eq)]
struct Input {
    role: &'static str,
    path: String,
    origin: &'static str,
    usage: &'static str,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl Options {
    pub(super) fn validate_output(
        &self,
        args: &super::Arguments,
        inputs: &[super::RunInput],
        cwd: &Path,
    ) -> Result<(), String> {
        let Some(file) = &self.report else {
            return Ok(());
        };
        validate_destination(
            file,
            "dependency report",
            args,
            inputs,
            cwd,
            args.cache_diagnostics.as_deref(),
        )
    }

    pub(super) fn enabled(&self) -> bool {
        self.report.is_some()
    }

    pub(super) fn prepare<'a>(&'a self, plan: &RunPlan, base: &Path) -> Option<Inspection<'a>> {
        let file = self.report.as_deref()?;
        let mut inspection = Inspection {
            options: self,
            file,
            base: base.into(),
            checks: BTreeMap::new(),
        };
        // A failed read can leave the artifact without selected rule IDs.
        for input in plan.inputs() {
            for id in input.rules.ids() {
                if !plan
                    .file_sets()
                    .rules
                    .iter()
                    .any(|rule| rule.id().as_str() == id)
                {
                    inspection.document(&id, input.input.key());
                }
            }
        }
        for (path, ids) in plan.skips().unreadable_inputs() {
            for id in ids {
                if let Some(check) = inspection.document(id, path) {
                    check.document(path, "unreadable");
                }
            }
        }
        Some(inspection)
    }
}

impl Inspection<'_> {
    fn document(&mut self, rule: &str, path: &str) -> Option<&mut Check> {
        if self
            .options
            .dependency_rule
            .as_ref()
            .is_some_and(|id| id != rule)
            || self
                .options
                .dependency_target
                .as_ref()
                .is_some_and(|target| target != path)
        {
            return None;
        }
        Some(
            self.checks
                .entry((rule.into(), Some(path.into())))
                .or_default(),
        )
    }

    fn collect(&mut self, report: &RunReport) {
        let mut failed = BTreeSet::new();
        for artifact in report.artifacts() {
            if artifact
                .failures()
                .iter()
                .any(|f| f.subject == FailureSubject::Input)
            {
                failed.insert(artifact.path());
            }
            for skip in artifact.skipped() {
                self.checks
                    .remove(&(skip.rule.clone(), Some(artifact.path().clone())));
            }
            for id in artifact.selected() {
                if report.file_sets().iter().any(|set| set.rule == *id) {
                    continue;
                }
                let Some(check) = self.document(id.as_str(), artifact.path()) else {
                    continue;
                };
                check.complete = artifact.completed().contains(id);
                if artifact.snapshot().is_some() || check.complete {
                    check.document(artifact.path(), "read");
                }
                for (name, input) in artifact.inputs().get(id.as_str()).into_iter().flatten() {
                    if name == "primary" && input.source == "primary" && input.evaluation.is_none()
                    {
                        continue;
                    }
                    check.inputs.insert(Input {
                        role: "worker_input",
                        path: safe_path(&input.path),
                        origin: "host",
                        usage: "evaluation",
                        state: capture_state(input.snapshot.is_some(), input.error.is_some()),
                        name: Some(safe_path(name)),
                    });
                }
                if id.as_str() == "omnicaliber/references-exist" {
                    for links in artifact.link_checks() {
                        check.references(links);
                    }
                }
            }
        }
        for ((_, target), check) in &mut self.checks {
            if let Some(path) = target
                && !check.inputs.iter().any(|i| i.role == "document")
            {
                check.document(
                    path,
                    if failed.contains(path) {
                        "unreadable"
                    } else {
                        "unknown"
                    },
                );
            }
        }
    }

    fn comparisons(&mut self, report: &RunReport) {
        for record in report.file_sets() {
            if self
                .options
                .dependency_rule
                .as_deref()
                .is_some_and(|id| id != record.rule.as_str())
                || self
                    .options
                    .dependency_target
                    .as_ref()
                    .is_some_and(|target| {
                        !record.sets.values().any(|set| {
                            set.members
                                .iter()
                                .chain(&set.unlisted)
                                .any(|m| &m.path == target)
                        })
                    })
            {
                continue;
            }
            let check = self
                .checks
                .entry((record.rule.to_string(), None))
                .or_default();
            check.complete =
                record.failures.is_empty() && record.sets.values().all(|set| set.complete);
            for (name, set) in &record.sets {
                for (role, member) in set
                    .members
                    .iter()
                    .map(|m| ("member", m))
                    .chain(set.unlisted.iter().map(|m| ("unlisted", m)))
                {
                    check.inputs.insert(Input {
                        role,
                        path: safe_path(&member.path),
                        origin: "host",
                        usage: "comparison",
                        state: capture_state(member.snapshot.is_some(), member.error.is_some()),
                        name: Some(safe_path(name)),
                    });
                }
            }
        }
    }

    pub(super) fn write(mut self, host: &Host, report: &RunReport) -> Result<(), String> {
        self.collect(report);
        self.comparisons(report);
        let mut rows = Vec::new();
        for ((rule, target), mut check) in self.checks {
            if let Some(files) = host.worker_dependencies(&rule) {
                check.worker_reads = Some("unknown");
                let origin = if files.fallback {
                    "fallback"
                } else {
                    "declaration"
                };
                for (paths, role, origin) in [
                    (files.command, "command", "host"),
                    (files.helpers, "implementation", origin),
                ] {
                    for path in paths {
                        check.inputs.insert(Input {
                            role,
                            path: safe_path(
                                &path
                                    .strip_prefix(&self.base)
                                    .unwrap_or(&path)
                                    .to_string_lossy(),
                            ),
                            origin,
                            usage: "baseline_content",
                            state: if role == "command" {
                                "observed"
                            } else {
                                "declared"
                            },
                            name: None,
                        });
                    }
                }
            }
            rows.push(Row {
                rule,
                target: target.as_deref().map(safe_path),
                check,
            });
        }
        let data = if self.file.extension().is_some_and(|e| e == "json") {
            let mut json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
            json.push('\n');
            json
        } else {
            text(&rows)
        };
        std::fs::File::create_new(self.file)
            .and_then(|mut file| std::io::Write::write_all(&mut file, data.as_bytes()))
            .map_err(|e| format!("{}: {e}", self.file.display()))
    }
}

impl Check {
    fn references(&mut self, links: &omnicaliber_core::execution::run_results::LinkChecks) {
        for path in &links.lookups {
            self.inputs.insert(Input {
                role: "lookup",
                path: safe_path(path),
                origin: "host",
                usage: "watch_existence",
                state: "observed",
                name: Some(safe_path(&links.from.project)),
            });
        }
        for link in &links.occurrences {
            let state = match link.outcome {
                LinkOutcome::Missing => "missing",
                LinkOutcome::Verified(_) => "present",
                LinkOutcome::MissingFragment => "missing_fragment",
                LinkOutcome::Other => "unknown",
            };
            let path = link
                .destination
                .split(['?', '#'])
                .next()
                .unwrap_or_default();
            let fragment = link
                .destination
                .split_once('#')
                .is_some_and(|(_, f)| !f.is_empty());
            self.inputs.insert(Input {
                role: "reference",
                path: if path.is_empty() {
                    safe_path(&links.from.path)
                } else {
                    safe_path(path)
                },
                origin: "host",
                usage: match link.outcome {
                    LinkOutcome::Other => "unknown",
                    LinkOutcome::MissingFragment => "fragment",
                    LinkOutcome::Verified(_) if fragment => "fragment",
                    _ => "resolution",
                },
                state,
                name: None,
            });
        }
    }

    fn document(&mut self, path: &str, state: &'static str) {
        self.inputs.insert(Input {
            role: "document",
            path: safe_path(path),
            origin: "host",
            usage: "evaluation",
            state,
            name: None,
        });
    }
}

#[derive(Serialize)]
struct Row {
    rule: String,
    target: Option<String>,
    #[serde(flatten)]
    check: Check,
}

fn capture_state(captured: bool, failed: bool) -> &'static str {
    match (captured, failed) {
        (false, false) => "unknown",
        (false, true) => "unreadable",
        (true, true) => "incomplete",
        (true, false) => "read",
    }
}

fn safe_path(path: &str) -> String {
    if path.contains(['@', '?', '#', '='])
        || path.chars().any(char::is_control)
        || path.contains("://")
        || path.starts_with("//")
    {
        return "<redacted>".into();
    }
    path.into()
}

fn text(rows: &[Row]) -> String {
    let mut out = String::new();
    for Row {
        rule,
        target,
        check,
    } in rows
    {
        let _ = writeln!(
            out,
            "{rule} {} {}{}",
            target.as_deref().unwrap_or("<file sets>"),
            if check.complete {
                "complete"
            } else {
                "incomplete"
            },
            if check.worker_reads.is_some() {
                " (worker reads unknown)"
            } else {
                ""
            }
        );
        for Input {
            role,
            path,
            origin,
            usage,
            state,
            name,
        } in &check.inputs
        {
            let _ = writeln!(
                out,
                "  {role}{} {path} [{origin}, {usage}, {state}]",
                name.as_ref().map_or_else(String::new, |n| format!(" {n}"))
            );
        }
    }
    out
}

pub(super) fn validate_destination(
    file: &Path,
    label: &str,
    args: &super::Arguments,
    inputs: &[super::RunInput],
    cwd: &Path,
    other_report: Option<&Path>,
) -> Result<(), String> {
    // Creating the report here could add it to a file set or resolve a missing link.
    let output = cwd.join(file);
    if output.symlink_metadata().is_ok() {
        return Err(format!("{label} requires a new file: {}", file.display()));
    }
    let key = |path: &Path| {
        let path = cwd.join(path);
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => parent
                .canonicalize()
                .map_or(path.clone(), |dir| dir.join(name)),
            _ => path,
        }
    };
    let destination = key(&output);
    let others = [
        &args.write_baseline,
        &args.save_run,
        &args.accounting_report,
        &args.decision_trace,
    ];
    if inputs
        .iter()
        .filter_map(super::RunInput::path)
        .chain(other_report)
        .chain(others.iter().filter_map(|other| other.as_deref()))
        .any(|other| key(other) == destination)
    {
        return Err(format!(
            "{label} must be separate from inputs and other outputs"
        ));
    }
    Ok(())
}

pub(super) fn protect_accounting_inputs<'a>(
    output: &Path,
    paths: impl Iterator<Item = &'a Path>,
) -> Result<(), String> {
    #[cfg(unix)]
    let metadata = output
        .metadata()
        .map_err(|e| format!("accounting report {}: {e}", output.display()))?;
    for other in paths {
        #[cfg(unix)]
        let same = {
            use std::os::unix::fs::MetadataExt;
            other
                .metadata()
                .map(|peer| (metadata.dev(), metadata.ino()) == (peer.dev(), peer.ino()))
        };
        #[cfg(not(unix))]
        let same = same_file::is_same_file(output, other);
        match same {
            Ok(true) => {
                return Err(format!(
                    "accounting report must be separate from inputs and other outputs: {} conflicts with {}",
                    output.display(),
                    other.display()
                ));
            }
            Ok(false) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => {
                return Err(format!(
                    "accounting report {}: cannot compare with {}: {e}",
                    output.display(),
                    other.display()
                ));
            }
        }
    }
    Ok(())
}
