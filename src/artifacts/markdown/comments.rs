use crate::artifacts::markdown::{Document, NodeKind};
use crate::artifacts::text::SourceComment;

pub(crate) fn extract(document: &Document<'_>) -> Vec<SourceComment> {
    let mut groups: Vec<HtmlGroup> = Vec::new();
    for node in document.nodes() {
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
