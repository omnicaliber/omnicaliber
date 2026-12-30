use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use omnicaliber_syntax::{Embedded, holds_text};

use super::{FrontMatterValue, ProseView};
use crate::artifacts::html::{
    self,
    fragment::{self, Select},
};
use crate::artifacts::markdown::{Document, Jsx, NodeId, NodeKind};
use crate::artifacts::prose::{ProseBuilder, ProseError};

/// The first line of a Python-Markdown admonition, collapsible block, or tab.
static ADMONITION: LazyLock<Regex> = LazyLock::new(|| {
    let types = r"[\w-]+(?:[ \t]+[\w-]+)*";
    let title = r#""[^\n]*""#;
    Regex::new(&format!(
        r"^[ \t>]*((?:(?:!!!|\?\?\?\+?)[ \t]*{types}(?:[ \t]+{title})?|\?\?\?\+?[ \t]*{title}|===[!+]{{0,2}}[ \t]+{title}))[ \t]*$"
    ))
    .unwrap_or_else(|error| panic!("invalid built-in admonition pattern: {error}"))
});

fn front_matter(document: &Document<'_>, view: &mut ProseBuilder<'_>) {
    if document.prose_fields.is_empty() {
        return;
    }
    let Some(FrontMatterValue::Mapping(fields)) =
        document.front_matter().map(|data| &data.root.value)
    else {
        return;
    };
    for (key, value) in fields {
        let Some(name) = key.as_str() else { continue };
        if !document.prose_fields.contains(name) {
            continue;
        }
        let Some(text) = value.as_str() else {
            view.unread(
                value.span.clone(),
                format!("front matter field {name:?} must be a string"),
            );
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let span = value.span.clone();
        let raw = super::front_matter::without_properties(&document.source()[span.clone()]);
        let start = span.end - raw.len();
        let evidence = match raw.as_bytes() {
            [b'"', .., b'"'] | [b'\'', .., b'\''] if &raw[1..raw.len() - 1] == text => {
                start + 1..span.end - 1
            }
            _ if raw == text && !raw.starts_with('*') => start..span.end,
            _ => span,
        };
        if let Err(error) = view.push(text, evidence) {
            view.unread(value.span.clone(), error.to_string());
        }
        view.insert_block_break();
    }
}

pub(super) fn extract(document: &Document<'_>) -> ProseView {
    let mut view = ProseBuilder::new(document.source());
    front_matter(document, &mut view);
    let mut excluded = Vec::with_capacity(document.nodes().len());
    // Each node's latest child so far, to find the block before a code block.
    let mut latest: Vec<Option<NodeId>> = vec![None; document.nodes().len()];
    // Open JSX elements: the node that follows each one, and how its end
    // separates text.
    let mut elements: Vec<(NodeId, Boundary)> = Vec::new();
    for (id, node) in document.nodes().iter().enumerate() {
        while let Some((_, boundary)) = elements.pop_if(|(end, _)| *end <= id) {
            boundary.mark(&mut view);
        }
        let inside = node.parent().is_some_and(|parent| excluded[parent]);
        let before = node.parent().and_then(|parent| latest[parent].replace(id));
        excluded.push(inside || node.kind().excludes_text());
        if inside {
            continue;
        }
        match node.kind() {
            NodeKind::Text(text) if !text.is_empty() => {
                // Markdown parser spans are validated when constructing the snapshot.
                view.push(text, node.span())
                    .unwrap_or_else(|error| panic!("invalid Markdown prose: {error}"));
            }
            NodeKind::HtmlBlock => html_block(document, id, &mut view),
            NodeKind::CodeBlock(info) => {
                view.insert_block_break();
                if info.is_none()
                    && let Some(marker) = before.and_then(|before| admonition(document, before))
                    && holds_prose(document, id)
                {
                    view.unread(
                        node.span(),
                        format!(
                            "CommonMark reads the indented text after `{marker}` as code, but it \
                             may be the body of an admonition"
                        ),
                    );
                }
            }
            NodeKind::JsxBlock(element) => {
                view.insert_block_break();
                unread_attributes(element, node.span(), &mut view);
                elements.push((node.subtree_end, Boundary::Block));
            }
            NodeKind::InlineJsx(element) => {
                let boundary = Boundary::of(element);
                boundary.mark(&mut view);
                unread_attributes(element, node.span(), &mut view);
                elements.push((node.subtree_end, boundary));
            }
            NodeKind::Esm(code)
            | NodeKind::ExpressionBlock(code)
            | NodeKind::InlineExpression(code) => {
                let (embedded, name) = if matches!(node.kind(), NodeKind::Esm(_)) {
                    (Embedded::Module, "`import` or `export`")
                } else {
                    (Embedded::Expression, "expression")
                };
                if matches!(node.kind(), NodeKind::InlineExpression(_)) {
                    view.insert_separator();
                } else {
                    view.insert_block_break();
                }
                if holds_text(code, embedded) {
                    view.unread(
                        node.span(),
                        format!(
                            "this MDX {name} holds text in JavaScript, but only running it shows \
                             what a reader sees"
                        ),
                    );
                }
            }
            NodeKind::Emphasis
            | NodeKind::Strong
            | NodeKind::Link(_)
            | NodeKind::Image(_)
            | NodeKind::FootnoteReference(_) => {}
            NodeKind::Code(_)
            | NodeKind::InlineHtml(_)
            | NodeKind::SoftBreak
            | NodeKind::HardBreak
            | NodeKind::Text(_) => view.insert_separator(),
            NodeKind::Document
            | NodeKind::Paragraph
            | NodeKind::Heading(_)
            | NodeKind::BlockQuote
            | NodeKind::List(_)
            | NodeKind::Item
            | NodeKind::FootnoteDefinition(_)
            | NodeKind::Html(_)
            | NodeKind::Table
            | NodeKind::TableHead
            | NodeKind::TableRow
            | NodeKind::TableCell
            | NodeKind::ThematicBreak => view.insert_block_break(),
        }
    }
    view.finish()
}

fn html_block(document: &Document<'_>, id: NodeId, view: &mut ProseBuilder<'_>) {
    view.insert_block_break();
    if let Err(error) = html(document, id, Select::Prose, view) {
        view.unread(document.nodes()[id].span(), error.to_string());
    }
    view.insert_block_break();
}

fn unread_attributes(element: &Jsx<'_>, span: Range<usize>, view: &mut ProseBuilder<'_>) {
    if element.holds_text {
        let name = &element.name;
        view.unread(
            span,
            format!(
                "a prop of `<{name}>` holds JSX with text, but only running its JavaScript shows \
                 what a reader sees"
            ),
        );
    }
}

/// How an inline JSX element separates the text around and inside it.
#[derive(Clone, Copy)]
enum Boundary {
    Joined,
    Separate,
    Block,
}

impl Boundary {
    /// A component is treated like an HTML element that HTML doesn't define.
    fn of(element: &Jsx<'_>) -> Self {
        let name = element.name.as_ref();
        if html::block(name) {
            Self::Block
        } else if name.is_empty() || (html::inline(name) && !html::excluded_tag(name)) {
            Self::Joined
        } else {
            Self::Separate
        }
    }

    fn mark(self, view: &mut ProseBuilder<'_>) {
        match self {
            Self::Joined => {}
            Self::Separate => view.insert_separator(),
            Self::Block => view.insert_block_break(),
        }
    }
}

/// Read an HTML block. Its events omit quote and list prefixes, so join them
/// and keep the source range of each.
pub(super) fn html(
    document: &Document<'_>,
    block: usize,
    select: Select<'_>,
    view: &mut ProseBuilder<'_>,
) -> Result<(), ProseError> {
    let mut joined = String::new();
    let mut pieces: Vec<(usize, Range<usize>)> = Vec::new();
    for node in document.children(block) {
        if let NodeKind::Html(text) = node.kind() {
            pieces.push((joined.len(), node.span()));
            joined.push_str(text);
        }
    }
    let locate = |range: Range<usize>| {
        let offset = |at: usize| {
            let index = pieces.partition_point(|(start, _)| *start <= at) - 1;
            let (start, span) = &pieces[index];
            (span.start + at - start).min(span.end)
        };
        offset(range.start)..offset(range.end - 1) + 1
    };
    fragment::extract(&joined, locate, select, view)
}

/// The admonition line of the paragraph `before` a code block.
fn admonition<'a>(document: &Document<'a>, before: NodeId) -> Option<&'a str> {
    let before = document
        .node(before)
        .filter(|node| matches!(node.kind(), NodeKind::Paragraph))?;
    document
        .source_text(before.span())?
        .lines()
        .find_map(|line| ADMONITION.captures(line)?.get(1))
        .map(|marker| marker.as_str().trim_end())
}

/// Whether an indented block has text once its indentation is removed. A body
/// that holds only code has none. This looks at one level only, because a nested
/// admonition starts with a line of text. Recursion could overflow the stack.
fn holds_prose(document: &Document<'_>, block: usize) -> bool {
    let body: String = document
        .children(block)
        .filter_map(|node| match node.kind() {
            NodeKind::Text(text) => Some(text.as_ref()),
            _ => None,
        })
        .collect();
    let body = Document::parse(&body);
    body.nodes()
        .iter()
        .enumerate()
        .any(|(id, node)| match node.kind() {
            NodeKind::HtmlBlock => {
                let mut text = ProseBuilder::new(body.source());
                html(&body, id, Select::Prose, &mut text).is_err() || text.finish().words() > 0
            }
            NodeKind::Text(text) => {
                text.contains(char::is_alphanumeric)
                    && !node
                        .parent()
                        .and_then(|parent| body.node(parent))
                        .is_some_and(|parent| matches!(parent.kind(), NodeKind::CodeBlock(_)))
            }
            _ => false,
        })
}
