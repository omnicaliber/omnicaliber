//! Effective severity and confidence policy, resolved from configuration.
//!
//! Severity is policy: a rule declares a default, effective configuration
//! overrides it. Confidence is a separate axis the check produces; a per-rule
//! threshold classifies a finding as low-confidence. The quality gate takes both
//! as inputs (it is not severity alone), mirroring SARIF's `kind`/`level` split.
use std::collections::BTreeMap;

use crate::severity::Severity;

/// How a finding should be treated under the effective policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// Shown and blocks the run: resolved `Error` severity, confidence passes.
    Gating,
    /// Shown but does not block: below `Error`, confidence passes.
    Advisory,
    /// Below the rule's confidence threshold: hidden unless requested, never gates.
    LowConfidence,
}

/// Per-rule effective severity and confidence threshold for one resolved scope.
#[derive(Clone, Debug, Default)]
pub struct FindingPolicy {
    severities: BTreeMap<String, Severity>,
    thresholds: BTreeMap<String, f64>,
}

impl FindingPolicy {
    /// Build from already-resolved per-rule settings. Callers pass the effective
    /// severity and any confidence threshold for each configured rule ID.
    #[must_use]
    pub fn new(severities: BTreeMap<String, Severity>, thresholds: BTreeMap<String, f64>) -> Self {
        Self {
            severities,
            thresholds,
        }
    }

    /// Effective severity for a rule. Uncatalogued rules (for example the
    /// reference checker) have no declared default, so they resolve to `Error`:
    /// an unknown finding blocks rather than being silently demoted.
    #[must_use]
    pub fn severity(&self, rule_id: &str) -> Severity {
        self.severities
            .get(rule_id)
            .copied()
            .unwrap_or(Severity::Error)
    }

    pub(crate) fn declared_severity(&self, rule_id: &str) -> Option<Severity> {
        self.severities.get(rule_id).copied()
    }

    /// Confidence threshold for a rule, if one applies.
    #[must_use]
    pub fn confidence_threshold(&self, rule_id: &str) -> Option<f64> {
        self.thresholds.get(rule_id).copied()
    }

    /// Whether a finding falls below its rule's confidence threshold. A finding
    /// with no confidence (deterministic or aggregate) is never low-confidence.
    #[must_use]
    pub fn is_low_confidence(&self, rule_id: &str, confidence: Option<f64>) -> bool {
        matches!(
            (confidence, self.confidence_threshold(rule_id)),
            (Some(value), Some(threshold)) if value < threshold
        )
    }

    /// Classify a finding for reporting and gating.
    #[must_use]
    pub fn classify(&self, rule_id: &str, confidence: Option<f64>) -> Disposition {
        self.classify_resolved(rule_id, self.severity(rule_id), confidence)
    }

    pub(crate) fn blocks(
        &self,
        rule_id: &str,
        severity: Severity,
        confidence: Option<f64>,
        accepted: bool,
    ) -> bool {
        !accepted && self.classify_resolved(rule_id, severity, confidence) == Disposition::Gating
    }

    fn classify_resolved(
        &self,
        rule_id: &str,
        severity: Severity,
        confidence: Option<f64>,
    ) -> Disposition {
        if self.is_low_confidence(rule_id, confidence) {
            Disposition::LowConfidence
        } else if severity == Severity::Error {
            Disposition::Gating
        } else {
            Disposition::Advisory
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Disposition, FindingPolicy};
    use crate::severity::Severity;
    use std::collections::BTreeMap;

    fn policy() -> FindingPolicy {
        FindingPolicy::new(
            BTreeMap::from([
                ("blocker".into(), Severity::Error),
                ("advisory".into(), Severity::Info),
                ("visual".into(), Severity::Warning),
            ]),
            BTreeMap::from([("visual".into(), 0.8)]),
        )
    }

    #[test]
    fn error_severity_gates_and_lower_is_advisory() {
        assert_eq!(policy().classify("blocker", None), Disposition::Gating);
        assert_eq!(policy().classify("advisory", None), Disposition::Advisory);
    }

    #[test]
    fn below_threshold_is_low_confidence_regardless_of_severity() {
        assert_eq!(
            policy().classify("visual", Some(0.5)),
            Disposition::LowConfidence
        );
        assert_eq!(
            policy().classify("visual", Some(0.95)),
            Disposition::Advisory
        );
    }

    #[test]
    fn threshold_is_inclusive_at_the_boundary() {
        // Exactly at the threshold passes; just below is low-confidence.
        assert_eq!(
            policy().classify("visual", Some(0.8)),
            Disposition::Advisory
        );
        assert_eq!(
            policy().classify("visual", Some(0.799)),
            Disposition::LowConfidence
        );
    }

    #[test]
    fn missing_confidence_never_filters_and_unknown_rule_gates() {
        assert_eq!(policy().classify("visual", None), Disposition::Advisory);
        assert_eq!(policy().classify("uncatalogued", None), Disposition::Gating);
    }
}
