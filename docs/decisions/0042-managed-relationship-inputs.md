---
status: accepted
date: 2026-12-06
visibility: public
---

# 0042: Supply relationship evidence as managed inputs to ordinary rule code

## Context

[Issue #168](https://example.org/contribution) asks how rules
compare related material without losing evidence or reusing stale results.
A comment/code comparison needs two operands, but does not need a content graph.
A coverage check needs a known requirement and a complete inventory of potential
covering records. A transcript comparison needs the original recording as well
as the words that a provider returned.

The existing contracts supply parts of this design. Named inputs bind facts to
sources; bounded planning derives requests from options; source capture retains
separate artifacts; host decision callbacks let ordinary code request model work.
The relationship overlay supplies snapshot-qualified nodes and directed edges.
These mechanisms do not yet form a worker relationship pipeline.

The code-first runtime research
uses Pants to explain the division between ordinary rule code and managed work.
The multi-artifact research
uses Bazel Skyframe to distinguish content dependencies from discovery results.
The resource study separates
active source storage from projection size and worker concurrency. Those lessons
support explicit requests and bounded execution. They do not require a build
system, a query language, or persistent incremental storage.

The prior-art comparison also
examines UIMA, Checkov, CodeQL, Semgrep Code, Acrolinx, Salsa, SHACL, and academic
work. Pants is the closest execution model; UIMA is the closest model for typed
annotations over separate representations. The comparison records which parts
we adopt, reject, or defer and the evidence needed to reconsider those choices.

## Decision

This decision supersedes the restrictions listed below. Bounded inventory inputs
and target outcomes are implemented, along with mapped prose. The draft specifications and
implementation sketch track the remaining
rerun work:

- ADR [0016](0016-relationship-overlay.md) and
  [0022](0022-relationship-check-contract.md) restrict workers to selecting
  `Neighbors` or `ChainHead` and prohibit rule-owned traversal. Ordinary rule code
  will own traversal over managed, bounded inputs. Both selectors remain optional
  host conveniences; `petgraph` remains the host's implementation detail.
- Those ADRs use the one-request protocol as a reason to prohibit callbacks.
  [ADR 0038](0038-host-managed-worker-decisions.md) already supplies a bounded
  conversation. Isolation does not prohibit requests during evaluation. This
  proposal does not add relationship callbacks without a consumer that needs them.
- ADR 0022's unresolved cross-artifact byte anchors remain descriptive provenance
  until validated. New managed relationship inputs must resolve required evidence
  against captured sources before a finding can claim grounded support.

All other choices in those records remain. This proposal extends
[0034](0034-named-worker-inputs.md), [0035](0035-bounded-worker-planning.md), and
[0036](0036-multi-artifact-worker-sources.md), retaining their named roles,
identity checks, source ownership, planning bounds, and failures. It reuses
[0040](0040-revision-correspondence-and-acceptance.md) for native locations and
revision correspondence. A dependency key does not authorize acceptance transfer.

### Choose inputs by the evidence required

Use paired facts when one extractor already supplies the operands together.
`omnicaliber/code-comments@1` is the example: syntax association supplies nearby
code and its limits without asserting symbol ownership.

Use named inputs for independent projections, including separate sources. Rules
own joins, comparisons, branching, and loops. Configuration selects rules,
providers, source roles, narrow projections, and predicate parameters. It cannot
encode predicates, workflow graphs, or configurable validator chains.

Use a graph only when the inspected content has relationships that a consumer
needs to query. Add a versioned host fact capability for a bounded graph slice,
using the existing named-input envelope and evidence references. The first
consumer is requirement coverage over explicitly declared records and links.
A worker receives nodes, edge occurrences, producer identity, and scope coverage,
then runs ordinary traversal code. No new policy predicate or core edge kind is
needed to implement a different traversal. The graph capability earns shared
status through validated endpoint evidence and scope accounting, not through a
catalog of business predicates.

The first graph request selects a declared scope and edge kinds, including all
registered nodes in that scope. It does not recursively discover sources.
The host rejects oversized requests with explicit incomplete results instead of
truncating the graph. The existing one planning round can choose this request
from options and available capabilities. Planning still receives no extracted
facts. Adaptive graph requests are deferred until a consumer cannot reasonably
use a bounded slice; they would need request counts, byte limits, scope accounting,
a deadline, cancellation, and retained callback failures.

### Govern edge semantics separately from transport

The draft [reference contract](../requirements/references.md#draft) defines
identifier validation and producer ownership. `core.references`, `core.supersedes`,
and `core.covers` are the supported core vocabulary. Their directions are stable
semantic conventions. Traversal direction is a separate caller choice.

A producer may emit a registered core kind only under its published evidence and
coverage contract. A provider owns its namespace and may introduce kinds without
a core release. A run rejects conflicting declarations rather than interpreting
an unknown kind as a complete empty relation. An edge name identifies meaning;
a capability version identifies a payload contract. Provider implementation and
settings identify extraction semantics. None substitutes for the others.

The project remains experimental. Implementations update schemas, callers, and
fixtures together, with no migration path. Capability labels describe the current
host/worker exchange; they do not promise stable internal representations. Future
stabilization may require compatibility decisions, but this proposal adds no
version history, migration code, or support for old internal states.

The first implementation uses one host-owned reader for an explicit JSON inventory
of requirements, verification records, and links. Its entry point accepts a
captured inventory and validated declarations and returns graph facts plus target
outcomes. Provider semantics are trusted assertions. The host checks identifier
ownership, declaration equality, schema shape, and evidence bindings; it does not
prove that an approval or coverage assertion is true. Registration is a per-run
lookup table, not a new plugin protocol or semantic contract checker. Additional
producer mechanisms require a demonstrated consumer.

### Preserve evidence and uncertainty

Original bytes, derived text, and native locations retain their existing distinct
identities. DOCX provider nodes, PDF rectangles, and audio cues identify evidence
within a capture. They do not establish continuity across edits. Every operand
retains its extraction settings, provider identity, mapping precision, and known
omissions. An asserted relationship also needs evidence for the assertion;
endpoint existence alone does not prove that one requirement covers another.

Evaluation completion differs from coverage sufficient for absence. A rule can
report an observed contradiction while another target remains inconclusive.
Missing targets and failed extraction remain failures. Unknown original coverage,
missing OCR, and unassessed transcription accuracy cannot become absence evidence
because the returned text happens to be empty.

Cross-format inputs require one change to the existing capture boundary before
adding projections. Shared source capture must own immutable original bytes and
retain each derived representation with its adapter mapping. Adapters consume
those captured bytes, or a host-owned temporary copy when an executable requires
a path; they must not reopen the mutable original. The same capture supplies the
original digest, extraction, and reported evidence. Original buffers and retained
derived text/output buffers count against the existing source-memory budget;
serialized fact payloads retain their separate limit. This accounting does not
claim an RSS bound for parsers or subprocesses.

Named-worker result conversion must use those mappings and existing native
evidence types instead of assuming every location is a UTF-8 original-source
span. This work belongs in the mapped-prose follow-up and needs no separate capture service,
a second identity model, or changes to graph work. Keep the existing text path as
one supported representation of the shared capture contract.

Target-level outcomes need a small extension to the existing worker result.
Each failed or inconclusive outcome identifies its input, target, and reason.
The host validates attribution and preserves its own failures independently of
worker output. Any affected check remains incomplete while valid sibling findings
survive. Extend the current response and reporting types; do not introduce a new
result framework.

### Keep intermediate data temporary

Captured bytes, extracted representations, mappings, graph facts, declaration
tables, and dependency bookkeeping live only as long as the active run needs
them. Release them when their consumers finish. Temporary files for external tools
are working copies and shall be cleaned up, not retained as an archive. The next
run rebuilds its inputs. No intermediate-state database, replay store, serialized
working graph, or persisted extraction cache is part of this proposal.

Final reports may contain the excerpts, locations, source identities, and failure
reasons needed to explain results. They do not contain a checkpoint for resuming
the pipeline. Existing optional result export, baselines, and provider-call caches
keep their separate contracts; this work does not expand them to save pipeline
state. Internal representation changes discard old working data rather than
versioning or migrating it.

### Recompute before optimizing

The runtime tracks computation dependencies independently of content edges. A
comment/code check depends on both operands even when no relationship edge exists.
A coverage check also depends on inventory membership and the successful search
for covering records, including a search that returned none.

The first implementation recaptures declared sources, rebuilds discovery and
extraction, and reruns every selected relationship rule on each watch trigger.
Any change to watched roots, configuration, providers, or extraction semantics
invalidates that run. Unknown event scope also forces a full run. Cancellation
prevents a superseded run from replacing the current report.

Trusted worker filesystem reads, network calls, clock reads, and mutable state
remain outside automatic tracking. Such workers have no reusable-verdict claim.
A full rerun reevaluates them when triggered; it cannot detect an unwatched remote
change. Hosts must expose manual refresh or polling for those dependencies and
state that results describe the last execution. Exact provider-call caching
retains its existing contract; this proposal adds no persistent rule-result cache.

## Approaches considered and rejected

The selected approach combines ordinary rule code with bounded, host-managed
inputs. The closest execution comparison is Pants, while UIMA provides a useful
comparison for separate analysis representations. We adopt those divisions of
responsibility without adopting either framework. The
research comparison records
primary sources and the limits of each comparison.

| Approach                                                                       | Benefit                                                                                            | Decision and reason                                                                                                                                                                                                                                                                                                  |
| ------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Keep workers limited to `Neighbors` and `ChainHead`, as in ADRs 0016/0022      | Small host API with predictable traversal behavior.                                                | Rejected as the authoring boundary. A new traversal would require a core change. Workers can traverse bounded facts in ordinary code; the two selectors remain conveniences. Process isolation does not require this restriction, as ADR 0038's callbacks demonstrate.                                               |
| Make every comparison a content-graph operation                                | One representation for all multi-operand checks.                                                   | Rejected. Comment/context pairs and separate document inputs already carry their operands. Adding edges would duplicate facts and could imply semantic ownership that syntax association does not establish.                                                                                                         |
| Adopt Checkov-style graph-policy blocks, CodeQL's QL model, or SHACL shapes    | Declarative policy composition and opportunities for specialized validation or query optimization. | Rejected as the required policy-authoring model. It would make a language and its predicates part of the core's responsibilities. Our authors need unrestricted ordinary code over managed inputs. This concerns Checkov's YAML graph-policy approach; it does not imply that Checkov lacks Python checks.           |
| Adopt a complete Pants/Skyframe-style engine with adaptive dependency requests | Discover dependencies during execution and reuse work through a managed computation graph.         | Deferred. A bounded preplanned slice serves the first consumers through the existing worker contract. Adaptive graph requests need a consumer that cannot fit that model, plus explicit round, byte, deadline, and coverage bounds. We retain the lesson that undeclared reads prevent safe reuse.                   |
| Add unrestricted worker callbacks or ambient source discovery                  | Let a worker fetch whatever later traversal needs.                                                 | Rejected. The host could not establish a finite captured scope, account for all work, or justify absence and cache reuse. A future managed callback must enforce those constraints.                                                                                                                                  |
| Add Salsa or differential-dataflow incrementality now                          | Avoid recomputing unaffected functions or iterative graph results.                                 | Deferred until measured rerun costs justify it. Neither system repairs missing dependency declarations or uncertain extraction. Full recomputation supplies the correctness reference for later incremental tests.                                                                                                   |
| Replace existing facts and evidence with a universal CAS, RDF, or code graph   | Share a broad representation and query model across analysis components.                           | Rejected for this delivery. The first consumers need typed inputs and native evidence, already represented in the Rust contracts. A replacement would add mapping and integration work without a demonstrated requirement. UIMA's separate views and PROV's derivation distinctions remain useful design references. |
| Infer finding continuity from text similarity                                  | Relocate content despite edits or path changes.                                                    | Rejected for automatic acceptance transfer. Similarity-based content grouping, as documented by Acrolinx, does not establish that the same finding occurrence survived. ADR 0040's correspondence contract remains authoritative.                                                                                    |

Semgrep Code is a useful commercial comparison for cross-file analysis, but its
separate proprietary binary is a packaging choice, not evidence that our rules
need a second engine. Its language-specific interprocedural analysis is outside
this proposal's scope. We do not infer an architectural necessity from that
product boundary.

## Consequences

Full recomputation costs more than selective invalidation. Bounded graph inputs
may reject a large inventory that a streaming or adaptive engine could process.
Those are deliberate initial limits. The graph follow-up must demonstrate that the
producer, schema, and scope-validation machinery pays for itself in a concrete
coverage rule; the mapped-prose follow-up must demonstrate comparisons without a graph.

Adaptive execution requires a consumer whose dependencies depend on earlier
facts. Incremental execution requires measured costs, complete dependency
records, and equivalence tests against full recomputation. Broader shared data
models require multiple consumers or a concrete interoperability obligation.
Symbol resolution, a universal code graph, a general query language, and migration
machinery remain outside this proposal.
