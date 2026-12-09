//! Structural JSON Schema documents; semantic schema validation remains fallible.
#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum SchemaDocument {
    Boolean(bool),
    Object(serde_json::Map<String, serde_json::Value>),
}
impl SchemaDocument {
    pub(crate) fn value(&self) -> serde_json::Value {
        match self {
            Self::Boolean(value) => serde_json::Value::Bool(*value),
            Self::Object(value) => serde_json::Value::Object(value.clone()),
        }
    }
}
