//! Checks files that a [`Host`] reads itself, for rule-test suites and library
//! callers. Each file takes the path that every other host uses: select its
//! rules, then run [`views::lint_file`].
use super::{
    file_type::FileTypes,
    fix,
    run_results::{ArtifactAccumulator, Completion, Failure, FailureSubject, RunReport},
    views::{self, FileInput, FileRequest, HostServices},
    worker_stage::WorkerInputs,
};
use crate::{
    config::Selected,
    formats::Format,
    plugins::{Admission, Cancellation, Host, read_stable},
};
use futures_util::{StreamExt, stream};
use std::path::{Path, PathBuf};

/// Result of applying a file's fixes to a fixed point (ADR 0019). The source is
/// never written here; the caller decides whether to write it or show a diff.
#[derive(Debug)]
pub struct FixOutcome {
    /// Source before any fix was applied.
    pub original: String,
    /// Source after fixes reached a fixed point.
    pub fixed: String,
    /// Number of passes that changed the text.
    pub passes: usize,
    /// Why the fixed-point loop stopped.
    pub stop: fix::Stop,
    /// Findings surviving on the final (fixed) source; these still gate the run.
    pub report: RunReport,
}

impl FixOutcome {
    /// Whether applying fixes changed the source.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.original != self.fixed
    }
}

/// One file and the rules to run on it.
struct Target<'a> {
    path: &'a Path,
    absolute: PathBuf,
    format: Format,
    rules: Selected,
}

impl Host {
    /// Check `paths` with the rules that the configuration enables for each, or
    /// with only the `selected` ones. Planning reads no file and starts no worker.
    ///
    /// # Errors
    /// Rejects an invalid selection, and a rule that can't check one of the
    /// files, before reading any of them. The report holds later failures.
    pub async fn run(
        &self,
        paths: &[PathBuf],
        selected: &[String],
        planning: bool,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        let targets = paths
            .iter()
            .map(|path| self.target(path, selected))
            .collect::<Result<Vec<_>, _>>()?;
        self.refresh_sources();
        let mut checks = stream::iter(&targets)
            .map(|target| async move {
                if planning {
                    Ok(RunReport::new(
                        vec![self.unevaluated(target)?.finish()],
                        true,
                    ))
                } else {
                    self.check_target(target, cancel).await
                }
            })
            .buffered(self.jobs);
        let mut reports = vec![RunReport::new(Vec::new(), planning)];
        while let Some(report) = checks.next().await {
            reports.push(report?);
        }
        Ok(RunReport::merge_all(reports))
    }

    /// Apply the fixes of a file's rules to a fixed point at the requested tier,
    /// and report the findings that survive. Never writes to disk.
    ///
    /// # Errors
    /// Rejects an invalid selection, a file that isn't readable text, and
    /// conflicting edits.
    pub async fn fix(
        &self,
        path: &Path,
        selected: &[String],
        tier: fix::Tier,
        cancel: &Cancellation,
    ) -> Result<FixOutcome, String> {
        let target = self.target(path, selected)?;
        self.refresh_sources();
        let original = String::from_utf8(read(path)?)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut source = original.clone();
        let mut session = fix::Session::new(&source);
        let (report, stop) = loop {
            let report = self
                .check_bytes(&target, source.as_bytes(), None, cancel)
                .await?;
            if report.completion() != Completion::Complete {
                break (report, fix::Stop::Incomplete);
            }
            match session.step_report(&source, &report, tier)? {
                fix::Step::Applied(next) => source = next,
                fix::Step::Done(stop) => break (report, stop),
            }
        };
        Ok(FixOutcome {
            original,
            fixed: source,
            passes: session.passes(),
            stop,
            report,
        })
    }

    fn target<'a>(&self, path: &'a Path, selected: &[String]) -> Result<Target<'a>, String> {
        let name = |error| format!("{}: {error}", path.display());
        let config = self.configuration();
        let absolute = std::path::absolute(path).map_err(|error| name(error.to_string()))?;
        let rules = config.select(Some(&absolute), selected).map_err(name)?;
        let format = config.format(None, path).map_err(name)?;
        let fields = config
            .structured(Some(&absolute))
            .map_err(name)?
            .has_fields();
        let skipped = views::inapplicable(format, &rules.builtin, fields).map_err(name)?;
        if let Some(skip) = skipped.first() {
            return Err(name(format!("{}: {}", skip.rule, skip.reason)));
        }
        for rule in &rules.workers {
            if let Some(reason) = self.worker_rejection(&absolute, rule.id()).map_err(name)? {
                return Err(name(format!("{}: {reason}", rule.id())));
            }
        }
        Ok(Target {
            path,
            absolute,
            format,
            rules,
        })
    }

    /// An artifact that lists the file's rules and holds no results.
    fn unevaluated(&self, target: &Target<'_>) -> Result<ArtifactAccumulator, String> {
        let policy = self
            .configuration()
            .finding_policy(Some(&target.absolute))?;
        Ok(ArtifactAccumulator::select(
            target.path.display().to_string(),
            "unevaluated",
            target.rules.ids().iter(),
        )
        .with_finding_policy(policy))
    }

    async fn check_target(
        &self,
        target: &Target<'_>,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        if cancel.cancelled() {
            return self.failed(target, "cancelled".into());
        }
        let workers = &target.rules.workers;
        let admission = if workers.is_empty() {
            None
        } else {
            Some(self.admit(&target.absolute, None, workers, cancel).await)
        };
        let checked = match read(target.path) {
            Ok(bytes) => self.check_bytes(target, &bytes, admission, cancel).await,
            Err(error) => Err(error),
        };
        match checked {
            Ok(report) => Ok(report),
            Err(error) => self.failed(target, error),
        }
    }

    fn failed(&self, target: &Target<'_>, error: String) -> Result<RunReport, String> {
        let mut artifact = self.unevaluated(target)?;
        artifact.fail(Failure::stage(FailureSubject::Input, error));
        Ok(RunReport::new(vec![artifact.finish()], false))
    }

    async fn check_bytes(
        &self,
        target: &Target<'_>,
        bytes: &[u8],
        admission: Option<Admission>,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        let config = self.configuration();
        let path = Some(target.absolute.as_path());
        let name = target.path.display().to_string();
        let selection = config.structured(path)?;
        let provider = self.model_provider(&name, cancel);
        let mut report = views::lint_file(
            FileRequest {
                format: target.format,
                input: FileInput::Bytes(bytes),
                rules: &target.rules.builtin,
                selection: &selection,
                types: Some(FileTypes {
                    config,
                    path,
                    gate: None,
                }),
                project: None,
                left_out: &target.rules.left_out,
                workers: Some(WorkerInputs {
                    rules: &target.rules.workers,
                    path,
                    admission,
                    planning: false,
                }),
            },
            HostServices {
                provider: provider.as_ref(),
                classifier: None,
                urls: self.urls.as_deref(),
                issues: None,
                extractors: Some(&self.extractors),
                plugins: Some(self),
            },
            cancel,
        )
        .await?;
        report.identify(&name);
        report.apply_policy(&config.finding_policy(path)?);
        Ok(report)
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    read_stable(path, u64::MAX).map_err(|error| format!("{}: {error}", path.display()))
}
