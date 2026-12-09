//! Compiled built-in identities and requirements, owned by rule authors.

/// Analysis needed to evaluate a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analysis {
    /// Complete ordered heading facts.
    Headings,
    /// Decoded prose with source mappings.
    Prose,
    /// Markdown block structure and inline literal boundaries.
    MarkdownStructure,
    /// Markdown front matter.
    MarkdownMetadata,
    /// Structured records.
    Structured,
    /// HTML structure.
    Html,
    /// Email headers and MIME structure.
    Email,
    /// PDF inspection.
    Pdf,
    /// SVG markup.
    Svg,
    /// Rendered SVG pixels.
    SvgPixels,
    /// Raster image pixels.
    ImagePixels,
    /// Image occurrences paired with alternatives and page context.
    ImageAlt,
}

impl Analysis {
    /// Stable machine-readable token for this analysis, used by introspection
    /// surfaces (the MCP `list_rules`/`describe` tools). Distinct from the CLI's
    /// prettier human labels: this token is a contract and must stay stable.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Headings => "headings",
            Self::Prose => "prose",
            Self::MarkdownMetadata => "markdown-metadata",
            Self::MarkdownStructure => "markdown-structure",
            Self::Structured => "structured",
            Self::Html => "html",
            Self::Email => "email",
            Self::Pdf => "pdf",
            Self::Svg => "svg",
            Self::SvgPixels => "svg-pixels",
            Self::ImagePixels => "image-pixels",
            Self::ImageAlt => "image-alt",
        }
    }
}

/// Human- and agent-readable documentation a rule owns, rendered by `--explain`
/// and the MCP `list_rules` tool.
///
/// The three fields are the `Rule` vocabulary's promise made legible: what
/// triggers a finding, why it matters, and how to address it (see the
/// [ubiquitous language](../../UBIQUITOUS_LANGUAGE.md) and the
/// per-rule docs research). They
/// are declared with the rule so every surface generates from one source and
/// cannot drift. Each is a single plain sentence or two: the research warns that
/// volume of explanation does not help, readability does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleDoc {
    /// What triggers a finding.
    pub summary: &'static str,
    /// Why the finding matters.
    pub rationale: &'static str,
    /// How to address a finding.
    pub fix: &'static str,
}
