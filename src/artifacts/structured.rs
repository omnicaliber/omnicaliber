//! Decoded structured data with JSON Pointer locations in an immutable source.
mod csv;
mod input;
pub mod projection;
mod scalar;
mod selection;
mod strings;
pub use input::{Input, Record};
pub use scalar::{
    Cell, Date, Decimal, FieldSelector, ScalarError, ScalarValue, compare_dates, compare_decimal,
};
pub use selection::{CompiledSelection, RecordLocation, Selection};

use std::{collections::BTreeMap, ops::Range};

use crate::{FrontMatterValue, ProseError};
use saphyr::{LoadableYamlNode, MarkedYaml};
use serde_json::Value;

use crate::{
    FrontMatterNode,
    artifacts::text::{Position, SourceIndex, TextSource},
};

/// Source-backed data consumed by JSON Schema validation.
/// Additional formats can implement this without changing the validator.
pub trait StructuredData: TextSource {
    /// Decoded JSON-compatible instance.
    fn value(&self) -> &Value;
    /// Source envelope for a JSON Pointer, falling back to its nearest parent.
    fn location(&self, pointer: &str) -> Range<usize>;
}

#[derive(Debug)]
enum Locations {
    Json(BTreeMap<String, Range<usize>>),
    Yaml(FrontMatterNode),
    Csv {
        span: Range<usize>,
        columns: Vec<String>,
    },
}

/// A standalone JSON or YAML snapshot, including its original coordinates.
#[derive(Debug)]
pub struct Document<'a> {
    source: &'a str,
    value: Value,
    locations: Locations,
    lines: SourceIndex,
}

impl<'a> Document<'a> {
    /// Parse strict JSON, preserving source envelopes for every value.
    ///
    /// # Errors
    /// Rejects malformed JSON and values beyond the parser's nesting limit.
    pub fn parse_json(source: &'a str) -> Result<Self, String> {
        let value = serde_json::from_str(source).map_err(|error| error.to_string())?;
        let mut locations = BTreeMap::new();
        json_locations(source, &mut 0, String::new(), &mut locations)?;
        Ok(Self {
            source,
            value,
            locations: Locations::Json(locations),
            lines: SourceIndex::default(),
        })
    }

    /// Parse a single YAML document with JSON-compatible values and string keys.
    /// Empty YAML is null. Aliases retain the alias occurrence's location.
    ///
    /// # Errors
    /// Rejects malformed or multiple documents, non-string keys, non-finite
    /// numbers, and nesting deeper than 128 levels.
    pub fn parse_yaml(source: &'a str) -> Result<Self, String> {
        let documents = MarkedYaml::load_from_str(source).map_err(|error| error.to_string())?;
        if documents.len() > 1 {
            return Err("expected a single YAML document".into());
        }
        let offsets: Vec<_> = source
            .char_indices()
            .map(|(offset, _)| offset)
            .chain(std::iter::once(source.len()))
            .collect();
        let root = match documents.first() {
            Some(node) => {
                crate::artifacts::markdown::front_matter::convert(node, &offsets, 0, Some(source))
                    .map_err(|error| error.to_string().replace("front matter", "YAML"))?
            }
            None => FrontMatterNode {
                span: 0..0,
                value: crate::FrontMatterValue::Null,
            },
        };
        let value = yaml_to_json(&root).map_err(|error| {
            error
                .to_string()
                .replace("omnicaliber/front-matter-schema", "omnicaliber/json-schema")
        })?;
        Ok(Self {
            source,
            value,
            locations: Locations::Yaml(root),
            lines: SourceIndex::default(),
        })
    }
}
impl TextSource for Document<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.lines.evidence(self.source(), span)
    }

    fn source(&self) -> &str {
        self.source
    }
    fn position(&self, offset: usize) -> Option<Position> {
        self.lines.position(self.source, offset)
    }
}
impl StructuredData for Document<'_> {
    fn value(&self) -> &Value {
        &self.value
    }
    fn location(&self, pointer: &str) -> Range<usize> {
        match &self.locations {
            Locations::Csv { span, .. } => span.clone(),
            Locations::Yaml(root) => yaml_location(root, pointer),
            Locations::Json(locations) => {
                let mut path = pointer;
                loop {
                    if let Some(span) = locations.get(path) {
                        return span.clone();
                    }
                    match path.rsplit_once('/') {
                        Some((parent, _)) => path = parent,
                        None => return 0..0,
                    }
                }
            }
        }
    }
}

fn whitespace(source: &str, cursor: &mut usize) {
    while source
        .as_bytes()
        .get(*cursor)
        .is_some_and(u8::is_ascii_whitespace)
    {
        *cursor += 1;
    }
}

// Syntax and depth were checked by serde_json before walking the source. Decode
// scalars with the same parser so escapes and numeric semantics cannot diverge.
fn scalar(source: &str, cursor: &mut usize) -> Result<Value, String> {
    let mut stream = serde_json::Deserializer::from_str(&source[*cursor..]).into_iter::<Value>();
    let value = stream
        .next()
        .ok_or("expected JSON value")?
        .map_err(|error| error.to_string())?;
    *cursor += stream.byte_offset();
    Ok(value)
}

fn json_locations(
    source: &str,
    cursor: &mut usize,
    pointer: String,
    locations: &mut BTreeMap<String, Range<usize>>,
) -> Result<(), String> {
    whitespace(source, cursor);
    // JSON objects use the last occurrence of a duplicate key. Discard the old
    // subtree's evidence too, including children absent from the replacement.
    if locations.contains_key(&pointer) {
        let prefix = format!("{pointer}/");
        locations.retain(|path, _| path != &pointer && !path.starts_with(&prefix));
    }
    let start = *cursor;
    let opening = source.as_bytes()[*cursor];
    if matches!(opening, b'{' | b'[') {
        *cursor += 1;
        whitespace(source, cursor);
        let closing = if opening == b'{' { b'}' } else { b']' };
        let mut index = 0;
        while source.as_bytes()[*cursor] != closing {
            let token = if opening == b'{' {
                let key = scalar(source, cursor)?;
                whitespace(source, cursor);
                *cursor += 1; // colon
                key.as_str()
                    .ok_or("expected object key")?
                    .replace('~', "~0")
                    .replace('/', "~1")
            } else {
                index.to_string()
            };
            json_locations(source, cursor, format!("{pointer}/{token}"), locations)?;
            index += 1;
            whitespace(source, cursor);
            if source.as_bytes()[*cursor] == b',' {
                *cursor += 1;
                whitespace(source, cursor);
            }
        }
        *cursor += 1;
    } else {
        scalar(source, cursor)?;
    }
    locations.insert(pointer, start..*cursor);
    Ok(())
}

/// Convert parsed YAML into JSON-compatible values.
///
/// # Errors
/// Rejects non-finite numbers and non-string mapping keys.
pub fn yaml_to_json(node: &FrontMatterNode) -> Result<Value, ProseError> {
    Ok(match &node.value {
        FrontMatterValue::String(value) => Value::String(value.clone()),
        FrontMatterValue::Integer(value) => Value::from(*value),
        FrontMatterValue::Float(value) => {
            Value::Number(serde_json::Number::from_f64(*value).ok_or(ProseError(
                "YAML infinity or NaN cannot be represented as JSON".into(),
            ))?)
        }
        FrontMatterValue::Boolean(value) => Value::Bool(*value),
        FrontMatterValue::Null => Value::Null,
        FrontMatterValue::Sequence(items) => {
            Value::Array(items.iter().map(yaml_to_json).collect::<Result<_, _>>()?)
        }
        FrontMatterValue::Mapping(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, value)| {
                    let key = key.as_str().ok_or(ProseError(
                        "JSON objects require string mapping keys".into(),
                    ))?;
                    Ok((key.to_owned(), yaml_to_json(value)?))
                })
                .collect::<Result<_, _>>()?,
        ),
    })
}

/// Locate a JSON Pointer in the original YAML source.
#[must_use]
pub fn yaml_location(root: &FrontMatterNode, pointer: &str) -> Range<usize> {
    let mut node = root;
    for token in pointer
        .strip_prefix('/')
        .into_iter()
        .flat_map(|path| path.split('/'))
    {
        let key = token.replace("~1", "/").replace("~0", "~");
        let next = match &node.value {
            FrontMatterValue::Mapping(_) => node.get(&key),
            FrontMatterValue::Sequence(items) => {
                key.parse::<usize>().ok().and_then(|index| items.get(index))
            }
            _ => None,
        };
        let Some(next) = next else { break };
        node = next;
    }
    node.span.clone()
}
