//! Bounded record enumeration with scalar evidence in original file coordinates.
use super::{Document, FieldSelector, Input, RecordLocation, Selection, StructuredData};
use crate::formats::Format;
use serde_json::{Value, json};
use std::{collections::BTreeMap, ops::Range};

/// A complete enumeration; malformed fields remain missing with explicit errors.
pub struct Projection {
    /// Serialized records, scalar fields, and retained errors.
    pub wire: Value,
    /// Original source evidence keyed by projection-local scalar ID.
    pub evidence: BTreeMap<String, (Range<usize>, RecordLocation)>,
}

/// Project up to 256 records and 4096 scalar cells from a JSON/YAML document.
/// Field selectors are relative to each selected record.
///
/// # Errors
/// Rejects malformed documents/selectors, no selected records, and projections
/// exceeding record, cell, selector, or serialized-byte limits. Never truncates.
pub fn project(
    format: &str,
    source: &str,
    selector: &str,
    fields: &BTreeMap<String, String>,
) -> Result<Projection, String> {
    if fields.is_empty()
        || fields.len() > 128
        || fields.values().map(String::len).sum::<usize>() + selector.len() > 16_384
    {
        return Err(
            "record projection requires 1..128 fields and at most 16384 selector bytes".into(),
        );
    }
    let document = match Format::from_name(format) {
        Some(Format::Json) => Document::parse_json(source),
        Some(Format::Yaml) => Document::parse_yaml(source),
        _ => return Err("record projection requires JSON or YAML".into()),
    }?;
    let input = Input::from_document(document);
    let selection = Selection {
        records: selector.into(),
        require_match: true,
        ..Selection::default()
    }
    .compile()?;
    let records = input.records_bounded(&selection, 256.min(4096 / fields.len()))?;
    if records.len() > 256 || records.len().saturating_mul(fields.len()) > 4096 {
        return Err("record projection exceeds 256 records or 4096 cells".into());
    }
    let selectors = fields
        .iter()
        .map(|(alias, expression)| {
            FieldSelector::new(expression)
                .map(|query| (alias, expression, query))
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut evidence = BTreeMap::new();
    let mut errors = Vec::new();
    let mut selected_bytes = 0_usize;
    for (index, record) in records.iter().enumerate() {
        let id = format!("r{index}");
        let mut aliases = BTreeMap::new();
        let mut row_errors = Vec::new();
        if !record.value().is_object() {
            row_errors.push("selected record must be an object".to_owned());
        }
        for (alias, expression, query) in &selectors {
            let field_id = format!("{id}/{alias}");
            aliases.insert(*alias, field_id.clone());
            let selected = query
                .select(record)
                .map_err(|e| e.to_string())
                .and_then(|cell| {
                    let Some(cell) = cell else {
                        return Ok(None);
                    };
                    let span = cell.span();
                    let value = match cell.value() {
                        Value::Null => json!({"kind": "null"}),
                        Value::Bool(value) => json!({"kind": "boolean", "value": value}),
                        Value::String(value) => json!({"kind": "string", "value": value}),
                        Value::Number(_) => {
                            cell.decimal(false).map_err(|e| e.to_string())?;
                            json!({"kind": "decimal", "value": &source[span.clone()]})
                        }
                        _ => return Err("expected scalar".into()),
                    };
                    Ok(Some((value, span, cell.address().clone())))
                });
            let mut field =
                json!({"id": field_id, "selector": expression, "value": {"kind": "missing"}});
            match selected {
                Ok(Some((value, span, address))) => {
                    selected_bytes = selected_bytes.saturating_add(span.len());
                    if selected_bytes > 1_048_576 {
                        return Err("record projection exceeds 1 MiB of selected bytes".into());
                    }
                    field["value"] = value;
                    field["location"] = json!({"pointer": format!("{}{}", address.record_pointer, address.field_pointer), "span": {"start": span.start, "end": span.end}, "coarse": address.coarse});
                    evidence.insert(field_id, (span, address));
                }
                Ok(None) => {}
                Err(error) => row_errors.push(format!("{alias}: {error}")),
            }
            cells.push(field);
        }
        errors.extend(row_errors.iter().map(|error| format!("{id}: {error}")));
        rows.push(json!({"id": id, "pointer": record.address(String::new(), false).record_pointer, "fields": aliases, "errors": row_errors}));
    }
    let wire = json!({"complete": true, "selector": selector, "records": rows, "fields": cells, "errors": errors});
    if serde_json::to_vec(&wire).map_err(|e| e.to_string())?.len() > 1_048_576 {
        return Err("record projection exceeds 1 MiB serialized".into());
    }
    Ok(Projection { wire, evidence })
}
