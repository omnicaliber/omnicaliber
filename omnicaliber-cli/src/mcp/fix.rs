//! Read-only fix proposals and validation on the proposed text.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use omnicaliber_core::Severity;
use omnicaliber_core::config::Selected;
use omnicaliber_core::execution::fix::{Stop, Tier};
use omnicaliber_core::execution::run_results::{Completion, Failure, RunReport};
use omnicaliber_core::extractors::ConfiguredPrograms;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BudgetStatus, LintFinding, SkippedRules, UnreadText};
use crate::FileContext;
use crate::applicability::Applicability;
use crate::model_services::Providers;
use crate::server_context::ToolCall;

#[derive(Debug, Deserialize, JsonSchema)]
pub(super) struct FixParams {
    /// Non-empty list of workspace-relative text file paths. Absolute paths,
    /// parent components, stdin, and binary formats are rejected. No glob expansion.
    pub paths: Vec<String>,
    /// Run only these rule IDs; omit or leave empty for all applicable rules.
    #[serde(default)]
    pub rules: Vec<String>,
    /// Include unsafe fixes. Defaults to false. Display-only fixes never apply.
    #[serde(default)]
    pub unsafe_fixes: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct FixToolResult {
    /// One entry per requested path, in request order, including failed files.
    files: Vec<FixFile>,
    /// Validation findings on proposed content, or original files without proposals.
    findings: Vec<LintFinding>,
    /// Failures remain reportable alongside successful proposals and findings.
    errors: Vec<String>,
    /// Selected rules that can't check some files, grouped by reason. They do
    /// not make the result incomplete.
    skipped: Vec<SkippedRules>,
    /// Text that prose rules did not check because it may not be prose.
    unread: Vec<UnreadText>,
    /// Whether any reported finding gates the run.
    blocking: bool,
    /// True on errors, budget skips, cycles, or the fix pass cap.
    pub incomplete: bool,
    /// Session accounting; null on a server without a budget.
    pub budget: Option<BudgetStatus>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct FixFile {
    path: String,
    /// Null when this file could not produce a proposal; see errors. Also null, with no
    /// error, for a file that only rules over sets of files read.
    proposal: Option<Proposal>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Proposal {
    /// Snapshot read before fixing. Compare with disk before applying the proposal.
    original_content: String,
    /// Full replacement text, including unchanged text when no fix applied.
    proposed_content: String,
    /// Passes that changed the text.
    passes: usize,
    /// Why fixing stopped: converged, capped, cycle, or incomplete.
    stop: FixStop,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum FixStop {
    Converged,
    Capped,
    Cycle,
    Incomplete,
}

impl From<Stop> for FixStop {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Converged => Self::Converged,
            Stop::Capped => Self::Capped,
            Stop::Cycle => Self::Cycle,
            Stop::Incomplete => Self::Incomplete,
        }
    }
}

pub(super) async fn propose(
    root: PathBuf,
    paths: Vec<PathBuf>,
    selected: Vec<String>,
    unsafe_fixes: bool,
    call: ToolCall<'_>,
) -> Result<FixToolResult, String> {
    let crate::Loaded {
        config,
        root: config_root,
        path: config_path,
        ..
    } = crate::read_config_from(None, &root)?;
    let providers = Providers::of(&config);
    let mut context = crate::server_context::structured_context(
        config.compile(&crate::composition::registry()?, &config_root)?,
        Some(call.network),
        Severity::Info,
        call.trusted.programs(&root, config_path.as_deref()),
        &call.cancel,
    )?;
    context.checkout = crate::linked_files::Checkout::new(root.clone());
    let tier = if unsafe_fixes {
        Tier::Unsafe
    } else {
        Tier::Safe
    };
    let named: Vec<_> = paths.iter().map(|path| root.join(path)).collect();
    let due = context
        .host()?
        .due_file_sets(&crate::file_sets::named(&named), &selected)?;
    // Only a file-set rule can read a member with an unknown extension.
    let (paths, unread): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
        let absolute = root.join(path);
        context.file_format(&absolute).is_ok()
            || !due.rules.iter().any(|rule| rule.holds(&absolute))
    });
    let checked: Vec<_> = paths.iter().map(|path| root.join(path)).collect();
    let mut applicability = Applicability::for_run(&due);
    let selections: Vec<_> = paths
        .into_iter()
        .map(|path| {
            let rules = select(&context, &root, &path, &selected, &mut applicability);
            (path, rules)
        })
        .collect();
    applicability.require(&selected)?;
    let rules = selections
        .iter()
        .filter_map(|(_, rules)| rules.as_ref().ok());
    let models = call
        .models
        .connect(&providers, context.host()?, rules)
        .await?;
    context.use_models(models);
    context.file_sets = crate::file_sets::FileSets::new(due, root.clone());
    let context = Arc::new(context);
    let (proposals, texts) = fix_all(&context, &root, selections, tier).await;
    context.run_file_sets(texts).await?;
    let (mut files, mut report, incomplete) = report_all(&context, &root, proposals).await;
    files.extend(unread.into_iter().map(|path| FixFile {
        path: path.display().to_string(),
        proposal: None,
    }));
    for result in context.unchecked_file_sets(&checked)? {
        report = report.merge(result.report);
    }
    let findings = LintFinding::shown(&report, Severity::Info);
    let errors = crate::report_errors(&report);
    Ok(FixToolResult {
        blocking: findings.iter().any(|finding| finding.blocking),
        incomplete: incomplete || report.completion() != Completion::Complete,
        files,
        findings,
        errors,
        skipped: SkippedRules::capture(&applicability, &report),
        unread: UnreadText::capture(&report),
        budget: None,
    })
}

/// A file's rules, and its fixed text or why it has none.
type Fixed = Result<(Selected, Result<crate::FixedFile, String>), String>;

/// Fix every file before any check, because a rule that compares files reads all of the
/// fixed text. Returns each result, and the fixed text by absolute path.
async fn fix_all(
    context: &Arc<FileContext>,
    root: &Path,
    selections: Vec<(PathBuf, Result<Selected, String>)>,
    tier: Tier,
) -> (Vec<(PathBuf, Fixed)>, Vec<(PathBuf, Vec<u8>)>) {
    let mut proposals = Vec::new();
    let mut texts = Vec::new();
    for (path, rules) in selections {
        let (worker, key, own_root) = (Arc::clone(context), path.clone(), root.to_path_buf());
        let fixed = on_worker(async move || {
            let rules = rules?;
            let fixed = fix(&worker, &own_root, &key, &rules, tier).await?;
            Ok((rules, fixed))
        })
        .await;
        if let Ok((_, Ok(fixed))) = &fixed {
            texts.push((root.join(&path), fixed.fixed.clone().into_bytes()));
        }
        proposals.push((path, fixed));
    }
    (proposals, texts)
}

/// Check each file's fixed text. Returns the proposals, the findings, and whether a fix
/// loop stopped early.
async fn report_all(
    context: &Arc<FileContext>,
    root: &Path,
    proposals: Vec<(PathBuf, Fixed)>,
) -> (Vec<FixFile>, RunReport, bool) {
    let mut files = Vec::new();
    let mut report = RunReport::new(Vec::new(), false);
    let mut incomplete = false;
    for (path, fixed) in proposals {
        let display = path.display().to_string();
        let own_path = root.join(&path);
        let (worker, root) = (Arc::clone(context), root.to_path_buf());
        let result = match fixed {
            Ok((rules, fixed)) => {
                on_worker(async move || check(&worker, &root, &path, &rules, fixed).await).await
            }
            Err(error) => Err(error),
        };
        let proposal = match result {
            Ok((fixed, checked)) => {
                report = report.merge(checked);
                fixed.map(|fixed| {
                    incomplete |= fixed.stop != Stop::Converged;
                    Proposal {
                        original_content: fixed.original,
                        proposed_content: fixed.fixed,
                        passes: fixed.passes,
                        stop: fixed.stop.into(),
                    }
                })
            }
            Err(error) => {
                let failed = crate::FileResult::failed(&display, error);
                let failed = context.with_file_sets(&own_path, &display, failed);
                report = report.merge(failed.report);
                None
            }
        };
        files.push(FixFile {
            path: display,
            proposal,
        });
    }
    (files, report, incomplete)
}

/// Select the rules that can check one text file.
fn select(
    context: &FileContext,
    root: &Path,
    path: &Path,
    selected: &[String],
    applicability: &mut Applicability,
) -> Result<Selected, String> {
    let absolute = root.join(path);
    let host = context.host()?;
    let config = host.configuration();
    let rules = config.select(Some(&absolute), selected)?;
    let format = context
        .file_format(&absolute)
        .inspect_err(|_| drop(applicability.unreadable()))?;
    if !format.is_text() {
        return Err("image, PDF, and DOCX inputs have no editable text source".into());
    }
    applicability.narrow(host, path, Some(&absolute), format, rules)
}

/// Run work that never yields off the thread that serves requests.
async fn on_worker<T: Send + 'static>(
    work: impl AsyncFnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(move || tokio::runtime::Handle::current().block_on(work()))
        .await
        .unwrap_or_else(|error| Err(format!("file worker failed: {error}")))
}

/// Fix one file. The inner error says why it has no proposal, and its original text
/// is checked instead.
async fn fix(
    context: &FileContext,
    root: &Path,
    path: &Path,
    rules: &Selected,
    tier: Tier,
) -> Result<Result<crate::FixedFile, String>, String> {
    if context.cancel.cancelled() {
        return Err("cancelled".into());
    }
    let absolute = root.join(path);
    let format = context.format(path)?;
    let mut deterministic = context.deterministic(rules)?;
    // Rules that can't run here don't keep the others from proposing fixes. The
    // check of the proposed text reports them.
    if matches!(
        context.host()?.programs(),
        ConfiguredPrograms::Blocked { .. }
    ) {
        let blocked = deterministic.workers.drain(..);
        deterministic
            .left_out
            .extend(blocked.map(|rule| rule.id().clone()));
    }
    Ok(context
        .fix_file(&absolute, &deterministic, tier, format, Some(&absolute))
        .await)
}

/// Check the proposed text with every rule.
async fn check(
    context: &FileContext,
    root: &Path,
    path: &Path,
    rules: &Selected,
    fixed: Result<crate::FixedFile, String>,
) -> Result<(Option<crate::FixedFile>, RunReport), String> {
    let absolute = root.join(path);
    let display = path.display().to_string();
    let fixed = match fixed {
        Ok(fixed) => fixed,
        Err(error) => {
            // Keep valid original findings when a failed rule prevents proposing edits.
            let mut checked = context.check(&absolute, &display, rules).await;
            checked.report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Fix,
                error,
            ));
            return Ok((None, checked.report));
        }
    };
    let format = context.format(path)?;
    let checked = match context
        .report_fixed(
            &absolute,
            &display,
            format,
            &fixed.fixed,
            rules,
            Some(&absolute),
        )
        .await
    {
        Ok(result) => result.report,
        Err(error) => crate::FileResult::failed(&display, error).report,
    };
    Ok((Some(fixed), checked))
}
