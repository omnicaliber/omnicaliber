use std::fmt;
use std::ops::Range;

use saphyr::{LoadableYamlNode, MarkedYaml, Scalar, YamlData};

use crate::artifacts::text::{Position, SourceIndex};

/// YAML metadata preceding a Markdown body.
#[derive(Debug)]
pub struct FrontMatter {
    /// Entire block, including delimiters and the closing line ending.
    pub span: Range<usize>,
    /// Root mapping, or null for an empty block.
    pub root: FrontMatterNode,
}

impl FrontMatter {
    /// Find a top-level field by its case-sensitive name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&FrontMatterNode> {
        self.root.get(name)
    }
}

/// A YAML value with a location in the original Markdown snapshot.
#[derive(Debug)]
pub struct FrontMatterNode {
    /// Source envelope. Markdown collections use an empty span at their start.
    /// This is not a character-by-character map of decoded strings.
    pub span: Range<usize>,
    /// Decoded YAML value.
    pub value: FrontMatterValue,
}

impl FrontMatterNode {
    /// Whether the original source spells this value as a plain scalar.
    #[must_use]
    pub fn is_plain_scalar(&self, source: &str) -> bool {
        if matches!(
            self.value,
            FrontMatterValue::Mapping(_) | FrontMatterValue::Sequence(_)
        ) {
            return false;
        }
        let Some(written) = source.get(self.span.clone()) else {
            return false;
        };
        let text = without_properties(written);
        !text.is_empty() && !text.starts_with(['*', '"', '\'', '|', '>'])
    }

    /// Return a decoded string without coercing numbers, booleans, or null.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            FrontMatterValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Find a mapping entry by its case-sensitive string key.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Self> {
        match &self.value {
            FrontMatterValue::Mapping(entries) => entries
                .iter()
                .find(|(key, _)| key.as_str() == Some(name))
                .map(|(_, value)| value),
            _ => None,
        }
    }
}

/// YAML values supported in front matter. Mapping order follows the source.
#[derive(Debug)]
pub enum FrontMatterValue {
    /// Decoded text, including quoted and block strings.
    String(String),
    /// A signed YAML integer.
    Integer(i64),
    /// A YAML floating-point number, including infinity and NaN.
    Float(f64),
    /// A YAML boolean.
    Boolean(bool),
    /// An empty or explicit null value.
    Null,
    /// Ordered list items, each with its own location.
    Sequence(Vec<FrontMatterNode>),
    /// Ordered key/value pairs, both with locations.
    Mapping(Vec<(FrontMatterNode, FrontMatterNode)>),
}

/// Invalid front matter, located in the original document.
#[derive(Debug)]
pub struct FrontMatterError {
    /// Human-readable failure reason.
    pub message: String,
    /// Original source location; parser errors use an empty range.
    pub span: Range<usize>,
    /// Line and byte column where the span starts.
    pub position: Position,
}

impl fmt::Display for FrontMatterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Position { line, column } = self.position;
        write!(
            formatter,
            "invalid front matter at line {line}, column {column}: {}",
            self.message
        )
    }
}

impl std::error::Error for FrontMatterError {}

/// Invalid YAML, at a byte offset that its caller turns into a line and column.
pub(crate) struct YamlError {
    message: String,
    offset: usize,
}

impl YamlError {
    fn position(&self, source: &str) -> Position {
        position(source, self.offset)
    }

    /// The message for a standalone YAML file.
    pub(crate) fn in_file(&self, source: &str) -> String {
        let Position { line, column } = self.position(source);
        format!(
            "invalid YAML at line {line}, column {column}: {}",
            self.message
        )
    }
}

/// The line and byte column of `offset`, or of the file's start if it has none.
pub(super) fn position(source: &str, offset: usize) -> Position {
    SourceIndex::default()
        .position(source, offset)
        .unwrap_or(Position { line: 1, column: 1 })
}

fn error(message: impl Into<String>, offset: usize) -> YamlError {
    YamlError {
        message: message.into(),
        offset,
    }
}

/// Parse a standalone YAML file, which may hold at most one document.
pub(crate) fn load_file(source: &str) -> Result<Option<FrontMatterNode>, YamlError> {
    load_single(source, false)
}

pub(crate) fn load_structured_file(source: &str) -> Result<Option<FrontMatterNode>, YamlError> {
    load_single(source, true)
}

fn load_single(
    source: &str,
    include_collections: bool,
) -> Result<Option<FrontMatterNode>, YamlError> {
    let (documents, offsets) = load(source, 0)?;
    if let Some(second) = documents.get(1) {
        let start = offsets[second.span.start.index().min(offsets.len() - 1)];
        return Err(error("expected a single YAML document", start));
    }
    documents
        .first()
        .map(|root| convert(root, &offsets, 0, Some(source), include_collections))
        .transpose()
}

/// Parse `yaml`, which starts at byte `start` of its file. Also returns the byte
/// offset of each character, because Saphyr counts characters.
fn load(yaml: &str, start: usize) -> Result<(Vec<MarkedYaml<'_>>, Vec<usize>), YamlError> {
    let offsets: Vec<_> = yaml
        .char_indices()
        .map(|(offset, _)| start + offset)
        .chain(std::iter::once(start + yaml.len()))
        .collect();
    let documents = MarkedYaml::load_from_str(yaml).map_err(|failure| {
        error(
            failure.info(),
            offsets[failure.marker().index().min(offsets.len() - 1)],
        )
    })?;
    Ok((documents, offsets))
}

// Split all Markdown line endings without normalizing the original source.
fn line(source: &str, start: usize) -> (&str, usize) {
    let rest = &source[start..];
    let end = start + rest.find(['\r', '\n']).unwrap_or(rest.len());
    let newline = if source[end..].starts_with("\r\n") {
        2
    } else {
        usize::from(end < source.len())
    };
    (&source[start..end], end + newline)
}

/// Where the body starts, after any byte order mark and front matter. An opening `---` with no
/// closing line is a thematic break, as it is to a renderer.
///
/// # Errors
/// Returns an error for a closed block that isn't valid metadata.
pub(crate) fn body_start(source: &str) -> Result<usize, FrontMatterError> {
    let unmarked = usize::from(source.starts_with('\u{feff}')) * '\u{feff}'.len_utf8();
    let (_, mut cursor) = line(source, unmarked);
    while cursor < source.len() {
        let (closing, next) = line(source, cursor);
        if matches!(closing.trim_end_matches([' ', '\t']), "---" | "...") {
            return Ok(parse(source)?.map_or(unmarked, |front_matter| front_matter.span.end));
        }
        cursor = next;
    }
    Ok(unmarked)
}

/// Parse only the opening YAML block, if present.
///
/// # Errors
/// Returns the location of malformed or unterminated front matter.
pub fn parse(source: &str) -> Result<Option<FrontMatter>, FrontMatterError> {
    read(source).map_err(|error| FrontMatterError {
        position: error.position(source),
        span: error.offset..error.offset,
        message: error.message,
    })
}

fn read(source: &str) -> Result<Option<FrontMatter>, YamlError> {
    let start = usize::from(source.starts_with('\u{feff}')) * '\u{feff}'.len_utf8();
    let (opening, yaml_start) = line(source, start);
    if opening.trim_end_matches([' ', '\t']) != "---" {
        return Ok(None);
    }
    let mut cursor = yaml_start;
    while cursor < source.len() {
        let (closing, next) = line(source, cursor);
        if matches!(closing.trim_end_matches([' ', '\t']), "---" | "...") {
            let (documents, offsets) = load(&source[yaml_start..cursor], yaml_start)?;
            let mut root = match documents.first() {
                Some(node) => convert(node, &offsets, 0, None, false)?,
                None => FrontMatterNode {
                    span: yaml_start..yaml_start,
                    value: FrontMatterValue::Null,
                },
            };
            if documents.len() > 1
                || !matches!(
                    root.value,
                    FrontMatterValue::Mapping(_) | FrontMatterValue::Null
                )
            {
                return Err(error(
                    "front matter must be a single YAML mapping",
                    yaml_start,
                ));
            }
            trim(&mut root, source);
            return Ok(Some(FrontMatter {
                span: 0..next,
                root,
            }));
        }
        cursor = next;
    }
    Err(error("unterminated YAML front matter", start))
}

/// End each scalar's span where its text ends. Saphyr runs a quoted scalar, and a
/// null that isn't written, on to the next token, over spaces and comments.
pub(crate) fn trim(node: &mut FrontMatterNode, source: &str) {
    match &mut node.value {
        FrontMatterValue::Sequence(items) => {
            for item in items {
                trim(item, source);
            }
        }
        FrontMatterValue::Mapping(entries) => {
            for (key, value) in entries {
                trim(key, source);
                trim(value, source);
            }
        }
        FrontMatterValue::String(_) => {
            let text = without_properties(&source[node.span.clone()]);
            if let Some(length) = quoted_length(text) {
                node.span.end = node.span.end - text.len() + length;
            }
        }
        FrontMatterValue::Null => {
            let text = without_properties(&source[node.span.clone()]);
            if !text.starts_with(['~', 'n', 'N', '*']) {
                node.span.end = node.span.start;
            }
        }
        _ => {}
    }
}

/// A scalar's text after any anchor and tag.
pub(super) fn without_properties(mut text: &str) -> &str {
    while text.starts_with(['&', '!']) {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        text = text[end..].trim_start();
    }
    text
}

/// The length of a leading quoted scalar, with both quotes.
fn quoted_length(text: &str) -> Option<usize> {
    let quote = text.chars().next().filter(|quote| "'\"".contains(*quote))?;
    let mut characters = text.char_indices().skip(1).peekable();
    while let Some((index, character)) = characters.next() {
        if character == quote {
            // Two single quotes are one escaped quote.
            if quote == '\'' && characters.next_if(|(_, next)| *next == quote).is_some() {
                continue;
            }
            return Some(index + 1);
        }
        if quote == '"' && character == '\\' {
            characters.next();
        }
    }
    None
}

fn convert(
    node: &MarkedYaml<'_>,
    offsets: &[usize],
    depth: usize,
    alias_source: Option<&str>,
    include_collections: bool,
) -> Result<FrontMatterNode, YamlError> {
    let start = offsets[node.span.start.index().min(offsets.len() - 1)];
    let end = offsets[node.span.end.index().min(offsets.len() - 1)];
    if depth > 128 {
        return Err(error("nesting exceeds 128 levels", start));
    }
    let mut span = start..end.max(start);
    let value = match &node.data {
        YamlData::Value(scalar) => match scalar {
            Scalar::String(value) => FrontMatterValue::String(value.clone().into_owned()),
            Scalar::Integer(value) => FrontMatterValue::Integer(*value),
            Scalar::FloatingPoint(value) => FrontMatterValue::Float(value.0),
            Scalar::Boolean(value) => FrontMatterValue::Boolean(*value),
            Scalar::Null => FrontMatterValue::Null,
        },
        YamlData::Sequence(items) => {
            span = start..start;
            FrontMatterValue::Sequence(
                items
                    .iter()
                    .map(|item| {
                        convert(item, offsets, depth + 1, alias_source, include_collections)
                    })
                    .collect::<Result<_, _>>()?,
            )
        }
        YamlData::Mapping(entries) => {
            span = start..start;
            FrontMatterValue::Mapping(
                entries
                    .iter()
                    .map(|(key, value)| {
                        if key.data.as_str().is_none() {
                            let key = offsets[key.span.start.index().min(offsets.len() - 1)];
                            return Err(error("mapping keys must be strings", key));
                        }
                        Ok((
                            convert(key, offsets, depth + 1, alias_source, include_collections)?,
                            convert(value, offsets, depth + 1, alias_source, include_collections)?,
                        ))
                    })
                    .collect::<Result<_, _>>()?,
            )
        }
        _ => return Err(error("unsupported YAML value", start)),
    };
    let mut result = FrontMatterNode { span, value };
    // Saphyr relocates an alias root but retains the anchor's descendant spans.
    // Standalone YAML must attribute the whole expanded subtree to this alias.
    // Front-matter callers omit alias_source to preserve their existing mapping.
    if alias_source.is_some_and(|source| source.as_bytes().get(start) == Some(&b'*')) {
        relocate(&mut result, &(start..end.max(start)));
    } else if include_collections && let Some(source) = alias_source {
        // Saphyr marks the closing delimiter of a flow collection. A block
        // can end at the next record, so stop at its last child instead.
        let (last, close) = match &result.value {
            FrontMatterValue::Sequence(items) => (items.last(), b']'),
            FrontMatterValue::Mapping(entries) => (entries.last().map(|(_, value)| value), b'}'),
            _ => {
                trim(&mut result, source);
                return Ok(result);
            }
        };
        result.span.end = match source.as_bytes().get(end) {
            Some(byte) if *byte == close => end + 1,
            _ => last.map_or(start, |child| child.span.end.max(start)),
        };
    }
    Ok(result)
}

fn relocate(node: &mut FrontMatterNode, span: &Range<usize>) {
    node.span = span.clone();
    match &mut node.value {
        FrontMatterValue::Sequence(items) => {
            for item in items {
                relocate(item, span);
            }
        }
        FrontMatterValue::Mapping(entries) => {
            for (key, value) in entries {
                relocate(key, span);
                relocate(value, span);
            }
        }
        _ => {}
    }
}
