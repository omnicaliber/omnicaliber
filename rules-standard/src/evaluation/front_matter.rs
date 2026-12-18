//! JSON Schema policies for structured documents and Markdown front matter.
use std::sync::Arc;

use jsonschema::error::ValidationErrorKind;
use omnicaliber_core::artifacts::structured::{yaml_key_location, yaml_location, yaml_to_json};
use serde_json::{Map, Value};

use omnicaliber_core::{
    artifacts::markdown::{Document, FrontMatterValue, ProseError},
    rules::Finding,
};

/// A compiled JSON Schema reusable across structured source formats.
#[derive(Clone, Debug)]
pub struct JsonSchema {
    validator: Arc<jsonschema::Validator>,
    /// The schema document as configured, retained so introspection surfaces
    /// (the `describe` projection) report the exact schema the validator
    /// enforces rather than a parallel copy that could drift. Arc-shared so a
    /// deduplicated schema is not cloned per rule.
    source: Arc<Value>,
}

impl JsonSchema {
    /// Validate structured data and map each error back to its source snapshot.
    pub fn validate(
        &self,
        document: &impl omnicaliber_core::artifacts::structured::StructuredData,
    ) -> Vec<Finding> {
        let mut findings: Vec<_> = self
            .validator
            .iter_errors(document.value())
            .map(|error| {
                let pointer = error.instance_path().as_str();
                let span = if let ValidationErrorKind::AdditionalProperties { unexpected }
                | ValidationErrorKind::UnevaluatedProperties { unexpected } =
                    error.kind()
                    && let [name] = unexpected.as_slice()
                {
                    document.key_location(pointer, name)
                } else {
                    document.location(pointer)
                };
                Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                        "omnicaliber/json-schema",
                    ),
                    finding_code: None,
                    reference_type: None,
                    structured: Some(omnicaliber_core::artifacts::structured::RecordLocation {
                        record_id: None,
                        record_line: None,
                        record_pointer: String::new(),
                        field_pointer: pointer.to_owned(),
                        coarse: false,
                    }),
                    message: format!(
                        "{}: {error}",
                        if pointer.is_empty() { "/" } else { pointer }
                    ),
                    span,
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                }
            })
            .collect();
        omnicaliber_core::execution::order_findings(&mut findings);
        findings
    }

    /// Compile an inline schema once for reuse across documents.
    /// Defaults to draft 2020-12; `$schema` may select another supported draft.
    /// External file and HTTP reference retrieval are disabled.
    ///
    /// # Errors
    /// Rejects invalid schemas and unresolved references.
    pub fn new(schema: &Value) -> Result<Self, String> {
        let validator = jsonschema::validator_for(schema).map_err(|error| error.to_string())?;
        Ok(Self {
            validator: Arc::new(validator),
            source: Arc::new(schema.clone()),
        })
    }

    /// The schema document this rule enforces, as configured.
    #[must_use]
    pub fn source(&self) -> &Value {
        &self.source
    }

    pub(crate) fn check(
        &self,
        document: &Document<'_>,
        suppressions: &omnicaliber_core::finding_management::suppressions::Suppressions,
    ) -> Result<Vec<Finding>, ProseError> {
        // Rust callers may supply a plain CommonMark snapshot. Reparse only when
        // metadata is absent, so that a plain snapshot cannot silently skip YAML.
        let parsed;
        let document = if document.front_matter().is_some() {
            document
        } else {
            parsed = document.parse_alike(document.source()).map_err(|_| {
                ProseError(
                    "omnicaliber/front-matter-schema requires valid YAML front matter".into(),
                )
            })?;
            &parsed
        };
        let root = document.front_matter().map(|metadata| &metadata.root);
        let instance = match root {
            Some(root) if !matches!(root.value, FrontMatterValue::Null) => yaml_to_json(root)?,
            _ => Value::Object(Map::new()),
        };
        Ok(self
            .validator
            .iter_errors(&instance)
            .filter_map(|error| {
                let pointer = error.instance_path().as_str();
                let span = root.map_or(0..0, |root| {
                    if let ValidationErrorKind::AdditionalProperties { unexpected } = error.kind()
                        && let [name] = unexpected.as_slice()
                    {
                        return yaml_key_location(root, pointer, name);
                    }
                    yaml_location(root, pointer)
                });
                if suppressions.suppressed(document, "omnicaliber/front-matter-schema", span.start)
                {
                    return None;
                }
                Some(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                        "omnicaliber/front-matter-schema",
                    ),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message: format!(
                        "{}: {error}",
                        if pointer.is_empty() { "/" } else { pointer }
                    ),
                    span,
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                })
            })
            .collect())
    }
}
