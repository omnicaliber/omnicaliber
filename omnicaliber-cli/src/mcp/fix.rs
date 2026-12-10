//! Read-only fix proposals and validation on the proposed text.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use omnicaliber_core::Severity;
use omnicaliber_core::execution::fix::{Stop, Tier};
use omnicaliber_core::execution::run_results::{Completion, Failure, RunReport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BudgetStatus, LintFinding};
use crate::inputs::FormatOptions;
use crate::{FileContext, Format, LoadedInput, OpenRouter};

#[derive(Debug, Deserialize, JsonSchema)]
pub(super) struct FixParams {
    /// Non-empty list of workspace-relative text file paths. Absolute paths,
    /// parent components, stdin, and binary formats are rejected. No glob expansion.
    pub paths: Vec<String>,
    /// Run only these rule IDs; omit or leave empty for all applicable rules.
    /// Remote rules require a server launched with a budget.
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
    provider: Option<OpenRouter>,
    urls: Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<FixToolResult, String> {
    let (config, config_root) = crate::read_config_from(None, &root)?;
    let context = Arc::new(crate::server_context::structured_context(
        config.compile(&crate::composition::registry()?, &config_root)?,
        provider,
        Some(urls),
        Severity::Info,
    ));
    let tier = if unsafe_fixes {
        Tier::Unsafe
    } else {
        Tier::Safe
    };
    let mut files = Vec::new();
    let mut report = RunReport::new(Vec::new(), false);
    let mut incomplete = false;
    for path in paths {
        let worker = Arc::clone(&context);
        let root = root.clone();
        let selected = selected.clone();
        let display = path.display().to_string();
        let result = tokio::task::spawn_blocking(move || {
            tokio::runtime::Handle::current()
                .block_on(propose_file(&worker, &root, &path, &selected, tier))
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
    let filter = omnicaliber_core::reporting::FindingFilter {
        show_accepted: false,
        show_low_confidence: false,
        ..Default::default()
    };
    let findings: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            artifact
                .findings()
                .iter()
                .filter(|finding| filter.includes(finding))
                .map(|finding| LintFinding::capture(artifact.path(), finding))
        })
        .collect();
    let errors = crate::report_errors(&report);
    Ok(FixToolResult {
        blocking: findings.iter().any(|finding| finding.blocking),
        incomplete: incomplete || report.completion() != Completion::Complete,
        files,
        findings,
        errors,
        budget: None,
    })
}

async fn propose_file(
    context: &FileContext,
    root: &Path,
    path: &Path,
    selected: &[String],
    tier: Tier,
) -> Result<(Option<crate::FixedFile>, RunReport), String> {
    let absolute = root.join(path);
    let config = context.config.as_ref().ok_or("missing configuration")?;
    let mut rules = config.select(Some(&absolute), selected)?;
    if context.provider.is_none() {
        rules.retain(|rule| !rule.metadata().requires_provider());
    }
    let format = Format::select(None, path);
    if matches!(format, Format::Image | Format::Pdf | Format::Docx) {
        return Err("image, PDF, and DOCX inputs have no editable text source".into());
    }
    format.validate(
        &rules,
        false,
        config.structured(Some(&absolute))?.has_fields(),
    )?;
    let deterministic = rules
        .iter()
        .filter(|rule| !rule.metadata().requires_provider())
        .cloned()
        .collect::<Vec<_>>();
    let display = path.display().to_string();
    let fixed = match context
        .fix_file(&absolute, &deterministic, tier, format, Some(&absolute))
        .await
    {
        Ok(fixed) => fixed,
        Err(error) => {
            // Keep valid original findings when a failed rule prevents proposing edits.
            let mut checked = context.check(&absolute, &display, &rules).await;
            checked.report.fail(Failure {
                extension: "fix".into(),
                message: error,
            });
            return Ok((None, checked.report));
        }
    };
    let scoped = context
        .provider
        .as_ref()
        .map(|client| client.clone().with_artifact(display.clone()));
    let loaded = LoadedInput::Text(fixed.fixed.clone());
    let checked = match context
        .report_loaded(
            path,
            &display,
            &loaded,
            &rules,
            scoped.as_ref(),
            Some(&absolute),
        )
        .await
    {
        Ok(result) => result.report,
        Err(error) => crate::FileResult::failed(&display, error).report,
    };
    Ok((Some(fixed), checked))
}
