//! Rule-local output awaiting capture against its input snapshot.
use crate::execution::{ExecutionError, Finding};

/// Findings and failures from one check, before execution captures original evidence.
/// This carries no run completion or finding policy; callers use execution runners
/// to obtain a `crate::execution::run_results::RunReport`.
#[derive(Debug, Default)]
pub struct CheckResult {
    /// Findings with coordinates in the check's input representation.
    pub findings: Vec<Finding>,
    /// Failures from independent targets of this check.
    pub errors: Vec<ExecutionError>,
    /// Claim evidence retained independently of visible findings.
    pub claim_analyses: Vec<crate::claims::ClaimAnalysis>,
}

impl CheckResult {
    /// Retain another check's findings, failures, and claim evidence.
    pub(crate) fn merge(&mut self, additional: Self) {
        self.findings.extend(additional.findings);
        self.errors.extend(additional.errors);
        self.claim_analyses.extend(additional.claim_analyses);
    }

    /// Evaluate an independent target, preserving earlier findings on failure.
    pub fn evaluate(
        &mut self,
        rule_id: &str,
        target: impl std::fmt::Debug,
        check: impl FnOnce(&mut Self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    ) {
        if let Err(error) = check(self) {
            self.errors.push(ExecutionError::from(format!(
                "{rule_id}: target {target:?}: {error}"
            )));
        }
    }
}
