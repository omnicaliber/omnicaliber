use std::fmt;
use std::ops::Range;

use saphyr::{LoadableYamlNode, MarkedYaml, Scalar, YamlData};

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
    /// Scalar source envelope; collections have an empty span at their start.
    /// This is not a character-by-character map of decoded strings.
    pub span: Range<usize>,
    /// Decoded YAML value.
    pub value: FrontMatterValue,
}

impl FrontMatterNode {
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

/// Invalid front matter, with a byte location in the original document.
#[derive(Debug)]
pub struct FrontMatterError {
    /// Human-readable failure reason.
    pub message: String,
    /// Original source location; parser errors use an empty range.
    pub span: Range<usize>,
}

impl fmt::Display for FrontMatterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} at byte {}", self.message, self.span.start)
    }
}

impl std::error::Error for FrontMatterError {}

fn error(message: impl Into<String>, offset: usize) -> FrontMatterError {
    FrontMatterError {
        message: message.into(),
        span: offset..offset,
    }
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

pub(crate) fn parse(source: &str) -> Result<Option<FrontMatter>, FrontMatterError> {
    let start = usize::from(source.starts_with('\u{feff}')) * '\u{feff}'.len_utf8();
    let (opening, yaml_start) = line(source, start);
    if opening.trim_end_matches([' ', '\t']) != "---" {
        return Ok(None);
    }
    let mut cursor = yaml_start;
    while cursor < source.len() {
        let (closing, next) = line(source, cursor);
        if matches!(closing.trim_end_matches([' ', '\t']), "---" | "...") {
            let yaml = &source[yaml_start..cursor];
            // Saphyr indexes characters; the rest of our API indexes UTF-8 bytes.
            let offsets: Vec<_> = yaml
                .char_indices()
                .map(|(offset, _)| yaml_start + offset)
                .chain(std::iter::once(cursor))
                .collect();
            let documents = MarkedYaml::load_from_str(yaml).map_err(|failure| {
                error(
                    failure.info(),
                    offsets[failure.marker().index().min(offsets.len() - 1)],
                )
            })?;
            let mut root = match documents.first() {
                Some(node) => convert(node, &offsets, 0, None)?,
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
fn trim(node: &mut FrontMatterNode, source: &str) {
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
fn without_properties(mut text: &str) -> &str {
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

pub(crate) fn convert(
    node: &MarkedYaml<'_>,
    offsets: &[usize],
    depth: usize,
    alias_source: Option<&str>,
) -> Result<FrontMatterNode, FrontMatterError> {
    let start = offsets[node.span.start.index().min(offsets.len() - 1)];
    let end = offsets[node.span.end.index().min(offsets.len() - 1)];
    if depth > 128 {
        return Err(error("front matter nesting exceeds 128 levels", start));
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
                    .map(|item| convert(item, offsets, depth + 1, alias_source))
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
                            return Err(error("front matter mapping keys must be strings", start));
                        }
                        Ok((
                            convert(key, offsets, depth + 1, alias_source)?,
                            convert(value, offsets, depth + 1, alias_source)?,
                        ))
                    })
                    .collect::<Result<_, _>>()?,
            )
        }
        _ => return Err(error("unsupported YAML value in front matter", start)),
    };
    let mut result = FrontMatterNode { span, value };
    // Saphyr relocates an alias root but retains the anchor's descendant spans.
    // Standalone YAML must attribute the whole expanded subtree to this alias.
    // Front-matter callers omit alias_source to preserve their existing mapping.
    if alias_source.is_some_and(|source| source.as_bytes().get(start) == Some(&b'*')) {
        relocate(&mut result, &(start..end.max(start)));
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
