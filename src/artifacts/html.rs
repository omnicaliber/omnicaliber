//! HTML parsing and prose extraction using SWC, with original UTF-8 evidence.
pub(super) mod fragment;
pub mod structure;

use std::{cell::OnceCell, ops::Range};

use swc_atoms::Atom;
use swc_common::{BytePos, input::StringInput};
use swc_html_ast::{Child, Element, Text, Token, TokenAndSpan};
use swc_html_parser::{
    error::Error,
    lexer::{Lexer, State},
    parser::{Parser, ParserConfig, input::ParserInput},
};

use super::{
    email_addresses::{Collector, Context, EmailAddressArtifact, EmailAddressFacts, Link, Target},
    prose::{ProseBuilder, ProseError, ProseView, UnreadRegion},
    text::{Position, ProseArtifact, SourceComment, SourceIndex, TextSource},
};

type Decoded = Result<(ProseView, ProseView, Vec<SourceComment>), ProseError>;

/// An HTML snapshot with eligible body prose and parsed suppression comments.
/// Parsing performs no I/O or script execution. HTML recovery follows SWC.
#[derive(Debug)]
pub struct Document<'a> {
    source: &'a str,
    tree: swc_html_ast::Document,
    line_index: SourceIndex,
    prose: ProseView,
    code: ProseView,
    comments: Vec<SourceComment>,
}

/// Tags and text of `source` in order, without tree repair. Unlike the tree, this
/// needs no recursion, so deeply nested markup is safe to read. The content of
/// elements such as `script` is read as markup.
///
/// # Errors
/// Rejects oversized input.
pub(crate) fn tokens(source: &str) -> Result<impl Iterator<Item = Token> + '_, ProseError> {
    let end =
        u32::try_from(source.len()).map_err(|_| ProseError("HTML input is too large".into()))?;
    let lexer = Lexer::new(StringInput::new(source, BytePos(0), BytePos(end)));
    Ok(lexer.map(|token| token.token))
}

impl<'a> Document<'a> {
    /// Recovered HTML structure, separate from the eligible body-prose view.
    #[must_use]
    pub fn structure(&self) -> structure::Structure<'_> {
        structure::Structure {
            children: &self.tree.children,
            source: self.source,
        }
    }

    /// Parse a UTF-8 HTML document, including body markup without a document shell.
    /// Scripting is enabled for parsing `noscript`, but no scripts execute.
    ///
    /// # Errors
    /// Rejects oversized input, fatal parse errors, and text whose original
    /// character evidence cannot be recovered unambiguously after tree repair.
    pub fn parse(source: &'a str) -> Result<Self, ProseError> {
        Self::parse_with(source, |extract| extract())
    }

    pub(crate) fn parse_with(
        source: &'a str,
        load: impl FnOnce(&dyn Fn() -> Decoded) -> Decoded,
    ) -> Result<Self, ProseError> {
        let end = u32::try_from(source.len())
            .map_err(|_| ProseError("HTML input is too large".into()))?;
        let mut characters = Vec::new();
        let lexer = Lexer::new(StringInput::new(source, BytePos(0), BytePos(end)));
        let input = Capture {
            source,
            lexer,
            characters: &mut characters,
        };
        let mut parser = Parser::new(
            input,
            ParserConfig {
                scripting_enabled: true,
                ..ParserConfig::default()
            },
        );
        let tree = parser
            .parse_document()
            .map_err(|_| ProseError("cannot parse HTML".into()))?;
        drop(parser);
        let characters = TextMap {
            tokens: &characters,
            roots: &tree.children,
            spans: OnceCell::new(),
        };
        let build = || -> Result<_, ProseError> {
            let mut prose = ProseBuilder::new(source);
            let mut comments = Vec::new();
            extract(&tree.children, &characters, &mut prose, &mut comments)?;
            let mut code = ProseBuilder::new(source);
            extract_code(&tree.children, &characters, false, &mut code);
            comments.sort_by_key(|comment| comment.start);
            Ok((prose.finish(), code.finish(), comments))
        };
        let (prose, code, comments) = load(&build)?;
        Ok(Self {
            source,
            tree,
            line_index: SourceIndex::default(),
            prose,
            code,
            comments,
        })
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
    fn prose_headings(&self) -> Option<&dyn super::headings::HeadingArtifact> {
        Some(self)
    }

    fn prose_regions(&self) -> Result<Vec<super::scopes::ProseRegion>, ProseError> {
        use super::{
            headings::HeadingArtifact,
            scopes::{ProseRegion, ProseSelector},
        };
        let facts = self
            .heading_facts()
            .map_err(|_| ProseError("incomplete section headings".into()))?;
        let mut regions = super::scopes::sections(self.source(), &self.prose, &facts)?;
        for element in self
            .structure()
            .elements()
            .filter(|element| element.is_html("blockquote") || element.is_html("q"))
        {
            regions.push(ProseRegion {
                selector: ProseSelector::Quotation,
                span: element.span().ok_or(ProseError(
                    "quotation has no original source envelope".into(),
                ))?,
            });
        }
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
                let Ok(updated) = Document::parse(source) else {
                    return false;
                };
                updated.prose().text() == expected
            },
        )
    }

    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    fn comments(&self) -> Vec<SourceComment> {
        self.comments.clone()
    }
}

struct Character {
    value: char,
    span: Range<usize>,
}

// Capture the lexer's exact character spans while the tree builder controls
// raw-text states. Re-tokenizing arbitrary text slices would lose that context.
struct Capture<'a, 'b> {
    source: &'a str,
    lexer: Lexer<'a, StringInput<'a>>,
    characters: &'b mut Vec<Character>,
}
impl Iterator for Capture<'_, '_> {
    type Item = TokenAndSpan;
    fn next(&mut self) -> Option<Self::Item> {
        let token = self.lexer.next()?;
        if let Token::Character { value, raw } = &token.token {
            let mut span = token.span.lo.0 as usize..token.span.hi.0 as usize;
            // SWC emits the second code point of an entity with no raw spelling
            // and an empty span. Both decoded characters share the entity source.
            if raw.is_none()
                && span.is_empty()
                && let Some(previous) = self
                    .characters
                    .last()
                    .filter(|previous| previous.span.end == span.start)
            {
                span = previous.span.clone();
            }
            // After an invalid reference such as `&#w`, only the `&` has a span.
            if span.is_empty()
                && let Some(previous) = self.characters.last()
                && self.source[previous.span.end..].starts_with(*value)
            {
                span = previous.span.end..previous.span.end + value.len_utf8();
            }
            span = literal_or_entity(self.source, *value, span);
            self.characters.push(Character {
                value: *value,
                span,
            });
        }
        Some(token)
    }
}
/// Correct SWC's spans after a stray `&` or `<`, or an empty `</>`. A span there
/// can start or end too far out, name the next character, or lose an entity's `&`.
fn literal_or_entity(source: &str, value: char, mut span: Range<usize>) -> Range<usize> {
    let Some(text) = source.get(span.clone()) else {
        return span;
    };
    let mut before = &source[..span.start];
    let mut text = text;
    while let Some(rest) = text
        .strip_prefix("</>")
        .or_else(|| text.strip_prefix("/>").filter(|_| before.ends_with('<')))
        .filter(|rest| !rest.is_empty())
    {
        span.start = span.end - rest.len();
        (before, text) = (&source[..span.start], rest);
    }
    if text.len() > 1 && before.ends_with('&') && entity_name(text) {
        return span.start - 1..span.end;
    }
    // The shortest spellings of `&` itself are `&amp` and `&#38`.
    if let Some(start) = text.rfind('&')
        && entity_name(&text[start + 1..])
        && (value != '&' || text.len() - start >= "&amp".len())
    {
        return span.start + start..span.end;
    }
    if text.starts_with(value) {
        span.start..span.start + value.len_utf8()
    } else if value != '\n' && text.ends_with(value) {
        span.end - value.len_utf8()..span.end
    } else if matches!(value, '&' | '<') && before.ends_with(value) {
        span.start - 1..span.start
    } else {
        span
    }
}

/// Whether `text` could follow the `&` of an entity.
fn entity_name(text: &str) -> bool {
    let name = text.strip_suffix(';').unwrap_or(text);
    let digits = |text: &str, radix| !text.is_empty() && text.chars().all(|c| c.is_digit(radix));
    match name.strip_prefix('#') {
        Some(number) => match number.strip_prefix(['x', 'X']) {
            Some(number) => digits(number, 16),
            None => digits(number, 10),
        },
        None => name.len() > 1 && name.bytes().all(|byte| byte.is_ascii_alphanumeric()),
    }
}

impl ParserInput for Capture<'_, '_> {
    fn start_pos(&mut self) -> BytePos {
        self.lexer.start_pos()
    }
    fn last_pos(&mut self) -> BytePos {
        self.lexer.last_pos()
    }
    fn take_errors(&mut self) -> Vec<Error> {
        self.lexer.take_errors()
    }
    fn set_last_start_tag_name(&mut self, name: &Atom) {
        self.lexer.set_last_start_tag_name(name);
    }
    fn set_input_state(&mut self, state: State) {
        self.lexer.set_input_state(state);
    }
    fn set_adjusted_current_node_to_html_namespace(&mut self, value: bool) {
        self.lexer
            .set_adjusted_current_node_to_html_namespace(value);
    }
}

fn extract(
    children: &[Child],
    characters: &TextMap<'_>,
    prose: &mut ProseBuilder<'_>,
    comments: &mut Vec<SourceComment>,
) -> Result<(), ProseError> {
    for child in children {
        match child {
            Child::Element(element) => {
                let block = block(&element.tag_name);
                if excluded(element) {
                    if block {
                        prose.insert_block_break();
                    } else {
                        prose.insert_separator();
                    }
                    continue;
                }
                // Unlisted elements, such as `br` and `img`, separate words
                // without ending a sentence.
                let boundary = !inline(&element.tag_name);
                if block {
                    prose.insert_block_break();
                } else if boundary {
                    prose.insert_separator();
                }
                extract(&element.children, characters, prose, comments)?;
                if block {
                    prose.insert_block_break();
                } else if boundary {
                    prose.insert_separator();
                }
            }
            Child::Text(text) => push_text(text, characters, prose)?,
            Child::Comment(comment) => comments.push(SourceComment {
                start: comment.span.lo.0 as usize,
                text: comment.data.to_string(),
            }),
            Child::DocumentType(_) => {}
        }
    }
    Ok(())
}

struct TextMap<'a> {
    tokens: &'a [Character],
    roots: &'a [Child],
    spans: OnceCell<Vec<Range<usize>>>,
}

fn collect_text_spans(children: &[Child], spans: &mut Vec<Range<usize>>) {
    for child in children {
        match child {
            Child::Text(text) => spans.push(text.span.lo.0 as usize..text.span.hi.0 as usize),
            Child::Element(element) => {
                collect_text_spans(&element.children, spans);
                if let Some(content) = &element.content {
                    collect_text_spans(&content.children, spans);
                }
            }
            _ => {}
        }
    }
}

/// Append a text node's characters, each with its original spelling.
fn push_text(
    text: &Text,
    characters: &TextMap<'_>,
    view: &mut ProseBuilder<'_>,
) -> Result<(), ProseError> {
    let span = text.span.lo.0 as usize..text.span.hi.0 as usize;
    let tokens = characters.tokens;
    let first = tokens.partition_point(|ch| ch.span.end <= span.start);
    let mut selected: Vec<_> = tokens[first..]
        .iter()
        .take_while(|ch| ch.span.start < span.end)
        .collect();
    let matches = |chars: &[&Character]| chars.iter().map(|ch| ch.value).eq(text.data.chars());
    if !matches(&selected) {
        // SWC can join text from between table rows before the table. Its
        // span then covers other text nodes, including hidden cell contents.
        let spans = characters.spans.get_or_init(|| {
            let mut spans = Vec::new();
            collect_text_spans(characters.roots, &mut spans);
            spans.sort_unstable_by_key(|range| range.start);
            spans
        });
        let first = spans.partition_point(|range| range.start <= span.start);
        let mut inner = spans[first..]
            .iter()
            .take_while(|range| range.start < span.end)
            .filter(|range| range.end < span.end)
            .peekable();
        selected.retain(|ch| {
            while inner.next_if(|range| range.end <= ch.span.start).is_some() {}
            inner
                .peek()
                .is_none_or(|range| range.start > ch.span.start || range.end < ch.span.end)
        });
        if !matches(&selected) {
            return Err(ProseError(
                "cannot map recovered HTML text to original source".into(),
            ));
        }
    }
    for ch in selected {
        view.push(ch.value.encode_utf8(&mut [0; 4]), ch.span.clone())?;
    }
    Ok(())
}

/// Read the text of code elements, which the prose view leaves out. Unlike
/// prose, code that can't be mapped is unread and doesn't fail the document.
fn extract_code(
    children: &[Child],
    characters: &TextMap<'_>,
    inside: bool,
    code: &mut ProseBuilder<'_>,
) {
    for child in children {
        match child {
            Child::Element(element) => {
                let here = code_tag(&element.tag_name);
                if hidden(element) || (excluded_tag(&element.tag_name) && !here) {
                    code.insert_separator();
                    continue;
                }
                let joined = inline(&element.tag_name);
                if !joined {
                    code.insert_separator();
                }
                extract_code(&element.children, characters, inside || here, code);
                if !joined {
                    code.insert_separator();
                }
            }
            Child::Text(text) if inside => {
                if let Err(error) = push_text(text, characters, code) {
                    let span = text.span.lo.0 as usize..text.span.hi.0 as usize;
                    code.unread(span, error.to_string());
                }
            }
            _ => {}
        }
    }
}

fn excluded(element: &Element) -> bool {
    excluded_tag(&element.tag_name) || hidden(element)
}

fn hidden(element: &Element) -> bool {
    element
        .attributes
        .iter()
        .any(|attribute| attribute.name == "hidden")
}

/// Excluded elements that show code to a reader.
pub(in crate::artifacts) fn code_tag(name: &str) -> bool {
    matches!(name, "code" | "pre" | "kbd" | "samp")
}

pub(super) fn excluded_tag(name: &str) -> bool {
    matches!(
        name,
        "head"
            | "script"
            | "style"
            | "code"
            | "pre"
            | "kbd"
            | "samp"
            | "template"
            | "noscript"
            | "textarea"
            | "title"
            | "iframe"
            | "xmp"
            | "noembed"
            | "noframes"
            | "plaintext"
    )
}

pub(super) fn block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "caption"
            | "dd"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "legend"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "td"
            | "th"
            | "tr"
            | "ul"
    )
}

pub(super) fn inline(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "cite"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "i"
            | "ins"
            | "label"
            | "mark"
            | "q"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
            | "var"
    )
}

impl super::headings::HeadingArtifact for Document<'_> {
    fn heading_facts(
        &self,
    ) -> Result<super::headings::HeadingFacts, super::headings::HeadingError> {
        use super::headings::{Heading, HeadingError, HeadingFacts, HeadingLocation};
        let mut headings = Vec::new();
        for element in self
            .structure()
            .elements()
            .filter(|element| !element.hidden())
        {
            let Some(level) = (1..=6).find(|level| element.is_html(&format!("h{level}"))) else {
                continue;
            };
            let span = element.span().ok_or(HeadingError::Incomplete(
                "heading has no original source envelope",
            ))?;
            headings.push(Heading {
                top_level: true,
                text: element
                    .text()
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                id: format!("heading-{}", span.start),
                scope: "document".into(),
                level: std::num::NonZeroU32::new(level)
                    .ok_or(HeadingError::Incomplete("invalid heading rank"))?,
                location: HeadingLocation::Text(span),
            });
        }
        HeadingFacts::new(
            super::evidence::Snapshot::new(self.source().as_bytes()),
            headings,
        )
    }
}

impl EmailAddressArtifact for Document<'_> {
    fn email_addresses(&self) -> EmailAddressFacts {
        let mut addresses = Collector::new(self.source);
        let mut links = Vec::new();
        for element in self
            .structure()
            .elements()
            .filter(|element| !element.hidden())
        {
            let Some(href) = element.attribute("href") else {
                continue;
            };
            let (Some(span), Some(envelope)) = (href.span, element.span()) else {
                // Every attribute is in the source, so this is only a parser error.
                addresses.gap(UnreadRegion {
                    span: element.span().unwrap_or(0..self.source.len()),
                    reason: "an `href` has no original source envelope".into(),
                });
                continue;
            };
            links.push(Link {
                target: Target::Url(href.text),
                context: if element.in_code() {
                    Context::Code
                } else {
                    Context::Prose
                },
                span,
                envelope,
            });
        }
        addresses.links(links);
        addresses.finish(&self.prose, &self.code, &[])
    }
}
