//! Ordered structural facts, independent of parser nodes and UTF-8 transcripts.
use std::{collections::HashSet, num::NonZeroU32, ops::Range};

use super::evidence::Snapshot;

/// Original coordinates for a heading in the facts' immutable snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HeadingLocation {
    /// Original UTF-8 source envelope, validated by the adapter.
    Text(Range<usize>),
    /// A package member and an adapter-defined structural selector within it.
    /// Neither value is a byte offset into the binary package.
    PackagePart {
        /// Package-relative member name, such as `word/document.xml`.
        part: String,
        /// Stable selector within that member in this snapshot.
        selector: String,
    },
}

/// One heading. Identity and scope are opaque and local to the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Unique heading identity; independent of native syntax node IDs.
    pub id: String,
    /// Independent outline. Reusing a scope resumes its previous heading;
    /// a reset must use a fresh scope identity.
    pub scope: String,
    /// Decoded heading content with whitespace folded to single spaces.
    pub text: String,
    /// Eligible for document sections outside Markdown containers.
    pub top_level: bool,
    /// Positive rank. The contract permits levels beyond HTML's six ranks.
    pub level: NonZeroU32,
    /// Original evidence, never a derived transcript offset.
    pub location: HeadingLocation,
}

/// A complete sequence in adapter-defined document order.
#[derive(Clone, Debug)]
pub struct HeadingFacts {
    snapshot: Snapshot,
    headings: Vec<Heading>,
}

impl HeadingFacts {
    /// Assert complete extraction for the adapter's documented eligibility rules.
    /// Slice order is document order, including interleaved independent scopes.
    ///
    /// # Errors
    /// Rejects duplicate or empty identities, empty scopes, and empty evidence.
    /// Adapters must additionally validate source ranges against original UTF-8.
    pub fn new(snapshot: Snapshot, headings: Vec<Heading>) -> Result<Self, HeadingError> {
        let mut ids = HashSet::new();
        for heading in &headings {
            let valid_location = match &heading.location {
                HeadingLocation::Text(span) => span.start < span.end,
                HeadingLocation::PackagePart { part, selector } => {
                    !part.is_empty() && !selector.is_empty()
                }
            };
            if heading.id.is_empty()
                || heading.scope.is_empty()
                || !ids.insert(&heading.id)
                || !valid_location
            {
                return Err(HeadingError::Incomplete("invalid heading facts"));
            }
        }
        Ok(Self { snapshot, headings })
    }

    /// Identity of the original bytes to which every location refers.
    #[must_use]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Complete headings in document order. An empty slice is a complete empty result.
    #[must_use]
    pub fn headings(&self) -> &[Heading] {
        &self.headings
    }
}

/// Extraction failure; neither variant is a complete clean result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadingError {
    /// This adapter does not supply heading facts.
    Unsupported,
    /// Some eligible headings, their order, scopes, or evidence could not be recovered.
    Incomplete(&'static str),
}
impl std::fmt::Display for HeadingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("heading extraction is unsupported"),
            Self::Incomplete(reason) => write!(f, "heading extraction is incomplete: {reason}"),
        }
    }
}
impl std::error::Error for HeadingError {}

/// Structural capability with no text-source or native-tree requirement.
pub trait HeadingArtifact {
    /// Ordered source offsets witnessing content outside top-level headings.
    /// Include at least one offset per nonempty gap between headings or EOF.
    ///
    /// # Errors
    /// Return an error when the adapter cannot classify section bodies.
    fn section_body_offsets(&self) -> Result<Vec<usize>, HeadingError> {
        Err(HeadingError::Unsupported)
    }

    /// Extract the complete ordered sequence or explicitly reject evaluation.
    ///
    /// # Errors
    /// Returns unsupported or incomplete extraction; partial facts must not be used
    /// to infer adjacency across a gap.
    fn heading_facts(&self) -> Result<HeadingFacts, HeadingError> {
        Err(HeadingError::Unsupported)
    }
}
