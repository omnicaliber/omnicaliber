---
status: accepted
date: 2026-12-03
visibility: public
---

# 0026: Classify conceptual artifact type as a gated, cached facet that rulesets target

## Context

Rule selection today keys off **format**: a file extension picks an
[`Analysis`](../../src/rules/catalog.rs) (`Prose`, `Html`, `Pdf`, `Svg`,
`ImagePixels`, …), and every artifact of that format is treated identically.
Format answers *what parser/extractor does this need*; it cannot answer *what
kind of thing is this*, which is what most useful policy wants to target. Every
Markdown file is "prose plus front matter" whether it is a spec, a blog post, a
README, or a changelog; every image is just an image whether it is a chart, a
portrait, or a logo. internal/184 asks to close that gap: determine an artifact's
conceptual (semantic) type, and let a ruleset target artifacts *by that type*
instead of hand-mapping it onto paths.

> "Follow the recommended Tufte guidelines for all charts/graphs."
> "Documentation should be written in Simplified Technical English."

The owner names a kind of artifact (`chart`, `documentation`), not a glob or a
format. Any artifact the classifier labels a chart inherits the Tufte ruleset; a
logo in the same directory does not. Two surveys bracket this: the
conceptual-artifact-type-classification survey
(internal/180) studies how to *produce* the type, and the
composable-rules-by-semantic-type survey
(internal/91) studies what to do with it. Both are research only; this ADR fixes the
**categories and contracts** so the capability can be built, and like
[ADR 0016](0016-relationship-overlay.md), [ADR 0022](0022-relationship-check-contract.md),
and [ADR 0023](0023-open-world-fact-checking.md) before it, it does not wire the
pipeline end-to-end. It changes no existing rule and no golden spec, because it
adds no observable behavior yet.

The choice needs a durable record because it constrains several components and
is costly to reverse:

- **It is easy to weld conceptual type to format and never undo it.** SonarQube's
  "quality profile per *language*" is the cautionary tale both surveys cite: once
  "type" collapses into the concrete representation, the same policy is
  re-authored per representation and the two axes can never vary independently.
  Which axis conceptual type lives on is a one-way door.
- **The vocabulary and the single-label-vs-facets shape bind the config surface,
  the cache key, and the dispatch contract at once.** Genre is genuinely
  multi-label (a README that is half tutorial; a chart embedded in a doc), so
  whether a span/artifact carries one type or several from orthogonal namespaces
  decides the shape of the classifier call, the cache key, and what "which rules
  fire" means. The type-class coherence warning (Wadler & Blott) applies: if two
  signals assert different types over the same span, dispatch must be
  deterministic.
- **A linter that makes a paid model call per file to decide a type a path glob
  already implies would be rightly distrusted.** The cascade, the gate, and the
  cache key together are a correctness-and-cost contract, not a local algorithm
  choice.

## Options

The capability decomposes into five questions. For each, the surveyed systems
converge on one shape, and the alternatives below are the ones they warn against.

1. **What axis does conceptual type live on:** a value of the existing
   `Analysis`/format enum, or an orthogonal facet classified separately?

   - *Fold it into `Analysis`.* One axis, no new machinery. This is SonarQube's
     "type = language" trap: a spec-requirement rule and a blog-SEO rule both
     want `Prose`, so the format enum would have to split into
     `SpecProse`/`BlogProse`/… and every format-level capability re-states itself
     per conceptual type. The surveys are unanimous this is the mistake.
   - *A separate orthogonal facet.* Conceptual type answers a different question
     than format and varies independently; the DLP products (Purview, Macie)
     never fold "sensitivity" into "file type," and the composable-rules survey
     models exactly this as its `audience/*` gate.

2. **What is the vocabulary, and where does the label space come from:** a fixed
   built-in taxonomy, free-text model output, or an owner-defined namespaced set
   derived from the enabled rules?

   - *Fixed built-in taxonomy.* Predictable but wrong-sized: it is never exactly
     the set the project's rules care about, and extending it is a release.
   - *Free-text type string from the model.* A generated type can be misspelled,
     novel, or out of set, so you are parsing and normalizing model prose, with
     structured-output errors by construction.
   - *Owner-defined, namespaced, config-derived option set.* The label space is
     "the types that an active, type-constrained rule targets," plus an explicit
     `other`/`unknown`. Google Document AI's custom classifier validates the
     "describe the types, don't train" contract; the project already uses
     namespaced, versioned concept identifiers (`spec/Requirement`).

3. **Single-label or facets:** one type per artifact, or orthogonal facet
   namespaces a span/artifact can carry several of at once? Genre is genuinely
   multi-label (web-genre research proposed multi-label WGI precisely because "a
   web page can share conventions of several genres"). A single forced `Choice`
   is simplest but cannot express "spec *and* tutorial" or a chart embedded in a
   doc; full typed-feature unification (Carpenter 1992) handles conflict but is
   far heavier than a first version needs.

4. **How is the type produced:** one model call per artifact, deterministic
   signals only, or a cheap-to-expensive cascade with the model last?

   - *A model call per artifact, always.* Simple and uniform, but pure cost and a
     potential wrong answer for a file whose path is literally `docs/adr/0023-*.md`.
   - *Deterministic signals only.* Free and exact where a signal exists, but
     cannot classify the genuine ambiguous remainder.
   - *A cascade, model last (Linguist's model).* Front-matter `type:`, path glob,
     filename resolve most artifacts for free; the model runs only on the
     remainder, and only when a rule is gated on type. The trained
     disambiguator-of-last-resort is exactly where Linguist puts naive Bayes.

5. **How does a ruleset bind to a type, and what happens when nothing can emit
   it:** bind to a format adapter, or to the type, and on an unsatisfiable
   requirement fail loud or pass silently? The composable-rules survey and internal/183
   are explicit that a ruleset whose required type no provider/classifier can emit
   must be reported as a skipped capability, never a silent pass. The inverse
   failure, a ruleset that quietly does nothing, is the one that erodes trust.

## Decision

Adopt the orthogonal facet, the owner-defined config-derived vocabulary,
single-label-within-a-facet with multi-label across facets, the deterministic-
first cascade with a gated `Choice` fallback, and loud rejection of unsatisfiable
ruleset requirements. The pipeline for one facet:

```mermaid
flowchart TD
    A[Artifact snapshot] --> G{"any enabled rule gated<br/>on this facet?"}
    G -- no --> N[No classification: zero calls]
    G -- yes --> D{"deterministic signal?<br/>front-matter type: / path glob / filename"}
    D -- "yes (owner intent)" --> T["Facet value set; source = declared/path/filename"]
    D -- no --> C{"calibrated Choice over<br/>configured types + other/unknown"}
    C -- "score >= threshold" --> T
    C -- "below threshold" --> U["unknown: default ruleset, not a guess"]
    T --> R["Dispatch: every ruleset whose target type is present runs; findings union"]
    U --> R
```

### Conceptual type is an orthogonal facet, never a value of `Analysis`

A conceptual-type value is a **facet** in the sense the composable-rules survey
uses the word (the same shape as its `audience/external` gate), classified
separately from and orthogonal to the [`Analysis`](../../src/rules/catalog.rs)
format axis. `Analysis` keeps answering "what parser/extractor does this need";
the facet answers "what kind of thing is this." A spec and a blog post are both
`Prose`; a chart export and a logo are both `ImagePixels`; the facet is what tells
them apart. Collapsing the two axes is explicitly rejected (the SonarQube trap).

The facet attaches to the **whole artifact** by default, which is the common case
("this document is a spec") and the smallest useful version. It **generalizes to a
span-anchored concept** through the overlay category [ADR 0023](0023-open-world-fact-checking.md)
established, for the richer case of a typed sub-region (a chart embedded in a
doc): a span concept is the same facet value carried on a stand-off,
snapshot-anchored range rather than the artifact. Start artifact-level; reach for
the span overlay only when an embedded typed region needs its own ruleset. A
conceptual type is neither an edge ([ADR 0016](0016-relationship-overlay.md)) nor,
in the artifact-level case, a span concept. It is a classification *of* the
artifact that gates dispatch.

### The vocabulary is a rule-authoring choice; the option set is derived from active rules

Two separate decisions, deliberately kept apart. **Which vocabulary to standardize
around is a rule-authoring concern, settled when a type-constrained rule is
defined, not when an artifact is classified.** An author names the rule's target
type from a namespaced, versioned vocabulary (`genre/spec@1`, `chart/*@1`),
optionally aligned to a
[schema.org `CreativeWork`](https://schema.org/CreativeWork) or
[DCMI](https://www.dublincore.org/specifications/dublin-core/dcmi-type-vocabulary/)
base type for interchange, never inventing a competing universal taxonomy.
Standardizing the identifier is what lets independently-authored rulesets that
target the same kind of thing agree, and lets the classifier emit a label the
rules recognize. This matches the project's existing namespaced concept
identifiers and the composable-rules survey's facet convention.

**The classifier's option set is then derived, not configured: exactly the types
that at least one active, type-constrained rule targets, plus an explicit
`other`/`unknown`.** It is never the whole vocabulary, and not even every type the
config names: a type no active rule is gated on has no consumer, so classifying
for it is pure cost. A project typically cares about a handful of types, and the
option set is exactly that handful. This is the same gate as "zero calls when no
rule is gated on the facet," applied at the granularity of a single type.
Vocabulary alignment (the schema.org/DCMI anchor, and the SARIF taxon it maps to)
is naming and interchange metadata on those few types; it **does not widen the
option set**. Fixing the taxonomy (making the active type set mutually exclusive
and exhaustive, always with an `other`) is the highest-leverage work and precedes
any prompt tuning.

### Single-label within a facet; multi-label across facets; dispatch is the union

Model conceptual type as **one or more orthogonal facet namespaces** (`genre/*`,
`chart/*`, `audience/*`). **Within a facet, start single-label**: one calibrated
`Choice` picks one value (or `unknown`). **Across facets, an artifact carries
several values at once**: this is where real multi-label lives (a `genre/spec`
that is also `audience/external`), the N-degrees-of-separation / faceted-
classification model, not one overloaded taxonomy. Dispatch semantics start at
the simplest coherent point the composable-rules survey names: **every ruleset
whose target type is present runs independently, and findings union.** Defer
typed-feature unification and conflict models until a real conflict appears.
This settles internal/184's single-label-vs-facets question: single-label per facet,
multi-label by composing facets, union dispatch.

### Classification is a deterministic-first cascade; the model is the last resort

Follow Linguist's cascade and the decision-model discipline's first rule, *does
this even need a model?*

1. **Gate on need.** If no enabled rule is gated on a facet, classify nothing for
   it: zero calls. Classifying unconditionally is pure cost.
2. **Deterministic signals first, and they win.** An explicit front-matter `type:`
   (parsed by [`front_matter`](../../src/artifacts/markdown/front_matter.rs)), a
   path glob (`blog/**`, `docs/adr/**`, reusing the override globs in
   [`config`](../../src/config.rs)), or a filename (`README`, `CHANGELOG`) resolve
   most artifacts for free and *exactly*. An explicit signal is the owner's
   declared intent and **overrides** any model guess.
3. **The model only for the genuine remainder.** Run it only on artifacts no
   deterministic signal classifies *and* for which some enabled rule is gated on
   the facet.

### When the model runs, it is one format-specific `Choice` over a bounded slice

Conceptual type is a single bounded pick from a closed set, exactly a Jev
`Choice` (a bounded-pick decision, the sibling of the `noul` yes/no question
that [`src/decisions.rs`](../../src/decisions.rs) issues today), not a yes/no and
not free text. One `Choice` call per artifact per facet, options = the
configured types + `other`, yielding one calibrated answer per option and no
string to parse. The **cascade, caching, and facet model are shared, but the
fallback classifier is format-specific**: a text-slice `Choice` for prose, a
vision `Choice` for images. For prose the state block is a **bounded slice**:
front matter and the first heading verbatim, plus roughly the first 1-2k and last
~512 characters of body, because genre is recoverable from a head(+tail) slice
and a bounded slice keeps the call cheap *and* the cache key stable under body
edits. For images the state is the image itself.

### Cache the decision, keyed on everything that changes the answer

Reuse the SQLite+Moka decision cache ([ADR 0006](0006-persistent-decisions.md),
[`src/decision_cache.rs`](../../src/decision_cache.rs)), keying the
classification on `(content/slice hash, candidate option set, model, question version)`. The subtle, load-bearing consequence: **adding a conceptual type to
the config changes the option set, so cached classifications made against the old
set must not be reused**. The option set is in the key precisely so a config
edit invalidates the affected entries, the same discipline per-artifact
configuration requires for allowlists. The classification is anchored to the
immutable snapshot ([ADR 0002](0002-source-snapshots.md)) and re-run on content
change, which also makes it replayable in tests through the cassette
([ADR 0013](0013-decision-record-replay.md)).

### Rulesets target a type; an unsatisfiable requirement fails loud

A ruleset declares the conceptual type it targets (`requires: [genre/spec@1]`),
not an adapter or format; any artifact carrying that type activates it. Dispatch
runs a rule only on artifacts whose facets carry its target type. A ruleset whose
required type **no deterministic signal and no enabled classifier can emit** is
**rejected and reported as a skipped capability**, never a silent pass,
consistent with internal/183 and the composable-rules "reject, don't silently pass"
contract. The inverse (a ruleset that quietly matches nothing) is the failure
that erodes trust.

### Routing is inspectable and overridable

Classification is a routing hint, not an immovable truth. Extend the
`describe`-command surface ([ADR 0024](0024-describe-effective-ruleset.md), internal/181,
which already reports the effective ruleset for files/globs) with an
`--explain`-style trace showing, per artifact, **which
signal set each facet value** (declared / path / filename / model+calibrated
score) and **which type activated each rule**. A front-matter `type:` or a path
rule visibly wins over a model guess. This echoes the composable-rules "make
selection inspectable" contract and the project's existing per-rule explain
affordance.

### Calibration and the `unknown` escape

Do not gate on an LLM's self-reported confidence, which is uncalibrated. Use the
decision model's **calibrated** score and **validate the threshold on a labeled
sample** before automating. Route the uncertain middle to the default ruleset or
an explicit `unknown`, never to a guess; `unknown` and `other` are first-class
outcomes, distinct from "classified," so a low-confidence run is never read as a
confident misclassification. Thresholds are model-specific: a model swap is a
re-calibration, not a drop-in.

### Evaluation

Before adopting, validate on a labeled fixture set through the
[rule-testing harness](0012-rule-testing-harness.md) and the record/replay
cassette: spec, blog post, README, changelog, and marketing copy for prose;
chart, portrait, and logo for images; plus deliberately ambiguous and `other`
cases. Confirm deterministic signals win over the model, the calibrated threshold
routes low-confidence cases to `unknown` rather than guessing, a body edit does
not re-classify, and adding a type to the config invalidates the relevant cache
entries. Accept if free signals cover the obvious cases, the model is called only
on the ambiguous remainder, and the type is always explainable and overridable.

## Consequences

- **A new facet category to build and version.** The conceptual-type facet needs
  a representation (artifact-level by default, span-anchored via the 0023 overlay
  when needed), namespaced and versioned independently, with a migration story for
  a renamed or merged type (the semantic-annotation evolution warning). Its
  Plugin Communication Protocol wire delivery is a versioned change under
  [ADR 0008](0008-worker-plugins.md)/[ADR 0009](0009-worker-protocol-schema.md),
  deferred here as 0016 and 0023 deferred theirs.
- **The decision layer gains a `Choice` question and a vision-input classifier.**
  `src/decisions.rs` today issues `noul` questions; conceptual type adds a
  `Choice` question and, for images, a vision-modality call. The cache key gains
  the candidate option set and question version alongside the existing model and
  endpoint.
- **A config surface for target types and the derived option set.** Rulesets gain
  a `requires`/target-type declaration; the classifier's option set is computed
  as the set of types those active rules target, not configured directly. A
  deterministic signal table
  (front-matter `type:`, path globs, filenames) joins the existing override-glob
  machinery in [`config`](../../src/config.rs).
- **The facet must be data-only where dispatch reads it.** Classification is a
  decision-model judgment and belongs in the `semantic` layer (which may import
  `decisions`); the facet *value* that dispatch consumes must stay data-only, so
  it needs a `pup.ron` import boundary like the other owned overlays, the same
  gap 0023 flagged for the claim overlay.
- **Zero cost when unused; bounded cost when used.** No enabled rule gated on a
  facet means zero calls. When used, deterministic signals carry most artifacts
  for free and the model runs once per ambiguous artifact per facet over a bounded
  slice; cost scales with the ambiguous remainder, not the file count.
- **Classification is a silent bug class.** A wrong type routes the wrong ruleset
  (or none), so every signal tier and the model fallback need fixtures and the
  calibrated threshold needs a labeled sample; an uncalibrated threshold that
  over-trusts the head slice is the likeliest failure.
- **No runtime or golden-spec change in this ADR.** It records the architecture;
  the facet, the signal table, the gated classifier, dispatch, and the explain
  trace land in follow-on PRs that update the affected specs with their behavior.
- **Still deferred.** The gated `Choice` fallback classifier wired through the
  cache and cassette; the vision classifier for images; span-level typed regions
  via the 0023 overlay beyond the artifact-level default; the embedding-router
  optimization (faster than a generative call once a project's type set stabilizes
  and has labeled examples, but uncalibrated out of the box); facet-vocabulary
  governance and migration; and multi-label conflict resolution beyond the union.

## Relation to established systems

The conceptual-artifact-type-classification survey
and the composable-rules-by-semantic-type survey
are the sources. This design **follows** them where they agree and **diverges**
where a constraint they do not share forces it.

Where it follows:

- **Conceptual type as an orthogonal facet, classified once and reused across
  policies.** Microsoft Purview / Google Sensitive Data Protection / AWS Macie
  never fold sensitivity into file type, and classify once then drive many
  policies; the composable-rules survey's `audience/*` gate is the same shape.
- **A cheap-to-expensive cascade with the trained disambiguator last.** GitHub
  Linguist's cascade (modelines, then filename, then heuristics, then a
  naive-Bayes shortlist) is the structural template; the `Choice` call sits
  exactly where Bayes does.
- **Classify once, cache, decouple from the handler.** The semantic routers
  (vLLM, Aurelio, Red Hat) classify a request with a small fast model, cache it,
  and dispatch: "classify then route" as a pipeline.
- **Owner-defined labels from descriptions, not training.** Google Document AI's
  custom classifier labels into owner-defined types from names and descriptions
  with no training, the contract a `Choice`-from-options offers.
- **Stand-off, snapshot-anchored multi-label on one span, classifier decoupled
  from consumers.** UIMA's CAS, GATE's stand-off annotation, and RDF multi-typing
  for the span-level generalization; faceted ("colon") classification and
  N-degrees-of-separation for orthogonal facets over one artifact.

Where it diverges, and why:

- **Classification gated on rule need, not run unconditionally.** The IDP and DLP
  products classify every document as a matter of course; we make the classifier a
  *gate on work* (zero calls when no rule depends on the facet) because a linter
  that pays per file to decide a type a path glob implies would be rightly
  distrusted, and the cost story is itself a differentiator.
- **The label space is derived from configuration, not fixed or trained.** The
  surveyed classifiers carry a fixed taxonomy or a trained class set; ours is
  exactly "the types an active type-constrained rule targets," so what can be
  classified and what the rules can consume are the same set by construction, a
  coupling the general-purpose classifiers do not offer.
- **Deterministic signals override the model, and routing is inspectable.** The
  commercial classifiers are black boxes returning a label; we let a front-matter
  `type:` or a path rule win over a model guess and surface *which signal set the
  type* with its calibrated score, because a routing decision an operator cannot
  see or override is not reviewable.
- **Single-label within a facet, multi-label by composing orthogonal facets.**
  The linting world is weakest exactly here (Vale scopes, textlint node kinds, and
  Spectral aliases are single-axis or flat); we borrow the annotation/semantic-web
  model (orthogonal namespaced facets, union dispatch) rather than forcing one
  taxonomy or adopting heavyweight unification up front.
- **Unsatisfiable ruleset requirements fail loud.** SonarQube silently applies
  whatever profile matches the language; we reject a ruleset whose target type
  nothing can emit and report it as a skipped capability (internal/183), because a ruleset
  that quietly matches nothing is the failure mode that reads as "clean."

## Implementation (PR for internal/188)

The follow-on PR for internal/188 builds the mechanism end to end, as worked examples
over both modalities (the vision classifier for images, deferred in the original
ADR body, is included):

- **Decision layer.** A `Choice` primitive joins `noul`/`score` in
  [`src/decisions.rs`](../../src/decisions.rs): a bounded pick answered with one
  calibrated score per option. Its candidate set and a question version ride in
  the request body, so the SQLite+Moka cache and the record/replay cassette key
  on them: adding a type to the config widens the set and invalidates the
  affected rows, verified by a test.
- **Data-only facet.** [`src/facet.rs`](../../src/facet.rs) holds the
  `ConceptualType`, `Facet`, and `Facets` value types dispatch reads. The
  `pup.ron` `overlays_are_data` boundary holds it to the same
  data-only rule as the claim and relationship overlays.
- **Config surface.** A rule gains an optional `requires` target type; a `facets`
  section supplies each namespace its `Choice` wording, score gate, and
  deterministic signals (front-matter `type:`, path globs, filenames). The
  candidate option set is derived from the active rules' targets, never
  configured. An unsatisfiable `requires` is rejected at compile time.
- **Classifier and dispatch.** [`src/classify.rs`](../../src/classify.rs) runs
  the deterministic-first cascade (gate on need, deterministic signals win, one
  bounded `Choice` for the remainder, the uncertain middle to `unknown`) and the
  union gate. The two worked examples: a markdown document classified `genre/email`
  gates the new deterministic `prose-placeholder` rule; an image classified
  `chart/chart` gates the existing `image-visual-jev` pixel check.
- **Inspectable routing.** `describe` reports, per path, which type each rule
  requires and the facet plan (candidate set, signals, score gate, and which
  type activates which rule).

One surfacing step remains for a later PR: gating at run time inside the CLI
`check` loop, which needs the per-file relative path threaded to the signal
matcher and the fix loop reconciled. The classifier, the gate seam, and the
`describe` trace are all in place for it.
