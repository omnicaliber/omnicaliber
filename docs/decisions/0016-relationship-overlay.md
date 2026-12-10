---
status: accepted
date: 2026-12-02
visibility: public
---

# 0016: Represent cross-fragment relationships as a petgraph overlay

## Context

Most checks are keyed to a single span. A growing set is keyed to how fragments
relate: a spec references an ADR, one ADR supersedes another, a link resolves to
an anchor that exists in another document, a requirement is covered by a test.
The cross-fragment research
(internal/113) found this capability is *architectural*: it cannot be bolted onto
an engine that only ever hands a rule a single span. Checkov paid for a full
backend rewrite (1.x → 2.0) to add it, and the engines that support it well all
made relationships first-class in the data model rather than in the execution
loop. The [ubiquitous language](../../UBIQUITOUS_LANGUAGE.md) already names a
project snapshot as "the declared set of artifact snapshots *and relationships*,"
but the relationships had no contract.

The research recommends designing the relationship *data model* in now while the
rule-execution contract and Plugin Communication Protocol can still accommodate it, and
that
choice needs a durable record because it fixes a substrate the host assembles and
every relationship rule queries. The specific question this ADR settles is
narrow: **what in-memory representation backs the overlay.** The declarative
rule-execution contract (how a worker *declares* the related fragments it needs)
and its wiring into the finding model remain deferred, per the research, and are
tracked for the follow-on ADR.

A concrete motivating rule frames the substrate requirement: *a spec must not
reference a superseded ADR.* Deciding it needs more than the one `References`
hop; the current ADR is reached by following `Supersedes` edges to the head of a
chain of unbounded length, which must also tolerate a malformed chain (a cycle,
or two ADRs that each claim to supersede the same one).

## Options

1. **Hand-rolled `HashMap`/`Vec` adjacency.** Keep per-relation maps (e.g.
   `BTreeMap<NodeRef, NodeRef>` for supersession) and walk them directly. Zero
   new dependency, and for a *single single-successor* relation this is
   genuinely adequate. But the overlay must hold *several* typed relations
   (references, supersedes, and soon covers / defines-uses / agrees-with) over
   one shared node set, some of them multi-cardinality (one requirement, many
   tests). Every traversal (transitive closure, cycle detection, branch
   detection) becomes code we write and test ourselves, re-deriving a graph
   library one visited-set at a time. That is the ESLint `eslint-plugin-import`
   path the research flags: a cross-fragment feature grown by hand outside a
   model built for it, carrying its own cost model and its own bugs.
2. **An in-memory directed graph library (`petgraph`).** Represent the overlay as
   one typed `DiGraph` of snapshot-qualified nodes and kinded edges, and get
   neighbor queries, directed traversal, and the visitor machinery for cycle and
   reachability checks from a mature, widely-used Rust crate. This is the direct
   analogue of Checkov's `networkx` graph (the one mainstream scanner that could
   author cross-resource rules), rebuilt in Rust.
3. **An embedded graph database or SQL relational backend.** Persist nodes and
   edges in SQLite (already a dependency) or an embedded graph store and query
   with SQL/Cypher. The research is pointed here: *no* surveyed comp stood up a
   graph database, and CodeQL's *abandoned* SQL backend is the sharpest
   cautionary tale: QL compiled to "deeply nested joins and lots of recursion"
   with "disappointing" performance, which is why they built a bespoke
   evaluator.
4. **A Datalog / relational-algebra evaluator, or an incremental dataflow engine
   (`differential-dataflow`).** The CodeQL/Doop/Soufflé lineage, or DDlog's
   incremental substrate. These earn their cost when the query surface is a
   general recursive algebra over whole programs (scope this project has
   explicitly put *out* of scope), and incremental dataflow specifically pays off
   only once watch-mode incrementality over relationships is a hard requirement.

## Decision

Adopt option 2: back the overlay with an in-memory `petgraph` `DiGraph`, exposed
through [`src/relationships.rs`](../../src/relationships.rs).

- **Why not option 1 (`HashMap`/`Vec`).** The honest line is that a flat map
  suffices for one single-successor relation, and we say so. `petgraph` earns its
  place the moment the overlay holds *multiple typed, mixed-cardinality relations
  queried by traversal*, which the killer use cases
  require. The stale-ADR rule already needs transitive closure with **cycle** and
  **branch** detection; hand-rolling those is exactly the re-implementation a
  graph library exists to prevent, and doing it now avoids the Checkov-style
  retrofit the research warns is "ruinous."
- **Why not option 3 (graph DB / SQL).** Disproportionate and contraindicated.
  An embedded, in-memory overlay is the proportionate default every comp
  converged on, and a general relational backend is the wrong substrate the
  moment relationship rules grow recursion.
- **Why not option 4 (Datalog / dataflow).** Built for a general recursive query
  surface we have deliberately excluded. We keep `differential-dataflow`, the
  one Rust-native incremental substrate already in production (what DDlog
  compiles to), named as the documented escape hatch *if* watch-mode
  incrementality over relationships later becomes a requirement, rather than
  paying for it preemptively.

Three properties keep the choice aligned with the surrounding architecture:

- **Declarative, host-resolved queries.** The public surface offers two
  primitives, one-hop `neighbors` (the existence check behind reference
  resolution) and transitive `chain_head` (the closure behind supersession), and
  a rule *names* a relation and direction rather than imperatively walking edges.
  The host builds and queries the overlay; a worker never traverses it. This fits
  [ADR 0008](0008-worker-plugins.md)'s one-request/one-response protocol: related
  fragments are resolved *before* the worker runs, preserving process isolation.
- **Immutable overlay anchored to snapshots.** The overlay is built once and
  frozen. Nodes are snapshot-qualified (`NodeRef` = artifact `Target` plus an
  optional snapshot-local `NodeId`, honoring [ADR 0002](0002-source-snapshots.md)'s
  "node ids belong to one snapshot"), and edges carry an optional byte-span
  anchor for findings.
- **`petgraph` is an implementation detail, not a public dependency.** The
  module exposes its own `Direction` rather than re-exporting petgraph's, so the
  substrate can be swapped (for `differential-dataflow`, say) without a breaking
  API change.
- **The edge vocabulary is open and provider-declarable.** `EdgeKind` is a
  namespaced identifier, not a closed enum: the built-ins (`core.supersedes`,
  `core.references`) are well-known constants, and a semantic overlay generator
  declares its own with `EdgeKind::new("vendor.kind")`. This mirrors how semantic
  concepts are provider-declared (the
  composable-rules survey
  and its OpenTelemetry/SHACL/Vale precedents): a closed enum would let only this
  crate add kinds, defeating the overlay's purpose as a surface overlay
  *generators* contribute to. Direction is therefore not a property of the kind
  (a closed enum could document it per variant); it is a traversal choice the
  caller makes, which keeps the two query primitives uniform across built-in and
  provider-declared kinds.

## Consequences

- A new `petgraph` dependency (default features off; `std` only). It is confined
  to `src/relationships.rs`; nothing else in the crate imports it.
- The overlay is **not yet wired into the execution pipeline or the finding
  model.** `Finding.related` currently carries only same-snapshot spans, so a
  cross-artifact finding cannot yet be emitted through it. The stale-ADR example
  therefore returns a purpose-built `StaleReferenceReport` rather than `Finding`s.
  Wiring the overlay into the check-context contract (a declared relationship
  selector plus dependency scope) and extending the finding model to carry
  cross-artifact related locations are the deferred follow-on to internal/113.
- **Completeness is carried, not assumed.** The overlay has an `is_complete`
  flag, mirroring a reference [`Scope`](../../src/references.rs)'s `complete`.
  An incomplete overlay can prove a relationship exists but never that one is
  absent; `stale_adr_references` reports found supersessions regardless but a
  future absence-claiming rule must consult the flag.
- **Edge construction is a new, silent bug class.** The research shows a wrong
  edge becomes a wrong finding (Checkov's `count`/`for_each` index stripping
  dropped real edges). Whichever substrate holds the edges, their construction
  needs its own fixtures and evidence via the
  [rule-testing harness](0012-rule-testing-harness.md). The example ships unit and
  integration tests ([`src/relationships.rs`](../../src/relationships.rs),
  [`tests/relationships.rs`](../../tests/relationships.rs)) covering multi-hop
  resolution, cycles, branches, and incompleteness.
- **Recursion stays bounded.** `chain_head` walks a single edge kind with a
  visited-set and rejects cycles and forks. A general recursive relationship-rule
  algebra (rules referencing rules) remains out of scope; the research's
  SHACL finding is that tractability dies there without a stratification story.
- Open questions deferred to the follow-on ADR: **governance** of the edge
  vocabulary (which `core.*` kinds are blessed, and the versioning and migration
  story for namespaces the composable-rules survey warns is required), how a
  relationship selector is expressed in a policy, the completeness signal a
  resolved context carries, and the invalidation contract for incremental
  watch-mode re-runs. This ADR fixes that the vocabulary is *open*; it does not
  settle how first-party kinds are governed.
