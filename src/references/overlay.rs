//! The reference overlay: the reference occurrences an artifact adapter
//! extracted from one snapshot. Rules read it alongside an inventory; it holds
//! no resolution or policy.
use super::Reference;
use crate::artifacts::evidence::Snapshot;

/// Reference occurrences anchored to one snapshot's original UTF-8 source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceOverlay {
    snapshot: Snapshot,
    occurrences: Vec<Reference>,
}

impl ReferenceOverlay {
    /// Record the occurrences extracted from `source`, whose spans address its
    /// bytes.
    #[must_use]
    pub fn new(source: &str, occurrences: Vec<Reference>) -> Self {
        Self {
            snapshot: Snapshot::new(source.as_bytes()),
            occurrences,
        }
    }

    /// Identity of the source the occurrences were extracted from.
    #[must_use]
    pub const fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Occurrences in extraction order.
    #[must_use]
    pub fn occurrences(&self) -> &[Reference] {
        &self.occurrences
    }

    /// Whether the occurrences were extracted from exactly `source`, so their
    /// spans address it.
    #[must_use]
    pub fn describes(&self, source: &str) -> bool {
        Snapshot::new(source.as_bytes()) == self.snapshot
    }
}
