//! Checks files that a [`Host`] reads itself, for rule-test suites and library
//! callers. Each file takes the path that every other host uses: select its
//! rules, then run [`views::lint_file`].
use super::{
    file_sets::{FileSetOptions, FileSetRun, NO_MEMBERS},
    file_type::FileTypes,
    fix, linked_source,
    run_results::{ArtifactAccumulator, Completion, Failure, FailureSubject, RunReport},
    views::{self, FileInput, FileRequest, HostServices},
    worker_stage::WorkerInputs,
};
use crate::{
    config::Selected,
    formats::Format,
    plugins::{Admission, Cancellation, Host, Requested, read_stable},
};
use futures_util::{StreamExt, stream};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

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
    /// A rule that compares files can also report files that aren't in `paths`.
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
        let file_sets = self
            .target_file_sets(&targets, selected, &[], planning, cancel)
            .await?;
        let file_sets = file_sets.as_ref();
        let mut checks = stream::iter(&targets)
            .map(|target| async move {
                if planning {
                    Ok(RunReport::new(
                        vec![self.unevaluated(target)?.finish()],
                        true,
                    ))
                } else {
                    self.check_target(target, None, file_sets, cancel).await
                }
            })
            .buffered(self.jobs);
        let mut reports = vec![RunReport::new(Vec::new(), planning)];
        while let Some(report) = checks.next().await {
            reports.push(report?);
        }
        if let Some(file_sets) = file_sets {
            reports.extend(self.unchecked_reports(file_sets, &targets)?);
        }
        Ok(RunReport::merge_all(reports))
    }

    /// Check `content` as if it were the file at `path`, which needn't exist.
    ///
    /// # Errors
    /// Rejects an invalid selection, and a rule that can't check the file. The
    /// report holds later failures.
    pub async fn run_content(
        &self,
        path: &Path,
        content: &[u8],
        selected: &[String],
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        let targets = [self.target(path, selected)?];
        self.refresh_sources();
        let texts = [(targets[0].absolute.clone(), content.to_vec())];
        let file_sets = self
            .target_file_sets(&targets, selected, &texts, false, cancel)
            .await?;
        let report = self
            .check_target(&targets[0], Some(content), file_sets.as_ref(), cancel)
            .await?;
        self.with_file_sets(report, file_sets.as_ref(), &targets)
    }

    /// Run the file-set rules that apply to `targets`, if any do.
    async fn target_file_sets(
        &self,
        targets: &[Target<'_>],
        selected: &[String],
        texts: &[(PathBuf, Vec<u8>)],
        planning: bool,
        cancel: &Cancellation,
    ) -> Result<Option<FileSetRun>, String> {
        if targets
            .iter()
            .all(|target| target.rules.file_sets.is_empty())
        {
            return Ok(None);
        }
        let requested: Vec<_> = targets
            .iter()
            .map(|target| Requested::File(target.absolute.clone()))
            .collect();
        let due = self.due_file_sets(&requested, selected)?;
        // Like every other rule here, one that has nothing to check is an error.
        if let Some(skipped) = due.skipped.first() {
            return Err(format!("{skipped}: {NO_MEMBERS}"));
        }
        let display = |path: &Path| {
            targets
                .iter()
                .find(|target| target.absolute == path)
                .map_or(path, |target| target.path)
                .display()
                .to_string()
        };
        let options = FileSetOptions {
            texts,
            display: &display,
            planning,
        };
        self.run_file_sets(&due.rules, &options, cancel)
            .await
            .map(Some)
    }

    /// Add the records of the file-set rules and the files that only they report.
    fn with_file_sets(
        &self,
        report: RunReport,
        file_sets: Option<&FileSetRun>,
        targets: &[Target<'_>],
    ) -> Result<RunReport, String> {
        let Some(file_sets) = file_sets else {
            return Ok(report);
        };
        let mut reports = vec![report];
        reports.extend(self.unchecked_reports(file_sets, targets)?);
        Ok(RunReport::merge_all(reports))
    }

    fn unchecked_reports(
        &self,
        file_sets: &FileSetRun,
        targets: &[Target<'_>],
    ) -> Result<Vec<RunReport>, String> {
        let checked: Vec<_> = targets
            .iter()
            .map(|target| target.absolute.clone())
            .collect();
        let mut reports = vec![file_sets.report()];
        for path in file_sets.unchecked(&checked) {
            let mut report = file_sets.file(self, &path)?.into_report();
            report.identify(&path.display().to_string());
            reports.push(report);
        }
        Ok(reports)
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
        // An invalid selection fails before the file is read.
        self.target(path, selected)?;
        self.fix_content(path, read(path)?, selected, tier, cancel)
            .await
    }

    /// [`Self::fix`] for `content` as if it were the file at `path`, which
    /// needn't exist.
    ///
    /// # Errors
    /// Rejects an invalid selection, content that isn't text, and conflicting
    /// edits.
    pub async fn fix_content(
        &self,
        path: &Path,
        content: Vec<u8>,
        selected: &[String],
        tier: fix::Tier,
        cancel: &Cancellation,
    ) -> Result<FixOutcome, String> {
        let mut target = self.target(path, selected)?;
        // The rules that compare files offer no fix. They run once, on the fixed text.
        let file_sets = std::mem::take(&mut target.rules.file_sets);
        let left_out = target.rules.left_out.len();
        let ids = file_sets.iter().map(|rule| rule.id().clone());
        target.rules.left_out.extend(ids);
        self.refresh_sources();
        let original =
            String::from_utf8(content).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut source = original.clone();
        let mut session = fix::Session::new(&source);
        let (report, stop) = loop {
            let report = self
                .check_bytes(&target, source.as_bytes(), None, None, cancel)
                .await?;
            if report.completion() != Completion::Complete {
                break (report, fix::Stop::Incomplete);
            }
            match session.step_report(&source, &report, tier)? {
                fix::Step::Applied(next) => source = next,
                fix::Step::Done(stop) => break (report, stop),
            }
        };
        let report = if file_sets.is_empty() {
            report
        } else {
            target.rules.file_sets = file_sets;
            target.rules.left_out.truncate(left_out);
            let targets = [target];
            let texts = [(targets[0].absolute.clone(), source.clone().into_bytes())];
            let found = self
                .target_file_sets(&targets, selected, &texts, false, cancel)
                .await?;
            let report = self
                .check_bytes(&targets[0], source.as_bytes(), None, found.as_ref(), cancel)
                .await?;
            self.with_file_sets(report, found.as_ref(), &targets)?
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
        let format = config
            .format(self.named_format.as_deref(), path)
            .map_err(name)?;
        let fields = config
            .structured(Some(&absolute))
            .map_err(name)?
            .has_fields();
        // This host finds no checkout, and like any rule that can't check a file here,
        // one that needs it is an error.
        if let Some(rule) = rules.builtin.iter().find(|rule| linked_source::reads(rule)) {
            return Err(name(format!(
                "{}: linked-source rules run only in the CLI",
                rule.id()
            )));
        }
        let skipped =
            views::inapplicable(format, Some(path), &rules.builtin, fields).map_err(name)?;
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
        content: Option<&[u8]>,
        file_sets: Option<&FileSetRun>,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        if cancel.cancelled() {
            return self.failed(target, "cancelled".into());
        }
        let workers = &target.rules.workers;
        let admission = if workers.is_empty() {
            None
        } else {
            let length = content.map(|bytes| bytes.len() as u64);
            Some(self.admit(&target.absolute, length, workers, cancel).await)
        };
        let content = content.map_or_else(
            || read(target.path).map(Cow::Owned),
            |bytes| Ok(Cow::Borrowed(bytes)),
        );
        let checked = match content {
            Ok(bytes) => {
                self.check_bytes(target, &bytes, admission, file_sets, cancel)
                    .await
            }
            Err(error) => Err(error),
        };
        match checked {
            Ok(report) => Ok(report),
            Err(error) => {
                let failed = self.failed(target, error)?;
                let Some(run) = file_sets else {
                    return Ok(failed);
                };
                let mut found = run.file(self, &target.absolute)?.into_report();
                found.identify(&target.path.display().to_string());
                Ok(failed.combine(found))
            }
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
        file_sets: Option<&FileSetRun>,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        let file_sets = file_sets
            .map(|run| run.file(self, &target.absolute))
            .transpose()?;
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
                linked: None,
                left_out: &target.rules.left_out,
                file_sets: file_sets.as_ref(),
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
