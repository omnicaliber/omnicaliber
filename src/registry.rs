//! Shared occurrence preparation policies declared by rule packages.
use crate::artifacts::{prose::Occurrence, text::ProseArtifact};

/// One canonical eligibility policy and its complete source dependency.
pub struct OccurrencePolicy {
    /// Stable identity for compatibility checks within one registry.
    pub id: &'static str,
    /// Literal occurrence pattern shared by compatible consumers.
    pub pattern: &'static str,
    eligible: fn(&dyn ProseArtifact, &Occurrence) -> bool,
    dependency: fn(&dyn ProseArtifact, &Occurrence) -> std::ops::Range<usize>,
}
impl OccurrencePolicy {
    /// Declare a shared immutable occurrence policy.
    pub const fn new(
        id: &'static str,
        pattern: &'static str,
        eligible: fn(&dyn ProseArtifact, &Occurrence) -> bool,
        dependency: fn(&dyn ProseArtifact, &Occurrence) -> std::ops::Range<usize>,
    ) -> Self {
        Self {
            id,
            pattern,
            eligible,
            dependency,
        }
    }
    /// Evaluate eligibility using only the declared source dependency.
    #[must_use]
    pub fn eligible(&self, document: &dyn ProseArtifact, occurrence: &Occurrence) -> bool {
        (self.eligible)(document, occurrence)
    }
    /// Complete context needed to reuse an eligibility decision.
    #[must_use]
    pub fn dependency(
        &self,
        document: &dyn ProseArtifact,
        occurrence: &Occurrence,
    ) -> std::ops::Range<usize> {
        (self.dependency)(document, occurrence)
    }
}
