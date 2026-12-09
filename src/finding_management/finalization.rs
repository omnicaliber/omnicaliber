//! Policy finalization before format-specific evidence conversion and rendering.
use crate::execution::run_results::{Completion, Gate};
use crate::severity::Severity;

use super::{Disposition, FindingPolicy};

/// Presentation preferences do not participate in the gate.
#[derive(Clone, Copy, Debug)]
pub struct Presentation {
    /// Lowest displayed severity.
    pub min_severity: Severity,
    /// Include findings below their confidence threshold.
    pub show_low_confidence: bool,
}

/// Whether findings are reported or recorded as baseline acceptance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingMode {
    /// Report unaccepted findings and let them affect the gate.
    Report,
    /// Record eligible findings without failing for those findings.
    RecordBaseline,
}

/// Resolved policy for one finding, retained even when hidden.
#[derive(Clone, Copy, Debug)]
pub struct FindingDecision {
    /// Effective severity from the resolved rule policy.
    pub severity: Severity,
    /// Whether this unaccepted finding blocks an evaluated run.
    pub gating: bool,
    /// Whether presentation includes this finding.
    pub visible: bool,
    /// Whether confidence permits recording baseline acceptance.
    pub baseline_eligible: bool,
}

/// Findings and policy outcome, independent of output success.
#[derive(Debug)]
pub struct FinalizedFindings<T> {
    /// All original payloads, including accepted and hidden findings.
    pub findings: Vec<(T, FindingDecision)>,
    /// Policy outcome before evidence conversion or output.
    pub gate: Gate,
}

impl FindingPolicy {
    /// Finalize payloads paired with rule ID, confidence, and baseline acceptance.
    /// The caller supplies execution completion; presentation never changes it.
    #[must_use]
    pub fn finalize<'a, T>(
        &self,
        findings: impl IntoIterator<Item = (T, &'a str, Option<f64>, bool)>,
        presentation: Presentation,
        completion: Completion,
        mode: FindingMode,
    ) -> FinalizedFindings<T> {
        let findings: Vec<_> = findings
            .into_iter()
            .map(|(finding, rule_id, confidence, accepted)| {
                let disposition = self.classify(rule_id, confidence);
                let severity = self.severity(rule_id);
                let low_confidence = disposition == Disposition::LowConfidence;
                let decision = FindingDecision {
                    severity,
                    gating: self.blocks(rule_id, severity, confidence, accepted),
                    visible: mode == FindingMode::Report
                        && completion != Completion::Planned
                        && !accepted
                        && (!low_confidence || presentation.show_low_confidence)
                        && severity >= presentation.min_severity,
                    baseline_eligible: !low_confidence,
                };
                (finding, decision)
            })
            .collect();
        let gate = super::run_gate::policy_gate(
            completion,
            mode == FindingMode::Report && findings.iter().any(|(_, decision)| decision.gating),
        );
        FinalizedFindings { findings, gate }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn policy_matrix_retains_findings_independently_of_visibility_and_completion() {
        // Expected blocking and baseline eligibility for each policy input.
        let cases = [
            (Severity::Error, None, true, true),
            (Severity::Error, Some(0.8), true, true),
            (Severity::Error, Some(0.79), false, false),
            (Severity::Warning, Some(0.9), false, true),
            (Severity::Warning, Some(0.2), false, false),
            (Severity::Info, None, false, true),
        ];
        for (severity, confidence, blocking, eligible) in cases {
            let policy = FindingPolicy::new(
                BTreeMap::from([("rule".into(), severity)]),
                BTreeMap::from([("rule".into(), 0.8)]),
            );
            for accepted in [false, true] {
                for completion in [
                    Completion::Complete,
                    Completion::Partial,
                    Completion::Planned,
                ] {
                    for min_severity in [Severity::Info, Severity::Warning, Severity::Error] {
                        for show_low_confidence in [false, true] {
                            let report = policy.finalize(
                                [("original evidence", "rule", confidence, accepted)],
                                Presentation {
                                    min_severity,
                                    show_low_confidence,
                                },
                                completion,
                                FindingMode::Report,
                            );
                            let expected_gate = match completion {
                                Completion::Partial => Gate::Error,
                                Completion::Planned => Gate::NotEvaluated,
                                Completion::Complete if blocking && !accepted => Gate::Findings,
                                Completion::Complete => Gate::Clean,
                            };
                            assert_eq!(report.gate, expected_gate);
                            assert_eq!(report.findings.len(), 1);
                            let (evidence, decision) = &report.findings[0];
                            assert_eq!(*evidence, "original evidence");
                            assert_eq!(decision.severity, severity);
                            assert_eq!(decision.gating, blocking && !accepted);
                            assert_eq!(decision.baseline_eligible, eligible);
                            assert_eq!(
                                decision.visible,
                                completion != Completion::Planned
                                    && !accepted
                                    && (eligible || show_low_confidence)
                                    && severity >= min_severity
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn partial_execution_retains_accepted_advisory_and_blocking_siblings() {
        let policy = FindingPolicy::new(
            BTreeMap::from([("advice".into(), Severity::Warning)]),
            BTreeMap::new(),
        );
        let presentation = Presentation {
            min_severity: Severity::Info,
            show_low_confidence: false,
        };
        let report = policy.finalize(
            [
                ("accepted", "unknown", None, true),
                ("advisory", "advice", None, false),
                ("blocking", "unknown", None, false),
            ],
            presentation,
            Completion::Partial,
            FindingMode::Report,
        );
        assert_eq!(report.gate, Gate::Error);
        assert_eq!(
            report
                .findings
                .iter()
                .map(|(finding, _)| *finding)
                .collect::<Vec<_>>(),
            ["accepted", "advisory", "blocking"]
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|(_, decision)| decision.visible)
                .count(),
            2
        );
        let empty = policy.finalize(
            std::iter::empty::<((), &str, Option<f64>, bool)>(),
            presentation,
            Completion::Partial,
            FindingMode::Report,
        );
        assert_eq!(empty.gate, Gate::Error);
    }
    #[test]
    fn baseline_recording_ignores_presentation_but_never_clears_failures() {
        let policy = FindingPolicy::new(BTreeMap::new(), BTreeMap::from([("rule".into(), 0.8)]));
        for completion in [Completion::Complete, Completion::Partial] {
            let report = policy.finalize(
                [
                    ("eligible", "rule", Some(0.8), false),
                    ("uncertain", "rule", Some(0.7), false),
                ],
                Presentation {
                    min_severity: Severity::Error,
                    show_low_confidence: true,
                },
                completion,
                FindingMode::RecordBaseline,
            );
            assert_eq!(
                report.gate,
                if completion == Completion::Partial {
                    Gate::Error
                } else {
                    Gate::Clean
                }
            );
            assert!(
                report
                    .findings
                    .iter()
                    .all(|(_, decision)| !decision.visible)
            );
            assert_eq!(
                report
                    .findings
                    .iter()
                    .filter(|(_, decision)| decision.baseline_eligible)
                    .map(|(finding, _)| *finding)
                    .collect::<Vec<_>>(),
                ["eligible"]
            );
        }
    }
}
