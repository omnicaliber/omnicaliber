//! Derived, immutable relationship overlay over artifact snapshots.
//!
//! Most checks are keyed to a single span. A *relationship* rule is keyed to how
//! two or more fragments relate: a spec references an ADR, one ADR supersedes
//! another, a requirement is covered by a test. The
//! cross-fragment research
//! argues this capability must be first-class in the data model rather than
//! bolted onto a per-fragment loop, and [ADR 0016](../docs/decisions/0016-relationship-overlay.md)
//! records the choice of an in-memory [`petgraph`] directed graph as the
//! substrate.
//!
//! This module is the host-side overlay: the host assembles typed edges between
//! snapshot-qualified [`NodeRef`]s, then rules query the overlay declaratively.
//! Named workers may traverse bounded inventory projections in ordinary code.
//! The host validates their scope and evidence before invocation.
//!
//! [`petgraph`] is an implementation detail. The public surface uses this
//! module's own [`Direction`] rather than re-exporting petgraph's, so the
//! substrate can change without a breaking API change.
//!
//! The overlay is built once and then immutable, consistent with the snapshot
//! immutability of [ADR 0002](../docs/decisions/0002-source-snapshots.md):
//! edges anchor to original-source byte spans, and node identity is
//! snapshot-local.
//!
//! ```
//! use omnicaliber_core::references::ArtifactRef;
//! use omnicaliber_core::relationships::{Direction, EdgeKind, NodeRef, RelationshipGraph};
//!
//! fn adr(path: &str) -> NodeRef {
//!     NodeRef::artifact(ArtifactRef {
//!         project: "docs".into(),
//!         path: path.into(),
//!         revision: "r1".into(),
//!     })
//! }
//!
//! // 0005 supersedes 0003; a spec still references the superseded 0003.
//! let mut overlay = RelationshipGraph::builder();
//! overlay.add_edge(adr("decisions/0005.md"), adr("decisions/0003.md"), EdgeKind::SUPERSEDES, None);
//! overlay.add_edge(adr("spec.md"), adr("decisions/0003.md"), EdgeKind::REFERENCES, Some(10..24));
//! let overlay = overlay.build();
//!
//! // Rules walk the reference edges and follow each target's supersession
//! // chain to its current head. Each edge keeps the occurrence's anchor.
//! let reference = overlay.edges(&EdgeKind::REFERENCES).next().unwrap();
//! assert_eq!(reference.source, &adr("spec.md"));
//! assert_eq!(reference.anchor, Some(&(10..24)));
//! let head = overlay
//!     .chain_head(reference.target, &EdgeKind::SUPERSEDES, Direction::Incoming)
//!     .unwrap();
//! assert_eq!(head, adr("decisions/0005.md"));
//! ```

pub(crate) mod inventory;
pub mod supersession;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

use petgraph::Direction as PetDirection;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;

use crate::artifacts::markdown::NodeId;
use crate::references::ArtifactRef;

/// A node in the overlay, identified by its artifact snapshot and, optionally,
/// a fragment within that snapshot.
///
/// Node ids belong to a single snapshot ([ADR 0002](../docs/decisions/0002-source-snapshots.md)),
/// so a cross-artifact edge endpoint is the artifact identity plus an optional
/// snapshot-local [`NodeId`]. `fragment` is `None` when the whole artifact is the
/// endpoint, as with document-level ADR supersession.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeRef {
    /// Identity and revision of the artifact snapshot this node belongs to.
    pub artifact: ArtifactRef,
    /// Snapshot-local fragment id, or `None` for the artifact as a whole.
    pub fragment: Option<NodeId>,
}

impl NodeRef {
    /// A reference to an artifact snapshot as a whole.
    #[must_use]
    pub const fn artifact(artifact: ArtifactRef) -> Self {
        Self {
            artifact,
            fragment: None,
        }
    }

    /// A reference to one fragment within an artifact snapshot.
    #[must_use]
    pub const fn fragment(artifact: ArtifactRef, fragment: NodeId) -> Self {
        Self {
            artifact,
            fragment: Some(fragment),
        }
    }
}

/// The kind of relationship an edge records, as a namespaced identifier.
///
/// The vocabulary is **open**: the built-in constants below are well-known
/// kinds, and a semantic overlay generator may declare its own with
/// [`EdgeKind::new`], exactly as semantic concepts are provider-declared (the
/// composable-rules survey
/// and its OpenTelemetry/SHACL/Vale precedents). A closed enum would let only
/// this crate add kinds; a provider could not contribute `acme.covers`.
///
/// Kinds should be namespaced to avoid collision. First-party kinds use the
/// reserved `core.` namespace; providers should use their own
/// (for example reverse-DNS or `vendor.kind`). The identifier is compared
/// whole, so `core.supersedes` and `acme.supersedes` are distinct kinds.
/// Until namespace governance lands (deferred to the follow-on ADR), avoiding
/// collisions and missing namespaces is the caller's responsibility: a mistyped
/// kind silently fails to match rather than erroring.
///
/// Direction is **not** a property of the kind: the newer-to-older orientation
/// of a supersession edge is a convention the edge builder follows, and the
/// caller picks which way to traverse with [`Direction`]. That keeps traversal
/// uniform across built-in and provider-declared kinds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeKind(Cow<'static, str>);

impl EdgeKind {
    /// `a --core.supersedes--> b`: node `a` replaces node `b`. The newer node
    /// points at the older one by convention, so the current version of a chain
    /// is reached by following [`Direction::Incoming`] edges of this kind to the
    /// node with no further predecessor.
    pub const SUPERSEDES: Self = Self(Cow::Borrowed("core.supersedes"));

    /// `a --core.references--> b`: node `a` points at node `b` (a link,
    /// citation, or symbolic reference). The edge anchors to the referring
    /// occurrence's span in `a`'s snapshot.
    pub const REFERENCES: Self = Self(Cow::Borrowed("core.references"));

    /// `a --core.covers--> b`: node `a` covers node `b` (a test covers a
    /// requirement, an ADR covers a spec). The current ADR of a covered node is
    /// reached by following [`Direction::Incoming`] edges of this kind. Whether a
    /// node is covered at all is the one-hop existence question an absence rule
    /// asks.
    pub const COVERS: Self = Self(Cow::Borrowed("core.covers"));

    /// Declare an edge kind from a namespaced identifier. Accepts a `'static`
    /// string for zero-allocation built-in and static-provider kinds, or an
    /// owned `String` for kinds computed at runtime.
    #[must_use]
    pub fn new(identifier: impl Into<Cow<'static, str>>) -> Self {
        Self(identifier.into())
    }

    /// The namespaced identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which way to traverse edges of a given [`EdgeKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Follow edges in their stored direction, from source to target.
    Outgoing,
    /// Follow edges against their stored direction, from target to source.
    Incoming,
}

impl Direction {
    const fn to_petgraph(self) -> PetDirection {
        match self {
            Self::Outgoing => PetDirection::Outgoing,
            Self::Incoming => PetDirection::Incoming,
        }
    }
}

/// An edge's kind and its anchor in the source node's snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edge {
    kind: EdgeKind,
    anchor: Option<Range<usize>>,
}

/// Why a relationship query could not be evaluated.
///
/// A malformed chain is itself a condition a rule may report, so these are
/// surfaced rather than silently collapsed (the research's "a wrong edge is a
/// silent wrong finding" caution).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RelationshipError {
    /// The starting node is not present in the overlay.
    MissingTarget(NodeRef),
    /// Following the chain revisited a node, so it contains a cycle.
    Cycle(NodeRef),
    /// A node had more than one distinct neighbor in the traversal direction, so the
    /// terminal node is ambiguous (for example, two ADRs that each claim to
    /// supersede the same one).
    Ambiguous(NodeRef),
}

impl fmt::Display for RelationshipError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTarget(node) => {
                write!(
                    formatter,
                    "target {}:{}@{} fragment {:?} is not registered in the overlay",
                    node.artifact.project,
                    node.artifact.path,
                    node.artifact.revision,
                    node.fragment
                )
            }
            Self::Cycle(node) => {
                write!(
                    formatter,
                    "relationship chain cycles at {}",
                    node.artifact.path
                )
            }
            Self::Ambiguous(node) => write!(
                formatter,
                "relationship chain forks at {}",
                node.artifact.path
            ),
        }
    }
}

impl std::error::Error for RelationshipError {}

/// Builds an immutable [`RelationshipGraph`]. Endpoints are deduplicated by
/// identity, so adding the same node or edge twice is idempotent in identity
/// (edge weights still accumulate as parallel edges only when added repeatedly).
#[derive(Debug, Default)]
pub struct RelationshipGraphBuilder {
    graph: DiGraph<NodeRef, Edge>,
    index: BTreeMap<NodeRef, NodeIndex>,
    complete: bool,
}

impl RelationshipGraphBuilder {
    /// A new, empty builder whose overlay is marked incomplete.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare whether every artifact in the analyzed scope is present.
    ///
    /// An incomplete overlay can prove a relationship exists but never that one
    /// is absent, so a rule making an absence claim must consult
    /// [`RelationshipGraph::is_complete`]. Mirrors the `complete` flag on a
    /// reference [`crate::references::Scope`]. The host must account for all inputs
    /// required by the selector's dependency scope and register query targets,
    /// including isolated nodes. This flag does not extend the inventory.
    #[must_use]
    pub const fn complete(mut self, complete: bool) -> Self {
        self.complete = complete;
        self
    }

    /// Insert a node if absent, returning its index.
    fn intern(&mut self, node: NodeRef) -> NodeIndex {
        if let Some(index) = self.index.get(&node) {
            return *index;
        }
        let index = self.graph.add_node(node.clone());
        self.index.insert(node, index);
        index
    }

    /// Add a standalone node to the overlay.
    pub fn add_node(&mut self, node: NodeRef) {
        self.intern(node);
    }

    /// Add a typed edge, interning both endpoints. `anchor` is the byte span of
    /// the relationship in `from`'s source snapshot, when the edge has one.
    pub fn add_edge(
        &mut self,
        from: NodeRef,
        to: NodeRef,
        kind: EdgeKind,
        anchor: Option<Range<usize>>,
    ) {
        let from = self.intern(from);
        let to = self.intern(to);
        self.graph.add_edge(from, to, Edge { kind, anchor });
    }

    /// Freeze the builder into an immutable overlay.
    #[must_use]
    pub fn build(self) -> RelationshipGraph {
        RelationshipGraph {
            graph: self.graph,
            index: self.index,
            complete: self.complete,
        }
    }
}

/// One edge of a [`RelationshipGraph`], as returned by
/// [`RelationshipGraph::edges`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationshipEdge<'graph> {
    /// The node the edge leaves.
    pub source: &'graph NodeRef,
    /// The node the edge enters.
    pub target: &'graph NodeRef,
    /// The span in `source`'s snapshot that the edge anchors to, if recorded.
    pub anchor: Option<&'graph Range<usize>>,
}

/// An immutable overlay of typed relationships between snapshot-qualified nodes.
///
/// Queries are read-only and declarative: callers name a relation and a
/// direction, and the overlay resolves it. There are two primitives: one-hop
/// [`neighbors`](RelationshipGraph::neighbors) (the existence check behind
/// reference resolution) and transitive [`chain_head`](RelationshipGraph::chain_head)
/// (the multi-hop closure behind supersession chains).
#[derive(Debug)]
pub struct RelationshipGraph {
    graph: DiGraph<NodeRef, Edge>,
    index: BTreeMap<NodeRef, NodeIndex>,
    complete: bool,
}

impl RelationshipGraph {
    /// Start building an overlay.
    #[must_use]
    pub fn builder() -> RelationshipGraphBuilder {
        RelationshipGraphBuilder::new()
    }

    /// Whether every artifact in the analyzed scope is present. See
    /// [`RelationshipGraphBuilder::complete`].
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// Every edge of `kind`, in insertion order. Parallel edges each appear,
    /// with their own anchors.
    pub fn edges<'graph>(
        &'graph self,
        kind: &'graph EdgeKind,
    ) -> impl Iterator<Item = RelationshipEdge<'graph>> + 'graph {
        self.graph
            .edge_references()
            .filter(move |edge| &edge.weight().kind == kind)
            .map(|edge| RelationshipEdge {
                source: &self.graph[edge.source()],
                target: &self.graph[edge.target()],
                anchor: edge.weight().anchor.as_ref(),
            })
    }

    /// Whether the overlay contains this node.
    #[must_use]
    pub fn contains(&self, node: &NodeRef) -> bool {
        self.index.contains_key(node)
    }

    /// Nodes reachable from `node` by a single edge of `kind` in `direction`.
    ///
    /// This is the one-hop existence primitive: "does a related node of this
    /// kind exist?" Returns an empty vector for a registered node with no such
    /// neighbor. Returns one entry per matching edge, so parallel edges repeat
    /// the same node. Order is unspecified.
    ///
    /// # Errors
    /// Returns [`RelationshipError::MissingTarget`] for an unregistered node.
    pub fn neighbors(
        &self,
        node: &NodeRef,
        kind: &EdgeKind,
        direction: Direction,
    ) -> Result<Vec<&NodeRef>, RelationshipError> {
        let Some(&start) = self.index.get(node) else {
            return Err(RelationshipError::MissingTarget(node.clone()));
        };
        Ok(self
            .step(start, kind, direction)
            .into_iter()
            .filter_map(|index| self.graph.node_weight(index))
            .collect())
    }

    /// Neighbor indices of `start` by one edge of `kind` in `direction`.
    fn step(&self, start: NodeIndex, kind: &EdgeKind, direction: Direction) -> Vec<NodeIndex> {
        let petgraph_direction = direction.to_petgraph();
        self.graph
            .edges_directed(start, petgraph_direction)
            .filter(|edge| &edge.weight().kind == kind)
            .map(|edge| match direction {
                Direction::Outgoing => edge.target(),
                Direction::Incoming => edge.source(),
            })
            .collect()
    }

    /// Follow `kind` edges in `direction` from `start` to the single terminal
    /// node of the chain.
    ///
    /// This is the multi-hop closure primitive. For ADR supersession, the
    /// current version of a referenced ADR is
    /// `chain_head(adr, &EdgeKind::SUPERSEDES, Direction::Incoming)`. A node with
    /// no further neighbor is the terminal node and is returned as-is (a node
    /// that supersedes nothing is its own current version).
    ///
    /// # Errors
    /// Returns [`RelationshipError::MissingTarget`] if `start` is absent,
    /// [`RelationshipError::Cycle`] if the chain revisits a node, and
    /// [`RelationshipError::Ambiguous`] if a node has more than one distinct neighbor
    /// in `direction`. Parallel edges to the same neighbor count as one successor.
    pub fn chain_head(
        &self,
        start: &NodeRef,
        kind: &EdgeKind,
        direction: Direction,
    ) -> Result<NodeRef, RelationshipError> {
        let Some(&first) = self.index.get(start) else {
            return Err(RelationshipError::MissingTarget(start.clone()));
        };
        let mut visited = BTreeSet::new();
        visited.insert(first);
        let mut current = first;
        loop {
            let mut next = self.step(current, kind, direction);
            next.sort_unstable();
            next.dedup();
            match next.len() {
                0 => {
                    return self
                        .graph
                        .node_weight(current)
                        .cloned()
                        .ok_or_else(|| RelationshipError::MissingTarget(start.clone()));
                }
                1 => {
                    let step = next.remove(0);
                    if !visited.insert(step) {
                        let at = self.graph.node_weight(step).cloned();
                        return Err(RelationshipError::Cycle(
                            at.unwrap_or_else(|| start.clone()),
                        ));
                    }
                    current = step;
                }
                _ => {
                    let at = self.graph.node_weight(current).cloned();
                    return Err(RelationshipError::Ambiguous(
                        at.unwrap_or_else(|| start.clone()),
                    ));
                }
            }
        }
    }

    /// Resolve a declared [`RelationshipSelector`] for `target` into the context
    /// handed to a rule.
    ///
    /// This is the host-resolved contract of
    /// [ADR 0022](../docs/decisions/0022-relationship-check-contract.md): a
    /// rule *names* the relation it needs and the host resolves it against the
    /// overlay before the rule runs, preserving [ADR 0008](../docs/decisions/0008-worker-plugins.md)
    /// process isolation. The returned [`ResolvedContext`] carries the resolved
    /// related nodes, any malformed-chain errors surfaced rather than swallowed,
    /// and the overlay's completeness signal.
    ///
    /// # Errors
    /// Returns [`RelationshipError::MissingTarget`] unless the exact target is registered.
    pub fn resolve(
        &self,
        target: &NodeRef,
        selector: &RelationshipSelector,
    ) -> Result<ResolvedContext, RelationshipError> {
        if !self.contains(target) {
            return Err(RelationshipError::MissingTarget(target.clone()));
        }
        let (related, errors) = match &selector.relationship {
            Relationship::Neighbors { kind, direction } => (
                self.neighbors(target, kind, *direction)?
                    .into_iter()
                    .cloned()
                    .collect(),
                Vec::new(),
            ),
            Relationship::ChainHead { kind, direction } => {
                match self.chain_head(target, kind, *direction) {
                    Ok(head) => (vec![head], Vec::new()),
                    Err(error) => (Vec::new(), vec![error]),
                }
            }
        };
        Ok(ResolvedContext {
            target: target.clone(),
            related,
            errors,
            complete: self.complete,
        })
    }
}

/// How much of the project a relationship rule depends on.
///
/// The ubiquitous language's dependency scope made concrete: the extent of
/// inputs that can affect the rule's answer. The host uses it to decide which
/// artifacts must be present for [`RelationshipGraph::is_complete`] to hold, and
/// it is the hook a later watch run keys invalidation on. A fragment-targeted
/// rule may still depend on the whole project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyScope {
    /// Only the target fragment affects the answer.
    Fragment,
    /// The target's whole artifact affects the answer.
    Artifact,
    /// Any artifact in the project may affect the answer.
    Project,
}

/// The overlay query a rule declares, naming one of the two query primitives and
/// a direction.
///
/// A rule never walks edges; it picks a primitive and a kind, and the host
/// resolves it (Checkov's `connection` block, `CodeQL`'s declared source/sink,
/// SHACL's `sh:path`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Relationship {
    /// One-hop existence, resolved by [`RelationshipGraph::neighbors`]: "does a
    /// related node of this kind exist?"
    Neighbors {
        /// The relation to resolve.
        kind: EdgeKind,
        /// Which way to traverse it.
        direction: Direction,
    },
    /// Transitive closure to a single terminal node, resolved by
    /// [`RelationshipGraph::chain_head`]: the head of a supersession chain.
    ChainHead {
        /// The relation to follow.
        kind: EdgeKind,
        /// Which way to follow it.
        direction: Direction,
    },
}

/// A declared relationship selector plus its dependency scope.
///
/// A rule declares this; [`RelationshipGraph::resolve`] turns it into a
/// [`ResolvedContext`]. The selector is the whole of what a rule says about the
/// related fragments it needs: the relation, the direction, and the breadth of
/// project context, which is what lets the host resolve and bound it without a
/// host callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipSelector {
    /// The overlay query to resolve.
    pub relationship: Relationship,
    /// The breadth of project context the rule depends on.
    pub scope: DependencyScope,
}

/// Host-resolved related context for one target node, handed to a relationship
/// rule.
///
/// Carries the resolved related nodes, any [`RelationshipError`]s surfaced rather than
/// swallowed, and whether the overlay scope was complete. An absence-claiming
/// rule must consult [`is_complete`](ResolvedContext::is_complete): on an
/// incomplete overlay, "none found" is inconclusive, not a finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedContext {
    target: NodeRef,
    related: Vec<NodeRef>,
    errors: Vec<RelationshipError>,
    complete: bool,
}

impl ResolvedContext {
    /// The node whose relationships were resolved.
    #[must_use]
    pub const fn target(&self) -> &NodeRef {
        &self.target
    }

    /// The related nodes the selector resolved to. Empty when none exist; a
    /// `ChainHead` selector yields at most one, and nothing when the chain was
    /// malformed (see [`errors`](ResolvedContext::errors)).
    #[must_use]
    pub fn related(&self) -> &[NodeRef] {
        &self.related
    }

    /// Malformed-chain errors encountered while resolving, surfaced so a rule can
    /// report them rather than silently dropping a finding.
    #[must_use]
    pub fn errors(&self) -> &[RelationshipError] {
        &self.errors
    }

    /// Whether the overlay scope was complete. `false` means an absence claim is
    /// inconclusive, not a finding. Mirrors a reference
    /// [`Scope`](crate::references::Scope)'s `complete`.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::{
        DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipError,
        RelationshipGraph, RelationshipSelector,
    };
    use crate::references::ArtifactRef;

    fn target(path: &str) -> ArtifactRef {
        ArtifactRef {
            project: "docs".into(),
            path: path.into(),
            revision: "r1".into(),
        }
    }

    fn adr(path: &str) -> NodeRef {
        NodeRef::artifact(target(path))
    }

    #[test]
    fn neighbors_is_one_hop_and_direction_sensitive() {
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        // 0005 supersedes 0003: outgoing from 0005 reaches 0003...
        assert_eq!(
            graph
                .neighbors(&adr("0005.md"), &EdgeKind::SUPERSEDES, Direction::Outgoing)
                .unwrap(),
            vec![&adr("0003.md")]
        );
        // ...and incoming to 0003 reaches 0005.
        assert_eq!(
            graph
                .neighbors(&adr("0003.md"), &EdgeKind::SUPERSEDES, Direction::Incoming)
                .unwrap(),
            vec![&adr("0005.md")]
        );
        // One hop only: nothing further out from 0003.
        assert_eq!(
            graph
                .neighbors(&adr("0003.md"), &EdgeKind::SUPERSEDES, Direction::Outgoing)
                .unwrap(),
            Vec::<&NodeRef>::new()
        );
    }

    #[test]
    fn neighbors_filters_by_edge_kind() {
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(0..4),
        );
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        // Incoming References to 0003 is the spec, not the superseding ADR.
        assert_eq!(
            graph
                .neighbors(&adr("0003.md"), &EdgeKind::REFERENCES, Direction::Incoming)
                .unwrap(),
            vec![&adr("spec.md")]
        );
    }

    #[test]
    fn chain_head_follows_a_multi_hop_chain() {
        // 0005 supersedes 0003 supersedes 0001.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0003.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        // From the oldest, the head is the newest, two hops away.
        assert_eq!(
            graph
                .chain_head(&adr("0001.md"), &EdgeKind::SUPERSEDES, Direction::Incoming)
                .unwrap(),
            adr("0005.md")
        );
        // The head is its own head.
        assert_eq!(
            graph
                .chain_head(&adr("0005.md"), &EdgeKind::SUPERSEDES, Direction::Incoming)
                .unwrap(),
            adr("0005.md")
        );
    }

    #[test]
    fn chain_head_detects_cycles() {
        // 0001 supersedes 0005 supersedes 0001: malformed.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0001.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        assert!(matches!(
            graph.chain_head(&adr("0001.md"), &EdgeKind::SUPERSEDES, Direction::Incoming),
            Err(RelationshipError::Cycle(_))
        ));
    }

    #[test]
    fn chain_head_reports_ambiguous_forks() {
        // Two ADRs each claim to supersede 0003.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0006.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        assert_eq!(
            graph.chain_head(&adr("0003.md"), &EdgeKind::SUPERSEDES, Direction::Incoming),
            Err(RelationshipError::Ambiguous(adr("0003.md")))
        );
    }

    #[test]
    fn chain_head_missing_start() {
        let graph = RelationshipGraph::builder().build();
        assert_eq!(
            graph.chain_head(&adr("0003.md"), &EdgeKind::SUPERSEDES, Direction::Incoming),
            Err(RelationshipError::MissingTarget(adr("0003.md")))
        );
    }

    #[test]
    fn resolve_surfaces_a_malformed_chain_as_an_error() {
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0002.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        let selector = RelationshipSelector {
            relationship: Relationship::ChainHead {
                kind: EdgeKind::SUPERSEDES,
                direction: Direction::Incoming,
            },
            scope: DependencyScope::Project,
        };
        let context = graph.resolve(&adr("0002.md"), &selector).unwrap();
        assert_eq!(context.related(), []);
        assert!(matches!(
            context.errors().first(),
            Some(RelationshipError::Cycle(_))
        ));
    }
}
