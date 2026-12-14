//! Runs the rules that compare files, once beside the checks of the files (ADR 0064).
use std::{
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::{Arc, OnceLock},
};

use omnicaliber_core::{
    config::Config,
    execution::{
        file_sets::{DueFileSets, FileSetOptions, FileSetResult, FileSetRun},
        run_results::FileSetRecord,
    },
    extractors::ConfiguredPrograms,
    plugins::{FileSetRule, Host, Requested, own_path},
};

use crate::{FileContext, FileResult};

/// The file-set rules of one run, and what they found once they have run.
#[derive(Default)]
pub(crate) struct FileSets {
    rules: Vec<FileSetRule>,
    /// The directory that reported paths are relative to.
    base: PathBuf,
    ran: OnceLock<FileSetRun>,
}

impl FileSets {
    /// The rules of `due`, for a run that names files from `base`.
    pub(crate) fn new(due: DueFileSets, base: PathBuf) -> Self {
        Self {
            rules: due.rules,
            base,
            ran: OnceLock::new(),
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Each rule that ran or failed.
    pub(crate) fn records(&self) -> &[FileSetRecord] {
        self.ran.get().map_or(&[], FileSetRun::records)
    }

    /// Reject a member that a baseline can't name.
    ///
    /// # Errors
    /// Names the rule and the first member outside the current directory.
    pub(crate) fn require_baseline_paths(&self) -> Result<(), String> {
        for rule in &self.rules {
            if let Some(member) = rule
                .members()
                .map(|member| name(&self.base, member))
                .find(|member| Path::new(member).is_absolute())
            {
                return Err(format!(
                    "{}: {member} is outside the current directory, so a baseline can't hold its \
                     findings; run from the configuration's directory",
                    rule.id()
                ));
            }
        }
        Ok(())
    }
}

/// The report's name for a member: relative to `base`, or absolute outside it.
fn name(base: &Path, path: &Path) -> String {
    let resolved = || {
        let base = base.canonicalize().ok()?;
        own_path(path)
            .strip_prefix(base)
            .ok()
            .map(Path::to_path_buf)
    };
    path.strip_prefix(base)
        .ok()
        .map(Path::to_path_buf)
        .or_else(resolved)
        .map_or_else(
            || path.display().to_string(),
            |path| path.display().to_string().replace(MAIN_SEPARATOR, "/"),
        )
}

/// Read command-line arguments before anything expands or filters them.
pub(crate) fn requested(arguments: &[PathBuf]) -> Vec<Requested> {
    arguments
        .iter()
        .filter_map(|argument| Requested::from_argument(argument))
        .collect()
}

/// Paths that a caller named, which are never globs.
pub(crate) fn named(paths: &[PathBuf]) -> Vec<Requested> {
    paths.iter().cloned().map(Requested::File).collect()
}

/// Whether a run on `arguments` needs a file-set rule. `selected` holds the rules
/// that the caller named.
///
/// # Errors
/// Reports a configuration that doesn't compile.
pub(crate) fn reaches(
    config: &Config,
    root: &Path,
    selected: &[String],
    arguments: &[PathBuf],
) -> Result<bool, String> {
    let config = config
        .clone()
        .compile(&crate::composition::registry()?, root)?;
    let host = Host::new(config, ConfiguredPrograms::Allowed)?;
    let requested = requested(arguments);
    Ok(host
        .file_sets(selected)?
        .iter()
        .any(|rule| rule.due(&requested)))
}

impl FileContext {
    /// Run the file-set rules before the files' own checks. `texts` holds fixed text to
    /// read instead of the files on disk.
    ///
    /// # Errors
    /// Reports a rule that the host can't look up. Failures of the rules themselves are
    /// in their records.
    pub(crate) async fn run_file_sets(
        self: &Arc<Self>,
        texts: Vec<(PathBuf, Vec<u8>)>,
    ) -> Result<(), String> {
        if self.file_sets.is_empty() {
            return Ok(());
        }
        let context = Arc::clone(self);
        let runtime = tokio::runtime::Handle::current();
        // Reading and parsing the members would keep Ctrl-C from being noticed.
        let ran = tokio::task::spawn_blocking(move || {
            let sets = &context.file_sets;
            let options = FileSetOptions {
                texts: &texts,
                display: &|path| name(&sets.base, path),
                planning: context.planning,
            };
            runtime.block_on(
                context
                    .host()?
                    .run_file_sets(&sets.rules, &options, &context.cancel),
            )
        })
        .await
        .map_err(|error| format!("file-set rules failed: {error}"))??;
        self.file_sets
            .ran
            .set(ran)
            .map_err(|_| "file-set rules ran twice".to_owned())
    }

    /// What the file-set rules found in one file, given by its absolute path.
    pub(crate) fn file_set_result(
        &self,
        path: Option<&Path>,
    ) -> Result<Option<FileSetResult>, String> {
        match (self.file_sets.ran.get(), path) {
            (Some(ran), Some(path)) => ran.file(self.host()?, path).map(Some),
            _ => Ok(None),
        }
    }

    /// The results for files that the run didn't check, then the rules' records.
    /// `checked` holds the absolute path of each file that it did.
    ///
    /// # Errors
    /// Reports a file that the configuration can't resolve.
    pub(crate) fn unchecked_file_sets(
        &self,
        checked: &[PathBuf],
    ) -> Result<Vec<FileResult>, String> {
        let Some(ran) = self.file_sets.ran.get() else {
            return Ok(Vec::new());
        };
        let host = self.host()?;
        let mut results = Vec::new();
        for path in ran.unchecked(checked) {
            let report = ran.file(host, &path)?.into_report();
            let key = name(&self.file_sets.base, &path);
            results.push(self.finalize_run(Path::new(&key), &key, report, Some(&path))?);
        }
        results.push(FileResult {
            report: ran.report(),
            output: Vec::new(),
        });
        Ok(results)
    }
}
