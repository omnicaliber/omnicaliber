//! Gate policy for captured run coverage, independent of rendering.
use crate::execution::run_results::{ArtifactReport, Completion, Gate};

pub(crate) fn run_gate(completion: Completion, artifacts: &[ArtifactReport]) -> Gate {
    policy_gate(
        completion,
        artifacts.iter().any(|artifact| {
            artifact.findings().iter().any(|finding| {
                artifact.finding_policy().blocks(
                    &finding.rule_id,
                    finding.severity(),
                    finding.confidence,
                    finding.accepted(),
                )
            })
        }),
    )
}

pub(super) fn policy_gate(completion: Completion, blocking: bool) -> Gate {
    if completion == Completion::Partial {
        Gate::Error
    } else if completion == Completion::Planned {
        Gate::NotEvaluated
    } else if blocking {
        Gate::Findings
    } else {
        Gate::Clean
    }
}
