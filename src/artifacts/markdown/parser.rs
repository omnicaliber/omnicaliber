use crate::artifacts::text::SourceIndex;
use std::borrow::Cow;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Parser, Tag};

use crate::{Document, Link, LinkKind, Node, NodeKind, ReferenceDefinition};

pub(super) fn parse(source: &str) -> Document<'_> {
    parse_body(source, 0)
}

pub(super) fn parse_body(source: &str, body_start: usize) -> Document<'_> {
    let parser = Parser::new(&source[body_start..]);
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
    for (event, span) in parser.into_offset_iter() {
        let span = span.start + body_start..span.end + body_start;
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
            _ => unreachable!("extension event with CommonMark options"),
        };
        let id = nodes.len();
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
        front_matter: None,
        nodes,
        definitions,
        line_index: SourceIndex::default(),
    }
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
        Tag::Paragraph => NodeKind::Paragraph,
        Tag::Heading { level, .. } => NodeKind::Heading(level as u8),
        Tag::BlockQuote(_) => NodeKind::BlockQuote,
        Tag::List(start) => NodeKind::List(start),
        Tag::Item => NodeKind::Item,
        Tag::CodeBlock(CodeBlockKind::Indented) => NodeKind::CodeBlock(None),
        Tag::CodeBlock(CodeBlockKind::Fenced(info)) => NodeKind::CodeBlock(Some(text(info))),
        Tag::HtmlBlock => NodeKind::HtmlBlock,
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
        _ => unreachable!("extension tag with CommonMark options"),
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
        _ => unreachable!("extension or callback link with CommonMark options"),
    };
    Link {
        kind,
        destination: text(destination),
        title: text(title),
        label: text(label),
    }
}
