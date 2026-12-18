//! `JSONPath` selection and record identity independent of physical source lines.
use serde::Deserialize;
use serde_json::Value;
use serde_json_path::JsonPath;
use std::collections::BTreeSet;

/// Structured-input selection. `JSONPath` expressions are relative to each record.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// Select records from each JSON/YAML document or JSONL/CSV record. Defaults to `$`.
    /// An empty list passes, but a path that a file doesn't have is an error.
    pub records: String,
    /// Select string values within each record. No implicit all-string selection.
    /// Each selector must match in at least one of a file's records.
    pub fields: Vec<String>,
    /// Exact top-level YAML keys whose strings are prose in Markdown and MDX.
    pub front_matter_fields: BTreeSet<String>,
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
            front_matter_fields: BTreeSet::new(),
            record_id: None,
            require_match: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct FieldQuery {
    /// The selector as configured. `JsonPath` displays `$..a` as `$...a`.
    pub(super) expression: String,
    pub(super) path: JsonPath,
}

#[derive(Clone, Debug)]
pub(super) struct RecordQuery {
    pub(super) expression: String,
    pub(super) path: JsonPath,
    steps: Vec<Step>,
}

/// One segment of a record selector, such as `.items` or `[*]`.
#[derive(Clone, Debug)]
struct Step {
    /// The selector up to and including this segment.
    prefix: String,
    path: JsonPath,
    target: Target,
}

/// What a segment asks for. A union has the target of its broadest selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    /// Names or indices. They ask for one value, so finding none means it's missing.
    Value,
    /// Slices. They can select nothing from a list that exists.
    ListItems,
    /// Wildcards or filters. They can select nothing from a list or object that exists.
    AnyItems,
}

/// The first step of a record selector that a value can't satisfy.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MissingPath<'a> {
    pub(super) step: usize,
    pub(super) path: &'a str,
    /// What is wrong with `path`, as a predicate such as "does not exist".
    pub(super) problem: &'static str,
}

impl RecordQuery {
    fn parse(expression: &str) -> Result<Self, String> {
        let path = parse(expression)?;
        let mut steps = Vec::new();
        for (end, target) in segments(expression) {
            let prefix = expression[..end].trim_end_matches(is_blank).to_owned();
            steps.push(Step {
                path: parse(&prefix)?,
                prefix,
                target,
            });
        }
        Ok(Self {
            expression: expression.to_owned(),
            path,
            steps,
        })
    }

    /// Why this selector matches nothing in `root`, or `None` if it matches or if
    /// what it looks in is empty.
    pub(super) fn missing(&self, root: &Value) -> Option<MissingPath<'_>> {
        let mut parents = vec![root];
        let mut parent_path = "$";
        for (index, step) in self.steps.iter().enumerate() {
            let matches = step.path.query(root).all();
            if matches.is_empty() {
                let (path, problem) = match step.target {
                    Target::Value => (step.prefix.as_str(), "does not exist"),
                    Target::ListItems => (parent_path, "is not a list"),
                    Target::AnyItems => (parent_path, "is not a list or object"),
                };
                // `items:` with nothing after it is null in YAML, and means an empty list.
                let empty = parents.iter().any(|parent| match step.target {
                    Target::Value => false,
                    Target::ListItems => parent.is_array() || parent.is_null(),
                    Target::AnyItems => parent.is_array() || parent.is_object() || parent.is_null(),
                });
                return (!empty).then_some(MissingPath {
                    step: index,
                    path,
                    problem,
                });
            }
            parents = matches;
            parent_path = &step.prefix;
        }
        None
    }
}

/// Whitespace that `JSONPath` allows between segments. Any other is part of a name.
fn is_blank(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\r' | '\n')
}

/// The end and target of each segment in a valid `JSONPath`. `JsonPath` doesn't expose
/// its parsed segments.
fn segments(expression: &str) -> Vec<(usize, Target)> {
    let mut segments = Vec::new();
    let (mut depth, mut quote, mut escaped) = (0_usize, None, false);
    let mut target = Target::Value;
    let mut previous = '$';
    for (index, character) in expression.char_indices().skip(1) {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == open {
                quote = None;
            }
            continue;
        }
        // `..` starts one segment, whether a name, a wildcard, or a bracket follows it.
        if depth == 0
            && matches!(character, '.' | '[')
            && previous != '.'
            && !expression[1..index].chars().all(is_blank)
        {
            segments.push((index, target));
            target = Target::Value;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '*' | '?' => target = Target::AnyItems,
            ':' => target = target.max(Target::ListItems),
            _ => {}
        }
        previous = character;
    }
    if !expression[1..].chars().all(is_blank) {
        segments.push((expression.len(), target));
    }
    segments
}

fn parse(text: &str) -> Result<JsonPath, String> {
    JsonPath::parse(text).map_err(|e| format!("invalid JSONPath {text:?}: {e}"))
}

/// Compiled selectors, reusable across input files.
#[derive(Clone, Debug)]
pub struct CompiledSelection {
    pub(super) records: RecordQuery,
    pub(super) fields: Vec<FieldQuery>,
    /// The frontmatter keys selected for prose checks.
    pub front_matter_fields: BTreeSet<String>,
    pub(super) record_id: Option<JsonPath>,
    pub(super) require_match: bool,
}
impl Selection {
    /// Compile and validate every `JSONPath` expression before reading inputs.
    ///
    /// # Errors
    /// Returns a configuration error for invalid `JSONPath` syntax.
    pub fn compile(&self) -> Result<CompiledSelection, String> {
        Ok(CompiledSelection {
            front_matter_fields: self.front_matter_fields.clone(),
            records: RecordQuery::parse(&self.records)?,
            fields: self
                .fields
                .iter()
                .map(|expression| {
                    Ok(FieldQuery {
                        expression: expression.clone(),
                        path: parse(expression)?,
                    })
                })
                .collect::<Result<_, String>>()?,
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
            "records": self.records.path,
            "fields": self.fields.iter().map(|field| &field.path).collect::<Vec<_>>(),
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

#[cfg(test)]
mod tests {
    use super::{Target::*, *};

    #[test]
    fn record_selectors_split_into_segments() -> Result<(), String> {
        for (expression, expected) in [
            ("$", vec![]),
            ("$[*]", vec![("$[*]", AnyItems)]),
            ("$.a[0]", vec![("$.a", Value), ("$.a[0]", Value)]),
            ("$ .a ['b']", vec![("$ .a", Value), ("$ .a ['b']", Value)]),
            ("$..a.*", vec![("$..a", Value), ("$..a.*", AnyItems)]),
            ("$..['a','b']", vec![("$..['a','b']", Value)]),
            ("$..[*]", vec![("$..[*]", AnyItems)]),
            ("$['a',*]", vec![("$['a',*]", AnyItems)]),
            ("$[1:2].é", vec![("$[1:2]", ListItems), ("$[1:2].é", Value)]),
            ("$['a',1:]", vec![("$['a',1:]", ListItems)]),
            // Other whitespace is part of a name.
            (
                "$.a\u{a0}.\u{3000}[*]",
                vec![
                    ("$.a\u{a0}", Value),
                    ("$.a\u{a0}.\u{3000}", Value),
                    ("$.a\u{a0}.\u{3000}[*]", AnyItems),
                ],
            ),
            // Punctuation in a quoted name isn't syntax.
            (
                r#"$['a.b[*]?:\'c']["d\"].e"]"#,
                vec![
                    (r"$['a.b[*]?:\'c']", Value),
                    (r#"$['a.b[*]?:\'c']["d\"].e"]"#, Value),
                ],
            ),
            (
                "$.a[?@.b[0] == $.c['d']].e",
                vec![
                    ("$.a", Value),
                    ("$.a[?@.b[0] == $.c['d']]", AnyItems),
                    ("$.a[?@.b[0] == $.c['d']].e", Value),
                ],
            ),
        ] {
            let query = RecordQuery::parse(expression)?;
            let steps: Vec<_> = query
                .steps
                .iter()
                .map(|step| (step.prefix.as_str(), step.target))
                .collect();
            assert_eq!(steps, expected, "{expression}");
        }
        Ok(())
    }
}
