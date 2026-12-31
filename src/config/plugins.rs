//! Plugin manifests and the configuration entries that select their exports.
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
    #[serde(skip)]
    pub component_digest: Option<String>,
    /// How `command` reads and writes messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_module: Option<PathBuf>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, Rule>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub view_schemas: BTreeMap<String, Value>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub adapters: BTreeMap<String, Adapter>,
    #[serde(default)]
    #[serde(deserialize_with = "unique_map")]
    pub reporters: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fetchers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enumerators: Vec<String>,
}
/// The format of a worker's messages.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Encoding {
    /// One line of JSON for each message.
    #[default]
    Json,
    /// `MessagePack` after its length, as four big-endian bytes.
    Msgpack,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provides: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implementation_files: Vec<String>,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// The sets of files that the rule compares. Such a rule has no other inputs.
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub sets: BTreeMap<String, SetInput>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub inputs: BTreeMap<String, FactInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    pub options_schema: Value,
    #[serde(default)]
    pub configurable_inputs: Vec<String>,
}
/// What a file-set rule reads from each file of one set.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewBinding {
    pub provider: String,
    pub options: Value,
    #[serde(deserialize_with = "unique_map")]
    pub roles: BTreeMap<String, FileSet>,
}

/// The files that a configuration puts in one set.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// Globs relative to the configuration's directory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Patterns that may match no members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_files: Vec<String>,
    /// Globs for files and directories that stay out of the set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}
/// Each set of a file-set rule by its name in the manifest.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct FileSets(#[serde(deserialize_with = "unique_map")] pub BTreeMap<String, FileSet>);
/// What the host sends a rule that checks one document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per independently requested input"
)]
pub(crate) struct DocumentInputs {
    pub prose: bool,
    pub source: bool,
    pub comment_spans: bool,
    pub markdown_tree: bool,
    pub front_matter: bool,
    pub data: bool,
    pub references: bool,
    pub declarations: bool,
}
impl DocumentInputs {
    /// Read a `requires` array, which names each input at most once.
    pub(crate) fn parse(requires: &[String]) -> Option<Self> {
        Self::read(requires, false).filter(|inputs| !inputs.comment_spans || inputs.source)
    }

    pub(crate) fn parse_set(requires: &[String]) -> Option<Self> {
        Self::read(requires, true)
    }

    fn read(requires: &[String], set: bool) -> Option<Self> {
        let mut inputs = Self::default();
        for name in requires {
            let input = match name.as_str() {
                "prose" => &mut inputs.prose,
                "source" => &mut inputs.source,
                "data" => &mut inputs.data,
                "markdown_tree@1" => &mut inputs.markdown_tree,
                "comment_spans" if !set => &mut inputs.comment_spans,
                "declarations" if set => &mut inputs.declarations,
                "references" if set => &mut inputs.references,
                "front_matter" => &mut inputs.front_matter,
                _ => return None,
            };
            if std::mem::replace(input, true) {
                return None;
            }
        }
        if inputs.markdown_tree && (!inputs.source || inputs.data) {
            return None;
        }
        (!requires.is_empty()).then_some(inputs)
    }
}
impl Rule {
    /// The document inputs that the rule requires, unless it reads facts or file sets.
    pub(crate) fn document(&self) -> Option<DocumentInputs> {
        DocumentInputs::parse(&self.requires)
    }

    /// Whether the rule compares sets of files.
    pub(crate) fn compares_files(&self) -> bool {
        !self.sets.is_empty()
    }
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
    /// Bounds each call to the plugin, including pipe transfer.
    #[serde(default = "timeout_seconds")]
    pub timeout_seconds: u64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub id: String,
    pub options: Value,
}
pub(crate) fn primary_source() -> String {
    "primary".into()
}
pub(crate) fn source_memory_mib() -> u32 {
    256
}
fn timeout_seconds() -> u64 {
    30
}
pub(crate) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}
pub(crate) fn schema(schema: &Value, value: &Value, name: &str) -> Result<(), String> {
    schema_with_location(schema, value, name, |_, message| message)
}

pub(crate) fn schema_with_location(
    schema: &Value,
    value: &Value,
    name: &str,
    locate: impl FnOnce(&str, String) -> String,
) -> Result<(), String> {
    let validator = jsonschema::validator_for(schema)
        .map_err(|e| format!("{name}: invalid options schema: {e}"))?;
    validator.validate(value).map_err(|e| {
        let path = e.instance_path().as_str();
        let message = if path.is_empty() {
            format!("{name}: invalid options: {e}")
        } else {
            format!("{name}: invalid options at {path}: {e}")
        };
        locate(path, message)
    })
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

pub(crate) fn unique_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Visitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map with unique keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut access: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = access.next_entry::<String, T>()? {
                if entries.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!("duplicate key {key}")));
                }
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(Visitor(std::marker::PhantomData))
}
