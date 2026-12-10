---
status: accepted
date: 2026-12-03
visibility: public
---

# 0023: Architect open-world fact-checking as a claim overlay and a gated web-grounded verifier

## Context

Open-world fact-checking (*is this claim true?*, judged against the open web) is
the third and most expensive of the three verification tasks the
fact-checking survey separates from
attribution (does the *cited* source support the claim?) and closed-world
grounding (do the *supplied* artifacts support it?). The survey is explicit that
it "belongs behind the paid-operation controls, not in a default local run."
internal/174 asks to implement it as two cooperating pieces: a claim-extraction
front-end with a suitability gate, and a web-grounded verifier.

Neither piece has a home in the current architecture, and both constrain several
components, so the design needs a durable record before code lands:

- **There is no semantic-overlay concept provider.** The
  semantic-overlay survey calls a
  typed-concept provider "a proposed new extension category" that needs "new wire
  messages … a versioned protocol design under ADR 0008," and the
  claim-detection survey
  places claim extraction at that extension point rather than in the rule layer.
  Today [`src/relationships.rs`](../../src/relationships.rs) is a `petgraph`
  overlay of *edges between fragments* ([ADR 0016](0016-relationship-overlay.md),
  [ADR 0022](0022-relationship-check-contract.md)); nothing emits span-anchored
  typed concepts with features.
- **The decision provider is not pluggable.** The
  pluggable-decision-models survey
  treats a provider abstraction and the Parallel Decisions dialect as proposals.
  Today [`src/decisions.rs`](../../src/decisions.rs) hard-codes one vendor's
  endpoint and wire shape (OpenRouter's System One `noul`), and the built-in
  rule catalog carries only a boolean `requires_provider`, wired to that one
  client.

This ADR fixes the **categories and contracts** that let the pipeline be built
without the Checkov-style backend rewrite [ADR 0016](0016-relationship-overlay.md)
warns against: where a claim lives, which judgment stays local and free, which
runs behind the budget, and how a verdict binds to evidence. Like 0016 and 0022
before it, it does not wire the pipeline end-to-end through the execution path;
the Plugin Communication Protocol delivery of concept overlays and the runtime remain
deferred.
It changes no golden spec, because it adds no observable behavior yet.

## Options

The pipeline decomposes into four questions. For each, the surveyed systems
converge on one shape, and the alternatives below are the ones they warn against.

1. **Where does an extracted claim live:** in the rule that checks it, as a
   relationship edge, or as a typed concept in a semantic overlay?
   - *In the rule.* Every surveyed open-world pipeline (VeriScore, SAFE,
     FActScore) bundles extraction inside the one verification tool. For us this
     would re-extract claims once per consumer (the suitability gate, the
     verifier, and later attribution and grounding), the "every rule extracts its
     own inputs" baseline the semantic-overlay survey exists to beat.
   - *As an edge.* 0016's overlay models relationships *between* fragments. A
     claim is a span-anchored *node* with typed features (entities, dates,
     quantities, qualifications), not an edge; forcing it into the edge model
     loses the features a verdict needs.
   - *As a typed concept in an overlay.* A stand-off, span-anchored concept that
     several consumers read, matching UIMA's CAS, GATE's stand-off annotation,
     CodeQL's set-based classes, and spaCy's extension attributes.
2. **Which judgment decides a claim may be checked against the open web at all,
   and where does it run:** inside the paid web call, or as a separate local
   predicate? A claim that references internal project information (roadmap
   status, private metrics, unreleased features) cannot be verified against the
   open web, and sending it to an external API both yields a meaningless verdict
   and leaks internal content. No surveyed open-world system has this gate,
   because each operates on a public corpus. The choice is whether to fold the
   decision into the provider or keep it as a cheap, cached local precondition.
   A related cost question is whether to also throttle the paid call by
   *salience* (how much a claim is worth checking), given salience is an unstable
   label that should not gate correctness by default: as a mandatory ranking, as
   a recorded feature the rule filters on, or not at all.
3. **How is the web-grounded verifier integrated:** as a bespoke
   retrieve-then-entail stack, or as one more pluggable decision-provider
   dialect behind the existing provider/accounting/cache seam? FActScore, SAFE,
   and VeriScore each build their own retrieval and natural-language-inference
   loop. Parallel Decisions instead packages retrieval, verdict, and citations as
   a typed System One answer, which can ride the seam the local Jev rules already
   use.
4. **How does a verdict bind to evidence:** document- or claim-level with
   provider-shaped citations, or snapshot-anchored to the claim span with grounded
   original evidence? Parallel returns citations at *request* granularity, so the
   binding granularity (one claim per request, or a claim id carried through) is
   part of this question.

## Decision

Adopt the overlay concept, the local suitability gate and configurable salience
floor, the pluggable dialect, and the snapshot-anchored verdict. The pipeline is:

```mermaid
flowchart TD
    A[Artifact snapshot] --> B["Claim overlay: emit claim/Claim@1 concepts<br/>with verifiable flag, suitability, and Jev salience features"]
    B --> C{"verifiable and suitable?"}
    C -- "no (internal or not checkable)" --> Y[Not sent: withheld or not a checkable claim]
    C -- yes --> S{"fact-check rule: salience >= configured floor?"}
    S -- below floor --> Z[Skipped: below configured salience floor]
    S -- at or above floor --> E["Parallel Decisions verifier (paid, budget-gated)"]
    E --> F["Verdict + citations, bound to the claim span"]
```

### Claims are typed concepts in a new semantic-overlay category

A claim-detection provider emits typed `claim/Claim@1` concepts anchored to
original source byte spans, following the semantic-overlay survey's contracts:
stand-off annotation separate from the artifact, stable identity within one
snapshot, support for overlap, and several evidence ranges per concept. Extraction
is span-preserving and meaning-preserving per
[Claimify](https://aclanthology.org/2025.acl-long.348/) (selection,
disambiguation, decomposition) and
[VeriScore](https://arxiv.org/abs/2406.19276): a claim retains its entities,
dates, quantities, and qualifications, and a mixed sentence is trimmed to its
verifiable part so the verdict attaches to that span, not the surrounding
sentence. The concept carries a `verifiable` flag targeting objective,
specific, decidable claims rather than subjective check-worthiness: the
claim-detection survey's 1-of-880 inter-annotator result argues against learning
an importance score as a *gate*. The concept also records two model-derived
features the downstream paid rule reads: `open_world_suitable` (the egress
judgment below) and a `salience` score. Recording salience rather than gating on
it keeps every verifiable claim extracted and lets the fact-check rule decide, by
configuration, how much salience is worth paying to check. These model-derived
features carry their producer and model identity and an uncertainty value, per
the semantic-overlay survey's contract for derived features. Salience here is a
**general** estimate of how much a claim matters; document-, artifact-, and
domain-specific salience is deferred to future work. Claimify and VeriScore
inform the extraction
*contract* (what a good claim is), not the runtime method: the detector targets
the claim-detection survey's production lineage, a fine-tuned small transformer
or a cached text decision predicate, which the survey reports matches or beats a
prompted LLM at lower cost, rather than an LLM prompt per sentence. That is what
keeps extraction on the local, default path. Extraction distinguishes absent,
unknown, and failed, so a failed extraction yields incomplete coverage rather
than an empty claim set that makes every downstream check appear to pass.

This is a **new extension category**, a sibling of the relationship overlay, not
the rule layer and not the edge model. The concept vocabulary is open and
namespaced like 0016's `EdgeKind`, so `claim/Claim@1` is one declared type among
others, and claims may later participate in relationships (0016's "same meaning"
and "shares evidence" edges) without changing this contract.

### The suitability gate is a local, cached System One decision

Each verifiable claim passes through a **local** System One text decision (a Jev
`noul` question asked through the existing
[`OpenRouter`](../../src/decisions.rs) client, or any local provider once the
provider is pluggable) that classifies it
open-world-suitable versus internal or otherwise unverifiable against the open
web. This is the decision-model fit the
pluggable-decision-models survey
describes: a cheap, bounded, typed classification, cached per
decision caching on input, model, and
prompt. The result is recorded on the concept as `open_world_suitable`, and the
fact-check rule treats it as a **hard precondition**: the "which claims leave the
building" judgment stays local and free, so internal content is never sent to an
external web-grounded API. A claim classified internal is *withheld* with a
reason, which is distinct from both "not a claim" and any verdict.

### Salience is a recorded feature; the fact-check rule applies a floor

The same overlay records a `salience` score (a Jev System One `score`, the
ordinal primitive, rather than the `noul` boolean the suitability gate uses),
assessed locally and cached on the same input/model/prompt key. Salience does
**not** gate extraction: a verifiable, suitable claim is always extracted and its
salience recorded. Instead the fact-check rule carries a configurable minimum
**salience floor** and sends only claims scoring at or above it to the paid
verifier. The floor defaults to `0.0`, so by default salience filters nothing and
every verifiable, suitable claim is checked; raising it trades coverage for cost.
A claim below the floor is *skipped for low salience*, a state distinct from a
withheld-internal claim and from any verdict, so a cost-capped run is never read
as "nothing to check."

Why a recorded feature plus a rule-owned floor, not a default ranking: salience
is an unstable label (the 1-of-880 result), so it must not silently decide
correctness. Recording it and exposing the floor as configuration puts the
cost/coverage tradeoff in the operator's hands, which is where the claim-detection
survey says salience belongs. Like every probability threshold, the floor is
model-specific and needs calibration against the configured decision model
(pluggable-decision-models survey).

**Which stage owns the salience score is provisional.** For now it is cheapest to
assess salience in the **same Jev request** that judges verifiability and
suitability: the decision API already takes several named questions per call
(`src/decisions.rs`), so adding the `score` question is one more answer on a call
the overlay already makes, with no extra round trip. This couples the salience
estimate to what that single call can see (the claim and its local context).
Revisit the ownership if verifiability later moves to a separate detector (a
small transformer that cannot also score salience), or once salience needs
document-, artifact-, or domain-level context the per-claim call lacks: salience
may then move to its own stage or consumer rather than riding the extraction call.

### Verification is a pluggable decision-provider dialect behind the budget

Generalize the single hard-coded client in `src/decisions.rs` into a provider
abstraction selected by configuration, carrying endpoint, **wire dialect**,
authentication mode, model, input modality, and a web-grounding-with-citations
capability, keeping OpenRouter/Jev as the unchanged default. **Parallel
Decisions** (`https://api.parallel.ai/v1/decisions`) is the web-grounded dialect:
a typed System One answer that retrieves web evidence and returns citations with
source URLs and excerpts. Claims are text, so Parallel's text/JSON-only modality
is no constraint here.

The verifier runs **only** over spans the overlay typed verifiable **and**
open-world-suitable **and** scoring at or above the rule's configured salience
floor, and only behind the opt-in paid-operation
controls ([ADR 0020](0020-mcp-budget-gated-paid-rules.md),
paid-check cost controls,
MCP paid-operation controls):
never in a default local pass. It reuses the existing metering (reserve before
dispatch, settle after), the decision cache, and cancellation of superseded
requests ([ADR 0011](0011-resident-core-cancellation.md)). The cache key gains
the **dialect** alongside the endpoint and model, since two providers can share
an endpoint and model string yet serialize differently
(pluggable-decision-models survey).

### Verdicts bind to the claim span with grounded, cited evidence

A verdict surfaces four distinct outcomes, **supported**, **contradicted**,
**insufficient evidence**, and **ambiguous**, and keeps a **retrieval failure**
distinguishable from any of them: a failure to establish support is not a
conclusion about the claim. This follows the fact-checking survey's guidance and
the finding model's separation of severity from confidence
([ADR 0014](0014-finding-severity-and-confidence.md)); a capped or failed run is
never read as clean.

Because Parallel's citations are **request-level**, verification binds **one
claim per request** (or carries the claim id through the request) so each citation
attaches to the specific claim span rather than a document-level blur. The verdict
links to the citation URLs and excerpts and to the original claim span, bound to
one immutable snapshot ([ADR 0002](0002-source-snapshots.md)) and grounded as
original evidence ([ADR 0007](0007-original-evidence.md),
[evidence spec](../requirements/evidence.md)): the external citation is
provenance recorded with the verdict, not a fragment of the inspected artifact.
For interchange, a verdict can later export to schema.org `ClaimReview` while the
internal vocabulary stays project-defined (claim-detection survey).

### Sequencing and evaluation

Part 1 (the overlay and the suitability gate) is a prerequisite for Part 2 (the
Parallel verifier) and lands first: the paid call runs only on suitable spans, so
extraction and the egress gate must exist before verification. The pluggable
decision-provider abstraction belongs to Part 1, not Part 2: the gate is only
local and free once a local or cheap provider can back it, so the provider
refactor lands with the gate rather than with the Parallel dialect. Attribution
and closed-world grounding, the cheaper neighbors, stay tracked separately.

Before adopting the pipeline, evaluate it on representative project documents:
missed claims, meaning changes during extraction, evidence relevance, verdict
errors, and per-document web-retrieval cost. Evaluate the suitability gate
**asymmetrically**: withholding a claim that was in fact public is cheap, but
sending a claim that should have been withheld is a data leak, so measure recall
on internal content, not only precision, and have the gate fail closed (withhold
on low confidence) consistent with [ADR 0020](0020-mcp-budget-gated-paid-rules.md).
Bound the paid cost: one request per claim makes web-retrieval spend scale with
the number of verifiable, suitable claims per document above the salience floor,
which the 0020 budget's reserve-before-dispatch throttles, the configurable
salience floor reduces, and claim grouping (deferred) later reduces further.
Measure the floor's effect on coverage too, so a high floor's skipped claims stay
visible rather than reading as checked-and-clean.

### Context added 2026-12-09: background-knowledge prior

The local gate request now also asks whether the gate model's background
knowledge alone says the claim is false. When that probability meets a
configurable threshold for a cleared, salient claim, the rule reports
`prior-contradicted` and skips the verifier, including a grounded one. This
adds a stage before verification without changing the decisions above. The
egress gate and salience floor still run first, so a withheld claim is never
reported from the prior. The finding has its own `check_id`, carries no
citations, and says it has no retrieved evidence, so it never reads as a
grounded verdict. Only the verifier can report `supported`. The threshold
defaults to `0.9` and needs calibration per gate model; `null` disables the
stage. See [fact-checking](../requirements/fact-checking.md#background-knowledge-prior).

## Consequences

- **A new overlay category to build and version.** The claim overlay needs a
  concept schema, namespaced and versioned independently of the Plugin Communication
  Protocol,
  with the semantic-overlay survey's contracts (byte-range and snapshot
  preservation, overlap, absent/unknown/failed states). Its Plugin Communication
  Protocol wire
  delivery is a versioned change under [ADR 0008](0008-worker-plugins.md) and
  [ADR 0009](0009-worker-protocol-schema.md), deferred here exactly as 0016
  deferred the relationship contract.
- **The decision provider becomes dialect-aware.** `src/decisions.rs` grows a
  provider abstraction and a Parallel dialect; the cache key grows the dialect.
  Thresholds do not transfer across models, so a provider or model swap is a
  re-calibration, not a drop-in (pluggable-decision-models survey). The built-in
  rule catalog's boolean `requires_provider` is insufficient for a rule that
  needs a *web-grounded* provider specifically; a capability requirement replaces
  or extends it, and a rule needing a capability the configured provider lacks
  must fail fast, as a missing provider already does.
- **Local features, paid verification, with a cost knob.** Extraction, the
  suitability judgment, and the salience score are all local/cheap (a small
  classifier or cached text decisions, which the batched decision API can ask in
  few requests); only verification is paid and budget-gated. The suitability
  feature keeps internal content off the wire entirely; the optional salience
  floor lets an operator throttle how many suitable claims reach the paid call. A
  new `salience_floor` knob on the fact-check rule (0.0 to 1.0, default 0.0)
  exposes it; its value is model-specific and needs calibration like the other
  decision thresholds.
- **The overlay module needs its own import boundary.** The claim overlay must
  stay data-only (derived, immutable, consumed by rules) for the single-`Finding`
  path to hold, so it needs a `pup.ron` rule denying `reporting`, `plugins`, and
  execution orchestration, like the other owned modules. `src/relationships.rs`
  has no such boundary today; adding one for the existing overlay and the new one
  together closes that gap.
- **One finding and evidence path.** A verdict is an ordinary `Finding` with
  grounded evidence and cross-artifact-style citation provenance; reporting,
  baseline fingerprinting, suppression, and grounding flow through the existing
  tail, as 0022 established for cross-artifact findings. Retrieval failures and
  withheld (internal) claims are first-class states, not findings dressed as
  conclusions.
- **Extraction and edge construction remain silent bug classes.** A wrong span,
  a meaning-changing split, or a mis-typed `verifiable` flag becomes a wrong
  verdict. Each stage needs its own fixtures and evidence through the
  [rule-testing harness](0012-rule-testing-harness.md) and the record/replay
  cassette ([ADR 0013](0013-decision-record-replay.md)) for the model calls.
- **No runtime or golden-spec change in this ADR.** It records the architecture;
  Part 1 and Part 2 land in follow-on PRs that will update the affected specs
  with their behavior.
- **Still deferred.** Plugin Communication Protocol delivery of concept overlays;
  concept-schema
  governance (which `claim.*` types are blessed, versioning and migration);
  claim grouping and deduplication (the "same meaning" and "shares evidence"
  relationships the fact-checking survey keeps separate); document-, artifact-,
  and domain-specific salience (the salience feature is a **general** estimate for
  now); and the cheaper neighbors, attribution and closed-world grounding.

## Relation to established systems

The fact-checking survey, the
claim-detection survey,
the semantic-overlay survey, and
the pluggable-decision-models survey
are the sources. This design **follows** them where they agree and **diverges**
where a constraint they do not share forces it.

Where it follows:

- **Stand-off, span-anchored typed concepts over immutable source**, reusing one
  extraction across consumers: UIMA's CAS, GATE's stand-off annotation, spaCy's
  extension attributes, and CodeQL's set-based classes (a concept need not replace
  the parser node; multiple classifications can describe the same text).
- **Meaning-preserving, verifiability-first extraction**: Claimify's
  selection/disambiguation/decomposition and VeriScore's verifiable-claim filter
  for the extraction *contract*, attaching the verdict to the trimmed verifiable
  span; and the claim-detection survey's production lineage (a fine-tuned small
  transformer or a text decision predicate) for the extraction *method*.
- **Web-grounded typed verification with citations as the open-world building
  block**: Parallel Decisions, with Factiverse and Originality.ai (Perplexity
  Sonar) as commercial open-world comparators.
- **Default-off, budget-gated paid external calls**: our own
  [ADR 0020](0020-mcp-budget-gated-paid-rules.md) and its research.

Where it diverges, and why:

- **A suitability and egress gate before retrieval.** No surveyed open-world
  system (FActScore, SAFE, VeriScore, DEFAME, Factiverse, Full Fact) has a
  predicate deciding whether a claim may be sent to an external verifier at all;
  each assumes a public corpus where every extracted claim is checkable. Our
  inputs are an organization's internal documents, so an open-web verdict on
  internal information is both meaningless and a data-exfiltration risk. We insert
  a cheap, cached local System One classifier as a hard precondition on the paid
  call, keeping the "which claims leave the building" decision local and free.
- **Verifiability gates; salience only informs.** The journalism lineage
  (ClaimBuster, CLEF CheckThat!, Full Fact's early framing) ranks claims by
  salience, how much a claim matters enough to be worth checking, and makes that
  ranking the primary gate. We invert it: objective verifiability is the gate,
  and salience is *recorded* as a concept feature that the fact-check rule
  filters on through an optional, configurable floor (default off), never a
  default correctness gate. Check-worthiness is an unstable label (the
  claim-detection survey reports only 1 of 880 sentences judged check-worthy by
  all nine fact-checking organizations; Claimify's ablation shows the
  verifiability stage, not an importance score, carries extraction quality), so
  we refuse to let it decide correctness by default, but we let an operator trade
  coverage for cost with it, which is where the survey says salience belongs:
  configuration or human review.
- **Claims as shared overlay concepts, not per-tool extraction and not edges.**
  The open-world pipelines bundle extraction inside the one verification tool; we
  separate it into a reusable overlay so the gate, the verifier, and later
  attribution and grounding consume one extraction, avoiding the
  `eslint-plugin-import` "grown by hand outside a model built for it" trap 0016
  flags. Unlike 0016's overlay, a claim is a feature-bearing node, not an edge.
- **Verification as a pluggable typed decision, not a second engine.**
  FActScore, SAFE, and VeriScore each build a bespoke retrieve-then-entail stack.
  We treat open-world verification as one more decision-provider dialect behind
  the same provider, accounting, cache, and cancellation seam the local Jev rules
  use (ADRs [0003](0003-async-decisions.md), [0006](0006-persistent-decisions.md),
  [0011](0011-resident-core-cancellation.md), [0020](0020-mcp-budget-gated-paid-rules.md)),
  rather than the separate paid binary Semgrep shipped for cross-file reach that
  0022 warns against.
- **Per-claim request binding despite request-level citations.** Parallel returns
  citations at request granularity; commercial fact-checkers surface
  document-level or claim-level verdicts without a snapshot-anchored evidence
  obligation. We bind one claim per request so a citation attaches to the specific
  claim span, honoring the [evidence spec](../requirements/evidence.md)'s
  provenance model and [ADR 0007](0007-original-evidence.md).
- **Four explicit outcomes, with retrieval failure distinct from a conclusion.**
  SAFE collapses to Supported/Not-Supported for evaluation; we keep supported,
  contradicted, insufficient evidence, and ambiguous, and separate a retrieval
  failure from a veracity conclusion, because a document checker must explain
  whether it found contrary evidence or merely failed to establish support, and a
  capped run must never read as clean.
- **Snapshot-bound verdicts with grounded original evidence.** Comp systems
  reference live or mutable state; ours bind to one immutable snapshot
  ([ADR 0002](0002-source-snapshots.md)) and ground original evidence
  ([ADR 0007](0007-original-evidence.md)), recording the external citation as
  provenance rather than treating it as part of the inspected artifact.
