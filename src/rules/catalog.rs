//! Compiled built-in identities and requirements, owned by rule authors.

/// What every rule on decoded prose leaves out of a Markdown or MDX file. A prose rule
/// lists this in its [`RuleDoc::limitations`].
pub const MARKDOWN_PROSE_LIMITATION: &str = "In Markdown, prose rules don't check Markdown code, HTML attributes such as `alt`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as `title`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.";

/// Analysis needed to evaluate a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analysis {
    /// Complete ordered heading facts.
    Headings,
    /// Email addresses with how each is written.
    EmailAddresses,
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
    /// A source file's own comments and declarations, and the files its
    /// comments link (ADR 0052).
    LinkedSource,
    /// The text of a file as written, whatever its format.
    SourceText,
}

impl Analysis {
    /// Stable machine-readable token for this analysis, used by introspection
    /// surfaces (the MCP `list_rules`/`describe` tools). Distinct from the CLI's
    /// prettier human labels: this token is a contract and must stay stable.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Headings => "headings",
            Self::EmailAddresses => "email-addresses",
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
            Self::LinkedSource => "linked-source",
            Self::SourceText => "source-text",
        }
    }
}

/// Human- and agent-readable documentation a rule owns, rendered by `rule explain`
/// and the MCP `list_rules` tool.
///
/// The three required fields are the `Rule` vocabulary's promise made legible:
/// what triggers a finding, why it matters, and how to address it (see the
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
    /// Deliberate omissions and input assumptions, one sentence or two each, so
    /// a clean result is not read as broader coverage than the rule provides.
    pub limitations: &'static [&'static str],
}
