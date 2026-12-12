---
status: accepted
date: 2026-12-03
visibility: public
---

# 0022: Wire the relationship overlay into the check contract and finding model

## Context

[ADR 0016](0016-relationship-overlay.md) landed the `petgraph` relationship
overlay (`src/relationships.rs`) but settled only **what in-memory representation
backs the overlay.** It deliberately left the overlay "not yet wired into the
execution pipeline or the finding model," so no relationship rule could run
through the normal contract: the worked stale-ADR example returned a
purpose-built `StaleReferenceReport` instead of `Finding`s, because
`Finding.related` carried only same-snapshot spans and a cross-artifact finding
had nowhere to go. 0016's own consequences named the three pieces of the
follow-on, and the cross-fragment research
(internal/113) recommended designing them now, "while the rule-execution contract
and [Plugin Communication Protocol] can still accommodate it."

This ADR settles those three, and nothing wider:

1. **How a rule declares the related fragments it needs**: a declarative
   relationship selector plus a dependency scope, resolved by the host *before*
   the rule runs.
2. **How a finding carries cross-artifact related locations**: the finding
   model extension that lets a relationship rule emit a `Finding` at all.
3. **How the completeness signal reaches the rule**: so an absence-claiming
   rule knows whether "not found" means "absent."

It does **not** supersede 0016; it extends it. It does not change the Plugin Communication Protocol: the research and [ADR 0008](0008-worker-plugins.md) agree that
rule-*initiated* host callbacks are a later, versioned protocol change, and that
a declarative, host-resolved selector is what survives Plugin Communication Protocol
version 1's one-request/one-response isolation. Watch-mode invalidation keyed on the
dependency scope, and the governance (versioning/migration) of the edge
vocabulary, remain open where 0016 left them.

## Options

The three questions share one axis: **who holds the relationship, and when is it
resolved**, the rule as it runs, or the host before it runs. The comps in the
research converge on the latter, and the alternatives below are the ones they
warn against.

1. **Rule-initiated traversal (imperative pull).** Let a rule ask the host for
   arbitrary related fragments mid-evaluation and walk edges itself. This is the
   most expressive, and it is what every surveyed engine either avoids or paid
   to undo. It breaks [ADR 0008](0008-worker-plugins.md)'s process isolation (a
   worker would need a host callback channel version 1 does not have), and it is
   the unbounded-traversal shape CodeQL calls "not generally feasible" and
   Checkov's declarative `connection` block deliberately replaced.

2. **Declarative selector, host-resolved (chosen).** The rule *names* the
   relation and direction and a dependency scope; the host resolves it against
   the overlay and hands the rule a resolved context. This is Checkov's
   `connection` block, CodeQL's declared source/sink, and SHACL's
   `sh:path` + `sh:node`: the rule declares *what* relationship it needs and the
   engine owns *how* it is resolved. It fits version 1 unchanged, because the
   related fragments are resolved before the worker runs.

For the finding model, the sub-options were:

- **Additive cross-artifact field vs. retyping `related`.** Keep
  `related: Vec<Range<usize>>` and add a parallel cross-artifact list, or retype
  `related` into one list that holds both same- and cross-artifact locations.
  Adding any field already breaks every `Finding` construction site (Rust has no
  partial initialization), so "additive" buys no compatibility; a single
  `related` list keyed by location kind is what the ubiquitous language already
  describes ("related locations can explain cross-artifact findings") and keeps
  one ordering/grounding path.
- **Content-digest identity vs. logical identity for the other artifact.** The
  results layer already identifies artifacts by content `Snapshot`
  (`LocalFailureContext.artifact`). But the overlay knows a *logical* identity
  (`Target` = project/path/revision) and may not hold the other artifact's bytes
  when the edge is built, so a content digest is not available at edge-construction
  time. The cross-artifact related location therefore carries the logical
  `Target`.

## Decision

Adopt option 2, and the single-`related`-list, logical-identity finding model.

### Declarative relationship selector + dependency scope

`src/relationships.rs` gains a declarative selector the rule owns and the host
resolves:

- **`Relationship`** names one of the overlay's two query primitives and a
  direction: `Neighbors { kind, direction }` (one-hop existence, resolved by
  `neighbors`) or `ChainHead { kind, direction }` (transitive closure to a single
  terminal node, resolved by `chain_head`). A rule never walks edges; it picks a
  primitive and a kind, exactly as 0016's primitives intended.
- **`DependencyScope`** (`Fragment | Artifact | Project`) is the ubiquitous
  language's dependency scope made concrete: the breadth of inputs that can
  affect the answer. The host uses it to decide which artifacts must be present
  for the overlay to be complete, and it is the hook a later watch run will key
  invalidation on.
- **`RelationshipSelector`** pairs the two. The host resolves it with
  `RelationshipGraph::resolve(target, selector)`, returning a **`ResolvedContext`**:
  the related nodes the selector found, any `ChainError`s surfaced rather than
  swallowed (0016's "a wrong edge is a silent wrong finding" caution), and the
  completeness flag. This is the "resolved context handed to a rule" the finding
  rules consume. It preserves 0008 isolation because resolution happens host-side
  before the rule runs.

### Finding model for cross-artifact locations

`Finding.related` changes from `Vec<Range<usize>>` to `Vec<RelatedLocation>`,
where `RelatedLocation` is either `SameArtifact(Range<usize>)` (the existing
same-snapshot case, unchanged in meaning) or
`CrossArtifact { artifact: Target, anchor: Option<Range<usize>> }` (a fragment in
another artifact snapshot, identified by logical `Target`, with the edge's
optional byte anchor in *that* artifact's coordinates). The grounded form
mirrors it: `FindingEvidence.related` becomes `Vec<RelatedEvidence>`, whose
`SameArtifact` variant captures resolved `Evidence` exactly as before and whose
`CrossArtifact` variant carries the identity and unresolved anchor as
provenance: the other artifact's bytes are not in hand when this finding is
grounded, so its anchor is recorded, not validated.

To keep `Finding` inside its data-only import boundary (`pup.ron`'s
`execution_results_are_data` allows only `std`, `crate::artifacts`,
`crate::accounting::context`, and `serde`), the artifact-identity type `Target`
moves from `src/references.rs` into `src/artifacts/evidence.rs` (its honest home,
a sibling of `Snapshot` as the identity/provenance of an artifact snapshot), and
`references` re-exports it so every existing `references::Target` path is
unchanged. There is now one artifact-snapshot identity for the whole crate.

### Completeness signal in the resolved context

`ResolvedContext::is_complete` carries the overlay's `is_complete` flag through
to the rule, mirroring a reference `Scope`'s `complete`. A rule making an
**absence** claim ("this requirement is covered by nothing") must consult it:
on an incomplete overlay, "none found" is inconclusive, not a finding: the
SonarQube caution that incomplete project context causes false negatives. A
rule making a **presence** claim (a supersession that *is* in the overlay) reports
regardless, because a present edge is true whether or not the scope was fully
loaded. The migrated `stale_adr_references` is a presence rule; the new
`uncovered_requirements` example is an absence rule and gates on the flag.

### Migrating the worked example

`stale_adr_references` returns `Vec<Finding>` instead of `StaleReferenceReport`;
`StaleReference` and `StaleReferenceReport` are deleted. Each stale reference
becomes a `Finding` anchored at the reference occurrence in the referrer's
snapshot (its primary `span`), carrying the superseded ADR and the current head
as `CrossArtifact` related locations. A malformed supersession chain becomes its
own `Finding` (a distinct `check_id`) anchored at the reference that led into it,
so one broken chain still cannot suppress a valid finding: the separation 0016
kept between `stale` and `malformed`, now expressed on the finding path.

## Consequences

- **One finding path for cross-artifact rules.** A relationship rule emits an
  ordinary `Finding`; reporting, baseline fingerprinting, suppression, and
  grounding all flow through the existing tail. Reporting renders a cross-artifact
  related location by naming its target rather than resolving a span in the
  inspected document; baseline fingerprints fold the target identity in so a
  cross-artifact finding fingerprints stably.
- **`Target` now lives in `artifacts`.** A pure data move with a re-export; call
  sites are unchanged. `Target` gains `Serialize` (it was `Deserialize`-only) so
  grounded cross-artifact evidence can serialize under
  [ADR 0032](0032-machine-readable-output.md).
- **Two example rules validate the interface.** `stale_adr_references`
  (transitive `ChainHead`, presence, cross-artifact related) and
  `uncovered_requirements` (one-hop `Neighbors`, absence, gated on
  `is_complete`) exercise both primitives, both claim kinds, and the completeness
  signal. They are the worked cases behind this contract, as the stale-ADR rule
  was for 0016.
- **The overlay is still assembled by the host, not a worker.** This ADR wires
  the *contract shape* and the finding model; it does not change how edges are
  discovered from real documents or ground a cross-artifact finding end-to-end
  through the execution pipeline. The selector is resolved against an overlay the
  host builds, consistent with 0016.
- **Edge-construction remains a silent bug class.** Nothing here relaxes 0016's
  obligation that edge construction carry its own fixtures and evidence; the new
  rules add finding-level tests on top.
- **Still deferred.** Plugin Communication Protocol delivery of the resolved context (a
  versioned protocol change under 0008), how a selector is expressed in a policy
  surface, watch-mode invalidation keyed on `DependencyScope`, and governance
  (versioning/migration) of the `core.*` edge vocabulary. This ADR adds
  `core.covers` to the well-known kinds alongside `core.supersedes` and
  `core.references`; which kinds are blessed and how namespaces are versioned
  stays open where 0016 left it.

## Relation to established linters

The cross-fragment research
is the source for these comps. This contract **follows** them where they agree:
the rule *declares* the relationship it needs and the engine resolves it (Checkov
`connection`, CodeQL source/sink, SHACL `sh:path` + `sh:node`), and relationships
are first-class data queried, not traversed by hand. It **diverges** in four
places, each forced by a constraint the comps do not share:

- **Resolved across a process boundary, not in-process.** Checkov (Python),
  CodeQL (its native evaluator), and SHACL validators all run the rule in the
  same process as the graph, so a rule can hold a live reference to graph nodes
  and pull neighbors as it goes. Our workers are out-of-process under
  [ADR 0008](0008-worker-plugins.md) (one request, one response, no host
  callbacks), so the host resolves the selector *first* and passes the related
  fragments in as request context. Same declarative posture, different delivery:
  the divergence buys the worker tier's crash isolation and language-agnostic
  authoring, which an in-process model does not need to pay for.
- **Two fixed primitives, not a general query or path language.** Checkov's
  `connection` DSL, CodeQL's QL (Datalog semantics), and SHACL property paths are
  general traversal surfaces. We expose only one-hop existence (`Neighbors`) and
  single-successor transitive closure (`ChainHead`), with no general recursive
  algebra. The research is why: recursive graph validation is NP-hard without a
  stratification restriction (SHACL), and unbounded global traversal is "not
  generally feasible" (CodeQL). Bounding to two primitives keeps the cost the
  host owns and keeps the general recursive surface we put out of scope out.
- **Completeness is a per-result signal, not a whole-project assumption.**
  SonarQube assumes every analyzed file is linked into one target and warns that
  excluding part of the project causes false positives and negatives, but
  completeness is an analysis-wide property there, not something a single result
  carries. We carry `is_complete` on the `ResolvedContext` so one rule can hedge
  per evaluation, because our input is an explicitly declared, possibly-incomplete
  inventory (a reference `Scope`), not an assumed-complete project tree.
- **Snapshot-bound findings with logical cross-artifact identity.** Comp findings
  reference live nodes in a mutable in-memory model. Ours is bound to one
  immutable snapshot ([ADR 0002](0002-source-snapshots.md)) and grounds evidence
  ([ADR 0007](0007-original-evidence.md)); a cross-artifact related location
  therefore carries a logical `Target` and an unresolved anchor as provenance,
  since the other artifact's bytes are not in hand when the finding is grounded.
  We cannot hold a live node, so we name one.

One divergence is upstream of this ADR but worth restating: Semgrep had to ship a
separate paid binary for cross-file reach because it could not be added to its
single-file engine. [ADR 0016](0016-relationship-overlay.md) designed the overlay
into the data model precisely to avoid that second-engine fracture; this contract
keeps cross-fragment rules in the one core finding path rather than a bolt-on.

## Later context

[ADR 0047](0047-self-contained-rule-definitions.md) gave rule suites ownership
of their rules, and the overlay now builds no findings. The stale-ADR evaluator
moved to `rules-standard` as `stale_references`, behind
`omnicaliber/stale-adr-reference`. The uncovered-requirement example became a
helper in `examples/relationship-graph.rs` and no longer emits findings. The
selector contract recorded above is unchanged.
