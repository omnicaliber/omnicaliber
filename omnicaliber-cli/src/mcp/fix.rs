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
    /// Null when this file could not produce a proposal; see errors.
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
    let mut applicability = Applicability::default();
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
    let context = Arc::new(context);
    let mut files = Vec::new();
    let mut report = RunReport::new(Vec::new(), false);
    let mut incomplete = false;
    for (path, rules) in selections {
        let worker = Arc::clone(&context);
        let root = root.clone();
        let display = path.display().to_string();
        let result = tokio::task::spawn_blocking(move || {
            tokio::runtime::Handle::current()
                .block_on(propose_file(&worker, &root, &path, rules?, tier))
        })
        .await;
        let proposal = match result {
            Ok(Ok((fixed, checked))) => {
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
            Ok(Err(error)) => {
                report = report.merge(crate::FileResult::failed(&display, error).report);
                None
            }
            Err(error) => {
                report = report.merge(
                    crate::FileResult::failed(&display, format!("file worker failed: {error}"))
                        .report,
                );
                None
            }
        };
        files.push(FixFile {
            path: display,
            proposal,
        });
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

async fn propose_file(
    context: &FileContext,
    root: &Path,
    path: &Path,
    rules: Selected,
    tier: Tier,
) -> Result<(Option<crate::FixedFile>, RunReport), String> {
    if context.cancel.cancelled() {
        return Err("cancelled".into());
    }
    let absolute = root.join(path);
    let format = context.format(path)?;
    let mut deterministic = context.deterministic(&rules)?;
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
    let display = path.display().to_string();
    let fixed = match context
        .fix_file(&absolute, &deterministic, tier, format, Some(&absolute))
        .await
    {
        Ok(fixed) => fixed,
        Err(error) => {
            // Keep valid original findings when a failed rule prevents proposing edits.
            let mut checked = context.check(&absolute, &display, &rules).await;
            checked.report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Fix,
                error,
            ));
            return Ok((None, checked.report));
        }
    };
    let checked = match context
        .report_fixed(
            &absolute,
            &display,
            format,
            &fixed.fixed,
            &rules,
            Some(&absolute),
        )
        .await
    {
        Ok(result) => result.report,
        Err(error) => crate::FileResult::failed(&display, error).report,
    };
    Ok((Some(fixed), checked))
}
