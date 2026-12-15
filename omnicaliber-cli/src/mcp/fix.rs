//! Read-only fix proposals and validation on the proposed text.
use std::path::{Path, PathBuf};

use omnicaliber_core::Severity;
use omnicaliber_core::execution::fix::{Stop, Tier};
use omnicaliber_core::execution::run::{FixHost, FixedFile, Reject, RunOutcome};
use omnicaliber_core::execution::run_input::RunInput;
use omnicaliber_core::execution::run_results::Completion;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BudgetStatus, LintFinding, SkippedRules, UnreadText};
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
    /// error, for a file that only rules over sets of files read, or that every rule
    /// skipped.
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

/// Collects the proposals. Nothing is written, so the run never needs to know whether a
/// file changed meanwhile.
#[derive(Default)]
struct Proposals(Vec<(RunInput, FixedFile)>);

impl FixHost for Proposals {
    fn before_read(&mut self, _: &RunInput) -> Result<(), String> {
        Ok(())
    }

    fn fixed(&mut self, input: &RunInput, file: FixedFile) -> Result<(), String> {
        self.0.push((input.clone(), file));
        Ok(())
    }

    fn writes(&self) -> bool {
        false
    }
}

impl Proposals {
    /// Remove and return what `path` got, if it could be fixed.
    fn take(&mut self, path: &str) -> Option<Proposal> {
        let found = self
            .0
            .iter()
            .position(|(input, _)| input.display() == path)?;
        let (_, file) = self.0.remove(found);
        Some(Proposal {
            original_content: file.original,
            proposed_content: file.fixed,
            passes: file.passes,
            stop: file.stop.into(),
        })
    }
}

pub(super) async fn propose(
    root: &Path,
    paths: &[PathBuf],
    selected: &[String],
    unsafe_fixes: bool,
    call: ToolCall<'_>,
) -> Result<FixToolResult, String> {
    let tier = if unsafe_fixes {
        Tier::Unsafe
    } else {
        Tier::Safe
    };
    let run = call.prepare(root, paths, selected, Reject::Input).await?;
    let mut proposals = Proposals::default();
    let RunOutcome { report, skips, .. } =
        Box::pin(run.fix(tier, &mut proposals, |_, _| Ok(()))).await?;
    let unfinished = proposals
        .0
        .iter()
        .any(|(_, file)| file.stop != Stop::Converged);
    let files = paths
        .iter()
        .map(|path| {
            let path = path.display().to_string();
            FixFile {
                proposal: proposals.take(&path),
                path,
            }
        })
        .collect();
    let findings = LintFinding::shown(&report, Severity::Info);
    Ok(FixToolResult {
        blocking: findings.iter().any(|finding| finding.blocking),
        incomplete: unfinished || report.completion() != Completion::Complete,
        files,
        findings,
        errors: crate::report_errors(&report),
        skipped: SkippedRules::capture(&skips, &report),
        unread: UnreadText::capture(&report),
        budget: None,
    })
}
