//! Validated prepared data shared by native checks and worker dispatch.
use super::{FactEvidence, protocol::InputIdentityCapability as Capability};
use crate::artifacts::{evidence::Snapshot, structured::ScalarValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize, Serialize)]
struct Data {
    capability: Capability,
    snapshot: super::protocol::Snapshot,
    complete: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    source: Option<Source>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    errors: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    outcomes: Option<Vec<super::protocol::ExtractionOutcome>>,
    #[serde(flatten)]
    payload: BTreeMap<String, Value>,
}
#[derive(Deserialize, Serialize)]
struct Source {
    role: String,
    path: std::path::PathBuf,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Passage {
    pub id: String,
    pub text: String,
    pub span: super::protocol::Span,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub confidence: Option<f64>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cell {
    pub id: String,
    pub selector: String,
    pub value: ScalarValue,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub location: Option<super::protocol::FieldLocation>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
    pub id: String,
    pub pointer: String,
    pub fields: BTreeMap<String, String>,
    pub errors: Vec<String>,
}

enum Payload {
    Prose {
        format: String,
        segments: Vec<Passage>,
    },
    Fields {
        fields: Vec<Cell>,
    },
    Records {
        fields: Vec<Cell>,
        records: Vec<Row>,
    },
    Other,
}

pub(crate) struct PreparedFacts {
    data: Data,
    payload: Payload,
    targets: std::collections::BTreeSet<String>,
    identity: String,
    serialized_bytes: usize,
    evidence: BTreeMap<String, FactEvidence>,
}
impl PreparedFacts {
    pub(in crate::plugins) fn new(
        mut wire: Value,
        evidence: BTreeMap<String, FactEvidence>,
    ) -> Result<Self, String> {
        fn take<T: serde::de::DeserializeOwned>(data: &mut Data, key: &str) -> Result<T, String> {
            serde_json::from_value(
                data.payload
                    .remove(key)
                    .ok_or_else(|| format!("missing prepared {key}"))?,
            )
            .map_err(|e| format!("invalid prepared {key}: {e}"))
        }
        #[derive(Deserialize)]
        struct Target {
            id: String,
        }
        wire.as_object_mut()
            .ok_or("invalid prepared facts")?
            .remove("identity");
        let mut data: Data =
            serde_json::from_value(wire).map_err(|e| format!("invalid prepared facts: {e}"))?;
        let payload = match data.capability {
            Capability::OmnicaliberMappedProse1 => Payload::Prose {
                format: take(&mut data, "format")?,
                segments: take(&mut data, "segments")?,
            },
            Capability::OmnicaliberStructuredFields1 => Payload::Fields {
                fields: take(&mut data, "fields")?,
            },
            Capability::OmnicaliberStructuredRecords1 => Payload::Records {
                fields: take(&mut data, "fields")?,
                records: take(&mut data, "records")?,
            },
            _ => Payload::Other,
        };
        let targets = data
            .payload
            .get("nodes")
            .map(|nodes| {
                serde_json::from_value::<Vec<Target>>(nodes.clone())
                    .map(|nodes| nodes.into_iter().map(|node| node.id).collect())
                    .map_err(|e| format!("invalid prepared targets: {e}"))
            })
            .transpose()?
            .unwrap_or_default();
        let mut prepared = Self {
            data,
            payload,
            targets,
            identity: String::new(),
            serialized_bytes: 0,
            evidence,
        };
        prepared.refresh_identity()?;
        Ok(prepared)
    }
    fn refresh_identity(&mut self) -> Result<(), String> {
        let mut wire = self.to_wire();
        wire.as_object_mut()
            .ok_or("invalid prepared facts")?
            .remove("identity");
        let bytes = serde_json::to_vec(&wire).map_err(|e| e.to_string())?;
        self.identity = Snapshot::new(&bytes).digest().into();
        // Counted rather than serialized again, because facts can be large.
        self.serialized_bytes = bytes.len() + ",\"identity\":\"\"".len() + self.identity.len();
        Ok(())
    }
    pub(in crate::plugins) fn bind_source(
        mut self,
        role: &str,
        captured: &Arc<crate::plugins::CapturedSource>,
    ) -> Result<Self, String> {
        self.data.source = Some(Source {
            role: role.into(),
            path: captured.path.clone(),
        });
        for evidence in self.evidence.values_mut() {
            if evidence.source.is_none() {
                evidence.source = Some(Arc::clone(captured));
                evidence.role = role.into();
            }
        }
        self.refresh_identity()?;
        Ok(self)
    }
    pub(in crate::plugins) fn to_wire(&self) -> Value {
        let mut wire = json!(self.data);
        wire["identity"] = json!(self.identity);
        match &self.payload {
            Payload::Prose { format, segments } => {
                wire["format"] = json!(format);
                wire["segments"] = json!(segments);
            }
            Payload::Fields { fields } => {
                wire["fields"] = json!(fields);
            }
            Payload::Records { fields, records } => {
                wire["fields"] = json!(fields);
                wire["records"] = json!(records);
            }
            Payload::Other => {}
        }
        wire
    }
    pub(in crate::plugins) fn to_protocol(
        &self,
    ) -> Result<super::protocol::InputCheckRequestInputsValue, String> {
        use super::protocol::{self, InputCheckRequestInputsValue as Input};
        let bound = self
            .data
            .source
            .as_ref()
            .ok_or("prepared facts have no source")?;
        let source = protocol::SourceIdentity {
            role: bound.role.clone(),
            path: bound
                .path
                .to_str()
                .ok_or("source path is not UTF-8")?
                .into(),
        };
        // Native prepared facts also serve built-in checks. Convert their domain
        // payload at dispatch, with required wire fields checked by generated types.
        macro_rules! input {
            ($name:ident, $capability:literal, $($field:ident: $value:expr),+ $(,)?) => {
                Input::$name(protocol::$name {
                    capability: $capability.into(), source,
                    snapshot: self.data.snapshot.clone(), identity: self.identity.clone(),
                    complete: self.data.complete, $($field: $value,)+
                })
            };
        }
        let errors = || self.data.errors.clone().ok_or("missing prepared errors");
        let outcomes = || {
            self.data
                .outcomes
                .clone()
                .ok_or("missing prepared outcomes")
        };
        Ok(match self.data.capability {
            Capability::OmnicaliberSourceText1 => input!(SourceText, "omnicaliber/source-text@1",
                text: self.wire_field("text")?),
            Capability::OmnicaliberHeadings1 => input!(HeadingFacts, "omnicaliber/headings@1",
                headings: self.wire_field("headings")?),
            Capability::OmnicaliberEmailAddresses1 => {
                input!(EmailAddresses, "omnicaliber/email-addresses@1",
                addresses: self.wire_field("addresses")?, outcomes: outcomes()?)
            }
            Capability::OmnicaliberStructuredFields1 => {
                input!(StructuredFields, "omnicaliber/structured-fields@1",
                fields: self.wire_cells()?)
            }
            Capability::OmnicaliberStructuredRecords1 => {
                input!(StructuredRecords, "omnicaliber/structured-records@1",
                fields: self.wire_cells()?, records: self.structured()?.1.iter().map(protocol::ProjectedRecord::from).collect(),
                selector: self.wire_field("selector")?, errors: errors()?)
            }
            Capability::OmnicaliberMappedProse1 => {
                input!(MappedProse, "omnicaliber/mapped-prose@1",
                format: self.prose()?.0.into(), segments: self.prose()?.1.iter().map(protocol::ProseSegment::from).collect(),
                representation: self.wire_field("representation")?, provider: self.wire_field("provider")?,
                extraction: self.wire_field("extraction")?, outcomes: outcomes()?)
            }
            Capability::OmnicaliberCodeComments1 => {
                input!(CodeComments, "omnicaliber/code-comments@1",
                comments: self.wire_field("comments")?, errors: errors()?)
            }
            Capability::OmnicaliberDeclarations1 => {
                input!(Declarations, "omnicaliber/declarations@1",
                declarations: self.wire_field("declarations")?, errors: errors()?)
            }
            Capability::OmnicaliberRelationships1 => {
                input!(RelationshipFacts, "omnicaliber/relationships@1",
                declarations: self.wire_field("declarations")?, edges: self.wire_field("edges")?,
                nodes: self.wire_field("nodes")?, outcomes: outcomes()?, scope: self.wire_field("scope")?,
                selection: self.wire_field("selection")?)
            }
            Capability::OmnicaliberCodeDependencies1 => {
                input!(DependencyFacts, "omnicaliber/code-dependencies@1",
                coverage: self.wire_field("coverage")?, edges: self.wire_field("edges")?,
                extraction: self.wire_field("extraction")?, nodes: self.wire_field("nodes")?, outcomes: outcomes()?)
            }
            Capability::OmnicaliberCodeDiagnostics1 => {
                input!(CodeDiagnostics, "omnicaliber/code-diagnostics@1",
                coverage: self.wire_field("coverage")?, diagnostics: self.wire_field("diagnostics")?,
                extraction: self.wire_field("extraction")?, outcomes: outcomes()?)
            }
        })
    }
    fn wire_field<T: serde::de::DeserializeOwned>(&self, field: &str) -> Result<T, String> {
        serde_json::from_value(
            self.data
                .payload
                .get(field)
                .ok_or_else(|| format!("missing prepared {field}"))?
                .clone(),
        )
        .map_err(|error| format!("invalid prepared {field}: {error}"))
    }
    fn wire_cells(&self) -> Result<Vec<super::protocol::ScalarField>, String> {
        self.structured()?.0.iter().map(Cell::to_protocol).collect()
    }
    pub(super) fn has_target(&self, target: &str) -> bool {
        self.targets.contains(target)
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn complete(&self) -> bool {
        self.data.complete
    }
    pub(crate) fn serialized_bytes(&self) -> usize {
        self.serialized_bytes
    }
    pub(crate) fn evidence(&self) -> &BTreeMap<String, FactEvidence> {
        &self.evidence
    }
    pub(super) fn capability(&self) -> &Capability {
        &self.data.capability
    }
    pub(super) fn snapshot(&self) -> &super::protocol::Snapshot {
        &self.data.snapshot
    }
    pub(super) fn errors(&self) -> &[String] {
        self.data.errors.as_deref().unwrap_or_default()
    }
    pub(super) fn outcomes(&self) -> &[super::protocol::ExtractionOutcome] {
        self.data.outcomes.as_deref().unwrap_or_default()
    }
    pub(crate) fn prose(&self) -> Result<(&str, &[Passage]), String> {
        match &self.payload {
            Payload::Prose { format, segments } => Ok((format, segments)),
            _ => Err("expected prepared prose".into()),
        }
    }
    pub(crate) fn structured(&self) -> Result<(&[Cell], &[Row]), String> {
        match &self.payload {
            Payload::Fields { fields } => Ok((fields, &[])),
            Payload::Records { fields, records } => Ok((fields, records)),
            _ => Err("expected prepared scalar fields or records".into()),
        }
    }
}

impl Cell {
    fn to_protocol(&self) -> Result<super::protocol::ScalarField, String> {
        Ok(super::protocol::ScalarField {
            id: self.id.clone(),
            selector: self.selector.clone(),
            location: self.location.clone(),
            value: serde_json::from_value(
                serde_json::to_value(&self.value).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?,
        })
    }
}

impl From<&Passage> for super::protocol::ProseSegment {
    fn from(segment: &Passage) -> Self {
        Self {
            id: segment.id.clone(),
            text: segment.text.clone(),
            span: segment.span.clone(),
            confidence: segment.confidence,
        }
    }
}
impl From<&Row> for super::protocol::ProjectedRecord {
    fn from(row: &Row) -> Self {
        Self {
            id: row.id.clone(),
            pointer: row.pointer.clone(),
            errors: row.errors.clone(),
            fields: super::protocol::RecordString(row.fields.clone().into_iter().collect()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    fn scalar() -> Value {
        json!({"capability":"omnicaliber/structured-fields@1", "snapshot":Snapshot::new(b"{}"),
            "complete":true, "fields":[{"id":"missing","selector":"$.missing","value":{"kind":"missing"}}]})
    }

    #[test]
    fn typed_serialization_preserves_payload_digest_and_bounds() {
        let original = scalar();
        let expected = Snapshot::new(&serde_json::to_vec(&original).unwrap());
        let facts = PreparedFacts::new(original.clone(), BTreeMap::new()).unwrap();
        assert_eq!(facts.identity(), expected.digest());
        let mut wire = facts.to_wire();
        assert_eq!(
            facts.serialized_bytes(),
            serde_json::to_vec(&wire).unwrap().len()
        );
        wire.as_object_mut().unwrap().remove("identity");
        assert_eq!(wire, original);
        assert_eq!(facts.structured().unwrap().0[0].value, ScalarValue::Missing);
        assert!(facts.evidence().is_empty());
    }

    #[test]
    fn all_capabilities_serialize_without_changing_projection_identity() {
        let cases = [
            ("source-text", json!({"text":"hi"})),
            (
                "headings",
                json!({"headings":[{"id":"h","scope":"document","text":"Title","top_level":true,"level":1,"span":{"start":0,"end":2}}]}),
            ),
            (
                "email-addresses",
                json!({"addresses":[{"id":"a","address":"a@example.com","form":"text","context":"code","valid":true,"span":{"start":0,"end":2}}],"outcomes":[{"target":"1:1","status":"inconclusive","reason":"dynamic"}]}),
            ),
            (
                "structured-fields",
                json!({"fields":[{"id":"x","selector":"$.x","value":{"kind":"missing"}}]}),
            ),
            (
                "structured-records",
                json!({"fields":[],"records":[{"id":"r","pointer":"/0","fields":{},"errors":["missing value"]}],"selector":"$[*]","errors":[]}),
            ),
            (
                "mapped-prose",
                json!({"format":"md","segments":[{"id":"p","text":"hi","span":{"start":0,"end":2},"confidence":0.8}],"representation":Snapshot::new(b"hi"),"provider":"native","extraction":{"nested":[null,42]},"outcomes":[]}),
            ),
            (
                "code-comments",
                json!({"comments":[],"errors":["parser failed"]}),
            ),
            (
                "relationships",
                json!({"declarations":{},"edges":[],"nodes":[],"outcomes":[],"scope":"project","selection":{"scope":"project","kinds":[]}}),
            ),
            (
                "code-dependencies",
                json!({"coverage":"observed-set","edges":[],"nodes":[],"extraction":{},"outcomes":[{"target":"missing.rs","status":"failed","reason":"unreadable"}]}),
            ),
            (
                "code-diagnostics",
                json!({"coverage":"observed-set","diagnostics":[],"extraction":{},"outcomes":[{"target":"x.rs","status":"inconclusive","reason":"unsupported"}]}),
            ),
        ];
        let mut schema: Value = serde_json::from_str(include_str!(
            "../../../schemas/worker-protocol/worker-protocol-v2.json"
        ))
        .unwrap();
        schema["$ref"] = json!("#/$defs/InputCheckRequest");
        let validator = jsonschema::validator_for(&schema).unwrap();
        for (capability, mut original) in cases {
            original["capability"] = json!(format!("omnicaliber/{capability}@1"));
            original["snapshot"] = json!(Snapshot::new(b"hi"));
            original["source"] = json!({"role":"primary","path":"input.md"});
            original["complete"] = json!(!matches!(
                capability,
                "email-addresses" | "code-comments" | "code-dependencies" | "code-diagnostics"
            ));
            let facts = PreparedFacts::new(original, BTreeMap::new()).unwrap();
            let typed = facts.to_protocol().unwrap();
            assert_eq!(
                serde_json::to_value(&typed).unwrap(),
                facts.to_wire(),
                "{capability}"
            );
            let request = super::super::protocol::InputCheckRequest {
                export: "example".into(),
                protocol: 2,
                request: crate::plugins::requests::UNNUMBERED,
                operation: super::super::protocol::InputCheckRequestOperation::CheckInputs1,
                options: super::super::protocol::RecordUnknown(serde_json::Map::new()),
                plan: None,
                inputs: [("input".into(), typed)].into(),
            };
            let wire = serde_json::to_value(request).unwrap();
            validator.validate(&wire).unwrap();
        }
        let facts = PreparedFacts::new(scalar(), BTreeMap::new()).unwrap();
        assert!(facts.to_protocol().unwrap_err().contains("no source"));
    }

    #[test]
    fn malformed_metadata_and_native_payloads_fail_at_preparation() {
        for (key, bad) in [
            ("complete", Value::Null),
            ("capability", json!("unknown/capability@1")),
            ("snapshot", json!({})),
            (
                "fields",
                json!([{"id":"x","selector":"$.x","value":{"kind":"unknown"}}]),
            ),
            (
                "outcomes",
                json!([{"target":"x","status":"success","reason":"gap"}]),
            ),
            ("errors", json!([42])),
            ("errors", Value::Null),
            ("outcomes", Value::Null),
            ("source", Value::Null),
        ] {
            let mut wire = scalar();
            wire[key] = bad;
            assert!(PreparedFacts::new(wire, BTreeMap::new()).is_err(), "{key}");
        }
        let mut missing = scalar();
        missing.as_object_mut().unwrap().remove("complete");
        assert!(PreparedFacts::new(missing, BTreeMap::new()).is_err());
    }
}
