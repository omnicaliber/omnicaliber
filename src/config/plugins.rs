//! Explicit manifests and policy composition for protocol version 1.
// Cargo-pup 0.1.9 allowlists require ungrouped imports.

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub id: String,
    pub version: String,
    pub protocol: u32,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_module: Option<PathBuf>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, Rule>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub adapters: BTreeMap<String, Adapter>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub reporters: BTreeMap<String, Value>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    #[serde(default)]
    pub services: Vec<String>,
    pub requires: Vec<String>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub inputs: BTreeMap<String, FactInput>,
    pub options_schema: Value,
    #[serde(default)]
    pub configurable_inputs: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FactInput {
    #[serde(default)]
    pub records: Option<String>,
    #[serde(default)]
    pub graph: Option<crate::relationships::inventory::Request>,
    pub capability: String,
    #[serde(default = "primary_source")]
    pub source: String,
    #[serde(default, deserialize_with = "unique_map")]
    pub fields: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct Selectors(#[serde(deserialize_with = "unique_map")] pub BTreeMap<String, String>);
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct Projections(
    #[serde(deserialize_with = "unique_map")] pub BTreeMap<String, Selectors>,
);
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adapter {
    pub provides: Vec<String>,
    pub options_schema: Value,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pin {
    pub manifest: PathBuf,
    pub version: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub id: String,
    pub options: Value,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Policy {
    #[serde(default)]
    pub code_extractor: Option<Selection>,
    #[serde(default)]
    pub prose_extractors: BTreeMap<String, ProseExtractor>,
    #[serde(default)]
    pub relationship_declarations: Vec<crate::relationships::inventory::Declaration>,
    pub protocol: u32,
    #[serde(default)]
    pub plugins: Vec<Pin>,
    #[serde(default)]
    pub structured: Value,
    #[serde(deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, Value>,
    #[serde(default, deserialize_with = "unique_map")]
    pub projections: BTreeMap<String, Projections>,
    #[serde(default, deserialize_with = "unique_map")]
    pub sources: BTreeMap<String, PathBuf>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub formats: BTreeMap<String, Selection>,
    #[serde(default)]
    pub overrides: Vec<Override>,
    #[serde(default)]
    pub reporter: Option<Selection>,
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
    #[serde(default = "jobs")]
    pub jobs: usize,
    #[serde(default = "source_memory_mib")]
    pub source_memory_mib: u32,
}
pub(crate) fn primary_source() -> String {
    "primary".into()
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProseExtractor {
    pub command: PathBuf,
    #[serde(default)]
    pub language: Option<String>,
}
pub(crate) fn source_memory_mib() -> u32 {
    256
}
fn jobs() -> usize {
    4
}
fn timeout() -> u64 {
    30_000
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Override {
    pub files: String,
    #[serde(deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, Value>,
    #[serde(default, deserialize_with = "unique_map")]
    pub projections: BTreeMap<String, Projections>,
}
pub(crate) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}
pub(crate) fn schema(schema: &Value, value: &Value, name: &str) -> Result<(), String> {
    let validator = jsonschema::validator_for(schema)
        .map_err(|e| format!("{name}: invalid options schema: {e}"))?;
    validator
        .validate(value)
        .map_err(|e| format!("{name}: invalid options at {}: {e}", e.instance_path()))
}
pub(crate) fn identity(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(format!(
            "invalid extension identity {id:?}; use ASCII letters, digits, -, _, ."
        ));
    }
    Ok(())
}
pub(crate) fn version(version: &str) -> Result<(), String> {
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 3
        || parts.iter().any(|part| {
            part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
                || part.parse::<u32>().is_err()
        })
    {
        return Err(format!(
            "invalid version {version:?}; expected MAJOR.MINOR.PATCH"
        ));
    }
    Ok(())
}

fn unique_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Visitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map with unique extension identities")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut access: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = access.next_entry::<String, T>()? {
                if entries.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "duplicate identity {key}"
                    )));
                }
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(Visitor(std::marker::PhantomData))
}
