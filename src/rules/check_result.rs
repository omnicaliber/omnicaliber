//! Rule-local output awaiting capture against its input snapshot.
use crate::execution::{ExecutionError, Finding};

/// Findings and failures from one check, before execution captures original evidence.
/// This carries no run completion or finding policy; callers use execution runners
/// to obtain a `crate::execution::run_results::RunReport`.
#[derive(Debug, Default)]
pub struct CheckResult {
    /// Successful selections, including those that produced no findings.
    pub target_selections: Vec<crate::execution::run_results::TargetSelection>,
    /// Findings with coordinates in the check's input representation.
    pub findings: Vec<Finding>,
    /// Failures from independent targets of this check.
    pub errors: Vec<ExecutionError>,
    /// Claim evidence retained independently of visible findings.
    pub claim_analyses: Vec<crate::claims::ClaimAnalysis>,
    /// Source that the check's input left out because it couldn't be read.
    pub unread: Vec<crate::artifacts::prose::UnreadRegion>,
}

impl CheckResult {
    /// Retain another check's findings, failures, and claim evidence.
    pub(crate) fn merge(&mut self, additional: Self) {
        self.target_selections.extend(additional.target_selections);
        self.findings.extend(additional.findings);
        self.errors.extend(additional.errors);
        self.claim_analyses.extend(additional.claim_analyses);
        self.unread.extend(additional.unread);
    }

    /// Evaluate an independent target, preserving earlier findings on failure.
    /// The error names the target; the runner attributes it to the rule.
    pub fn evaluate(
        &mut self,
        target: impl std::fmt::Display,
        check: impl FnOnce(&mut Self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    ) {
        if let Err(error) = check(self) {
            self.errors
                .push(ExecutionError::from(format!("{target}: {error}")));
        }
    }
}
