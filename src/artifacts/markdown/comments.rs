use crate::artifacts::markdown::{Document, Node, NodeKind, Syntax};
use crate::artifacts::text::SourceComment;

pub(crate) fn extract(document: &Document<'_>) -> Vec<SourceComment> {
    let mut groups: Vec<HtmlGroup> = Vec::new();
    if document.syntax() == Syntax::Mdx {
        return document
            .nodes()
            .iter()
            .flat_map(|node| expression(document, node))
            .collect();
    }
    for (id, node) in document.nodes().iter().enumerate() {
        if matches!(node.kind(), NodeKind::TableRow) {
            trailing_comments(document, id, &mut groups);
            continue;
        }
        let (NodeKind::Html(text) | NodeKind::InlineHtml(text)) = node.kind() else {
            continue;
        };
        let block = matches!(node.kind(), NodeKind::Html(_));
        if !block
            || groups
                .last()
                .is_none_or(|group| group.parent != node.parent())
        {
            groups.push(HtmlGroup {
                parent: if block { node.parent() } else { None },
                text: String::new(),
                offsets: Vec::new(),
            });
        }
        if let Some(group) = groups.last_mut() {
            group.offsets.push((group.text.len(), node.span().start));
            group.text.push_str(text);
        }
    }
    // Row tails were collected before the inline comments in their cells.
    groups.sort_by_key(|group| group.offsets[0].1);
    let mut result = Vec::new();
    let mut raw_element = None;
    for group in groups {
        for (offset, body) in comments(&group.text, &mut raw_element) {
            let index = group.offsets.partition_point(|&(start, _)| start <= offset) - 1;
            let (start, source_start) = group.offsets[index];
            result.push(SourceComment {
                start: source_start + offset - start,
                text: body.to_owned(),
            });
        }
    }
    result
}

// GFM discards everything after the last column. Accept only a run of
// comments there so an example in an excess code cell stays inert.
fn trailing_comments(document: &Document<'_>, row: usize, groups: &mut Vec<HtmlGroup>) {
    let Some(last) = document.children(row).last() else {
        return;
    };
    let end = document.nodes()[row].span().end;
    let tail = &document.source()[last.span().end..end];
    let Some(mut rest) = tail.strip_prefix('|') else {
        return;
    };
    while let Some(body) = rest.trim_start().strip_prefix("<!--") {
        let Some((_, after)) = body.split_once("-->") else {
            break;
        };
        let start = end - body.len() - "<!--".len();
        groups.push(HtmlGroup {
            parent: None,
            text: document.source()[start..end - after.len()].to_owned(),
            offsets: vec![(0, start)],
        });
        rest = after;
    }
}

/// The block comments of an MDX expression that holds nothing else. That is how
/// MDX spells a comment. One inside other code belongs to that code.
pub(super) fn expression(document: &Document<'_>, node: &Node<'_>) -> Vec<SourceComment> {
    let mut comments = Vec::new();
    if !matches!(
        node.kind(),
        NodeKind::ExpressionBlock(_) | NodeKind::InlineExpression(_)
    ) {
        return comments;
    }
    let mut rest = document
        .source_text(node.span())
        .and_then(|text| text.strip_prefix('{')?.strip_suffix('}'))
        .unwrap_or_default();
    let end = node.span().end - 1;
    // Later lines can start with the quote markers of a block quote.
    let gap = |text: &str| {
        text.find(|c: char| !c.is_whitespace() && c != '>')
            .unwrap_or(text.len())
    };
    loop {
        rest = &rest[gap(rest)..];
        if rest.is_empty() {
            return comments;
        }
        let Some((body, after)) = rest
            .strip_prefix("/*")
            .and_then(|body| body.split_once("*/"))
        else {
            return Vec::new();
        };
        let mut lines = body.split('\n');
        let mut text = lines.next().unwrap_or_default().to_owned();
        for line in lines {
            text.push('\n');
            text.push_str(&line[gap(line)..]);
        }
        comments.push(SourceComment {
            start: end - rest.len(),
            text,
        });
        rest = after;
    }
}

// HTML block events omit Markdown container prefixes. Keep an offset per event
// so a comment can span quoted/list lines without losing its source location.
struct HtmlGroup {
    parent: Option<crate::artifacts::markdown::NodeId>,
    text: String,
    offsets: Vec<(usize, usize)>,
}

fn comments<'a>(html: &'a str, raw_element: &mut Option<String>) -> Vec<(usize, &'a str)> {
    let mut result = Vec::new();
    let mut offset = 0;
    while let Some(relative) = html[offset..].find('<') {
        offset += relative;
        let remaining = &html[offset..];
        if let Some(name) = raw_element.as_ref() {
            let closing = format!("</{name}");
            if !remaining
                .get(..closing.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&closing))
                || !remaining
                    .as_bytes()
                    .get(closing.len())
                    .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'>')
            {
                offset += 1;
                continue;
            }
            *raw_element = None;
        }
        if let Some(body) = remaining.strip_prefix("<!--") {
            let Some(end) = body.find("-->") else {
                break;
            };
            result.push((offset, &body[..end]));
            offset += 4 + end + 3;
            continue;
        }
        let after_open = &remaining[1..];
        let name_start = after_open.strip_prefix('/').unwrap_or(after_open);
        if !name_start.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && !after_open.starts_with(['!', '?'])
        {
            offset += 1;
            continue;
        }
        // Consume complete tags, including any comment-looking attribute values.
        let mut quote = None;
        let end = remaining
            .bytes()
            .enumerate()
            .skip(1)
            .find_map(|(index, byte)| {
                if let Some(delimiter) = quote {
                    if byte == delimiter {
                        quote = None;
                    }
                } else if matches!(byte, b'\'' | b'"') {
                    quote = Some(byte);
                } else if byte == b'>' {
                    return Some(index);
                }
                None
            });
        let Some(end) = end else {
            break;
        };
        let name = remaining[1..end]
            .split(|ch: char| ch.is_ascii_whitespace() || ch == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "script"
                | "style"
                | "textarea"
                | "title"
                | "xmp"
                | "iframe"
                | "noembed"
                | "noframes"
                | "plaintext"
        ) {
            *raw_element = Some(name);
        }
        offset += end + 1;
    }
    result
}
