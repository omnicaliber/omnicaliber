//! Severity: how serious a finding is, as policy, not a model output.
//!
//! A small, closed, ordered set aligned with SARIF `level`. Severity is distinct
//! from `Confidence` (certainty in the diagnosis), from `Relevance`, and from
//! whether a workflow blocks (the quality gate). A rule ships a default; the user
//! overrides it per rule or scope. See the [severity survey] and the
//! [ubiquitous language].
//!
//! [severity survey]: ../research/configurable-severity-levels.md
//! [ubiquitous language]: ../UBIQUITOUS_LANGUAGE.md

use serde::{Deserialize, Serialize};

/// Consequence assigned to a finding, ordered `Info < Warning < Error`.
///
/// Closed and SARIF-aligned: `error`/`warning`/`info` map to SARIF
/// `error`/`warning`/`note`. We do not expose a free numeric severity; ordering
/// exists for gating and sorting, not human configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// A minor or advisory observation. Never blocks by default.
    Info,
    /// A problem worth surfacing that does not block by default.
    Warning,
    /// A serious problem. Blocks the run by default.
    Error,
}

impl Severity {
    /// Lowercase identifier used in configuration, diagnostics, and listings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    /// SARIF `result.level`. `info` maps to SARIF `note`.
    #[must_use]
    pub const fn sarif_level(self) -> &'static str {
        match self {
            Self::Info => "note",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::Severity;

    #[test]
    fn ordered_info_below_warning_below_error() {
        assert!(Severity::Info < Severity::Warning);
        assert!(Severity::Warning < Severity::Error);
    }

    #[test]
    fn serializes_to_sarif_aligned_identifiers() {
        assert_eq!(
            serde_json::to_string(&Severity::Error).unwrap(),
            "\"error\""
        );
        assert_eq!(
            serde_json::from_str::<Severity>("\"info\"").unwrap(),
            Severity::Info
        );
        assert_eq!(Severity::Info.sarif_level(), "note");
    }
}
