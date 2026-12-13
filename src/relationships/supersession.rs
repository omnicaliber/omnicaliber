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
    references::{ArtifactRef, ReferenceKind, ReferenceResolver, Resolution},
};

/// Project configuration naming the records whose front matter declares whole
/// supersession.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupersessionDeclaration {
    /// Conceptual type of the records, assigned by deterministic facet signals.
    #[serde(rename = "type")]
    pub conceptual_type: ConceptualType,
    /// Front-matter key whose string value identifies the replacing record.
    pub field: String,
    /// Reference type whose definitions map the field value to a record.
    pub reference_type: String,
}

/// One record of the declared type, as the host read it.
#[derive(Clone, Debug)]
pub struct SupersessionRecord {
    /// The record's project identity.
    pub target: ArtifactRef,
    /// The supersession field: `Ok(None)` when absent, `Err` when the host could
    /// not read it (invalid front matter or a non-string value).
    pub superseded_by: Result<Option<String>, String>,
}

/// Records of one declared type and the supersession edges among them.
#[derive(Clone, Debug, Default)]
pub struct SupersessionOverlay {
    records: BTreeSet<ArtifactRef>,
    /// `(successor, predecessor)` pairs.
    edges: Vec<(ArtifactRef, ArtifactRef)>,
    errors: BTreeMap<ArtifactRef, String>,
}

impl SupersessionOverlay {
    /// Resolve every record's field through `reference_type` definitions. A
    /// field that does not resolve to exactly one record of the type leaves the
    /// record without a successor and records an error against it, so no
    /// reference that reaches it is reported as current.
    #[must_use]
    pub fn build(
        records: Vec<SupersessionRecord>,
        reference_type: &str,
        resolver: &dyn ReferenceResolver,
    ) -> Self {
        let mut overlay = Self {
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
            let kind = ReferenceKind::Symbol {
                reference_type: reference_type.to_owned(),
                id: id.clone(),
                project: None,
            };
            let error = match resolver.resolve(&kind, &record.target) {
                Resolution::Resolved(successor) if overlay.records.contains(&successor) => {
                    overlay.edges.push((successor, record.target));
                    continue;
                }
                Resolution::Resolved(other) => {
                    format!(
                        "supersession value {id:?} names {}, which is not a record of the declared type",
                        other.path
                    )
                }
                Resolution::Directory { path, .. } => {
                    format!("supersession value {id:?} names the directory {path:?}, not a record")
                }
                Resolution::Missing(_) | Resolution::MissingFragment(_) => {
                    format!("supersession value {id:?} names no record")
                }
                Resolution::Ambiguous(targets) => {
                    format!("supersession value {id:?} names {} records", targets.len())
                }
                Resolution::Unavailable(reason) => {
                    format!("supersession value {id:?} cannot be resolved: {reason}")
                }
            };
            overlay.errors.insert(record.target, error);
        }
        overlay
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
        self.errors.get(target).map(String::as_str)
    }

    /// A graph builder holding every record and supersession edge, to which a
    /// rule adds one referring document's reference edges.
    #[must_use]
    pub fn builder(&self) -> RelationshipGraphBuilder {
        let mut builder = RelationshipGraphBuilder::new();
        for record in &self.records {
            builder.node(NodeRef::artifact(record.clone()));
        }
        for (successor, predecessor) in &self.edges {
            builder.edge(
                NodeRef::artifact(successor.clone()),
                NodeRef::artifact(predecessor.clone()),
                EdgeKind::SUPERSEDES,
                None,
            );
        }
        builder
    }
}
