//! Native PDF snapshots with content-free evidence for publishing checks.
mod device;
pub mod text;

use crate::artifacts::text::TextSource;
use hayro_interpret::hayro_syntax::{
    Pdf,
    object::{Array, Dict, MaybeRef, Name, Object, Rect},
};

/// Kind of content-free evidence extracted from PDF analysis.
#[derive(Debug, PartialEq)]
pub enum ObservationKind {
    /// Text retained beneath an opaque cover.
    CoveredText,
    /// A redaction annotation remains unapplied.
    UnappliedRedaction,
    /// An embedded file or attachment is present.
    EmbeddedFiles,
    /// Document metadata has no nonblank title.
    MissingTitle,
}

/// One observation from a completed PDF analysis.
#[derive(Debug)]
pub struct Observation {
    /// Extracted evidence category.
    pub kind: ObservationKind,
    /// One-based page number when the evidence belongs to a page.
    pub page: Option<usize>,
    /// Page-space bounds when available.
    pub bounds: Option<[f64; 4]>,
    /// Content-free description used in the evidence representation.
    pub message: String,
}

/// Independent PDF facts requested by execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Document Info metadata.
    Metadata,
    /// Embedded objects and file-attachment annotations.
    EmbeddedFiles,
    /// Unapplied redaction annotations and rectangles.
    RedactionAnnotations,
    /// Page interpretation for retained text beneath covers.
    CoveredText,
}
impl Capability {
    /// All supported analyses, in stable inventory order.
    pub const ALL: [Self; 4] = [
        Self::Metadata,
        Self::EmbeddedFiles,
        Self::RedactionAnnotations,
        Self::CoveredText,
    ];
}

/// Immutable, content-free evidence inventory for one PDF snapshot.
#[derive(Debug)]
pub struct Document {
    representation: std::sync::OnceLock<super::evidence::Representation>,
    pub(crate) observations: Vec<Observation>,
    source: String,
    analyses: Vec<(Capability, Result<(), String>)>,
    snapshot: super::evidence::Snapshot,
}
impl Document {
    /// Inspect PDF bytes entirely in Rust, without external executables or fonts.
    ///
    /// # Errors
    /// Returns parser, password, or unsupported font interpretation failures.
    /// This is a publishing-policy inspection, not strict PDF conformance validation.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let document = Self::inspect(bytes, &Capability::ALL)?;
        for (_, result) in &document.analyses {
            result.as_ref().map_err(Clone::clone)?;
        }
        Ok(document)
    }

    /// Run each requested capability once, preserving independent completed facts.
    ///
    /// # Errors
    /// Returns only opening failures. Inspect `analysis` for capability failures.
    pub fn inspect(bytes: &[u8], capabilities: &[Capability]) -> Result<Self, String> {
        let pdf = Pdf::new(bytes.to_vec())
            .map_err(|_| "PDF inspection failed: invalid or password-protected input".to_owned())?;
        if pdf.pages().is_empty() {
            return Err("PDF inspection failed: document has no pages".into());
        }
        let mut observations = Vec::new();
        let mut analyses = Vec::new();
        for capability in Capability::ALL {
            if !capabilities.contains(&capability) {
                continue;
            }
            let result =
                inspect_capability(&pdf, capability).map(|facts| observations.extend(facts));
            analyses.push((capability, result));
        }
        observations.sort_by_key(|item| {
            (
                item.page.unwrap_or(0),
                match item.kind {
                    ObservationKind::MissingTitle => 0,
                    ObservationKind::UnappliedRedaction => 1,
                    ObservationKind::EmbeddedFiles => 2,
                    ObservationKind::CoveredText => 3,
                },
            )
        });
        let mut source = String::new();
        for item in &observations {
            source.push_str(&item.message);
            source.push('\n');
        }
        Ok(Self {
            snapshot: super::evidence::Snapshot::new(bytes),
            representation: std::sync::OnceLock::new(),
            observations,
            source,
            analyses,
        })
    }

    /// Observations from completed analyses in evidence order.
    #[must_use]
    pub fn observations(&self) -> &[Observation] {
        &self.observations
    }

    /// Completion of a capability, or `None` if it was not requested.
    #[must_use]
    pub fn analysis(&self, capability: Capability) -> Option<&Result<(), String>> {
        self.analyses
            .iter()
            .find(|(kind, _)| *kind == capability)
            .map(|(_, result)| result)
    }

    pub(crate) fn snapshot(&self) -> &super::evidence::Snapshot {
        &self.snapshot
    }
}

fn inspect_capability(pdf: &Pdf, capability: Capability) -> Result<Vec<Observation>, String> {
    let mut observations = Vec::new();
    if capability == Capability::Metadata && pdf.metadata().title.as_deref().is_none_or(blank_title)
    {
        observations.push(Observation {
            kind: ObservationKind::MissingTitle,
            page: None,
            bounds: None,
            message: "document has no nonblank Info title".into(),
        });
    }
    if capability == Capability::EmbeddedFiles && has_embedded_files(pdf)? {
        observations.push(Observation {
            kind: ObservationKind::EmbeddedFiles,
            page: None,
            bounds: None,
            message: "document contains embedded files".into(),
        });
    }
    for (index, page) in pdf.pages().iter().enumerate() {
        let number = index + 1;
        if matches!(
            capability,
            Capability::RedactionAnnotations | Capability::EmbeddedFiles
        ) && let Some(annotations) = page.raw().get::<Array<'_>>(b"Annots")
        {
            for annotation in annotations.iter::<Dict<'_>>() {
                if capability == Capability::RedactionAnnotations
                    && named(&annotation, b"Subtype", b"Redact")
                {
                    let bounds = annotation
                        .get::<Rect>(b"Rect")
                        .ok_or("PDF redaction annotation has no valid rectangle")?;
                    observations.push(Observation {
                        kind: ObservationKind::UnappliedRedaction,
                        page: Some(number),
                        bounds: Some([bounds.x0, bounds.y0, bounds.x1, bounds.y1]),
                        message: format!(
                            "page {number}: unapplied redaction at [{}, {}, {}, {}]",
                            bounds.x0, bounds.y0, bounds.x1, bounds.y1
                        ),
                    });
                }
                if capability == Capability::EmbeddedFiles
                    && named(&annotation, b"Subtype", b"FileAttachment")
                {
                    observations.push(Observation {
                        kind: ObservationKind::EmbeddedFiles,
                        page: Some(number),
                        bounds: None,
                        message: format!("page {number}: file attachment annotation"),
                    });
                }
            }
        }
        if capability == Capability::CoveredText {
            device::inspect(pdf, page, number, &mut observations)?;
        }
    }
    Ok(observations)
}

fn has_embedded_files(pdf: &Pdf) -> Result<bool, String> {
    let mut remaining = 100_000;
    for object in pdf.objects() {
        if embedded_object(object, &mut remaining, 0)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn embedded_object(
    object: Object<'_>,
    remaining: &mut usize,
    depth: usize,
) -> Result<bool, String> {
    *remaining = remaining
        .checked_sub(1)
        .ok_or("PDF object inventory exceeds inspection limit")?;
    if depth >= 64 {
        return Err("PDF direct-object nesting exceeds inspection limit".into());
    }
    match object {
        Object::Stream(stream) => {
            if named(stream.dict(), b"Type", b"EmbeddedFile") {
                return Ok(true);
            }
            embedded_object(Object::Dict(stream.dict().clone()), remaining, depth + 1)
        }
        Object::Dict(dict) => {
            if dict.contains_key(b"EF") {
                return Ok(true);
            }
            // Indirect objects are visited by Pdf::objects; following references here
            // would revisit shared objects and loop through page-tree parents.
            for (_, value) in dict.entries() {
                if let MaybeRef::NotRef(value) = value
                    && embedded_object(value, remaining, depth + 1)?
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Object::Array(array) => {
            for value in array.raw_iter() {
                if let MaybeRef::NotRef(value) = value
                    && embedded_object(value, remaining, depth + 1)?
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn named(dict: &Dict<'_>, key: &[u8], value: &[u8]) -> bool {
    dict.get::<Name<'_>>(key)
        .is_some_and(|name| name.as_ref() == value)
}

fn blank_title(bytes: &[u8]) -> bool {
    if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let words: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&words).trim().is_empty();
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    bytes.iter().all(|byte| char::from(*byte).is_whitespace())
}

impl TextSource for Document {
    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        Ok(self.snapshot.clone())
    }

    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<super::evidence::Evidence, String> {
        use super::evidence::{Evidence, Location, Precision, Representation, RepresentationKind};
        let mut offset = 0;
        let mut locations = Vec::new();
        for item in &self.observations {
            let end = offset + item.message.len();
            if span.start < end && offset < span.end {
                locations.push(Location::Pdf {
                    page: item.page,
                    bounds: item.bounds,
                });
            }
            offset = end + 1;
        }
        let precision = if locations
            .iter()
            .all(|location| matches!(location, Location::Pdf { page: None, .. }))
        {
            Precision::WholeArtifact
        } else {
            Precision::Coarse
        };
        Evidence::new(
            self.representation
                .get_or_init(|| {
                    Representation::new(
                        self.snapshot.clone(),
                        &self.source,
                        RepresentationKind::PdfInventory,
                        "hayro publishing inspection",
                    )
                })
                .clone(),
            &self.source,
            span,
            precision,
            locations,
        )
    }

    fn source(&self) -> &str {
        &self.source
    }
}
