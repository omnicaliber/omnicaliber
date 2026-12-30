//! Derived text assembled with node associations, without searching flattened output.
use std::{ops::Range, sync::OnceLock};

use serde::{Deserialize, Serialize};

use super::evidence::Snapshot;

/// Snapshot-local navigation context. No field is a persistent occurrence ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeLocation {
    /// Pointer into the retained provider result.
    pub pointer: String,
    /// Provider-generated snapshot-local node identifier.
    pub node_id: String,
    /// Story/layer namespace, for example body or footer.
    pub story: String,
    /// One-based node ordinal in the provider structure.
    pub ordinal: usize,
    /// Enclosing heading labels, for display only.
    pub headings: Vec<String>,
    /// Zero-based table row and column, when applicable.
    pub cell: Option<[usize; 2]>,
    /// Row and column extents of a merged cell.
    pub cell_extent: Option<[usize; 2]>,
    /// Provider page hint, not a rendered or exact page location.
    pub approximate_page: Option<usize>,
}

/// One emitted segment. Synthetic separators have no original node.
#[derive(Clone, Debug, Serialize)]
pub struct Segment {
    /// Half-open UTF-8 bytes in the derived representation.
    pub span: Range<usize>,
    /// Derived navigation context, never an original ZIP/XML byte range.
    pub location: Option<NodeLocation>,
}

/// Exact derived representation and its extraction-time segment map.
#[derive(Clone, Debug, Serialize)]
pub struct MappedText {
    #[serde(skip)]
    retained_bytes: usize,
    /// Captured original package identity.
    original: Snapshot,
    /// Emitted text; byte ranges address this string.
    text: String,
    /// Ordered, nonoverlapping segments, including separators.
    segments: Vec<Segment>,
    /// Unsupported nodes and other mapping omissions.
    omissions: Vec<String>,
    /// Extractor and representation contract.
    provider: String,
    #[serde(skip)]
    representation: OnceLock<super::evidence::Representation>,
}

/// One mapped part of a rule's primary or supporting fragment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedFragment {
    /// Named operand role, retained in matching evidence.
    pub role: String,
    /// UTF-8 range in the derived text.
    pub span: Range<usize>,
    /// UTF-8 range within the containing emitted node.
    pub node_span: Range<usize>,
    /// Exact offending text.
    pub excerpt: String,
    /// Complete node text for display; excluded from matching by default.
    pub context: String,
    /// Adjacent emitted node text for display, excluded from matching.
    pub preceding: Option<String>,
    /// Following emitted node text for display, excluded from matching.
    pub following: Option<String>,
    /// Derived provider node navigation.
    pub location: NodeLocation,
}

impl MappedText {
    /// Begin an empty derived representation of captured original bytes.
    #[must_use]
    pub fn new(original: Snapshot, provider: String) -> Self {
        Self {
            retained_bytes: provider.len(),
            original,
            provider,
            representation: OnceLock::new(),
            text: String::new(),
            segments: Vec::new(),
            omissions: Vec::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn retained_buffer_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// Exact emitted UTF-8 representation.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Identity of captured original bytes.
    #[must_use]
    pub fn original(&self) -> &Snapshot {
        &self.original
    }
    /// Emission-order segment map, including synthetic separators.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
    /// Explicit extraction or mapping omissions.
    #[must_use]
    pub fn omissions(&self) -> &[String] {
        &self.omissions
    }
    /// Preserve an unsupported or missing input alongside usable text.
    pub fn omit(&mut self, message: String) {
        self.retained_bytes += message.len();
        self.omissions.push(message);
    }

    /// Emit a node and an explicitly synthetic separator.
    pub fn push(&mut self, text: &str, location: NodeLocation) {
        if text.is_empty() {
            return;
        }
        self.retained_bytes += text.len()
            + location.pointer.len()
            + location.node_id.len()
            + location.story.len()
            + location.headings.iter().map(String::len).sum::<usize>();
        if !self.text.is_empty() {
            self.retained_bytes += 2;
            let start = self.text.len();
            self.text.push_str("\n\n");
            self.segments.push(Segment {
                span: start..self.text.len(),
                location: None,
            });
        }
        self.representation.take();
        let start = self.text.len();
        self.text.push_str(text);
        self.segments.push(Segment {
            span: start..self.text.len(),
            location: Some(location),
        });
    }

    /// Resolve a fragment through the map, preserving every intersected node.
    ///
    /// # Errors
    /// Rejects invalid UTF-8 ranges and separator-only evidence.
    pub fn fragments(&self, role: &str, span: Range<usize>) -> Result<Vec<MappedFragment>, String> {
        if span.is_empty() || self.text.get(span.clone()).is_none() {
            return Err("invalid mapped-text evidence range".into());
        }
        let mut result = Vec::new();
        let nodes: Vec<_> = self
            .segments
            .iter()
            .filter(|s| s.location.is_some())
            .collect();
        for (index, segment) in nodes.iter().enumerate() {
            let Some(location) = &segment.location else {
                continue;
            };
            let start = span.start.max(segment.span.start);
            let end = span.end.min(segment.span.end);
            if start >= end {
                continue;
            }
            result.push(MappedFragment {
                role: role.into(),
                span: start..end,
                node_span: start - segment.span.start..end - segment.span.start,
                excerpt: self.text[start..end].into(),
                context: self.text[segment.span.clone()].into(),
                preceding: index
                    .checked_sub(1)
                    .map(|i| self.text[nodes[i].span.clone()].into()),
                following: nodes
                    .get(index + 1)
                    .map(|s| self.text[s.span.clone()].into()),
                location: location.clone(),
            });
        }
        if result.is_empty() {
            return Err("evidence addresses only synthetic separators".into());
        }
        Ok(result)
    }
}

impl super::text::TextSource for MappedText {
    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        Ok(self.original.clone())
    }

    fn source(&self) -> &str {
        &self.text
    }

    fn resolve_evidence(&self, span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        use super::evidence::{Evidence, Location, Precision, Representation, RepresentationKind};
        if span.is_empty() || self.text.get(span.clone()).is_none() {
            return Err("invalid mapped-text evidence range".into());
        }
        let first = self
            .segments
            .partition_point(|segment| segment.span.end <= span.start);
        let representation = self.representation.get_or_init(|| {
            Representation::new(
                self.original.clone(),
                &self.text,
                RepresentationKind::MappedText,
                &self.provider,
            )
        });
        let locations = self.segments[first..]
            .iter()
            .take_while(|segment| segment.span.start < span.end)
            .filter_map(|segment| {
                segment.location.as_ref().map(|node| Location::DerivedNode {
                    node: node.clone(),
                    span: span.start.max(segment.span.start) - segment.span.start
                        ..span.end.min(segment.span.end) - segment.span.start,
                })
            })
            .collect();
        Evidence::new(
            representation.clone(),
            &self.text,
            span,
            Precision::Derived,
            locations,
        )
    }
}

impl super::text::ProseArtifact for MappedText {
    fn prose(&self) -> super::prose::ProseView {
        let mut builder = super::prose::ProseBuilder::new(&self.text);
        for segment in &self.segments {
            if segment.location.is_some() {
                builder.insert_separator();
                builder
                    .push(&self.text[segment.span.clone()], segment.span.clone())
                    .unwrap_or_else(|error| panic!("invalid mapped segment invariant: {error}"));
            }
        }
        builder.finish()
    }

    fn comments(&self) -> Vec<super::text::SourceComment> {
        Vec::new()
    }
}
