//! Original snapshot identities and typed, representation-relative evidence.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// Identity and provenance of an artifact in an inventory snapshot.
///
/// The logical identity of an artifact snapshot (as opposed to [`Snapshot`], its
/// content digest): a project namespace, a path, and a caller-supplied revision.
/// It lives here, beside `Snapshot`, so the data-only finding model can name a
/// cross-artifact related location ([ADR 0022](../../docs/decisions/0022-relationship-check-contract.md))
/// without importing the reference-resolution subsystem; `references` re-exports
/// it for reference analysis.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    /// Project namespace.
    pub project: String,
    /// Slash-separated path relative to the project root.
    pub path: String,
    /// Caller-supplied immutable revision or content digest.
    pub revision: String,
}

/// Content identity of the exact original bytes, independent of paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(serde::Deserialize))]
pub struct Snapshot {
    digest: Box<str>,
    byte_length: usize,
}
impl Snapshot {
    /// SHA-256 identity of the captured original bytes.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Length of the exact original bytes.
    #[must_use]
    pub fn byte_length(&self) -> usize {
        self.byte_length
    }

    /// Hash the captured original bytes, never a derived transcript.
    #[must_use]
    pub fn new(bytes: &[u8]) -> Self {
        Self {
            digest: Sha256::digest(bytes)
                .iter()
                .fold(String::with_capacity(64), |mut output, byte| {
                    use std::fmt::Write as _;
                    let _ = write!(output, "{byte:02x}");
                    output
                })
                .into_boxed_str(),
            byte_length: bytes.len(),
        }
    }
}

/// Coordinate system addressed by diagnostic byte spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum RepresentationKind {
    /// Original UTF-8 source, after prose mappings have been resolved.
    Source,
    /// Recognized speech; byte offsets are not audio offsets.
    AudioTranscript,
    /// Recognized text; byte offsets are not image offsets.
    OcrTranscript,
    /// A generated observation anchored to whole-image pixels.
    ImagePixels,
    /// Content-free generated observations, not PDF file offsets.
    PdfInventory,
    /// Native PDF transcript, including potentially hidden content.
    PdfText,
    /// Node-associated text derived from a retained provider structure.
    MappedText,
}

/// Original identity, analysis identity, and extraction metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Representation {
    original: Snapshot,
    analysis: Snapshot,
    kind: RepresentationKind,
    provider: String,
}
impl Representation {
    /// Identity of the captured original artifact, distinct from derived text.
    #[must_use]
    pub fn original(&self) -> &Snapshot {
        &self.original
    }

    pub(crate) fn source(text: &str) -> Self {
        let snapshot = Snapshot::new(text.as_bytes());
        Self {
            original: snapshot.clone(),
            analysis: snapshot,
            kind: RepresentationKind::Source,
            provider: "source mapping".into(),
        }
    }

    /// Coordinate system addressed by analysis spans.
    #[must_use]
    pub fn kind(&self) -> RepresentationKind {
        self.kind
    }

    pub(crate) fn new(
        original: Snapshot,
        text: &str,
        kind: RepresentationKind,
        provider: &str,
    ) -> Self {
        Self {
            original,
            analysis: Snapshot::new(text.as_bytes()),
            kind,
            provider: provider.into(),
        }
    }
}

/// Spatial or temporal precision, independent of diagnostic confidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Precision {
    /// Original source fragment boundaries.
    Exact,
    /// Complete provider cue, word box, or source envelope.
    Coarse,
    /// Provider-node navigation without exact original byte coordinates.
    Derived,
    /// Applies to the complete artifact.
    WholeArtifact,
}

/// Original coordinates. Derived byte offsets never appear as original bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Location {
    /// A half-open original UTF-8 source fragment.
    Text(Range<usize>),
    /// A complete cue on the original recording timeline.
    Audio {
        /// Start in seconds, without interpolation.
        start: f64,
        /// Exclusive end in seconds.
        end: f64,
        /// Provider speaker identifier, if supplied.
        speaker: Option<String>,
    },
    /// A complete recognized word in original raster pixels.
    Pixels {
        /// Rectangle measured from the top-left corner.
        bounds: super::image::BoundingBox,
        /// Extraction score, separate from diagnostic confidence.
        confidence: Option<f64>,
    },
    /// A content-free PDF observation.
    Pdf {
        /// One-based page, absent for document observations.
        page: Option<usize>,
        /// Rectangle in PDF page coordinates, when available.
        bounds: Option<[f64; 4]>,
    },
    /// Native word in Poppler rotated media-box points, top-left origin.
    PdfText {
        /// One-based original page.
        page: usize,
        /// Left, top, right, bottom in points.
        bounds: [f64; 4],
        /// Width and height of the page in the same coordinate frame.
        page_size: [f64; 2],
    },
    /// Provider-node navigation in a retained derived representation.
    DerivedNode {
        /// Snapshot-local node address and display context.
        node: super::mapped_text::NodeLocation,
        /// UTF-8 bytes within emitted node text, not original package bytes.
        span: Range<usize>,
    },
    /// Evidence applies to the entire original artifact.
    WholeArtifact,
}

/// Validated evidence for one diagnostic span; locations can be disjoint.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Evidence {
    representation: Representation,
    span: Range<usize>,
    precision: Precision,
    locations: Vec<Location>,
}
impl Evidence {
    pub(crate) fn new(
        representation: Representation,
        text: &str,
        span: Range<usize>,
        precision: Precision,
        locations: Vec<Location>,
    ) -> Result<Self, String> {
        if text.get(span.clone()).is_none()
            || locations.is_empty()
            || locations.iter().any(|location| !valid_location(location))
            || (span.is_empty() && representation.kind != RepresentationKind::Source)
        {
            return Err("invalid or unmapped evidence range".into());
        }
        Ok(Self {
            representation,
            span,
            precision,
            locations,
        })
    }
    /// Original and analysis identities, with extraction metadata.
    #[must_use]
    pub fn representation(&self) -> &Representation {
        &self.representation
    }
    /// All original locations, preserving provider order and disjoint intervals.
    #[must_use]
    pub fn locations(&self) -> &[Location] {
        &self.locations
    }
    /// Precision of the original locations.
    #[must_use]
    pub fn precision(&self) -> Precision {
        self.precision
    }
    pub(crate) fn coarse(&mut self) {
        self.precision = Precision::Coarse;
    }
}

/// Ground original UTF-8 coordinates after decoding and field-selection mapping.
///
/// # Errors
/// Rejects out-of-bounds and split-UTF-8 ranges.
pub fn source(text: &str, span: Range<usize>) -> Result<Evidence, String> {
    source_with_representation(text, span, Representation::source(text))
}

pub(crate) fn source_with_representation(
    text: &str,
    span: Range<usize>,
    representation: Representation,
) -> Result<Evidence, String> {
    let (precision, location) = if span.is_empty() && span.start == 0 {
        (Precision::WholeArtifact, Location::WholeArtifact)
    } else {
        (Precision::Exact, Location::Text(span.clone()))
    };
    Evidence::new(representation, text, span, precision, vec![location])
}

pub(crate) fn valid_location(location: &Location) -> bool {
    match location {
        Location::Text(span) => span.start <= span.end,
        Location::Audio { start, end, .. } => {
            start.is_finite() && end.is_finite() && *start >= 0.0 && start < end
        }
        Location::Pixels { bounds, confidence } => {
            bounds.width > 0
                && bounds.height > 0
                && confidence
                    .is_none_or(|value| value.is_finite() && (0.0..=100.0).contains(&value))
        }
        Location::Pdf { page, bounds } => {
            page.is_none_or(|page| page > 0)
                && bounds.is_none_or(|bounds| {
                    page.is_some()
                        && bounds.iter().all(|value| value.is_finite())
                        && bounds[0] <= bounds[2]
                        && bounds[1] <= bounds[3]
                })
        }
        Location::PdfText {
            page,
            bounds,
            page_size,
        } => {
            *page > 0
                && bounds.iter().all(|v| v.is_finite())
                && bounds[0] < bounds[2]
                && bounds[1] < bounds[3]
                && page_size.iter().all(|v| v.is_finite() && *v > 0.0)
        }
        Location::DerivedNode { node, span } => !node.pointer.is_empty() && span.start < span.end,
        Location::WholeArtifact => true,
    }
}
