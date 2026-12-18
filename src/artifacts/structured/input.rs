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
    pub(crate) fn is_yaml(&self) -> bool {
        self.parts
            .first()
            .is_some_and(|part| matches!(part.document.locations, super::Locations::Yaml(_)))
    }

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
            let paths = pointers(&selection.records.path, part.document.value());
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
                    let id = part.record_id(query, &pointer, value)?;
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
                for field in &selection.fields {
                    let paths = pointers(&field.path, value);
                    if selection.require_match && paths.is_empty() {
                        return Err(record.unmatched_field(&field.expression));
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
impl Input<'_> {
    /// The selected records, or an error if the record selector's path isn't in the file.
    /// Every structured rule reads records, so a missing path leaves all of them unchecked.
    pub(crate) fn records_at_existing_path<'s>(
        &'s self,
        selection: &CompiledSelection,
    ) -> Result<Vec<Record<'s>>, String> {
        let records = self.records(selection)?;
        match self.missing_records(selection, &records) {
            Some(error) => Err(error),
            None => Ok(records),
        }
    }

    /// An error if the file has no records because the record selector's path isn't
    /// in it. An empty list isn't an error, and one in any JSONL line is enough.
    ///
    /// With a parse error, the path may be in the part that wasn't read.
    fn missing_records(
        &self,
        selection: &CompiledSelection,
        records: &[Record<'_>],
    ) -> Option<String> {
        if !records.is_empty() || !self.errors.is_empty() {
            return None;
        }
        let missing = self
            .parts
            .iter()
            .map(|part| selection.records.missing(part.document.value()))
            .collect::<Option<Vec<_>>>()?;
        // Of several JSONL lines, the one that matched the most of the path explains it best.
        let missing = missing
            .into_iter()
            .reduce(|best, next| if next.step > best.step { next } else { best })?;
        let hint = match self.parts.as_slice() {
            [part] if missing.step == 0 => part.list_hint("", part.document.value()),
            _ => "",
        };
        Some(format!(
            "record selector {} matched no records, because {} {}{hint}",
            selection.records.expression, missing.path, missing.problem
        ))
    }

    /// One error for each field selector that matches nothing in any of `records`.
    ///
    /// Without records, or with a parse error, there isn't enough evidence to say
    /// that a selector matches nothing in this file.
    pub(crate) fn unmatched_fields(
        &self,
        selection: &CompiledSelection,
        records: &[Record<'_>],
    ) -> Vec<String> {
        if records.is_empty() || !self.errors.is_empty() {
            return Vec::new();
        }
        selection
            .fields
            .iter()
            .filter(|field| {
                records
                    .iter()
                    .all(|record| field.path.query(record.value).is_empty())
            })
            .map(|field| match records {
                [record] => record.unmatched_field(&field.expression),
                _ => format!(
                    "field selector {} matched no values in any of the {} records",
                    field.expression,
                    records.len()
                ),
            })
            .collect()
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
    fn unmatched_field(&self, selector: &str) -> String {
        format!(
            "{}: field selector {selector} matched no values{}",
            self.label(),
            self.list_hint()
        )
    }
    pub(super) fn scalar_is_coarse(&self, source: &str, value: &serde_json::Value) -> bool {
        match self.part.document.locations {
            super::Locations::Csv { .. } => true,
            super::Locations::Json(_) => false,
            super::Locations::Yaml(_) => {
                source.starts_with('*') || value.as_str().is_some_and(|text| source != text)
            }
        }
    }
    /// Name this record for a reader by its pointer, ID, and physical line, whichever
    /// are known. A whole JSON/YAML document without an ID is "the document".
    #[must_use]
    pub fn label(&self) -> String {
        self.part.label(&self.pointer, self.id.as_deref())
    }
    /// Text to append to an error about a value that this record lacks. It suggests
    /// selecting list items when the record is a whole JSON/YAML document that is a
    /// list, and is empty otherwise.
    #[must_use]
    pub fn list_hint(&self) -> &'static str {
        self.part.list_hint(&self.pointer, self.value)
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
    fn key_location(&self, pointer: &str, name: &str) -> Range<usize> {
        let span = self
            .part
            .document
            .key_location(&format!("{}{pointer}", self.pointer), name);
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

    /// Select the ID of the record at `pointer`.
    fn record_id<'v>(
        &self,
        query: &serde_json_path::JsonPath,
        pointer: &str,
        value: &'v serde_json::Value,
    ) -> Result<&'v str, String> {
        let id = match pointers(query, value).as_slice() {
            [id] => value.pointer(id).and_then(serde_json::Value::as_str),
            _ => None,
        };
        id.filter(|id| !id.is_empty()).ok_or_else(|| {
            format!(
                "{}: record_id must select exactly one nonempty string{}",
                self.label(pointer, None),
                self.list_hint(pointer, value)
            )
        })
    }

    /// JSONL gets no hint, because the selector also applies to lines that aren't lists.
    fn list_hint(&self, pointer: &str, value: &serde_json::Value) -> &'static str {
        if self.line.is_none() && pointer.is_empty() && value.is_array() {
            ". Its root is a list, so set structured.records to \"$[*]\" to check each item."
        } else {
            ""
        }
    }

    fn label(&self, pointer: &str, id: Option<&str>) -> String {
        if pointer.is_empty() && id.is_none() && self.line.is_none() {
            return "the document".into();
        }
        let mut parts = vec!["record".to_owned()];
        if !pointer.is_empty() {
            parts.push(format!("{pointer:?}"));
        }
        if let Some(id) = id {
            parts.push(format!("(ID {id:?})"));
        }
        if let Some(line) = self.line {
            let format = if matches!(self.document.locations, super::Locations::Csv { .. }) {
                "CSV"
            } else {
                "JSONL"
            };
            parts.push(format!("at {format} line {line}"));
        }
        parts.join(" ")
    }
}
