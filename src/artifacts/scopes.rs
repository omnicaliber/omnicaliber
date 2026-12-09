//! Structural occurrence selection over immutable prose and original evidence.
use std::ops::Range;

use serde::Deserialize;

use super::{
    headings::{HeadingFacts, HeadingLocation},
    prose::{Occurrence, ProseError, ProseView},
    text::ProseArtifact,
};

/// A bounded structural selector; section names match decoded headings exactly.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProseSelector {
    /// Markdown block quotes and HTML blockquote or q elements.
    Quotation,
    /// A heading and its descendants, ending at the next same-or-higher rank.
    Section(String),
}

/// Each occurrence must fit one inclusion; exclusions always take precedence.
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProseScope {
    /// Empty means all eligible prose.
    #[serde(default)]
    pub include: Vec<ProseSelector>,
    /// Regions in which occurrences and edits are forbidden.
    #[serde(default)]
    pub exclude: Vec<ProseSelector>,
}

/// One extracted region, in original UTF-8 source coordinates.
#[derive(Clone, Debug)]
pub struct ProseRegion {
    /// Structural identity used to select this region.
    pub selector: ProseSelector,
    /// Original source envelope, including markup.
    pub span: Range<usize>,
}

/// Inspectable selection tied to a borrowed prose view.
pub struct ProseSelection<'a> {
    prose: &'a ProseView,
    included: Vec<Range<usize>>,
    excluded: Vec<Range<usize>>,
    regions: Vec<ProseRegion>,
}

impl ProseScope {
    /// Validate policy labels before extracting any artifact.
    ///
    /// # Errors
    /// Rejects blank section names.
    pub fn validate(&self) -> Result<(), ProseError> {
        if self.include.iter().chain(&self.exclude).any(
            |selector| matches!(selector, ProseSelector::Section(name) if name.trim().is_empty()),
        ) {
            return Err(ProseError("section scope names must be nonempty".into()));
        }
        Ok(())
    }

    /// Resolve a policy without changing the prose view or its source coordinates.
    ///
    /// # Errors
    /// Rejects unsupported adapters, incomplete facts and invalid source envelopes.
    pub fn select<'a>(
        &self,
        document: &dyn ProseArtifact,
        prose: &'a ProseView,
    ) -> Result<ProseSelection<'a>, ProseError> {
        self.validate()?;
        let regions = if self.include.is_empty() && self.exclude.is_empty() {
            Vec::new()
        } else {
            document.prose_regions()?
        };
        for region in &regions {
            if region.span.is_empty() || document.source().get(region.span.clone()).is_none() {
                return Err(ProseError("invalid prose region evidence".into()));
            }
        }
        let resolve = |selectors: &[ProseSelector]| {
            regions
                .iter()
                .filter(|region| selectors.contains(&region.selector))
                .map(|region| region.span.clone())
                .collect()
        };
        Ok(ProseSelection {
            prose,
            included: if self.include.is_empty() {
                std::iter::once(0..document.source().len()).collect()
            } else {
                resolve(&self.include)
            },
            excluded: resolve(&self.exclude),
            regions,
        })
    }
}

impl ProseSelection<'_> {
    /// Extracted regions, including those not selected by this policy.
    #[must_use]
    pub fn regions(&self) -> &[ProseRegion] {
        &self.regions
    }

    /// Included source envelopes; an empty list is a successfully empty selection.
    #[must_use]
    pub fn included(&self) -> &[Range<usize>] {
        &self.included
    }

    /// Explicit exceptions, which take precedence even inside included sections.
    #[must_use]
    pub fn excluded(&self) -> &[Range<usize>] {
        &self.excluded
    }

    /// Map an eligible occurrence, rejecting any crossing of a selected boundary.
    /// Full prose remains available to callers as read-only context.
    ///
    /// # Errors
    /// Rejects invalid decoded ranges or missing source evidence.
    pub fn occurrence(&self, range: Range<usize>) -> Result<Option<Occurrence>, ProseError> {
        let occurrence = self.prose.occurrence(range)?;
        let start = occurrence
            .spans
            .iter()
            .map(|span| span.start)
            .min()
            .unwrap_or(0);
        let end = occurrence
            .spans
            .iter()
            .map(|span| span.end)
            .max()
            .unwrap_or(0);
        let included = self
            .included
            .iter()
            .any(|span| span.start <= start && end <= span.end);
        let excluded = self
            .excluded
            .iter()
            .any(|span| start < span.end && span.start < end);
        Ok((included && !excluded).then_some(occurrence))
    }
}

/// Reuse ordered heading facts to construct named sections without a second parser.
///
/// # Errors
/// Rejects nontext locations, invalid source spans and nonmonotonic heading order.
pub(crate) fn sections(
    source: &str,
    prose: &ProseView,
    facts: &HeadingFacts,
) -> Result<Vec<ProseRegion>, ProseError> {
    let headings = facts.headings();
    let mut regions = Vec::new();
    let mut previous = 0;
    for (index, heading) in headings.iter().enumerate() {
        let HeadingLocation::Text(span) = &heading.location else {
            return Err(ProseError(
                "section headings require original text evidence".into(),
            ));
        };
        if span.start < previous || source.get(span.clone()).is_none() {
            return Err(ProseError("incomplete section heading order".into()));
        }
        previous = span.end;
        let end = headings[index + 1..]
            .iter()
            .find(|next| next.scope == heading.scope && next.level <= heading.level)
            .and_then(|next| match &next.location {
                HeadingLocation::Text(span) => Some(span.start),
                HeadingLocation::PackagePart { .. } => None,
            })
            .unwrap_or(source.len());
        regions.push(ProseRegion {
            selector: ProseSelector::Section(prose.source_text(span.clone()).trim().to_owned()),
            span: span.start..end,
        });
    }
    Ok(regions)
}
