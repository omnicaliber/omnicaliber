//! MDX read into the Markdown document tree, with original source positions.
//!
//! `markdown` is a port of the reference MDX tokenizer. It leaves JavaScript to
//! its caller, so the first-party grammar decides where each import, export, and
//! expression ends.
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use markdown::{
    Constructs, MdxExpressionKind, MdxSignal, ParseOptions,
    mdast::{self, AttributeContent, AttributeValue, ReferenceKind},
    message::{Message, Place},
    to_mdast,
};
use omnicaliber_syntax::{
    BracketCounter, Brackets, Embedded, Language, extract_comments, has_separate_statements,
    holds_jsx, holds_text, is_complete_javascript,
};

use super::{
    Document, Href, Jsx, Link, LinkKind, Node, NodeId, NodeKind, Position, ReferenceDefinition,
    Syntax, front_matter, parser,
};
use crate::artifacts::text::{Mappings, SourceIndex, line_starts};

/// Marks messages about JavaScript that the grammar rejected.
const JAVASCRIPT: &str = "omnicaliber-javascript";

/// Malformed MDX or front matter, located in the original document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdxError {
    /// Whether the front matter is malformed, instead of the MDX after it.
    pub in_front_matter: bool,
    /// What the parser expected or rejected.
    pub message: String,
    /// Original UTF-8 byte offset.
    pub offset: usize,
    /// Line and byte column of the offset.
    pub position: Position,
}

impl fmt::Display for MdxError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Position { line, column } = self.position;
        let part = if self.in_front_matter {
            "front matter"
        } else {
            "MDX"
        };
        write!(
            formatter,
            "invalid {part} at line {line}, column {column}: {}",
            self.message
        )
    }
}

impl std::error::Error for MdxError {}

pub(super) fn parse(source: &str) -> Result<Document<'_>, MdxError> {
    let front_matter = front_matter::parse(source).map_err(|error| MdxError {
        in_front_matter: true,
        message: error.message,
        offset: error.span.start,
        position: error.position,
    })?;
    // Blank out the metadata, so that every position is one in the source.
    let body = front_matter
        .as_ref()
        .map_or(Cow::Borrowed(source), |block| {
            let (metadata, body) = source.split_at(block.span.end);
            Cow::Owned(blank(metadata).chain(body.chars()).collect())
        });
    let root = tokenize(&body).map_err(|(offset, message)| located(source, offset, message))?;
    let mut tree = Tree::new(source);
    tree.read(root);
    Ok(tree.finish(front_matter))
}

/// Spaces and line endings that fill as many bytes as `text`.
fn blank(text: &str) -> impl Iterator<Item = char> {
    text.bytes().map(|byte| match byte {
        b'\r' | b'\n' => char::from(byte),
        _ => ' ',
    })
}

/// The document's module code at its original offsets, with everything else
/// blank: imports, exports, and the top-level comments between them. MDX can't
/// start a block of exports with a JavaScript comment, so an author writes
/// `{/* comment */}` above the first one.
pub(crate) fn module_code(document: &Document<'_>) -> String {
    let source = document.source;
    let mut code = String::with_capacity(source.len());
    for node in document.children(document.root()) {
        let span = match node.kind() {
            NodeKind::Esm(_) => node.span(),
            NodeKind::ExpressionBlock(_)
                if !super::comments::expression(document, node).is_empty() =>
            {
                node.span.start + 1..node.span.end - 1
            }
            _ => continue,
        };
        code.extend(blank(&source[code.len()..span.start]));
        code.push_str(&source[span]);
    }
    code
}

/// The JavaScript of each expression that holds more than comments, with its
/// offset. Parentheses replace the braces, which a JavaScript parser would
/// otherwise read as a block. Spaces replace the markers of block quotes.
pub(crate) fn expression_code(document: &Document<'_>) -> Vec<(usize, String)> {
    document
        .nodes()
        .iter()
        .filter(|node| {
            matches!(
                node.kind(),
                NodeKind::ExpressionBlock(_) | NodeKind::InlineExpression(_)
            ) && super::comments::expression(document, node).is_empty()
        })
        .filter_map(|node| {
            let code = document
                .source_text(node.span())?
                .strip_prefix('{')?
                .strip_suffix('}')?;
            let code = blank_quotes(code, quotes(document, node));
            Some((node.span().start, format!("({code})")))
        })
        .collect()
}

/// The text of each JavaScript comment, without its delimiters, with the source
/// range of each line. Comments in component props are left out.
pub(crate) fn comment_bodies(document: &Document<'_>) -> Vec<(String, Mappings)> {
    document
        .nodes()
        .iter()
        .filter_map(|node| {
            let source = document.source_text(node.span())?;
            let code = match node.kind() {
                NodeKind::Esm(_) => source.to_owned(),
                NodeKind::ExpressionBlock(_) | NodeKind::InlineExpression(_) => {
                    let code = source.strip_prefix('{')?.strip_suffix('}')?;
                    let code = blank_quotes(code, quotes(document, node));
                    // Parentheses that hold only comments are a syntax error.
                    if super::comments::expression(document, node).is_empty() {
                        format!("({code})")
                    } else {
                        format!(" {code} ")
                    }
                }
                _ => return None,
            };
            Some((node.span().start, code))
        })
        .flat_map(|(offset, code)| {
            // The parser accepted this code with the same substitution for a bare
            // `&` in JSX, so extraction has no syntax errors to report.
            extract_comments(&code.replace('&', "|"), Language::JavaScript, 0)
                .comments
                .into_iter()
                .map(|comment| {
                    let block = code[comment.span.clone()].starts_with("/*");
                    let lines = comment.fragments.into_iter().map(|line| line.span);
                    comment_body(&code, offset, lines.collect(), block)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Join a comment's lines. A block comment in nested JSX is indented with the
/// code around it, so drop the indentation that its lines share. Markdown would
/// otherwise read the text as indented code.
fn comment_body(
    code: &str,
    offset: usize,
    lines: Vec<Range<usize>>,
    block: bool,
) -> (String, Mappings) {
    let indent = |line: &Range<usize>| {
        let text = &code[line.clone()];
        text.len() - text.trim_start_matches([' ', '\t']).len()
    };
    let shared = lines
        .iter()
        .skip(1)
        .filter(|line| !code[(*line).clone()].trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or_default();
    let mut body = String::new();
    let mut mappings = Vec::new();
    for (index, mut line) in lines.into_iter().enumerate() {
        if block {
            // The first line follows the opening delimiter.
            let limit = if index == 0 { usize::MAX } else { shared };
            line.start += indent(&line).min(limit);
        }
        if index > 0 {
            body.push('\n');
        }
        let start = body.len();
        body.push_str(&code[line.clone()]);
        mappings.push((start..body.len(), offset + line.start..offset + line.end));
    }
    (body, mappings)
}

/// How many block quotes hold `node`.
fn quotes(document: &Document<'_>, node: &Node<'_>) -> usize {
    std::iter::successors(node.parent(), |&id| document.nodes()[id].parent())
        .filter(|&id| matches!(document.nodes()[id].kind(), NodeKind::BlockQuote))
        .count()
}

/// `code` with up to `depth` quote markers blanked at the start of each line
/// after the first.
fn blank_quotes(code: &str, depth: usize) -> String {
    let mut lines = code.split_inclusive('\n');
    let mut result = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        let mut left = depth;
        let mut prefix = true;
        result.extend(line.chars().map(|ch| {
            prefix &= ch.is_whitespace() || (ch == '>' && left > 0);
            if prefix && ch == '>' {
                left -= 1;
                return ' ';
            }
            ch
        }));
    }
    result
}

/// The syntax tree, or the offset and text of the first error.
fn tokenize(body: &str) -> Result<mdast::Node, (usize, String)> {
    // Trust bracket counts first, which keeps long JavaScript fast. A bracket in
    // JSX text or a comment can mislead them, so then ask only the grammar.
    let guessing = Unfinished {
        guess: true,
        ..Unfinished::default()
    };
    let result = attempt(body, &guessing);
    if guessing.misled.get() || (result.is_err() && guessing.guessed.get()) {
        return attempt(body, &Unfinished::default());
    }
    result
}

fn attempt(body: &str, unfinished: &Unfinished) -> Result<mdast::Node, (usize, String)> {
    // Some malformed input makes the tokenizer panic, such as an unclosed `<>`
    // in a link: https://github.com/wooorm/markdown-rs/issues/225.
    catch_unwind(AssertUnwindSafe(|| to_mdast(body, &options(unfinished))))
        .map_err(|panic| {
            let reason = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("unknown cause");
            let message = format!(
                "the MDX parser crashed, which an unclosed tag or code fence can cause: {reason}"
            );
            (0, message)
        })?
        .map_err(|error| explain(body, &error, unfinished))
}

fn located(source: &str, offset: usize, message: String) -> MdxError {
    let mut offset = offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    MdxError {
        in_front_matter: false,
        message,
        offset,
        position: front_matter::position(source, offset),
    }
}

/// How many bytes of rejected JavaScript to parse in one file. The tokenizer
/// retries with more text at each `}` or blank line, so the total can grow with
/// the square of the file's size. Among 5,600 real files, the largest total was
/// 1 MB.
const RETRY_LIMIT: usize = 8 << 20;

/// What the grammar has rejected so far.
#[derive(Clone, Default)]
struct Unfinished {
    /// The first text rejected since some was last accepted. The tokenizer
    /// reports a failure at the end of the file, far from this cause.
    text: Rc<RefCell<Option<String>>>,
    /// The total size of the rejected text that was parsed.
    parsed: Rc<Cell<usize>>,
    brackets: Rc<RefCell<BracketCounter>>,
    /// Whether to reject text when its bracket count is only a guess.
    guess: bool,
    /// Whether a guess rejected some text.
    guessed: Rc<Cell<bool>>,
    /// Whether a guess was wrong, so an export took in the text after it.
    misled: Rc<Cell<bool>>,
}

impl Unfinished {
    fn check(&self, opening: &str, source: &str, kind: Embedded, reason: &str) -> MdxSignal {
        let mut unfinished = self.text.borrow_mut();
        let brackets = self.brackets.borrow_mut().count(source);
        if self.guess && brackets == Brackets::MaybeOpen {
            self.guessed.set(true);
        } else if brackets != Brackets::Open {
            if is_complete_javascript(source, kind) {
                if kind == Embedded::Module && self.guessed.get() && has_separate_statements(source)
                {
                    self.misled.set(true);
                }
                *unfinished = None;
                return MdxSignal::Ok;
            }
            self.parsed.set(self.parsed.get() + source.len());
        }
        unfinished.get_or_insert_with(|| format!("{opening}{source}"));
        let (rule, origin) = (
            Box::new(JAVASCRIPT.to_owned()),
            Box::new(JAVASCRIPT.to_owned()),
        );
        if self.parsed.get() > RETRY_LIMIT {
            let reason = format!("{reason}, but stopped looking for the end after too many tries");
            return MdxSignal::Error(reason, 0, rule, origin);
        }
        MdxSignal::Eof(reason.to_owned(), rule, origin)
    }
}

fn options(unfinished: &Unfinished) -> ParseOptions {
    let (module, expression) = (unfinished.clone(), unfinished.clone());
    ParseOptions {
        // Footnotes are on for the same reason as in Markdown.
        constructs: Constructs {
            gfm_footnote_definition: true,
            gfm_label_start_footnote: true,
            ..Constructs::mdx()
        },
        mdx_esm_parse: Some(Box::new(move |source| {
            module.check(
                "",
                source,
                Embedded::Module,
                "expected a JavaScript `import` or `export` followed by a blank line",
            )
        })),
        mdx_expression_parse: Some(Box::new(move |source, kind| {
            let kind = match kind {
                MdxExpressionKind::Expression => Embedded::Expression,
                MdxExpressionKind::AttributeValueExpression => Embedded::Value,
                MdxExpressionKind::AttributeExpression => Embedded::Spread,
            };
            expression.check(
                "{",
                source,
                kind,
                "expected a JavaScript expression and its closing brace; write `\\{` for a brace in text",
            )
        })),
        ..ParseOptions::mdx()
    }
}

/// An error's offset and text. JavaScript errors move to the text that the
/// grammar first rejected, when the source has only one such text.
fn explain(body: &str, error: &Message, unfinished: &Unfinished) -> (usize, String) {
    let reported = match error.place.as_deref() {
        Some(Place::Point(point)) => point.offset,
        Some(Place::Position(position)) => position.start.offset,
        None => 0,
    };
    let cause = unfinished.text.borrow();
    let offset = cause
        .as_deref()
        .filter(|_| *error.source == JAVASCRIPT)
        .and_then(|text| {
            let first = text.lines().next().unwrap_or_default();
            let mut places = body
                .match_indices(first)
                .filter(|(offset, _)| spells_lines(&body[*offset..], text));
            places.next().filter(|_| places.next().is_none())
        })
        .map_or(reported, |(offset, _)| offset);
    (offset, error.reason.clone())
}

/// Whether the source starts with this text. The tokenizer drops quote markers
/// and indentation, so both are ignored at the start of later lines.
fn spells_lines(source: &str, text: &str) -> bool {
    let prefix = [' ', '\t', '>'];
    let mut lines = source.lines();
    text.lines().enumerate().all(|(index, expected)| {
        lines.next().is_some_and(|line| {
            if index == 0 {
                line.starts_with(expected)
            } else {
                line.trim_start_matches(prefix)
                    .starts_with(expected.trim_start_matches(prefix))
            }
        })
    })
}

/// Builds the flat preorder tree without recursion, so that nesting depth can't
/// overflow the stack.
struct Tree<'a> {
    source: &'a str,
    nodes: Vec<Node<'a>>,
    definitions: Vec<ReferenceDefinition<'a>>,
    targets: HashMap<String, usize>,
    /// References to resolve once every definition is known.
    references: Vec<(NodeId, String)>,
}

impl<'a> Tree<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            nodes: vec![Node {
                kind: NodeKind::Document,
                span: 0..source.len(),
                parent: None,
                subtree_end: 1,
            }],
            definitions: Vec::new(),
            targets: HashMap::new(),
            references: Vec::new(),
        }
    }

    fn push(&mut self, kind: NodeKind<'a>, span: Range<usize>, parent: NodeId) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            span,
            parent: Some(parent),
            subtree_end: id + 1,
        });
        id
    }

    fn read(&mut self, mut root: mdast::Node) {
        struct Open {
            id: NodeId,
            /// Paragraphs of a tight list are left out, as for Markdown.
            tight: bool,
            /// Whether this stands for its parent, whose subtree stays open.
            elided: bool,
            children: std::vec::IntoIter<mdast::Node>,
        }
        let mut open = vec![Open {
            id: 0,
            tight: false,
            elided: false,
            children: take_children(&mut root),
        }];
        while let Some(current) = open.last_mut() {
            let (parent, tight) = (current.id, current.tight);
            let Some(mut node) = current.children.next() else {
                if !current.elided {
                    self.nodes[parent].subtree_end = self.nodes.len();
                }
                open.pop();
                continue;
            };
            let children = take_children(&mut node);
            if tight && matches!(node, mdast::Node::Paragraph(_)) {
                open.push(Open {
                    id: parent,
                    tight: false,
                    elided: true,
                    children,
                });
                continue;
            }
            let tight = match &node {
                mdast::Node::List(list) => {
                    !list.spread
                        && !children
                            .as_slice()
                            .iter()
                            .any(|item| matches!(item, mdast::Node::ListItem(item) if item.spread))
                }
                mdast::Node::ListItem(_) => tight,
                _ => false,
            };
            if let Some(id) = self.add(node, parent) {
                open.push(Open {
                    id,
                    tight,
                    elided: false,
                    children,
                });
            }
        }
    }

    /// Add a node without its children. `None` means that it can't have any.
    fn add(&mut self, syntax: mdast::Node, parent: NodeId) -> Option<NodeId> {
        let span = syntax
            .position()
            .map_or(0..0, |position| position.start.offset..position.end.offset);
        let kind = match syntax {
            mdast::Node::Paragraph(_) => NodeKind::Paragraph,
            mdast::Node::Heading(heading) => NodeKind::Heading(heading.depth),
            mdast::Node::Blockquote(_) => NodeKind::BlockQuote,
            mdast::Node::List(list) => {
                NodeKind::List(list.ordered.then(|| u64::from(list.start.unwrap_or(1))))
            }
            mdast::Node::ListItem(_) => NodeKind::Item,
            mdast::Node::FootnoteDefinition(note) => {
                NodeKind::FootnoteDefinition(note.label.unwrap_or(note.identifier).into())
            }
            mdast::Node::Emphasis(_) => NodeKind::Emphasis,
            mdast::Node::Strong(_) => NodeKind::Strong,
            mdast::Node::Link(link) => NodeKind::Link(inline_link(link.url, link.title)),
            mdast::Node::LinkReference(link) => {
                self.references.push((self.nodes.len(), link.identifier));
                NodeKind::Link(reference(link.reference_kind, link.label))
            }
            mdast::Node::MdxJsxFlowElement(element) => {
                NodeKind::JsxBlock(jsx(element.name, &element.attributes))
            }
            mdast::Node::MdxJsxTextElement(element) => {
                NodeKind::InlineJsx(jsx(element.name, &element.attributes))
            }
            leaf => {
                self.add_leaf(leaf, span, parent);
                return None;
            }
        };
        Some(self.push(kind, span, parent))
    }

    fn add_leaf(&mut self, syntax: mdast::Node, span: Range<usize>, parent: NodeId) {
        let kind = match syntax {
            mdast::Node::Text(text) => return self.add_text(&text.value, span, parent),
            mdast::Node::Image(image) => {
                let kind = NodeKind::Image(inline_link(image.url, image.title));
                return self.add_image(kind, &image.alt, span, parent);
            }
            mdast::Node::ImageReference(image) => {
                self.references.push((self.nodes.len(), image.identifier));
                let kind = NodeKind::Image(reference(image.reference_kind, image.label));
                return self.add_image(kind, &image.alt, span, parent);
            }
            mdast::Node::Definition(definition) => {
                self.targets
                    .entry(definition.identifier.clone())
                    .or_insert_with(|| {
                        self.definitions.push(ReferenceDefinition {
                            label: definition.label.unwrap_or(definition.identifier),
                            destination: definition.url.into(),
                            title: definition.title.map(Cow::Owned),
                            span,
                        });
                        self.definitions.len() - 1
                    });
                return;
            }
            mdast::Node::Code(code) => {
                let info = [code.lang, code.meta]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                let block = NodeKind::CodeBlock(Some(info.join(" ").into()));
                let id = self.push(block, span.clone(), parent);
                self.add_code(&code.value, span, id);
                self.nodes[id].subtree_end = self.nodes.len();
                return;
            }
            mdast::Node::InlineCode(code) => NodeKind::Code(code.value.into()),
            mdast::Node::Break(_) => NodeKind::HardBreak,
            mdast::Node::ThematicBreak(_) => NodeKind::ThematicBreak,
            mdast::Node::FootnoteReference(note) => {
                NodeKind::FootnoteReference(note.label.unwrap_or(note.identifier).into())
            }
            mdast::Node::MdxjsEsm(module) => NodeKind::Esm(module.value.into()),
            mdast::Node::MdxFlowExpression(value) => NodeKind::ExpressionBlock(value.value.into()),
            mdast::Node::MdxTextExpression(value) => NodeKind::InlineExpression(value.value.into()),
            _ => unreachable!("node from a disabled construct"),
        };
        self.push(kind, span, parent);
    }

    /// Add each line of a fenced block's content, without the fences or the
    /// indentation and quote markers before it.
    fn add_code(&mut self, value: &str, block: Range<usize>, parent: NodeId) {
        if value.is_empty() {
            return;
        }
        let ranges = |text: &str| {
            let mut starts = line_starts(text);
            starts.push(text.len());
            starts
                .windows(2)
                .map(|pair| pair[0]..pair[1])
                .collect::<Vec<_>>()
        };
        let source = self.source;
        // The opening fence is the block's first line.
        let lines = ranges(&source[block.clone()]).into_iter().skip(1);
        for (text, line) in ranges(value).into_iter().zip(lines) {
            let text = &value[text];
            let line = block.start + line.start..block.start + line.end;
            let written = source[line.clone()].trim_end_matches(['\r', '\n']);
            let content = text.trim_end_matches(['\r', '\n']);
            // A tab that is partly indentation becomes spaces in the value.
            let length = [content, content.trim_start_matches([' ', '\t'])]
                .into_iter()
                .find(|content| written.ends_with(content))
                .map_or(written.trim_start().len(), str::len);
            let end = line.start + written.len();
            let ending = text.len() - content.len();
            self.push(
                NodeKind::Text(text.to_owned().into()),
                end - length..end + ending,
                parent,
            );
        }
    }

    /// Split decoded text into the parts that spell it. Text that can't be
    /// matched keeps its whole range, so its evidence is wider but never wrong.
    fn add_text(&mut self, value: &str, span: Range<usize>, parent: NodeId) {
        // `markdown` starts text after a leading escape's backslash, which makes
        // an escaped backslash look like the start of another escape:
        // https://github.com/wooorm/markdown-rs/issues/278.
        let escaped = span.start - usize::from(self.source[..span.start].ends_with('\\'));
        let found = [span.start, escaped]
            .into_iter()
            .find_map(|start| Some((start, spell(&self.source[start..span.end], value)?)));
        let Some((start, parts)) = found else {
            self.push(NodeKind::Text(value.to_owned().into()), span, parent);
            return;
        };
        for (text, part) in parts {
            let kind = text.map_or(NodeKind::SoftBreak, NodeKind::Text);
            self.push(kind, start + part.start..start + part.end, parent);
        }
    }

    /// `markdown` flattens an image description. Read its spelling again as
    /// CommonMark to find each part, and keep the whole range if they differ.
    fn add_image(&mut self, kind: NodeKind<'a>, alt: &str, span: Range<usize>, parent: NodeId) {
        let id = self.push(kind, span.clone(), parent);
        let parts: Vec<_> = parser::image_text(&self.source[span.clone()]);
        let whole: String = parts.iter().map(|(text, _)| text.as_ref()).collect();
        if whole == alt {
            for (text, part) in parts {
                let part = span.start + part.start..span.start + part.end;
                self.push(NodeKind::Text(text), part, id);
            }
        } else if !alt.is_empty() {
            self.push(NodeKind::Text(alt.to_owned().into()), span, id);
        }
        self.nodes[id].subtree_end = self.nodes.len();
    }

    fn finish(mut self, front_matter: Option<super::FrontMatter>) -> Document<'a> {
        let mut definition_spans = std::collections::HashMap::new();
        for (id, identifier) in self.references {
            let target = self.targets.get(&identifier);
            if let (Some(index), NodeKind::Link(link) | NodeKind::Image(link)) =
                (target, &mut self.nodes[id].kind)
            {
                let definition = &self.definitions[*index];
                definition_spans.insert(id, definition.span.clone());
                link.destination.clone_from(&definition.destination);
                link.title = definition.title.clone().unwrap_or_default();
            }
        }
        Document {
            source: self.source,
            syntax: Syntax::Mdx,
            front_matter,
            prose_fields: std::collections::BTreeSet::new(),
            decoded: None,
            nodes: self.nodes,
            definitions: self.definitions,
            definition_spans,
            line_index: SourceIndex::default(),
        }
    }
}

fn take_children(node: &mut mdast::Node) -> std::vec::IntoIter<mdast::Node> {
    node.children_mut()
        .map(std::mem::take)
        .unwrap_or_default()
        .into_iter()
}

fn inline_link<'a>(url: String, title: Option<String>) -> Link<'a> {
    Link {
        kind: LinkKind::Inline,
        destination: url.into(),
        title: title.unwrap_or_default().into(),
        label: Cow::Borrowed(""),
    }
}

fn reference<'a>(kind: ReferenceKind, label: Option<String>) -> Link<'a> {
    Link {
        kind: match kind {
            ReferenceKind::Shortcut => LinkKind::Shortcut,
            ReferenceKind::Collapsed => LinkKind::Collapsed,
            ReferenceKind::Full => LinkKind::Reference,
        },
        destination: Cow::Borrowed(""),
        title: Cow::Borrowed(""),
        label: label.unwrap_or_default().into(),
    }
}

fn jsx<'a>(name: Option<String>, attributes: &[AttributeContent]) -> Jsx<'a> {
    let property = |wanted: &str| {
        attributes.iter().find_map(|attribute| match attribute {
            AttributeContent::Property(property) if property.name == wanted => Some(property),
            _ => None,
        })
    };
    Jsx {
        // An expression can make the element visible, as in `hidden={false}`.
        hidden: property("hidden")
            .is_some_and(|hidden| !matches!(hidden.value, Some(AttributeValue::Expression(_)))),
        href: property("href").map(|href| match &href.value {
            Some(AttributeValue::Expression(code)) => Href::Expression(code.value.clone().into()),
            Some(AttributeValue::Literal(text)) => Href::Text(text.clone().into()),
            None => Href::Text(Cow::Borrowed("")),
        }),
        holds_text: attributes.iter().any(|attribute| match attribute {
            AttributeContent::Expression(spread) => holds_text(&spread.value, Embedded::Spread),
            AttributeContent::Property(property) => matches!(
                &property.value,
                Some(AttributeValue::Expression(value)) if holds_text(&value.value, Embedded::Value)
            ),
        }),
        scripts: attributes
            .iter()
            .filter_map(|attribute| match attribute {
                AttributeContent::Expression(spread) => Some((&spread.value, Embedded::Spread)),
                AttributeContent::Property(property) => match &property.value {
                    Some(AttributeValue::Expression(code)) if property.name != "href" => {
                        Some((&code.value, Embedded::Value))
                    }
                    _ => None,
                },
            })
            .filter(|(script, kind)| holds_jsx(script, *kind))
            .map(|(script, _)| script.clone().into())
            .collect(),
        name: name.unwrap_or_default().into(),
    }
}

/// Decoded text, or `None` for a line ending, with its range in the source.
type Part<'a> = (Option<Cow<'a, str>>, Range<usize>);

/// Find how `source` spells the decoded `value`: escapes, character references,
/// and line endings with the indentation and quote markers of the next line.
/// Returns `None` when the parts don't spell the value.
fn spell<'a>(source: &'a str, value: &str) -> Option<Vec<Part<'a>>> {
    let mut parts: Vec<Part<'a>> = Vec::new();
    let bytes = source.as_bytes();
    let (mut run, mut at) = (0, 0);
    let literal = |parts: &mut Vec<Part<'a>>, range: Range<usize>| {
        if !range.is_empty() {
            parts.push((Some(source[range.clone()].into()), range));
        }
    };
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => {
                literal(&mut parts, run..at);
                run = at + 1;
                at += 2;
            }
            b'&' => match character_reference(&source[at..]) {
                Some((text, length)) => {
                    literal(&mut parts, run..at);
                    parts.push((Some(text.into()), at..at + length));
                    at += length;
                    run = at;
                }
                None => at += 1,
            },
            b'\r' | b'\n' => {
                let end = run + source[run..at].trim_end_matches([' ', '\t']).len();
                literal(&mut parts, run..end);
                let next = at
                    + if source[at..].starts_with("\r\n") {
                        2
                    } else {
                        1
                    };
                parts.push((None, at..next));
                at = next;
                while matches!(bytes.get(at), Some(b' ' | b'\t' | b'>')) {
                    at += 1;
                }
                run = at;
            }
            _ => at += 1,
        }
    }
    literal(&mut parts, run..at);
    let mut rest = value;
    for (text, _) in &parts {
        rest = match text {
            Some(text) => rest.strip_prefix(text.as_ref())?,
            // `markdown` leaves out some line endings within JSX.
            None => rest
                .strip_prefix("\r\n")
                .or_else(|| rest.strip_prefix(['\r', '\n']))
                .unwrap_or(rest),
        };
    }
    rest.is_empty().then_some(parts)
}

/// Decode a character reference at the start of `source`, with its length.
fn character_reference(source: &str) -> Option<(String, usize)> {
    // The longest name has 31 characters.
    let end = source.bytes().take(34).position(|byte| byte == b';')?;
    let body = &source[1..end];
    let digits = |text: &str, limit: usize, valid: fn(&u8) -> bool| {
        !text.is_empty() && text.len() <= limit && text.as_bytes().iter().all(valid)
    };
    let text = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        digits(hex, 6, u8::is_ascii_hexdigit).then(|| markdown::decode_numeric(hex, 16))
    } else if let Some(decimal) = body.strip_prefix('#') {
        digits(decimal, 7, u8::is_ascii_digit).then(|| markdown::decode_numeric(decimal, 10))
    } else {
        markdown::decode_named(body, true)
    };
    Some((text?, end + 1))
}
