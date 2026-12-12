//! `JSONPath` selection and record identity independent of physical source lines.
use serde::Deserialize;
use serde_json::Value;
use serde_json_path::JsonPath;

/// Structured-input selection. `JSONPath` expressions are relative to each record.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// Select records from each JSON/YAML document or JSONL/CSV record. Defaults to `$`.
    pub records: String,
    /// Select string values within each record. No implicit all-string selection.
    pub fields: Vec<String>,
    /// Select exactly one nonempty string ID per record, unique within the file.
    pub record_id: Option<String>,
    /// Require a record and at least one match for every field selector per record.
    pub require_match: bool,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            records: "$".into(),
            fields: Vec::new(),
            record_id: None,
            require_match: false,
        }
    }
}

/// Compiled selectors, reusable across input files.
#[derive(Clone, Debug)]
pub struct CompiledSelection {
    pub(super) records: JsonPath,
    pub(crate) fields: Vec<JsonPath>,
    pub(super) record_id: Option<JsonPath>,
    pub(super) require_match: bool,
}
impl Selection {
    /// Compile and validate every `JSONPath` expression before reading inputs.
    ///
    /// # Errors
    /// Returns a configuration error for invalid `JSONPath` syntax.
    pub fn compile(&self) -> Result<CompiledSelection, String> {
        let parse = |text: &str| {
            JsonPath::parse(text).map_err(|e| format!("invalid JSONPath {text:?}: {e}"))
        };
        Ok(CompiledSelection {
            records: parse(&self.records)?,
            fields: self
                .fields
                .iter()
                .map(|s| parse(s))
                .collect::<Result<_, _>>()?,
            record_id: self.record_id.as_deref().map(parse).transpose()?,
            require_match: self.require_match,
        })
    }
}

pub(super) fn pointers(path: &JsonPath, value: &Value) -> Vec<String> {
    let mut pointers: Vec<_> = path
        .query_located(value)
        .all()
        .into_iter()
        .map(|node| node.location().to_json_pointer())
        .collect();
    pointers.sort();
    pointers.dedup();
    pointers
}

/// Logical field address plus positional information for the current snapshot.
/// Record IDs remain stable across reordering; pointers into arrays are positional.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecordLocation {
    /// Optional explicit ID, unique among selected records in this input file.
    pub record_id: Option<String>,
    /// One-based physical starting line for JSONL/CSV; absent for JSON/YAML documents.
    pub record_line: Option<usize>,
    /// JSON Pointer to the record within the document or JSONL/CSV record.
    pub record_pointer: String,
    /// JSON Pointer within the record; the root is the empty string.
    pub field_pointer: String,
    /// True when evidence covers a whole CSV record or YAML scalar/alias instead of exact characters.
    pub coarse: bool,
}

impl CompiledSelection {
    /// The selectors in normalized form, for evaluation identity.
    pub(crate) fn identity(&self) -> Value {
        serde_json::json!({
            "records": self.records,
            "fields": self.fields,
            "record_id": self.record_id,
            "require_match": self.require_match,
        })
    }

    /// Whether explicit selectors are available for prose checks.
    #[must_use]
    pub fn has_fields(&self) -> bool {
        !self.fields.is_empty()
    }
}
