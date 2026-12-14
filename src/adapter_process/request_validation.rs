//! Debug-only checks of host-authored worker requests.
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::OnceLock};

const SCHEMA_PATH: &str = "schemas/worker-protocol/worker-protocol-v2.json";
static VALIDATORS: OnceLock<Result<BTreeMap<String, jsonschema::Validator>, String>> =
    OnceLock::new();

pub(super) fn validate(request: &Value) -> Result<(), String> {
    let validators = VALIDATORS.get_or_init(|| {
        let schema: Value = serde_json::from_str(include_str!(
            "../../schemas/worker-protocol/worker-protocol-v2.json"
        ))
        .map_err(|error| format!("{SCHEMA_PATH}: {error}"))?;
        let definitions = schema["$defs"]
            .as_object()
            .ok_or_else(|| format!("{SCHEMA_PATH}: missing definitions"))?;
        definitions
            .iter()
            .filter(|(name, _)| name.ends_with("Request"))
            .filter_map(|(name, definition)| {
                definition["properties"]["operation"]["const"]
                    .as_str()
                    .map(|operation| (name, operation))
            })
            .map(|(name, operation)| {
                let mut selected = schema.clone();
                selected["$ref"] = json!(format!("#/$defs/{name}"));
                jsonschema::validator_for(&selected)
                    .map(|validator| (operation.to_owned(), validator))
                    .map_err(|error| format!("{SCHEMA_PATH}: {error}"))
            })
            .collect()
    });
    let validators = validators.as_ref().map_err(Clone::clone)?;
    let operation = request["operation"].as_str().unwrap_or_default();
    let validator = validators.get(operation).ok_or_else(|| {
        format!(
            "{SCHEMA_PATH}: outgoing worker request has unknown or missing operation {operation:?}"
        )
    })?;
    validator.validate(request).map_err(|error| {
        format!(
            "{SCHEMA_PATH}: outgoing {operation} request at {} violates {}: {error}",
            error.instance_path(),
            error.schema_path()
        )
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]
    use super::*;
    use crate::config::plugins::Encoding;

    #[test]
    fn rejects_missing_nested_field_at_serialization_boundary() {
        let mut request = json!({
            "operation": "check", "protocol": 2, "request": 1, "root": "/project",
            "checks": [{"export": "example", "options": {}}],
            "snapshot": {"digest": "abc", "byte_length": 2},
            "prose": {"text": "hi", "words": 1}
        });
        assert!(crate::adapter_process::serialize_request(Encoding::Json, &request).is_ok());
        request["prose"]
            .as_object_mut()
            .expect("object")
            .remove("words");
        let error = crate::adapter_process::serialize_request(Encoding::Json, &request)
            .expect_err("invalid request");
        assert!(error.contains(SCHEMA_PATH), "{error}");
        assert!(error.contains("/prose"), "{error}");
        assert!(error.contains("words"), "{error}");
        assert!(error.contains("/required"), "{error}");
    }

    #[test]
    fn rejects_unknown_operation() {
        let error = crate::adapter_process::serialize_request(
            Encoding::Json,
            &json!({"operation": "typo"}),
        )
        .expect_err("unknown operation");
        assert!(error.contains("unknown or missing operation"), "{error}");
    }
}
