use crate::artifacts::text::SourceIndex;
use std::borrow::Cow;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag};

use crate::artifacts::markdown::{
    Document, Link, LinkKind, Node, NodeKind, ReferenceDefinition, Syntax,
};

/// CommonMark plus GFM tables and footnotes. Without footnotes, a one-word `[^1]: note` is a
/// link definition and an indented second paragraph is code.
pub(crate) const OPTIONS: Options = Options::ENABLE_FOOTNOTES.union(Options::ENABLE_TABLES);

pub(super) fn parse(source: &str) -> Document<'_> {
    parse_body(source, 0)
}

pub(super) fn parse_body(source: &str, body_start: usize) -> Document<'_> {
    let parser = Parser::new_ext(&source[body_start..], OPTIONS);
    let mut definitions: Vec<_> = parser
        .reference_definitions()
        .iter()
        .map(|(label, def)| ReferenceDefinition {
            label: label.to_owned(),
            destination: Cow::Owned(def.dest.clone().into_string()),
            title: def
                .title
                .clone()
                .map(|value| Cow::Owned(value.into_string())),
            span: def.span.start + body_start..def.span.end + body_start,
        })
        .collect();
    definitions.sort_unstable_by_key(|def| def.span.start);
    let mut nodes = vec![Node {
        kind: NodeKind::Document,
        span: 0..source.len(),
        parent: None,
        subtree_end: 1,
    }];
    let mut stack = vec![0];
    let mut definition_spans = std::collections::HashMap::new();
    let mut events = parser.into_offset_iter();
    while let Some((event, span)) = events.next() {
        let mut span = span.start + body_start..span.end + body_start;
        if matches!(event, Event::End(_)) {
            if let Some(id) = stack.pop() {
                nodes[id].subtree_end = nodes.len();
            }
            continue;
        }
        let container = matches!(event, Event::Start(_));
        let kind = match event {
            Event::Start(tag) => tag_kind(tag),
            Event::Text(value) => NodeKind::Text(text(value)),
            Event::Code(value) => NodeKind::Code(text(value)),
            Event::Html(value) => NodeKind::Html(text(value)),
            Event::InlineHtml(value) => NodeKind::InlineHtml(text(value)),
            Event::SoftBreak => NodeKind::SoftBreak,
            Event::HardBreak => NodeKind::HardBreak,
            Event::Rule => NodeKind::ThematicBreak,
            Event::FootnoteReference(label) => NodeKind::FootnoteReference(text(label)),
            _ => unreachable!("event from a disabled extension"),
        };
        let id = nodes.len();
        if let NodeKind::Link(link) | NodeKind::Image(link) = &kind
            && !link.label.is_empty()
            && let Some(definition) = events.reference_definitions().get(&link.label)
        {
            // pulldown-cmark ends collapsed ranges at the label's closing bracket.
            if link.kind == LinkKind::Collapsed && source[span.end..].starts_with("[]") {
                span.end += 2;
            }
            let span = &definition.span;
            definition_spans.insert(id, span.start + body_start..span.end + body_start);
        }
        nodes.push(Node {
            kind,
            span,
            parent: stack.last().copied(),
            subtree_end: id + 1,
        });
        if container {
            stack.push(id);
        }
    }
    nodes[0].subtree_end = nodes.len();
    Document {
        source,
        syntax: Syntax::CommonMark,
        front_matter: None,
        prose_fields: std::collections::BTreeSet::new(),
        decoded: None,
        nodes,
        definitions,
        definition_spans,
        line_index: SourceIndex::default(),
    }
}

/// The decoded description of the image that `source` spells, in parts, with
/// the range of each.
pub(super) fn image_text(source: &str) -> Vec<(Cow<'_, str>, std::ops::Range<usize>)> {
    // Treat every label as defined, because its definition is elsewhere.
    let mut defined =
        |_: pulldown_cmark::BrokenLink<'_>| Some((CowStr::Borrowed("#"), CowStr::Borrowed("")));
    Parser::new_with_broken_link_callback(source, Options::empty(), Some(&mut defined))
        .into_offset_iter()
        .filter_map(|(event, span)| match event {
            Event::Text(value) | Event::Code(value) => Some((text(value), span)),
            _ => None,
        })
        .collect()
}

fn text(value: CowStr<'_>) -> Cow<'_, str> {
    match value {
        CowStr::Borrowed(value) => Cow::Borrowed(value),
        CowStr::Boxed(value) => Cow::Owned(value.into_string()),
        CowStr::Inlined(value) => Cow::Owned(value.as_ref().to_owned()),
    }
}

fn tag_kind(tag: Tag<'_>) -> NodeKind<'_> {
    match tag {
        Tag::Table(_) => NodeKind::Table,
        Tag::TableHead => NodeKind::TableHead,
        Tag::TableRow => NodeKind::TableRow,
        Tag::TableCell => NodeKind::TableCell,
        Tag::Paragraph => NodeKind::Paragraph,
        Tag::Heading { level, .. } => NodeKind::Heading(level as u8),
        Tag::BlockQuote(_) => NodeKind::BlockQuote,
        Tag::List(start) => NodeKind::List(start),
        Tag::Item => NodeKind::Item,
        Tag::CodeBlock(CodeBlockKind::Indented) => NodeKind::CodeBlock(None),
        Tag::CodeBlock(CodeBlockKind::Fenced(info)) => NodeKind::CodeBlock(Some(text(info))),
        Tag::HtmlBlock => NodeKind::HtmlBlock,
        Tag::FootnoteDefinition(label) => NodeKind::FootnoteDefinition(text(label)),
        Tag::Emphasis => NodeKind::Emphasis,
        Tag::Strong => NodeKind::Strong,
        Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        } => NodeKind::Link(link(link_type, dest_url, title, id)),
        Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        } => NodeKind::Image(link(link_type, dest_url, title, id)),
        _ => unreachable!("tag from a disabled extension"),
    }
}

fn link<'a>(
    kind: LinkType,
    destination: CowStr<'a>,
    title: CowStr<'a>,
    label: CowStr<'a>,
) -> Link<'a> {
    let kind = match kind {
        LinkType::Inline => LinkKind::Inline,
        LinkType::Reference => LinkKind::Reference,
        LinkType::Collapsed => LinkKind::Collapsed,
        LinkType::Shortcut => LinkKind::Shortcut,
        LinkType::Autolink => LinkKind::Autolink,
        LinkType::Email => LinkKind::Email,
        _ => unreachable!("link from a disabled extension or callback"),
    };
    Link {
        kind,
        destination: text(destination),
        title: text(title),
        label: text(label),
    }
}
