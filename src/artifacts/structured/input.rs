//! Structured input streams and independently selected prose fields.
use super::{
    Document, StructuredData,
    selection::{CompiledSelection, RecordLocation, pointers},
};
use crate::artifacts::{
    prose::ProseView,
    text::{Position, ProseArtifact, SourceComment, SourceIndex, TextSource},
};
use std::{collections::BTreeSet, ops::Range};

#[derive(Debug)]
pub(super) struct Part<'a> {
    pub(super) document: Document<'a>,
    pub(super) offset: usize,
    pub(super) line: Option<usize>,
}

/// A JSON/YAML document, CSV table, or JSONL stream retaining the original file coordinates.
#[derive(Debug)]
pub struct Input<'a> {
    pub(super) source: &'a str,
    pub(super) parts: Vec<Part<'a>>,
    pub(super) errors: Vec<String>,
    pub(super) lines: SourceIndex,
}
impl<'a> Input<'a> {
    pub(crate) fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Wrap a single parsed document without changing its coordinates.
    #[must_use]
    pub fn from_document(document: Document<'a>) -> Self {
        Self {
            source: document.source,
            parts: vec![Part {
                document,
                offset: 0,
                line: None,
            }],
            errors: Vec::new(),
            lines: SourceIndex::default(),
        }
    }
    /// Parse one JSON value per physical line. Invalid lines remain run errors;
    /// later valid records are retained. A final newline does not add a record.
    #[must_use]
    pub fn parse_jsonl(source: &'a str) -> Self {
        let mut input = Self {
            source,
            parts: Vec::new(),
            errors: Vec::new(),
            lines: SourceIndex::default(),
        };
        let mut offset = 0;
        for (index, line) in source.split_inclusive('\n').enumerate() {
            match Document::parse_json(line) {
                Ok(document) => input.parts.push(Part {
                    document,
                    offset,
                    line: Some(index + 1),
                }),
                Err(error) => input
                    .errors
                    .push(format!("JSONL line {}: {error}", index + 1)),
            }
            offset += line.len();
        }
        input
    }

    // The runner collects parse errors before exposing the retained valid records.
    pub(crate) fn records<'s>(
        &'s self,
        selection: &CompiledSelection,
    ) -> Result<Vec<Record<'s>>, String> {
        self.records_bounded(selection, usize::MAX)
    }

    pub(super) fn records_bounded<'s>(
        &'s self,
        selection: &CompiledSelection,
        limit: usize,
    ) -> Result<Vec<Record<'s>>, String> {
        let mut records = Vec::new();
        let mut ids = BTreeSet::new();
        for part in &self.parts {
            let paths = pointers(&selection.records, part.document.value());
            if records.len().saturating_add(paths.len()) > limit {
                return Err(format!("record projection exceeds {limit} records"));
            }
            if selection.require_match && paths.is_empty() {
                return Err(format!(
                    "{}: record selector matched no records",
                    part.label("", None)
                ));
            }
            for pointer in paths {
                let value = part
                    .document
                    .value()
                    .pointer(&pointer)
                    .ok_or("selected record disappeared")?;
                let id = if let Some(query) = &selection.record_id {
                    let paths = pointers(query, value);
                    let id = if paths.len() == 1 {
                        value.pointer(&paths[0]).and_then(serde_json::Value::as_str)
                    } else {
                        None
                    };
                    let id = id.filter(|id| !id.is_empty()).ok_or_else(|| {
                        format!(
                            "{}: record_id must select exactly one nonempty string",
                            part.label(&pointer, None)
                        )
                    })?;
                    if !ids.insert(id.to_owned()) {
                        return Err(format!(
                            "{}: duplicate record ID {id:?}",
                            part.label(&pointer, Some(id))
                        ));
                    }
                    Some(id.to_owned())
                } else {
                    None
                };
                let mut record = Record {
                    input: self,
                    part,
                    pointer,
                    id,
                    value,
                    fields: Vec::new(),
                };
                let mut fields = BTreeSet::new();
                for query in &selection.fields {
                    let paths = pointers(query, value);
                    if selection.require_match && paths.is_empty() {
                        return Err(format!(
                            "{}: field selector {query} matched no values",
                            part.label(&record.pointer, record.id.as_deref())
                        ));
                    }
                    fields.extend(paths);
                }
                for pointer in fields {
                    let text = value
                        .pointer(&pointer)
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| {
                            format!(
                                "{}: selected field {pointer:?} must be a string",
                                part.label(&record.pointer, record.id.as_deref())
                            )
                        })?;
                    let full = format!("{}{pointer}", record.pointer);
                    let span = part.document.location(&full);
                    let (prose, coarse) = super::strings::prose(
                        self.source,
                        text,
                        (span.start + part.offset)..(span.end + part.offset),
                        matches!(part.document.locations, super::Locations::Json(_)),
                        matches!(part.document.locations, super::Locations::Csv { .. }),
                    )?;
                    record.fields.push(Field {
                        column_order: part.column_order(&full),
                        input: self,
                        start: span.start + part.offset,
                        prose,
                        address: record.address(pointer, coarse),
                    });
                }
                record
                    .fields
                    .sort_by_key(|field| (field.start, field.column_order));
                records.push(record);
            }
        }
        if selection.require_match && records.is_empty() {
            return Err("record selector matched no records".into());
        }
        records.sort_by_key(|record| record.location("").start);
        Ok(records)
    }
}
impl TextSource for Input<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.lines.evidence(self.source(), span)
    }

    fn position(&self, offset: usize) -> Option<Position> {
        self.lines.position(self.source, offset)
    }
    fn source(&self) -> &str {
        self.source
    }
}

/// Borrowed record with logical identity and original-file coordinates.
pub struct Record<'a> {
    input: &'a Input<'a>,
    part: &'a Part<'a>,
    pointer: String,
    id: Option<String>,
    value: &'a serde_json::Value,
    pub(crate) fields: Vec<Field<'a>>,
}
impl Record<'_> {
    pub(super) fn scalar_is_coarse(&self, source: &str, value: &serde_json::Value) -> bool {
        match self.part.document.locations {
            super::Locations::Csv { .. } => true,
            super::Locations::Json(_) => false,
            super::Locations::Yaml(_) => {
                source.starts_with('*') || value.as_str().is_some_and(|text| source != text)
            }
        }
    }
    /// Address a field relative to this record. CSV addresses are always coarse.
    #[must_use]
    pub fn address(&self, field_pointer: String, coarse: bool) -> RecordLocation {
        RecordLocation {
            record_id: self.id.clone(),
            record_line: self.part.line,
            record_pointer: self.pointer.clone(),
            field_pointer,
            coarse: coarse || matches!(self.part.document.locations, super::Locations::Csv { .. }),
        }
    }
}
impl TextSource for Record<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.input.resolve_evidence(span)
    }

    fn position(&self, offset: usize) -> Option<Position> {
        self.input.position(offset)
    }
    fn source(&self) -> &str {
        self.input.source
    }
}
impl StructuredData for Record<'_> {
    fn value(&self) -> &serde_json::Value {
        self.value
    }
    fn location(&self, pointer: &str) -> Range<usize> {
        let span = self
            .part
            .document
            .location(&format!("{}{pointer}", self.pointer));
        (span.start + self.part.offset)..(span.end + self.part.offset)
    }
}
pub(crate) struct Field<'a> {
    input: &'a Input<'a>,
    start: usize,
    column_order: usize,
    prose: ProseView,
    pub(crate) address: RecordLocation,
}
impl TextSource for Field<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.input.resolve_evidence(span)
    }

    fn source(&self) -> &str {
        self.input.source
    }
    fn position(&self, offset: usize) -> Option<Position> {
        self.input.position(offset)
    }
}
impl ProseArtifact for Field<'_> {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

impl Part<'_> {
    fn column_order(&self, pointer: &str) -> usize {
        match &self.document.locations {
            super::Locations::Csv { columns, .. } => columns
                .iter()
                .position(|column| column == pointer)
                .unwrap_or(0),
            _ => 0,
        }
    }

    fn label(&self, pointer: &str, id: Option<&str>) -> String {
        let format = if matches!(self.document.locations, super::Locations::Csv { .. }) {
            "CSV"
        } else {
            "JSONL"
        };
        match (self.line, id) {
            (Some(line), Some(id)) => {
                format!("record {pointer:?} (ID {id:?}) at {format} line {line}")
            }
            (Some(line), None) => format!("record {pointer:?} at {format} line {line}"),
            (None, Some(id)) => format!("record {pointer:?} (ID {id:?})"),
            (None, None) => format!("record {pointer:?}"),
        }
    }
}
