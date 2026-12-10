---
status: accepted
date: 2026-12-02
visibility: public
---

# 0018: Add an ordering-rule family as named specification patterns over a trace

## Context

Every rule the engine runs asks a *point-in-time* question. A single-span rule
asks "is this title too long?"; a [relationship rule](0016-relationship-overlay.md)
asks "does this link resolve to a heading that exists?" Neither can express a
constraint on *order*: that one thing must appear **before** or **after**
another. The temporal/ordering research
(internal/132) found that this is a large, coherent rule family, not a set of
one-offs. The user-posed examples, "an acronym must be expanded before its first
bare use" and "a term must be defined before it is used," are literally the
oldest property in temporal reasoning (*S precedes P*), and so are checks the
engine already cares about (a spec must not reference a superseded ADR; a
requirement must eventually be covered by a test).

Three findings make this an architectural choice worth a durable record rather
than a local helper:

- **Borrow the vocabulary, not the logic.** Dwyer, Avrunin, and Corbett's
  property-specification patterns (Absence, Universality, Existence, Bounded
  Existence; Precedence, Response, and their chains, across five scopes) are a
  small named catalog that classifies **over 90% of 555 real temporal specs**.
  The pattern literature itself flags raw LTL as the usability problem the
  patterns exist to solve. So the *authoring surface* is a cross-cutting
  decision: it must be the named patterns, never LTL formulae.
- **A linter needs no model checker.** Model checking is expensive because a
  *program* has a branching, unbounded state space of all executions. A
  *document* in reading order is exactly one finite, fully known **trace**;
  checking a temporal property against one known trace is runtime verification
  done statically, in a single pass with bounded state. This fixes the execution
  model (a linear sweep) and rules out importing a state-space explorer.
- **The capability already half-exists.** `stale_adr_references` is already a
  precedence rule over supersession edges, and `neighbors`/`chain_head` already
  answer response/chain cases over the overlay graph. An ordering rule is "a
  relationship rule with a position constraint," so it must share the overlay's
  substrate and completeness discipline, not grow a parallel one.

The narrow question this ADR settles: **what the authored ordering-rule surface
is, and what evaluation model backs it.** It does not settle the policy-file
syntax for authoring one, which stays deferred with the relationship-selector
contract from ADR 0016.

## Options

1. **Bespoke per-rule code, as the comps do.** Vale's `conditional`, textlint's
   `unexpanded-acronym`, and Hyperlint each hand-built a define-before-use rule
   for the *one* case (acronyms), with no way to express the next ordering rule
   (defined legal term, footnote-before-reference) without new code. Cheap for
   one rule; it re-pays the cost for every new ordering question and never
   generalizes.
2. **A small named-pattern vocabulary over a trace (chosen).** Expose
   Precedence, Response, Absence, Existence, and Bounded Existence as named
   patterns parameterized by a Global-plus-one-boundary scope, authored against a
   typed observation stream (reading order) and the overlay's typed edges, each
   compiled internally to a single-pass or one-hop-reachability query. The Dwyer
   subset the 90%-coverage result says is enough, kept to the legible end of its
   usability curve.
3. **Raw temporal logic (LTL/CTL) with a checker.** Maximum expressiveness, and
   exactly what the pattern literature and §5 of the research argue against:
   LTL formulae are "complicated artifacts hard to compare, modify, or reason
   about," and a model checker's cost is justified only by a branching state
   space a document does not have.

## Decision

Adopt option 2: a named-pattern ordering-rule family in a new
[`src/ordering.rs`](../../src/ordering.rs) module, evaluated as a single pass
over a linear [`Trace`](../../src/ordering.rs) of typed observations.

- **Authoring surface is the named patterns, never LTL.** A rule is a
  [`Check`](../../src/ordering.rs): one \[`Pattern`\] (Precedence, Response,
  Absence, Existence, Bounded Existence) plus a \[`Scope`\]. Propositions
  (`Proposition`) and subject identities (`Subject`) are the typed-token
  vocabulary rules pair on, mirroring the open
  [`EdgeKind`](0016-relationship-overlay.md) vocabulary: a provider declares its
  own, and a mistyped one silently fails to match rather than erroring.
- **Evaluation is a linear sweep, not model checking.** Each pattern compiles to
  one pass with bounded state (a "seen-causes" set for Precedence, a per-subject
  counter for Bounded Existence, a last-response index for Response). The
  document *is* the model; there is no abstract state space to explore. This is
  the cost argument of research §5 made concrete, and it keeps ordering rules
  cheaper than most model-judged rules.
- **Scope stops at one boundary.** Only `Global`, `After Q`, and `Before R`
  ship. The research flags the full five-scope matrix (adding `Between Q and R`
  and `After Q until R`) as the authoring usability cliff; a single boundary
  fragment covers the legal "after the Definitions section" case without it.
- **Completeness is carried, not assumed**, inherited unchanged from the
  overlay. An absence-flavored finding (a use whose definition is nowhere, an
  existence miss) on an incomplete trace is reported as `Report::inconclusive`
  rather than a false positive; the same finding on a complete trace is a
  definite `violation`. A use whose definition appears *later in the analyzed
  scope* is always a definite violation (used before defined), complete or not.
- **Reuse the overlay for the graph cases.** Response and chain cases over
  non-linear structure stay one-hop `neighbors`/transitive `chain_head` queries
  on the ADR 0016 `DiGraph`; the requirements-covered-by-test example is a
  `neighbors` call, not new machinery.

## Consequences

- A new `ordering` module, exported from the crate root. It depends only on
  `std` and the crate's own `references`/`relationships` types; it adds no new
  third-party dependency.
- **The module is not yet wired into the execution pipeline or finding model.**
  Like the relationship overlay (ADR 0016), it returns a purpose-built
  [`Report`](../../src/ordering.rs) of `Violation`s rather than `Finding`s,
  because the finding model does not yet carry cross-fragment related locations.
  Wiring ordering rules into the check-context contract and the policy-file
  authoring syntax is the deferred follow-on, shared with ADR 0016's selector
  work.
  - Context (2026-12-03): [ADR 0022](0022-relationship-check-contract.md) has
    since delivered the finding-model half of that shared deferral: the finding
    model now carries cross-fragment related locations, and the relationship
    overlay's own example emits `Finding`s. Migrating `ordering`'s `Report` of
    `Violation`s onto that finding path is the remaining ordering-specific work;
    this consequence is left as written to record the state at acceptance.
- **The trace is supplied, not derived here.** The module checks an ordered
  observation stream; turning a parsed document (or a timecoded transcript) into
  that stream is the extractor's job. The first worked examples build the trace
  by hand in [`tests/ordering.rs`](../../tests/ordering.rs), one killer case per
  artifact type (prose acronym, legal defined term, transcript disclaimer,
  published-doc TODO, requirements coverage).
- **Dominance (branching "before on every path") is deferred.** The only genuinely
  new primitive the research names, precedence as dominance over the overlay
  graph, is not built; it waits for a concrete all-paths use case. Linear
  precedence and one-hop reachability cover the shipped examples.
- **Metric/bounded-time (MTL) is deferred.** "Within N seconds / three flashes
  per second" needs a real clock, which needs the extraction layer to emit
  timecoded fragments. The research promotes MTL from indefinitely-deferred to
  "first increment after the text family" on the strength of the timed-media
  compliance cases, but it is explicitly out of this increment. The transcript
  example here checks only the clock-free ordering half (disclaimer before
  claim). *(Superseded by [ADR 0021](0021-metric-temporal-ordering.md), which adds
  the metric layer; every other consequence here stands.)*
- **Context (2026-12-03): Allen's interval algebra is the vocabulary to reach for
  if this surface ever grows from point-events to interval relations.** The
  Cobra analyzer study records
  that Cobra, the one surveyed comp that matches over a flat token stream rather
  than an AST, composes matched spans with operators from Allen's interval
  algebra (`during`, `meets`, `precedes`, `follows`). The Dwyer patterns chosen
  above are point-event (does P hold at or after the instant Q); Allen's relate
  *intervals with extent*, which is the shape the metric layer
  ([ADR 0021](0021-metric-temporal-ordering.md)) introduced with
  `audio::Cue { start, end }`: a caption interval *during* a speaker turn, a
  disclosure interval *preceding* a claim window. If an interval-relation
  authoring surface is ever wanted, Allen's named relations are the cited
  precedent to reach for, the same way Dwyer's catalog is the precedent for the
  point patterns, and never raw LTL. Cobra also suppresses false positives with
  named-set algebra (`candidates - (candidates during exonerated)`); that idiom
  is a candidate mental model for the relationship-composition surface still
  deferred to [ADR 0022](0022-relationship-check-contract.md). This is a note to
  consider, not an adopted decision.
- **A general model checker, CTL/branching-time, past-time operators, and the
  full scope matrix are out of scope**, each gated on a concrete use case per
  research §8–§9.
- **Edge/observation construction is the same silent bug class as ADR 0016.** A
  mislabeled proposition is a wrong finding, so the family ships unit tests
  (`src/ordering.rs`) and per-artifact integration tests (`tests/ordering.rs`)
  covering each pattern, both scopes, per-subject pairing, and the
  complete/incomplete split.
