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
//! use omnicaliber_core::references::Target;
//! use omnicaliber_core::relationships::{
//!     EdgeKind, NodeRef, RelationshipGraph, stale_adr_references,
//! };
//!
//! fn adr(path: &str) -> NodeRef {
//!     NodeRef::artifact(Target {
//!         project: "docs".into(),
//!         path: path.into(),
//!         revision: "r1".into(),
//!     })
//! }
//!
//! // 0005 supersedes 0003; a spec still references the superseded 0003.
//! let mut overlay = RelationshipGraph::builder();
//! overlay.edge(adr("decisions/0005.md"), adr("decisions/0003.md"), EdgeKind::SUPERSEDES, None);
//! overlay.edge(adr("spec.md"), adr("decisions/0003.md"), EdgeKind::REFERENCES, Some(10..24));
//! let overlay = overlay.build();
//!
//! // The stale reference is one finding, anchored at the reference occurrence
//! // in the spec and naming the superseded ADR and its current head.
//! let findings = stale_adr_references(&overlay);
//! assert_eq!(findings.len(), 1);
//! assert_eq!(findings[0].check_id, Some("stale"));
//! assert_eq!(findings[0].span, 10..24);
//! assert_eq!(findings[0].related.len(), 2);
//! ```

pub(crate) mod inventory;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

use petgraph::Direction as PetDirection;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;

use crate::NodeId;
use crate::execution::{Finding, RelatedLocation};
use crate::references::Target;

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
    pub artifact: Target,
    /// Snapshot-local fragment id, or `None` for the artifact as a whole.
    pub fragment: Option<NodeId>,
}

impl NodeRef {
    /// A reference to an artifact snapshot as a whole.
    #[must_use]
    pub const fn artifact(artifact: Target) -> Self {
        Self {
            artifact,
            fragment: None,
        }
    }

    /// A reference to one fragment within an artifact snapshot.
    #[must_use]
    pub const fn fragment(artifact: Target, fragment: NodeId) -> Self {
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
    /// asks (see [`uncovered_requirements`]).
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
    pub fn node(&mut self, node: NodeRef) {
        self.intern(node);
    }

    /// Add a typed edge, interning both endpoints. `anchor` is the byte span of
    /// the relationship in `from`'s source snapshot, when the edge has one.
    pub fn edge(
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

/// Stable rule identifier for [`stale_adr_references`].
const STALE_ADR_RULE: &str = "omnicaliber/stale-adr-reference";

/// The anchor of a relationship finding, as the primary span in the referrer's
/// snapshot. An edge with no recorded anchor addresses the whole referrer
/// artifact, the empty-at-zero span the evidence layer grounds as
/// [`WholeArtifact`](crate::artifacts::evidence::Precision::WholeArtifact).
fn referrer_span(anchor: Option<&Range<usize>>) -> Range<usize> {
    anchor.cloned().unwrap_or(0..0)
}

/// Find references that point at a superseded ADR instead of its current
/// version, as [`Finding`]s on the normal finding path.
///
/// For every `References` edge, this resolves the referenced ADR's `Supersedes`
/// [`chain_head`](RelationshipGraph::chain_head); when the head differs from the
/// referenced ADR, the reference is stale. The finding is anchored at the
/// reference occurrence in the referrer's snapshot (its primary span) and names
/// the superseded ADR and the current head as cross-artifact related locations.
/// A malformed chain (cycle or fork) becomes its own finding (a distinct
/// `check_id`) anchored at the same reference, so one broken chain cannot
/// suppress a well-formed finding. This preserves the separation between
/// stale and malformed in [ADR 0016](../docs/decisions/0016-relationship-overlay.md),
/// now on the finding path
/// ([ADR 0022](../docs/decisions/0022-relationship-check-contract.md)).
///
/// Findings are deduplicated by `(referrer, span, check_id, message)`: the same
/// reference occurrence reported twice collapses, but two distinct referrers
/// that reference the same ADR at an equal anchor stay distinct, since a
/// `Finding` carries only its referrer-relative span, not whose snapshot it is.
///
/// This is a **presence** rule: a supersession that is in the overlay is a true
/// finding regardless of completeness, so it does not consult
/// [`ResolvedContext::is_complete`]. The deciding context (the chain head) is an
/// unbounded number of `Supersedes` hops from the referenced ADR, which is why a
/// single `References` hop cannot decide it.
#[must_use]
pub fn stale_adr_references(graph: &RelationshipGraph) -> Vec<Finding> {
    let selector = RelationshipSelector {
        relationship: Relationship::ChainHead {
            kind: EdgeKind::SUPERSEDES,
            direction: Direction::Incoming,
        },
        scope: DependencyScope::Project,
    };
    let mut findings = Vec::new();
    // Distinct referrers can reference the same ADR at a coincidentally equal
    // anchor, so the dedup key includes the referrer identity: the finding
    // itself carries only its referrer-relative span, not whose snapshot it is.
    // This keeps the old `(referrer, referenced, anchor)` dedup semantics.
    let mut seen = BTreeSet::new();
    for edge in graph.graph.edge_references() {
        if edge.weight().kind != EdgeKind::REFERENCES {
            continue;
        }
        let (Some(referrer), Some(referenced)) = (
            graph.graph.node_weight(edge.source()),
            graph.graph.node_weight(edge.target()),
        ) else {
            continue;
        };
        let span = referrer_span(edge.weight().anchor.as_ref());
        let (related, errors) = match graph.resolve(referenced, &selector) {
            Ok(context) => (context.related, context.errors),
            Err(error) => (Vec::new(), vec![error]),
        };
        let finding = if let Some(error) = errors.first() {
            Finding {
                rule_id: crate::rule_id::RuleId::from_static(STALE_ADR_RULE),
                check_id: Some("malformed-chain"),
                structured: None,
                message: format!("reference points into a malformed supersession chain: {error}"),
                span,
                related: vec![RelatedLocation::CrossArtifact {
                    artifact: referenced.artifact.clone(),
                    anchor: None,
                }],
                frequency: None,
                confidence: None,
                fix: None,
            }
        } else if let Some(current) = related.first().filter(|c| *c != referenced) {
            Finding {
                rule_id: crate::rule_id::RuleId::from_static(STALE_ADR_RULE),
                check_id: Some("stale"),
                structured: None,
                message: format!(
                    "reference to superseded {}; current is {}",
                    referenced.artifact.path, current.artifact.path
                ),
                span,
                related: vec![
                    RelatedLocation::CrossArtifact {
                        artifact: referenced.artifact.clone(),
                        anchor: None,
                    },
                    RelatedLocation::CrossArtifact {
                        artifact: current.artifact.clone(),
                        anchor: None,
                    },
                ],
                frequency: None,
                confidence: None,
                fix: None,
            }
        } else {
            continue;
        };
        let key = (
            referrer.clone(),
            finding.span.start,
            finding.span.end,
            finding.check_id,
            finding.message.clone(),
        );
        if seen.insert(key) {
            findings.push(finding);
        }
    }
    crate::execution::order_findings(&mut findings);
    findings
}

/// Coverage findings and targets whose coverage could not be established.
#[derive(Debug, Default)]
#[must_use]
pub struct CoverageReport {
    /// Requirements proven to have no covering edge.
    pub findings: Vec<Finding>,
    /// Query failures, including the full identity of each missing target.
    pub errors: Vec<RelationshipError>,
    /// Registered requirements with no observed cover in an incomplete scope.
    pub inconclusive: Vec<NodeRef>,
}

/// Flag requirement nodes that no node *covers*, as [`Finding`]s.
///
/// A second worked example behind
/// [ADR 0022](../docs/decisions/0022-relationship-check-contract.md), chosen to
/// exercise the other primitive and the completeness signal. It is an
/// **absence** rule: for each requirement it asks the one-hop existence question
/// "does anything cover this?" via a `Neighbors` selector over `core.covers`
/// incoming edges, and reports the requirement as uncovered only when the
/// overlay is complete. On an incomplete overlay a missing cover is inconclusive
/// (the required test may lie outside the loaded scope), so no finding is
/// emitted, mirroring a reference `Scope`'s completeness gate and `SonarQube`'s
/// incomplete-context caution.
///
/// `requirements` is the set of target nodes the host selected (by fragment type,
/// in a full wiring); each must already be registered in the overlay. The report
/// preserves missing-target errors and inconclusive checks alongside findings.
pub fn uncovered_requirements(
    graph: &RelationshipGraph,
    requirements: &[NodeRef],
) -> CoverageReport {
    let selector = RelationshipSelector {
        relationship: Relationship::Neighbors {
            kind: EdgeKind::COVERS,
            direction: Direction::Incoming,
        },
        scope: DependencyScope::Project,
    };
    let mut report = CoverageReport::default();
    for requirement in requirements {
        let context = match graph.resolve(requirement, &selector) {
            Ok(context) => context,
            Err(error) => {
                report.errors.push(error);
                continue;
            }
        };
        if context.related().is_empty() && !context.is_complete() {
            report.inconclusive.push(requirement.clone());
        }
        // Absence is a finding only when the scope was complete enough to prove it.
        if context.related().is_empty() && context.is_complete() {
            report.findings.push(Finding {
                rule_id: crate::rule_id::RuleId::from_static("omnicaliber/uncovered-requirement"),
                check_id: None,
                structured: None,
                message: format!(
                    "requirement {} is covered by nothing",
                    requirement.artifact.path
                ),
                span: 0..0,
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    }
    crate::execution::order_findings(&mut report.findings);
    report
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::{
        DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipError,
        RelationshipGraph, RelationshipSelector, stale_adr_references, uncovered_requirements,
    };
    use crate::execution::RelatedLocation;
    use crate::references::Target;

    /// The cross-artifact targets a finding's `related` locations name, in order.
    fn related_paths(finding: &crate::execution::Finding) -> Vec<String> {
        finding
            .related
            .iter()
            .filter_map(|location| match location {
                RelatedLocation::CrossArtifact { artifact, .. } => Some(artifact.path.clone()),
                RelatedLocation::SameArtifact(_)
                | RelatedLocation::Structured { .. }
                | RelatedLocation::ExternalCitation { .. } => None,
            })
            .collect()
    }

    fn target(path: &str) -> Target {
        Target {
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
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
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
        assert!(
            graph
                .neighbors(&adr("0003.md"), &EdgeKind::SUPERSEDES, Direction::Outgoing)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn neighbors_filters_by_edge_kind() {
        let mut builder = RelationshipGraph::builder();
        builder.edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(0..4),
        );
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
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
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0003.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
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
        builder.edge(adr("0005.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0001.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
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
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0006.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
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
    fn stale_adr_reference_flags_a_superseded_target() {
        // spec references 0003; 0005 supersedes 0003.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(10..24),
        );
        let graph = builder.build();

        let findings = stale_adr_references(&graph);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].check_id, Some("stale"));
        // Anchored at the reference occurrence in the referrer's snapshot...
        assert_eq!(findings[0].span, 10..24);
        // ...and naming both the superseded ADR and its current head.
        assert_eq!(related_paths(&findings[0]), vec!["0003.md", "0005.md"]);
    }

    #[test]
    fn stale_adr_reference_is_silent_for_current_targets() {
        // spec references 0005, which is the head of the chain.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("spec.md"),
            adr("0005.md"),
            EdgeKind::REFERENCES,
            Some(10..24),
        );
        let graph = builder.build();

        assert!(stale_adr_references(&graph).is_empty());
    }

    #[test]
    fn stale_adr_reference_resolves_through_a_multi_hop_chain() {
        // spec references 0001; 0005 supersedes 0003 supersedes 0001.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0003.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("spec.md"), adr("0001.md"), EdgeKind::REFERENCES, None);
        let graph = builder.build();

        let findings = stale_adr_references(&graph);
        assert_eq!(findings.len(), 1);
        // The current head is the newest, two hops from the referenced ADR.
        assert_eq!(related_paths(&findings[0]), vec!["0001.md", "0005.md"]);
        // No recorded anchor addresses the whole referrer artifact.
        assert_eq!(findings[0].span, 0..0);
    }

    #[test]
    fn stale_adr_reference_deduplicates_identical_references() {
        // The same reference edge added twice is one finding, but two distinct
        // reference occurrences (different anchors) are two findings.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(9..13),
        );
        let graph = builder.build();

        let findings = stale_adr_references(&graph);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].span, 1..5);
        assert_eq!(findings[1].span, 9..13);
    }

    #[test]
    fn stale_adr_reference_keeps_distinct_referrers_at_the_same_anchor() {
        // Two different specs reference the same superseded ADR at an equal
        // anchor. The findings are byte-identical except for the referrer, so a
        // referrer-blind dedup would wrongly collapse them to one.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("a.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.edge(
            adr("b.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        let graph = builder.build();

        assert_eq!(stale_adr_references(&graph).len(), 2);
    }

    #[test]
    fn stale_adr_reference_isolates_a_malformed_chain() {
        // A cycle in one chain is reported as its own finding without losing a
        // valid finding from the well-formed chain.
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0002.md"), adr("0004.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0004.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("spec_bad.md"),
            adr("0002.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.edge(adr("0009.md"), adr("0007.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(
            adr("spec_ok.md"),
            adr("0007.md"),
            EdgeKind::REFERENCES,
            Some(6..10),
        );
        let graph = builder.build();

        let findings = stale_adr_references(&graph);
        assert_eq!(findings.len(), 2);
        let stale: Vec<_> = findings
            .iter()
            .filter(|finding| finding.check_id == Some("stale"))
            .collect();
        assert_eq!(stale.len(), 1);
        assert_eq!(related_paths(stale[0]), vec!["0007.md", "0009.md"]);
        assert!(
            findings
                .iter()
                .any(|finding| finding.check_id == Some("malformed-chain"))
        );
    }

    #[test]
    fn uncovered_requirement_reports_only_when_complete() {
        // req-a is covered by a test; req-b is covered by nothing.
        let build = |complete: bool| {
            let mut builder = RelationshipGraph::builder().complete(complete);
            builder.edge(adr("test-a.md"), adr("req-a.md"), EdgeKind::COVERS, None);
            builder.node(adr("req-b.md"));
            builder.build()
        };
        let requirements = [adr("req-a.md"), adr("req-b.md")];

        // Complete overlay: the uncovered requirement is a finding.
        let findings = uncovered_requirements(&build(true), &requirements).findings;
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "omnicaliber/uncovered-requirement");
        assert!(findings[0].message.contains("req-b.md"));

        // Incomplete overlay: absence is inconclusive, so no finding.
        assert!(
            uncovered_requirements(&build(false), &requirements)
                .findings
                .is_empty()
        );
    }

    #[test]
    fn resolve_surfaces_a_malformed_chain_as_an_error() {
        let mut builder = RelationshipGraph::builder();
        builder.edge(adr("0002.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
        builder.edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        let graph = builder.build();

        let selector = RelationshipSelector {
            relationship: Relationship::ChainHead {
                kind: EdgeKind::SUPERSEDES,
                direction: Direction::Incoming,
            },
            scope: DependencyScope::Project,
        };
        let context = graph.resolve(&adr("0002.md"), &selector).unwrap();
        assert!(context.related().is_empty());
        assert!(matches!(
            context.errors().first(),
            Some(RelationshipError::Cycle(_))
        ));
    }
}
