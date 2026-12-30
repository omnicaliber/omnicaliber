//! Standalone SVG XML snapshots, visitable elements, and source-mapped text.
use std::collections::BTreeMap;

use super::{
    prose::{ProseBuilder, ProseError, ProseView},
    text::{Position, ProseArtifact, SourceComment, SourceIndex, TextSource},
};

/// The namespace of SVG elements in standalone XML.
pub const NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Immutable SVG markup with separate drawing text and descriptive metadata.
#[derive(Debug)]
pub struct Document<'a> {
    source: &'a str,
    tree: roxmltree::Document<'a>,
    line_index: SourceIndex,
    prose: ProseView,
    descriptions: ProseView,
    comments: Vec<SourceComment>,
}

impl<'a> Document<'a> {
    /// Parse standalone SVG XML without loading external resources.
    ///
    /// # Errors
    /// Rejects malformed XML, a non-SVG root, and invalid text mappings.
    pub fn parse(source: &'a str) -> Result<Self, String> {
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            entity_resolver: None,
            ..Default::default()
        };
        let tree = roxmltree::Document::parse_with_options(source, options)
            .map_err(|error| error.to_string())?;
        if !tree.root_element().has_tag_name((NAMESPACE, "svg")) {
            return Err("expected an svg root in the SVG namespace".into());
        }
        let (prose, descriptions, comments) = extract(source, &tree)?;
        Ok(Self {
            source,
            tree,
            line_index: SourceIndex::default(),
            prose,
            descriptions,
            comments,
        })
    }

    /// Visit the namespace-aware XML tree, including attribute and element ranges.
    #[must_use]
    pub fn tree(&self) -> &roxmltree::Document<'a> {
        &self.tree
    }

    /// Source-mapped `title` and `desc` text, separate from drawing text.
    #[must_use]
    pub fn descriptions(&self) -> &ProseView {
        &self.descriptions
    }
}

impl TextSource for Document<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.line_index.evidence(self.source(), span)
    }

    fn source(&self) -> &str {
        self.source
    }
    fn position(&self, offset: usize) -> Option<Position> {
        self.line_index.position(self.source, offset)
    }
}
impl ProseArtifact for Document<'_> {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    fn comments(&self) -> Vec<SourceComment> {
        self.comments.clone()
    }
}

#[derive(Clone, Copy, Default)]
struct Context {
    excluded: bool,
    text: bool,
    description: bool,
}

fn extract(
    source: &str,
    tree: &roxmltree::Document<'_>,
) -> Result<(ProseView, ProseView, Vec<SourceComment>), String> {
    let elements: BTreeMap<_, _> = tree
        .descendants()
        .filter(roxmltree::Node::is_element)
        .map(|node| (node.range().start, node))
        .collect();
    let mut prose = ProseBuilder::new(source);
    let mut descriptions = ProseBuilder::new(source);
    let mut comments = Vec::new();
    let mut stack = vec![Context::default()];
    for token in xmlparser::Tokenizer::from(source) {
        let token = token.map_err(|error| error.to_string())?;
        let context = stack.last().copied().unwrap_or_default();
        match token {
            xmlparser::Token::ElementStart { span, .. } => {
                let node = elements
                    .get(&span.start())
                    .ok_or("cannot map SVG element")?;
                let name = node.tag_name().name();
                let excluded = context.excluded
                    || node.tag_name().namespace() != Some(NAMESPACE)
                    || matches!(
                        name,
                        "defs"
                            | "symbol"
                            | "clipPath"
                            | "mask"
                            | "pattern"
                            | "marker"
                            | "script"
                            | "style"
                            | "metadata"
                            | "foreignObject"
                    );
                if excluded || matches!(name, "text" | "title" | "desc") {
                    prose.insert_block_break();
                    descriptions.insert_block_break();
                }
                stack.push(Context {
                    excluded,
                    text: !excluded
                        && !matches!(name, "title" | "desc")
                        && (name == "text" || context.text),
                    description: !excluded
                        && (matches!(name, "title" | "desc") || context.description),
                });
            }
            xmlparser::Token::ElementEnd {
                end: xmlparser::ElementEnd::Close(_, _) | xmlparser::ElementEnd::Empty,
                ..
            } => {
                stack.pop();
                let parent = stack.last().copied().unwrap_or_default();
                if context.text != parent.text || context.excluded != parent.excluded {
                    prose.insert_separator();
                }
                if context.description != parent.description {
                    descriptions.insert_separator();
                }
            }
            xmlparser::Token::Text { text } | xmlparser::Token::Cdata { text, .. } => {
                let cdata = matches!(token, xmlparser::Token::Cdata { .. });
                if !cdata {
                    check_content_references(tree, text)?;
                }
                if context.text {
                    append(&mut prose, text, cdata).map_err(|error| error.to_string())?;
                }
                if context.description {
                    append(&mut descriptions, text, cdata).map_err(|error| error.to_string())?;
                }
            }
            xmlparser::Token::Comment { text, span } if !context.excluded => {
                comments.push(SourceComment {
                    start: span.start(),
                    text: text.as_str().into(),
                });
            }
            _ => {}
        }
    }
    Ok((prose.finish(), descriptions.finish(), comments))
}

// An entity can insert entire elements that the source tokenizer never sees.
fn check_content_references(
    tree: &roxmltree::Document<'_>,
    text: xmlparser::StrSpan<'_>,
) -> Result<(), String> {
    for (offset, _) in text.match_indices('&') {
        let mut stream = xmlparser::Stream::from(&text.as_str()[offset..]);
        if let Some(xmlparser::Reference::Entity(name)) = stream.try_consume_reference() {
            return Err(format!(
                "cannot map SVG content from entity &{name}; at {}",
                tree.text_pos_at(text.start() + offset)
            ));
        }
    }
    Ok(())
}

// XML validation has already rejected unknown entities and invalid code points.
// Token spans keep CDATA delimiters and entity spellings out of literal matches.
fn append(
    builder: &mut ProseBuilder<'_>,
    text: xmlparser::StrSpan<'_>,
    cdata: bool,
) -> Result<(), ProseError> {
    let raw = text.as_str();
    let mut offset = 0;
    while offset < raw.len() {
        let tail = &raw[offset..];
        let (value, length) = if !cdata && tail.starts_with('&') {
            let end = tail
                .find(';')
                .ok_or(ProseError("invalid XML entity".into()))?;
            let entity = &tail[1..end];
            let value = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .and_then(|value| u32::from_str_radix(value, 16).ok())
                    .or_else(|| {
                        entity
                            .strip_prefix('#')
                            .and_then(|value| value.parse().ok())
                    })
                    .and_then(char::from_u32),
            }
            .ok_or(ProseError("invalid XML entity".into()))?;
            (value, end + 1)
        } else if tail.starts_with('\r') {
            ('\n', if tail.starts_with("\r\n") { 2 } else { 1 })
        } else {
            let value = tail
                .chars()
                .next()
                .ok_or(ProseError("invalid SVG text".into()))?;
            (value, value.len_utf8())
        };
        builder.push(
            value.encode_utf8(&mut [0; 4]),
            text.start() + offset..text.start() + offset + length,
        )?;
        offset += length;
    }
    Ok(())
}
