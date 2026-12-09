//! Bounded, snapshot-local records from an explicitly captured JSON inventory.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Declaration {
    pub kind: String,
    pub owner: String,
    pub revision: String,
    pub source_role: String,
    pub target_role: String,
    pub attributes_schema: Value,
    pub assertion_shape: String,
    pub coverage_contract: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub scope: String,
    pub kinds: Vec<String>,
}
impl Request {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.scope.is_empty()
            || self.scope.len() > 256
            || self.kinds.is_empty()
            || self.kinds.len() > 128
        {
            return Err("graph requests need a bounded scope and 1..128 kinds".into());
        }
        let mut seen = BTreeSet::new();
        for kind in &self.kinds {
            validate_kind(kind)?;
            if !seen.insert(kind) {
                return Err("duplicate requested kind".into());
            }
        }
        Ok(())
    }
}
fn validate_kind(kind: &str) -> Result<(), String> {
    if kind.len() > 128
        || kind.split('.').count() < 2
        || !kind.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
    {
        return Err("invalid relationship kind".into());
    }
    if kind.starts_with("core.") && kind != "core.covers" {
        return Err("inventory producer supports only core.covers among core kinds".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    scope: String,
    complete: bool,
    #[serde(deserialize_with = "bounded::<_, _, 128>")]
    declarations: Vec<Declaration>,
    #[serde(deserialize_with = "bounded::<_, _, 10000>")]
    requirements: Vec<Requirement>,
    #[serde(deserialize_with = "bounded::<_, _, 10000>")]
    verifications: Vec<Verification>,
    #[serde(deserialize_with = "bounded::<_, _, 50000>")]
    links: Vec<Link>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verification {
    id: String,
    approved: bool,
    reviewer: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    verification: String,
    requirement: String,
    kind: String,
}

pub(crate) struct Projection {
    pub wire: Value,
    pub selectors: BTreeMap<String, String>,
}

pub(crate) fn declarations(
    declared: &[Declaration],
) -> Result<BTreeMap<String, &Declaration>, String> {
    let mut declarations = BTreeMap::new();
    for declaration in declared {
        validate_kind(&declaration.kind)?;
        if !declaration
            .kind
            .starts_with(&format!("{}.", declaration.owner))
            || declaration.revision.is_empty()
            || !declaration.attributes_schema.is_object()
            || declaration.source_role != "verification"
            || declaration.target_role != "requirement"
            || declaration.assertion_shape != "json-pointer"
            || declaration.coverage_contract != "explicit-inventory"
        {
            return Err("unsupported relationship declaration contract".into());
        }
        jsonschema::validator_for(&declaration.attributes_schema).map_err(|e| e.to_string())?;
        if let Some(previous) = declarations.insert(declaration.kind.clone(), declaration)
            && previous != declaration
        {
            return Err(format!("conflicting declaration for {}", declaration.kind));
        }
    }
    Ok(declarations)
}

fn parse(source: &str) -> Result<Inventory, String> {
    // Bound the serialized inventory before materializing its records.
    if source.len() > 8 * 1_048_576 {
        return Err("graph inventory exceeds 8 MiB".into());
    }
    let inventory: Inventory =
        serde_json::from_str(source).map_err(|e| format!("invalid relationship inventory: {e}"))?;
    if inventory
        .requirements
        .len()
        .saturating_add(inventory.verifications.len())
        > 10_000
        || inventory.links.len() > 50_000
    {
        return Err("graph exceeds 10000 nodes or 50000 edge occurrences".into());
    }
    Ok(inventory)
}

/// No filesystem access: every assertion refers to this inventory capture.
pub(crate) fn project(
    source: &str,
    request: &Request,
    cancelled: &dyn Fn() -> bool,
) -> Result<Projection, String> {
    if cancelled() {
        return Err("cancelled".into());
    }
    request.validate()?;
    let inventory = parse(source)?;
    if inventory.scope != request.scope {
        return Err("graph scope mismatch".into());
    }
    let declarations = declarations(&inventory.declarations)?;
    for kind in &request.kinds {
        if !declarations.contains_key(kind) {
            return Err(format!("unregistered relationship kind {kind}"));
        }
    }
    let validators = declarations
        .values()
        .map(|d| jsonschema::validator_for(&d.attributes_schema).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let NodeFacts {
        mut nodes,
        mut selectors,
    } = build_nodes(&inventory, &validators, cancelled)?;
    let requirements: BTreeSet<_> = inventory.requirements.iter().map(|r| &r.id).collect();
    let verifications: BTreeSet<_> = inventory.verifications.iter().map(|r| &r.id).collect();
    let mut edges = Vec::new();
    let mut outcomes = Vec::new();
    let mut incomplete = BTreeSet::new();
    for (index, link) in inventory.links.iter().enumerate() {
        if cancelled() {
            return Err("cancelled".into());
        }
        let target = format!("links-{index}");
        selectors.insert(target.clone(), format!("/links/{index}"));
        if !requirements.contains(&link.requirement)
            || !verifications.contains(&link.verification)
            || !declarations.contains_key(&link.kind)
        {
            incomplete.insert(link.requirement.clone());
            outcomes.push(serde_json::json!({"target":target,"status":"failed","reason":"unregistered endpoint or kind"}));
            continue;
        }
        if request.kinds.contains(&link.kind) {
            edges.push(serde_json::json!({"source":link.verification,"target":link.requirement,"kind":link.kind,"evidence":target}));
        }
    }
    for node in &mut nodes {
        node["absence_complete"] = serde_json::json!(
            inventory.complete && !incomplete.contains(node["id"].as_str().unwrap_or_default())
        );
    }
    let complete = inventory.complete && outcomes.is_empty();
    Ok(Projection {
        wire: serde_json::json!({"capability":"omnicaliber/relationships@1","scope":inventory.scope,
        "selection":request,"complete":complete,"declarations":declarations,"nodes":nodes,"edges":edges,"outcomes":outcomes}),
        selectors,
    })
}

struct NodeFacts {
    nodes: Vec<Value>,
    selectors: BTreeMap<String, String>,
}
fn build_nodes(
    inventory: &Inventory,
    validators: &[jsonschema::Validator],
    cancelled: &dyn Fn() -> bool,
) -> Result<NodeFacts, String> {
    let mut ids = BTreeSet::new();
    let mut selectors = BTreeMap::new();
    let mut nodes = Vec::new();
    for (role, records) in [
        (
            "requirement",
            inventory
                .requirements
                .iter()
                .map(|r| (&r.id, serde_json::json!({})))
                .collect::<Vec<_>>(),
        ),
        (
            "verification",
            inventory
                .verifications
                .iter()
                .map(|r| {
                    (
                        &r.id,
                        serde_json::json!({"approved":r.approved,"reviewer":r.reviewer}),
                    )
                })
                .collect(),
        ),
    ] {
        let collection = if role == "requirement" {
            "requirements"
        } else {
            "verifications"
        };
        for (index, (id, attributes)) in records.into_iter().enumerate() {
            if cancelled() {
                return Err("cancelled".into());
            }
            if id.is_empty() || id.len() > 256 || !ids.insert(id.clone()) {
                return Err("empty, oversized, or duplicate graph node ID".into());
            }
            let evidence = format!("{collection}-{index}");
            if role == "verification" {
                for validator in validators {
                    validator
                        .validate(&attributes)
                        .map_err(|e| format!("invalid producer attributes: {e}"))?;
                }
            }
            selectors.insert(evidence.clone(), format!("/{collection}/{index}"));
            nodes.push(serde_json::json!({"id":id,"role":role,"attributes":attributes,"evidence":evidence}));
        }
    }
    Ok(NodeFacts { nodes, selectors })
}

fn bounded<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    struct Visitor<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> serde::de::Visitor<'de> for Visitor<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "at most {N} records")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut records = Vec::new();
            while records.len() < N {
                let Some(record) = sequence.next_element()? else {
                    return Ok(records);
                };
                records.push(record);
            }
            if sequence.next_element::<serde::de::IgnoredAny>()?.is_some() {
                return Err(serde::de::Error::custom(format!(
                    "graph exceeds {N} records"
                )));
            }
            Ok(records)
        }
    }
    deserializer.deserialize_seq(Visitor::<T, N>(std::marker::PhantomData))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../examples/plugins/coverage-inventory.json"
        ))
        .unwrap()
    }
    fn request() -> Request {
        Request {
            scope: "requirements".into(),
            kinds: vec!["acme.verifies".into()],
        }
    }
    fn read(value: &Value) -> Result<Projection, String> {
        project(&value.to_string(), &request(), &|| false)
    }

    #[test]
    fn cancellation_interrupts_projection_construction() {
        let calls = std::cell::Cell::new(0);
        let cancelled = || {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        };
        assert_eq!(
            project(&fixture().to_string(), &request(), &cancelled)
                .err()
                .unwrap(),
            "cancelled"
        );
    }

    #[test]
    fn isolated_nodes_duplicates_and_partial_scopes_are_preserved() {
        let mut value = fixture();
        let duplicate = value["links"][0].clone();
        value["links"].as_array_mut().unwrap().push(duplicate);
        let graph = read(&value).unwrap().wire;
        assert_eq!(graph["edges"].as_array().unwrap().len(), 2);
        assert_eq!(graph["nodes"].as_array().unwrap().len(), 3);
        assert_ne!(graph["edges"][0]["evidence"], graph["edges"][1]["evidence"]);
        value["complete"] = Value::Bool(false);
        assert_eq!(
            read(&value).unwrap().wire["nodes"][0]["absence_complete"],
            false
        );
        value["links"] = serde_json::json!([]);
        value["verifications"] = serde_json::json!([]);
        value["complete"] = Value::Bool(true);
        assert_eq!(
            read(&value).unwrap().wire["nodes"][1]["absence_complete"],
            true
        );
    }

    #[test]
    fn rejects_unknown_kinds_conflicts_scopes_and_duplicate_ids() {
        let mut value = fixture();
        let mut conflict = value["declarations"][0].clone();
        conflict["revision"] = serde_json::json!("2");
        value["declarations"].as_array_mut().unwrap().push(conflict);
        assert!(read(&value).err().unwrap().contains("conflicting"));
        value = fixture();
        value["declarations"] = serde_json::json!([]);
        assert!(read(&value).err().unwrap().contains("unregistered"));
        value = fixture();
        value["scope"] = serde_json::json!("elsewhere");
        assert!(read(&value).err().unwrap().contains("scope"));
        value = fixture();
        value["requirements"][1]["id"] = value["requirements"][0]["id"].clone();
        assert!(read(&value).err().unwrap().contains("duplicate"));
    }

    #[test]
    fn invalid_links_preserve_other_targets_without_authorizing_absence() {
        let mut value = fixture();
        value["links"][0]["verification"] = serde_json::json!("unregistered");
        let graph = read(&value).unwrap().wire;
        assert_eq!(graph["outcomes"][0]["status"], "failed");
        assert_eq!(graph["nodes"][0]["absence_complete"], false);
        assert_eq!(graph["nodes"][1]["absence_complete"], true);
        assert_eq!(graph["complete"], false);
    }

    #[test]
    fn resource_limits_reject_instead_of_truncating() {
        let mut value = fixture();
        value["links"] = Value::Array(vec![value["links"][0].clone(); 50_001]);
        assert!(read(&value).err().unwrap().contains("50000"));
        assert!(
            project(&" ".repeat(8 * 1_048_576 + 1), &request(), &|| false)
                .err()
                .unwrap()
                .contains("8 MiB")
        );
        value = fixture();
        value["requirements"] = Value::Array(
            (0..10_001)
                .map(|i| serde_json::json!({"id":format!("r-{i}")}))
                .collect(),
        );
        assert!(read(&value).err().unwrap().contains("10000"));
    }
}
