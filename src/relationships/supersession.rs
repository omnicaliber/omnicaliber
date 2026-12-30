//! Whole supersession declared in typed artifacts' front matter, as a project
//! relationship overlay (ADR 0050).
//!
//! The host decides which artifacts are records of a declared conceptual type
//! and reads each record's supersession field. This module resolves those field
//! values to records and keeps the resulting `core.supersedes` edges as data.
//! Rules add a referring document's references and evaluate the graph.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{EdgeKind, NodeRef, RelationshipGraphBuilder};
use crate::{
    facet::ConceptualType,
    references::{ArtifactRef, ReferenceIndex, ReferenceKind, ReferenceResolver, Resolution},
};

/// Project configuration naming the records whose front matter declares whole
/// supersession.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupersessionDeclaration {
    /// Conceptual type of the records, assigned by deterministic facet signals.
    #[serde(rename = "type")]
    pub conceptual_type: ConceptualType,
    /// Front-matter key whose value identifies the replacing record.
    pub field: String,
    /// Reference type whose definitions map the field value to a record.
    pub reference_type: String,
}

/// A record identifier in a supersession field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplacementId {
    /// Matches only the same identifier.
    Exact(String),
    /// Decimal digits as written, without quotation marks. Matches every
    /// identifier that differs only in leading zeros.
    Number(String),
}

impl ReplacementId {
    fn resolve(
        &self,
        reference_type: &str,
        index: &ReferenceIndex,
        from: &ArtifactRef,
    ) -> Resolution {
        match self {
            Self::Exact(id) => index.resolve(
                &ReferenceKind::Symbol {
                    reference_type: reference_type.to_owned(),
                    id: id.clone(),
                    project: None,
                },
                from,
            ),
            Self::Number(digits) => index.resolve_number(reference_type, digits, from),
        }
    }
}

impl std::fmt::Display for ReplacementId {
    /// Quotes only an exact identifier, so a message shows which form was read.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exact(id) => write!(formatter, "{id:?}"),
            Self::Number(digits) => formatter.write_str(digits),
        }
    }
}

/// One record of the declared type, as the host read it.
#[derive(Clone, Debug)]
pub struct SupersessionRecord {
    /// The record's project identity.
    pub target: ArtifactRef,
    /// The supersession field: `Ok(None)` when absent, `Err` when the host could
    /// not read it (invalid front matter or a value that isn't one identifier).
    pub superseded_by: Result<Option<ReplacementId>, String>,
}

/// Records of one declared type and the supersession edges among them.
#[derive(Clone, Debug, Default)]
pub struct SupersessionOverlay {
    records: BTreeSet<ArtifactRef>,
    /// `(successor, predecessor)` pairs.
    edges: Vec<(ArtifactRef, ArtifactRef)>,
    errors: BTreeMap<ArtifactRef, String>,
    unavailable: BTreeMap<ArtifactRef, String>,
    cycles: BTreeSet<ArtifactRef>,
    /// Configured field that holds the replacement identifier.
    pub field: String,
}

impl SupersessionOverlay {
    /// Resolve every record's field through `reference_type` definitions. A
    /// field that does not resolve to exactly one record of the type leaves the
    /// record without a successor and records an error against it, so no
    /// reference that reaches it is reported as current.
    #[must_use]
    pub fn build(
        records: Vec<SupersessionRecord>,
        declaration: &SupersessionDeclaration,
        index: &ReferenceIndex,
    ) -> Self {
        let mut overlay = Self {
            field: declaration.field.clone(),
            records: records.iter().map(|record| record.target.clone()).collect(),
            ..Self::default()
        };
        for record in records {
            let id = match record.superseded_by {
                Ok(None) => continue,
                Ok(Some(id)) => id,
                Err(error) => {
                    overlay.errors.insert(record.target, error);
                    continue;
                }
            };
            let error = match id.resolve(&declaration.reference_type, index, &record.target) {
                Resolution::Resolved(successor) if overlay.records.contains(&successor) => {
                    overlay.edges.push((successor, record.target));
                    continue;
                }
                Resolution::Resolved(other) => {
                    format!(
                        "supersession value {id} names {}, which is not a record of the declared type",
                        other.path
                    )
                }
                Resolution::Directory { path, .. } => {
                    format!("supersession value {id} names the directory {path:?}, not a record")
                }
                Resolution::Missing(_) | Resolution::MissingFragment(_) => {
                    format!("supersession value {id} names no record")
                }
                Resolution::Ambiguous(targets) => {
                    let paths: Vec<_> = targets.iter().map(|t| t.path.as_str()).collect();
                    format!(
                        "supersession value {id} is ambiguous: it names {}",
                        paths.join(", ")
                    )
                }
                Resolution::Unavailable(reason) => {
                    overlay.unavailable.insert(
                        record.target,
                        format!("supersession value {id} cannot be resolved: {reason}"),
                    );
                    continue;
                }
            };
            overlay.errors.insert(record.target, error);
        }
        // Only records inside a cycle declare cyclic edges. A chain that
        // leads into the cycle can still have a valid first step.
        let graph = overlay.builder().build().graph;
        for component in petgraph::algo::kosaraju_scc(&graph) {
            for &node in &component {
                if component.len() > 1 || graph.contains_edge(node, node) {
                    overlay.cycles.insert(graph[node].artifact.clone());
                }
            }
        }
        overlay
    }

    /// The declaration's defect, or a failure to determine its validity.
    ///
    /// # Errors
    /// Returns the resolver's reason when it lacked evidence.
    pub fn declaration_error(&self, target: &ArtifactRef) -> Result<Option<&str>, &str> {
        if let Some(reason) = self.unavailable.get(target) {
            return Err(reason);
        }
        if self.cycles.contains(target) {
            return Ok(Some("replacement creates a supersession cycle"));
        }
        Ok(self.error(target))
    }

    /// Whether `target` is a record of the declared type.
    #[must_use]
    pub fn contains(&self, target: &ArtifactRef) -> bool {
        self.records.contains(target)
    }

    /// Why `target`'s replacement is unknown, when its field could not be read
    /// or resolved. Such a record has no outgoing supersession edge, so a chain
    /// that reaches it always ends there.
    #[must_use]
    pub fn error(&self, target: &ArtifactRef) -> Option<&str> {
        self.errors
            .get(target)
            .or_else(|| self.unavailable.get(target))
            .map(String::as_str)
    }

    /// A graph builder holding every record and supersession edge, to which a
    /// rule adds one referring document's reference edges.
    #[must_use]
    pub fn builder(&self) -> RelationshipGraphBuilder {
        let mut builder = RelationshipGraphBuilder::new();
        for record in &self.records {
            builder.add_node(NodeRef::artifact(record.clone()));
        }
        for (successor, predecessor) in &self.edges {
            builder.add_edge(
                NodeRef::artifact(successor.clone()),
                NodeRef::artifact(predecessor.clone()),
                EdgeKind::SUPERSEDES,
                None,
            );
        }
        builder
    }
}
