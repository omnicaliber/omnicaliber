//! Decoded structured data with JSON Pointer locations in an immutable source.
mod csv;
mod input;
pub mod projection;
mod scalar;
mod selection;
mod strings;
pub(crate) use input::Field;
pub use input::{Input, Record};
pub use scalar::{
    Cell, Date, Decimal, FieldSelector, ScalarError, ScalarValue, compare_dates, compare_decimal,
};
pub use selection::{CompiledSelection, RecordLocation, Selection};

use std::{collections::BTreeMap, ops::Range};

use crate::artifacts::markdown::{FrontMatterValue, ProseError};
use serde_json::Value;

use crate::{
    artifacts::markdown::FrontMatterNode,
    artifacts::markdown::front_matter::load_structured_file,
    artifacts::text::{Position, SourceIndex, TextSource},
};

/// Source-backed data consumed by JSON Schema validation.
/// Additional formats can implement this without changing the validator.
pub trait StructuredData: TextSource {
    /// Decoded JSON-compatible instance.
    fn value(&self) -> &Value;
    /// Source envelope for a JSON Pointer, falling back to its nearest parent.
    fn location(&self, pointer: &str) -> Range<usize>;
    /// Source of a property name, falling back to the containing object.
    fn key_location(&self, pointer: &str, _name: &str) -> Range<usize> {
        self.location(pointer)
    }
}

#[derive(Debug)]
enum Locations {
    Json(BTreeMap<String, JsonLocation>),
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
    /// Rejects malformed JSON and values beyond the nesting or location budget.
    pub fn parse_json(source: &'a str) -> Result<Self, String> {
        let (value, locations) = parse_json_parts(source)?;
        Ok(Self {
            source,
            value,
            locations: Locations::Json(locations),
            lines: SourceIndex::default(),
        })
    }

    /// Parse JSON for selectors that need unambiguous keys.
    ///
    /// # Errors
    /// Reject duplicate keys and any input rejected by [`Self::parse_json`].
    pub fn parse_unique_json(source: &'a str) -> Result<Self, String> {
        let (value, locations) = json_parts(source, true)?;
        Ok(Self {
            source,
            value,
            locations: Locations::Json(locations),
            lines: SourceIndex::default(),
        })
    }

    /// Direct object keys and their source spans, in one pass over a YAML mapping.
    ///
    /// # Errors
    /// The pointer must resolve to an object with string keys.
    pub fn object_keys(&self, pointer: &str) -> Result<Vec<(&str, Range<usize>)>, String> {
        let object = self
            .value
            .pointer(pointer)
            .and_then(Value::as_object)
            .ok_or("expected an object")?;
        if let Locations::Yaml(root) = &self.locations {
            let node = yaml_node(root, pointer).map_err(|_| "missing YAML mapping")?;
            let FrontMatterValue::Mapping(entries) = &node.value else {
                return Err("expected a mapping".into());
            };
            return entries
                .iter()
                .map(|(key, _)| {
                    Ok((
                        key.as_str().ok_or("expected a string key")?,
                        key.span.clone(),
                    ))
                })
                .collect();
        }
        Ok(object
            .keys()
            .map(|key| (key.as_str(), self.key_location(pointer, key)))
            .collect())
    }

    /// Parse a single YAML document with JSON-compatible values and string keys.
    /// Empty YAML is null. Aliases retain the alias occurrence's location.
    ///
    /// # Errors
    /// Rejects malformed or multiple documents, non-string keys, non-finite
    /// numbers, and nesting deeper than 128 levels.
    pub fn parse_yaml(source: &'a str) -> Result<Self, String> {
        let root = load_structured_file(source)
            .map_err(|error| error.in_file(source))?
            .unwrap_or(FrontMatterNode {
                span: 0..0,
                value: FrontMatterValue::Null,
            });
        let value = yaml_to_json(&root).map_err(|error| error.to_string())?;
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
                    if let Some(location) = locations.get(path) {
                        return location.value.clone();
                    }
                    match path.rsplit_once('/') {
                        Some((parent, _)) => path = parent,
                        None => return 0..0,
                    }
                }
            }
        }
    }
    fn key_location(&self, pointer: &str, name: &str) -> Range<usize> {
        match &self.locations {
            Locations::Yaml(root) => yaml_key_location(root, pointer, name),
            Locations::Json(locations) => {
                let token = name.replace('~', "~0").replace('/', "~1");
                locations
                    .get(&format!("{pointer}/{token}"))
                    .and_then(|location| location.key.clone())
                    .unwrap_or_else(|| self.location(pointer))
            }
            Locations::Csv { span, .. } => span.clone(),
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

#[derive(Debug)]
pub(crate) struct JsonLocation {
    pub(crate) key: Option<Range<usize>>,
    pub(crate) value: Range<usize>,
}

/// Bound repeated prefixes even when a short array sits under a long key.
#[derive(Default)]
pub(crate) struct LocationBudget(usize);

impl LocationBudget {
    pub(crate) fn charge(&mut self, pointer: &str) -> Result<(), String> {
        self.0 = self.0.saturating_add(64).saturating_add(pointer.len());
        if self.0 > 32 * 1024 * 1024 {
            return Err("structured locations exceed the 32 MiB budget".into());
        }
        Ok(())
    }
}

pub(crate) fn parse_json_parts(
    source: &str,
) -> Result<(Value, BTreeMap<String, JsonLocation>), String> {
    json_parts(source, false)
}

fn json_parts(
    source: &str,
    unique: bool,
) -> Result<(Value, BTreeMap<String, JsonLocation>), String> {
    let value = serde_json::from_str(source).map_err(|error| error.to_string())?;
    let mut locations = BTreeMap::new();
    json_locations(
        source,
        &mut 0,
        String::new(),
        None,
        &mut locations,
        &mut LocationBudget::default(),
        unique,
    )?;
    Ok((value, locations))
}

fn json_locations(
    source: &str,
    cursor: &mut usize,
    pointer: String,
    key: Option<Range<usize>>,
    locations: &mut BTreeMap<String, JsonLocation>,
    budget: &mut LocationBudget,
    unique: bool,
) -> Result<(), String> {
    budget.charge(&pointer)?;
    whitespace(source, cursor);
    // JSON objects use the last occurrence of a duplicate key. Discard the old
    // subtree's evidence too, including children absent from the replacement.
    if locations.contains_key(&pointer) {
        if unique {
            return Err(format!("duplicate JSON key at {pointer}"));
        }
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
            let mut key_span = None;
            let token = if opening == b'{' {
                let start = *cursor;
                let key = scalar(source, cursor)?;
                key_span = Some(start..*cursor);
                whitespace(source, cursor);
                *cursor += 1; // colon
                key.as_str()
                    .ok_or("expected object key")?
                    .replace('~', "~0")
                    .replace('/', "~1")
            } else {
                index.to_string()
            };
            json_locations(
                source,
                cursor,
                format!("{pointer}/{token}"),
                key_span,
                locations,
                budget,
                unique,
            )?;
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
    locations.insert(
        pointer,
        JsonLocation {
            key,
            value: start..*cursor,
        },
    );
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
    yaml_target(root, pointer, None)
}

/// Locate a unique key in the mapping at a JSON Pointer, falling back to the
/// enclosing node when the path or key cannot be resolved.
#[must_use]
pub fn yaml_key_location(root: &FrontMatterNode, pointer: &str, name: &str) -> Range<usize> {
    yaml_target(root, pointer, Some(name))
}

fn yaml_target(root: &FrontMatterNode, pointer: &str, property: Option<&str>) -> Range<usize> {
    let node = match yaml_node(root, pointer) {
        Ok(node) => node,
        Err(parent) => return parent.span.clone(),
    };
    if let (Some(name), FrontMatterValue::Mapping(entries)) = (property, &node.value) {
        let mut keys = entries
            .iter()
            .map(|(key, _)| key)
            .filter(|key| key.as_str() == Some(name));
        if let (Some(key), None) = (keys.next(), keys.next()) {
            return key.span.clone();
        }
    }
    node.span.clone()
}

fn yaml_node<'a>(
    root: &'a FrontMatterNode,
    pointer: &str,
) -> Result<&'a FrontMatterNode, &'a FrontMatterNode> {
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
        let Some(next) = next else {
            return Err(node);
        };
        node = next;
    }
    Ok(node)
}
