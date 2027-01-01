//! Borrowed CommonMark and MDX snapshots, parsing, prose, and source mappings. No I/O.
mod comments;
mod email_addresses;
pub(crate) mod front_matter;
pub(crate) mod mdx;
pub(crate) mod parser;
mod prose;
mod source;

use crate::artifacts::text::{ProseArtifact, SourceComment, SourceIndex, TextSource};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

pub use crate::artifacts::prose::{
    FrequencyPolicy, FrequencyResult, Occurrence, ProseError, ProseView, TextIndex,
};
pub use front_matter::{
    FrontMatter, FrontMatterError, FrontMatterNode, FrontMatterValue, parse as parse_front_matter,
};
pub use mdx::MdxError;
pub use source::Position;

/// A node's index in one document's preorder node array, valid only in that snapshot.
pub type NodeId = usize;

/// CommonMark, footnote, and MDX structure. Text values are decoded; spans preserve original spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind<'a> {
    /// The entire input, including otherwise unrepresented whitespace.
    Document,
    /// A GFM table with a header followed by body rows.
    Table,
    /// The header row, with one child per column.
    TableHead,
    /// A body row.
    TableRow,
    /// A header or body cell containing inline nodes.
    TableCell,
    /// A paragraph (tight list paragraphs are elided by the engine).
    Paragraph,
    /// ATX or setext heading, level 1 through 6.
    Heading(u8),
    /// A block quote.
    BlockQuote,
    /// An ordered list with its initial number, or an unordered list (`None`).
    List(Option<u64>),
    /// One list item.
    Item,
    /// Indented (`None`) or fenced code with its decoded info string.
    CodeBlock(Option<Cow<'a, str>>),
    /// An HTML block container.
    HtmlBlock,
    /// A GFM footnote definition and its label; children hold its blocks.
    FootnoteDefinition(Cow<'a, str>),
    /// Emphasized content.
    Emphasis,
    /// Strongly emphasized content.
    Strong,
    /// A link and its resolved target.
    Link(Link<'a>),
    /// An image and its resolved target; children represent its alt text.
    Image(Link<'a>),
    /// Decoded text, also used for code block content.
    Text(Cow<'a, str>),
    /// Normalized inline code.
    Code(Cow<'a, str>),
    /// Raw HTML content in a block.
    Html(Cow<'a, str>),
    /// Inline raw HTML.
    InlineHtml(Cow<'a, str>),
    /// A reference to a defined footnote, by label.
    FootnoteReference(Cow<'a, str>),
    /// A soft line break.
    SoftBreak,
    /// A hard line break.
    HardBreak,
    /// A thematic break.
    ThematicBreak,
    /// An MDX component or element on its own lines; children hold its content.
    JsxBlock(Jsx<'a>),
    /// An MDX component or element within a paragraph or heading.
    InlineJsx(Jsx<'a>),
    /// JavaScript in braces on its own lines, without the braces (MDX).
    ExpressionBlock(Cow<'a, str>),
    /// JavaScript in braces within a paragraph or heading, without the braces (MDX).
    InlineExpression(Cow<'a, str>),
    /// JavaScript `import` and `export` statements (MDX).
    Esm(Cow<'a, str>),
}

impl NodeKind<'_> {
    /// Whether text nodes inside this node aren't prose. A JSX element follows
    /// the same list as the HTML element with its name. A component never
    /// matches, because its name isn't lowercase.
    #[must_use]
    pub fn excludes_text(&self) -> bool {
        match self {
            Self::CodeBlock(_) | Self::HtmlBlock => true,
            Self::JsxBlock(element) | Self::InlineJsx(element) => {
                super::html::excluded_tag(&element.name)
                    || (element.hidden
                        && element.name.starts_with(|c: char| c.is_ascii_lowercase()))
            }
            _ => false,
        }
    }
}

/// The syntax that a document was read with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    /// CommonMark with GFM footnotes and tables.
    CommonMark,
    /// MDX with GFM footnotes.
    Mdx,
}

/// An MDX component or element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jsx<'a> {
    /// Name as written, such as `Tab` or `details`. Empty for a fragment, `<>`.
    pub name: Cow<'a, str>,
    /// Whether it has a `hidden` attribute that isn't an expression.
    pub hidden: bool,
    /// Its `href` attribute.
    pub href: Option<Href<'a>>,
    /// Whether an attribute's JavaScript holds JSX with text.
    pub holds_text: bool,
    /// JavaScript that holds JSX, from its attributes except `href`.
    pub scripts: Vec<Cow<'a, str>>,
}

/// The `href` attribute of an MDX component or element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Href<'a> {
    /// A quoted value, decoded. Empty when the attribute has no value.
    Text(Cow<'a, str>),
    /// JavaScript in braces, without the braces.
    Expression(Cow<'a, str>),
}

/// The syntax used to introduce a link or image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](destination)`.
    Inline,
    /// `[text][label]`.
    Reference,
    /// `[label][]`.
    Collapsed,
    /// `[label]`.
    Shortcut,
    /// `<https://example.com>`.
    Autolink,
    /// `<name@example.com>`.
    Email,
}

/// Resolved link information, separate from its original source spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link<'a> {
    /// Original syntax category.
    pub kind: LinkKind,
    /// Decoded destination.
    pub destination: Cow<'a, str>,
    /// Decoded title, empty when absent.
    pub title: Cow<'a, str>,
    /// Reference label, empty for inline links and autolinks.
    pub label: Cow<'a, str>,
}

/// An effective reference definition, in source order.
///
/// Duplicate definitions are resolved first-wins by CommonMark. Only the first
/// is indexed; all original definitions remain available in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceDefinition<'a> {
    /// Label with the engine's whitespace normalization.
    pub label: String,
    /// Decoded target URL.
    pub destination: Cow<'a, str>,
    /// Optional decoded title.
    pub title: Option<Cow<'a, str>>,
    /// Half-open UTF-8 byte range in the original document.
    pub span: Range<usize>,
}

/// A node in a flat preorder tree. No per-node child allocation is needed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node<'a> {
    kind: NodeKind<'a>,
    span: Range<usize>,
    parent: Option<NodeId>,
    subtree_end: NodeId,
}

impl<'a> Node<'a> {
    /// Semantic node information.
    #[must_use]
    pub fn kind(&self) -> &NodeKind<'a> {
        &self.kind
    }

    /// Half-open UTF-8 byte range, including syntax delimiters for containers.
    ///
    /// A range is a source envelope, not a character-by-character mapping of
    /// decoded text. Nested blocks can contain quote/list prefixes and gaps.
    #[must_use]
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    /// Parent index; only the document root has no parent.
    #[must_use]
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }
}

/// Parsed structure borrowing the original document. No I/O or global state.
#[derive(Debug)]
pub struct Document<'a> {
    source: &'a str,
    syntax: Syntax,
    front_matter: Option<FrontMatter>,
    prose_fields: BTreeSet<String>,
    decoded: Option<Box<ProseView>>,
    nodes: Vec<Node<'a>>,
    pub(crate) definition_spans: std::collections::HashMap<NodeId, Range<usize>>,
    definitions: Vec<ReferenceDefinition<'a>>,
    line_index: SourceIndex,
}

impl<'a> Document<'a> {
    /// Parse CommonMark and GFM footnotes. Other extensions stay disabled.
    #[must_use]
    pub fn parse(source: &'a str) -> Self {
        parser::parse(source)
    }

    /// Parse an optional opening YAML front-matter block and a CommonMark body.
    ///
    /// ```
    /// use omnicaliber_core::artifacts::markdown::Document;
    /// let document = Document::parse_with_front_matter(
    ///     "---\nTitle: 'Café'\n---\nBody text.\n",
    /// )?;
    /// let title = document.front_matter().unwrap().get("Title").unwrap();
    /// assert_eq!(title.as_str().unwrap().chars().count(), 4);
    /// assert_eq!(document.source_text(title.span.clone()), Some("'Café'"));
    /// # Ok::<(), omnicaliber_core::artifacts::markdown::FrontMatterError>(())
    /// ```
    ///
    /// # Errors
    /// Returns an error for unterminated, malformed, or unsupported YAML metadata.
    pub fn parse_with_front_matter(source: &'a str) -> Result<Self, FrontMatterError> {
        let front_matter = front_matter::parse(source)?;
        let body_start = front_matter.as_ref().map_or(0, |value| value.span.end);
        let mut document = parser::parse_body(source, body_start);
        document.front_matter = front_matter;
        Ok(document)
    }

    /// Parse MDX, with an optional opening YAML front-matter block. MDX has no
    /// recovery for malformed input, so this never falls back to Markdown.
    ///
    /// ```
    /// use omnicaliber_core::artifacts::markdown::Document;
    /// let document = Document::parse_mdx("<Tabs>\n  <Tab>\n    Inner text.\n  </Tab>\n</Tabs>\n")?;
    /// assert_eq!(document.prose().text().trim(), "Inner text.");
    /// assert!(Document::parse_mdx("<Tab>").is_err());
    /// # Ok::<(), omnicaliber_core::artifacts::markdown::MdxError>(())
    /// ```
    ///
    /// # Errors
    /// Returns an error for malformed JSX, JavaScript, or front matter.
    pub fn parse_mdx(source: &'a str) -> Result<Self, MdxError> {
        mdx::parse(source)
    }

    /// Include the named top-level strings from parsed frontmatter in prose.
    #[must_use]
    pub fn with_front_matter_fields(mut self, fields: &BTreeSet<String>) -> Self {
        self.decoded = None;
        self.prose_fields.clone_from(fields);
        self
    }

    /// Parse `source` with this document's syntax, and with front matter.
    ///
    /// # Errors
    /// Returns an error for malformed MDX or front matter.
    pub fn parse_alike<'b>(&self, source: &'b str) -> Result<Document<'b>, ProseError> {
        match self.syntax {
            Syntax::CommonMark => {
                Document::parse_with_front_matter(source).map_err(|error| error.to_string())
            }
            Syntax::Mdx => Document::parse_mdx(source).map_err(|error| error.to_string()),
        }
        .map(|document| document.with_front_matter_fields(&self.prose_fields))
        .map_err(ProseError)
    }

    /// The syntax that this document was read with.
    #[must_use]
    pub fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// Structured metadata, present only when parsed with front-matter support.
    #[must_use]
    pub fn front_matter(&self) -> Option<&FrontMatter> {
        self.front_matter.as_ref()
    }

    /// Build an owned decoded prose snapshot with reusable metrics and source mapping.
    #[must_use]
    pub fn prose(&self) -> ProseView {
        self.decoded
            .as_deref()
            .cloned()
            .unwrap_or_else(|| prose::extract(self))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_prose(&mut self, view: ProseView) {
        self.decoded = Some(Box::new(view));
    }

    /// Original, unmodified UTF-8 input.
    #[must_use]
    pub fn source(&self) -> &'a str {
        self.source
    }

    /// Root index, always zero, including for empty input.
    #[must_use]
    pub fn root(&self) -> NodeId {
        0
    }

    /// All nodes in preorder, enabling one shared traversal for many rules.
    #[must_use]
    pub fn nodes(&self) -> &[Node<'a>] {
        &self.nodes
    }

    /// Fetch a node by its index in this document.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node<'a>> {
        self.nodes.get(id)
    }

    /// Direct children, skipping each child's subtree in constant time.
    /// Invalid parent indexes produce an empty iterator.
    pub fn children(&self, parent: NodeId) -> impl Iterator<Item = &Node<'a>> {
        self.descendants_if(parent, |_| false)
    }

    /// Visit descendants in preorder. Yield each node before its children.
    /// When the predicate returns false, skip that node's children.
    pub fn descendants_if(
        &self,
        parent: NodeId,
        mut descend: impl FnMut(&Node<'a>) -> bool,
    ) -> impl Iterator<Item = &Node<'a>> {
        let mut next = parent.saturating_add(1);
        let end = self.nodes.get(parent).map_or(0, |node| node.subtree_end);
        std::iter::from_fn(move || {
            if next >= end {
                return None;
            }
            let node = &self.nodes[next];
            next = if descend(node) {
                next + 1
            } else {
                node.subtree_end
            };
            Some(node)
        })
    }

    /// Effective reference definitions, sorted by source position.
    #[must_use]
    pub fn reference_definitions(&self) -> &[ReferenceDefinition<'a>] {
        &self.definitions
    }

    /// Recover original spelling; invalid ranges or UTF-8 boundaries return `None`.
    #[must_use]
    pub fn source_text(&self, span: Range<usize>) -> Option<&'a str> {
        self.source.get(span)
    }
}

impl TextSource for crate::artifacts::markdown::Document<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.line_index.evidence(self.source(), span)
    }

    fn source(&self) -> &str {
        self.source()
    }
    fn position(&self, offset: usize) -> Option<Position> {
        self.position(offset)
    }
}
/// Every node that a wording replacement must leave unchanged. An HTML block's
/// text is compared through the prose view, as the HTML adapter does.
fn syntax<'d, 'a>(document: &'d Document<'a>) -> impl Iterator<Item = &'d NodeKind<'a>> {
    document
        .nodes()
        .iter()
        .map(Node::kind)
        .filter(|kind| !matches!(kind, NodeKind::Text(_) | NodeKind::Html(_)))
}

impl ProseArtifact for crate::artifacts::markdown::Document<'_> {
    fn prose_headings(&self) -> Option<&dyn super::headings::HeadingArtifact> {
        Some(self)
    }

    fn prose_regions(&self) -> Result<Vec<super::scopes::ProseRegion>, super::prose::ProseError> {
        use super::{
            headings::HeadingArtifact,
            prose::ProseError,
            scopes::{ProseRegion, ProseSelector},
        };
        let facts = self
            .heading_facts()
            .map_err(|_| ProseError("incomplete section headings".into()))?;
        let mut regions = super::scopes::sections(self.source(), &self.prose(), &facts)?;
        regions.extend(
            self.nodes()
                .iter()
                .filter(|node| matches!(node.kind(), NodeKind::BlockQuote))
                .map(|node| ProseRegion {
                    selector: ProseSelector::Quotation,
                    span: node.span(),
                }),
        );
        Ok(regions)
    }

    fn prose_replacements(
        &self,
        replacements: &[(std::ops::Range<usize>, &str)],
    ) -> Vec<Option<String>> {
        crate::artifacts::text::approve_replacements(
            self.source(),
            &self.prose(),
            replacements,
            |source, expected| {
                let Ok(updated) = self.parse_alike(source) else {
                    return false;
                };
                updated.prose().text() == expected && syntax(self).eq(syntax(&updated))
            },
        )
    }

    fn prose(&self) -> ProseView {
        self.prose()
    }
    fn comments(&self) -> Vec<SourceComment> {
        comments::extract(self)
    }
}

impl super::headings::HeadingArtifact for Document<'_> {
    fn section_body_offsets(&self) -> Result<Vec<usize>, super::headings::HeadingError> {
        let mut excluded = Vec::new();
        for node in self.nodes() {
            if matches!(node.kind(), NodeKind::Item) {
                let span = node.span();
                let text = &self.source()[span.clone()];
                let marker = text
                    .trim_start()
                    .trim_start_matches(|c: char| c.is_ascii_digit());
                if let Some(rest) = marker.strip_prefix(['-', '+', '*', '.', ')']) {
                    excluded.push(span.start..span.end - rest.len());
                }
            }
            if (node.parent() == Some(self.root()) && matches!(node.kind(), NodeKind::Heading(_)))
                || matches!(node.kind(),
                    NodeKind::ExpressionBlock(code) | NodeKind::InlineExpression(code)
                        if omnicaliber_syntax::javascript_trivia_only(code)
                )
            {
                excluded.push(node.span());
            }
        }
        if self.syntax() != Syntax::Mdx {
            for comment in self.comments() {
                let start = comment.start;
                let end = self.source()[start..].find("-->").ok_or(
                    super::headings::HeadingError::Incomplete("invalid comment span"),
                )?;
                excluded.push(start..start + end + 3);
            }
        }
        excluded.sort_unstable_by_key(|range| range.start);
        let mut offsets = Vec::new();
        let mut cursor = 0;
        let end = self.source().len();
        for range in excluded.into_iter().chain(std::iter::once(end..end)) {
            if cursor < range.start
                && let Some(offset) =
                    self.source()[cursor..range.start].find(|c: char| !c.is_whitespace())
            {
                offsets.push(cursor + offset);
            }
            cursor = cursor.max(range.end);
        }
        Ok(offsets)
    }

    fn heading_facts(
        &self,
    ) -> Result<super::headings::HeadingFacts, super::headings::HeadingError> {
        use super::headings::{Heading, HeadingFacts, HeadingLocation};
        let headings = self
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(id, node)| {
                let NodeKind::Heading(level) = node.kind() else {
                    return None;
                };
                let mut text = String::new();
                for child in self.descendants_if(id, |_| true) {
                    match child.kind() {
                        NodeKind::Text(value) | NodeKind::Code(value) => text.push_str(value),
                        NodeKind::SoftBreak | NodeKind::HardBreak => text.push(' '),
                        _ => {}
                    }
                }
                Some(Heading {
                    top_level: node.parent() == Some(self.root()),
                    text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                    id: format!("heading-{}", node.span().start),
                    scope: "document".into(),
                    level: std::num::NonZeroU32::new(u32::from(*level))?,
                    location: HeadingLocation::Text(node.span()),
                })
            })
            .collect();
        HeadingFacts::new(
            super::evidence::Snapshot::new(self.source().as_bytes()),
            headings,
        )
    }
}
