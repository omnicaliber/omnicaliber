---
visibility: public
---

# Open-world fact-checking

Open-world fact-checking asks whether a claim is true, judged against the open
web. [ADR 0023](../decisions/0023-open-world-fact-checking.md) architects it as a
claim overlay, a local egress gate, a configurable salience floor, and a
pluggable web-grounded verifier. This spec records the observable contract of the
`omnicaliber/fact-check` rule and its claim overlay; the rule surface is summarized in
[rules](rules.md), the provider dialects in [decisions](decisions.md), and
citation provenance in [evidence](evidence.md).

## Claim overlay

The claim overlay shall be a derived, immutable set of typed concepts over one
artifact snapshot, a sibling of the [relationship overlay](references.md) and not
the rule layer. A concept shall carry a namespaced, versioned kind; the
first-party claim kind shall be `claim/Claim@1`. The vocabulary shall be open so a
provider may declare its own kind without changing this contract.

Each claim shall retain a primary diagnostic anchor and all remaining supporting
byte ranges in the original UTF-8 source, including fragments separated by inline
markup and source envelopes for decoded entities. It shall carry the trimmed,
decoded verifiable assertion as its text and have a snapshot-local identity stable
within one build. Suppression shall continue to use the primary anchor.

A claim shall record a `verifiable` flag targeting objective, decidable assertions,
and three model-derived features a downstream rule reads: `open_world_suitable`
(the egress judgment), `salience`, and `prior_contradicted` (the probability,
from the gate model's background knowledge alone, that the claim is false). Each derived
feature shall carry its producer, the decision-model identity behind it, and an
uncertainty in `[0, 1]`. A feature shall be absent until a resolver fills it.

The overlay shall record an extraction state of absent, unknown, failed, or
present, so a failed extraction is not read as an empty, and therefore clean,
document. An absence conclusion shall be sound only when extraction is present.

The overlay module shall stay data only: it shall not import the decision
provider, policy, reporting, or I/O, and a `pup.ron` boundary shall enforce this
for the claim and relationship overlays together. The resolver that fills the
model-derived features by calling a decision model shall live in the execution
layer, not in the overlay.

## Current-run inspection

A report shall retain the materialized claim overlay independently of findings.
`ArtifactReport::claim_analyses()` shall be empty when claim analysis was not requested.
Each capture shall retain the analysis snapshot, source evidence for every claim
fragment, a count of suppressed candidates without their text, extraction errors,
and the outcomes of feature evaluation and verification. Successful empty
extraction, incomplete extraction, setup failure, planned features, and failed
features shall remain distinguishable. Candidate completeness shall describe
sentence extraction over eligible, unsuppressed prose, not claim verification.
Captures from selected structured fields shall retain their record and field
identity, including when extraction finds no candidates.

Inspection shall read existing data without provider calls or further extraction.
Filtering findings, merging reports, and grounding findings shall preserve the
captures. Source evidence failures shall remain explicit even if the concept can
still be displayed. Each claim reference shall name its owning capture; equal
local IDs from different captures shall not resolve interchangeably. Hosts shall
retain logical artifact identity alongside captures and validate the current run
and source before navigation, including for artifacts with identical bytes.

Captures shall remain ephemeral. This API does not define a saved overlay format,
import/export compatibility, or identity across process lifetimes.

The shared extractor shall also support local inspection without a provider.
This path shall use the same candidates, suppressions, source fragments, and
evidence as evaluation, with feature and verification status marked not requested.
It shall not infer suitability, salience, or truth from sentence extraction.

## Extraction and the local egress gate

Extraction shall identify claim candidates from decoded prose using the shared
sentence splitter, including its abbreviation and decimal limitations. A
candidate shall not span a block break or a blank line, so a heading and the
paragraph after it are separate candidates;
[suppressed](finding-management.md) candidates shall make no request. The claim
detector described in the ADR is deferred, so extraction is candidate-level for
now.

For each candidate the resolver shall make one local decision request carrying an
`open_world_suitable` `noul` question, a `salience` `score` question, and a
`prior_contradicted` `noul` question, reusing the decision cache. The gate shall be a hard precondition and shall fail closed:
a claim shall be cleared to reach the verifier only when it is verifiable and its
suitability probability is at or above the configured `suitability_threshold`
(default `0.5`). A missing suitability judgment shall leave the claim uncleared,
so internal content is never sent to an external verifier. A gate request that fails shall leave the feature unset and
record an error, so the run reads as incomplete rather than clean.

The question builder shall share the salience question with approved-document
review. Its evidence-scope-specific suitability questions shall remain distinct:
public-web verifiability for this rule, objective project assertions for document
review. Internal assertions shall remain withheld from this rule's web verifier.

## Salience floor

Salience shall be recorded, not used to gate extraction: every verifiable,
suitable claim shall be extracted and its salience recorded. The `omnicaliber/fact-check`
rule shall carry a configurable `salience_floor` in `[0, 1]`, defaulting to
`0.0` so nothing is filtered. A claim scoring below the floor shall be skipped,
a state distinct from withheld and from any verdict, so a cost-capped run is not
read as clean. The floor is model-specific and needs calibration.

## Background-knowledge prior

When a claim clears the gate and the salience floor, and its
`prior_contradicted` probability is at or above the inclusive
`prior_contradiction_threshold` (default `0.9`), the rule shall report a
`prior-contradicted` finding without calling the verifier, whichever verifier
is configured. The finding's confidence shall be the prior probability. Its
message shall say the conclusion comes from the gate model's background
knowledge and has no retrieved evidence. Its verification status shall be
`prior_contradicted`. The distinct `finding_code` and status keep it apart from a
verifier's `contradicted` verdict in every output. A `null` threshold sends every cleared, salient claim to the verifier.
A strong prior that a claim is true shall not skip verification; only the
verifier reports `supported`. The threshold is model-specific and needs
calibration.

[`omnicaliber/todo-world-claim`](todo-conditions.md#world-claim-rule) reuses
the gate's suitability and salience questions without the prior, because the
conditions it checks are expected to change after the gate model's training.

## Verification and verdicts

A claim that is verifiable, suitable, at or above the floor, and not settled by
the prior shall be verified
one claim per request, so a request-level citation attaches to that claim. The
verifier dialect shall be ungrounded Jev (a reaction from training data, no
citations) or web-grounded Parallel Decisions (a verdict grounded in retrieved
web evidence, with citations), selected by the rule's `verifier` option. The
local gate shall always use the local provider; only the verdict shall use the
configured verifier. With `jev`, the rule declares no
[web search](rules.md#services-that-rules-need), so it never receives a grounded
verifier that another rule in the run needs.

Verification shall ask a `supported` and a `contradicted` `noul` question and map
the pair, each against the inclusive `verdict_threshold`, to one verdict:
supported (support high, contradict low), contradicted (support low, contradict
high), insufficient evidence (both low), or ambiguous (both high). A retrieval
failure, the verifier call failing or a grounded verifier returning no evidence,
shall remain distinct from every verdict.

A verdict shall be an ordinary finding anchored at the claim span, with a
`finding_code` of the verdict name and the model probability behind its direction as
confidence; insufficient and ambiguous carry no single probability. A grounded
verdict shall attach its citations as external-citation provenance (see
[evidence](evidence.md)). Withheld, skipped, and retrieval-failure shall be
`Info` findings with their own `finding_code`s and no confidence, never dressed as a
veracity conclusion. Every outcome shall retain the remaining claim fragments as
same-artifact related locations. Grounding shall preserve their original evidence
alongside any external citations.

## Evaluation and cost

The gate shall be evaluated asymmetrically: withholding a public claim is cheap,
but sending a claim that should have been withheld is a data leak, so recall on
internal content matters more than precision, and the gate fails closed. One
request per claim makes verification cost scale with the number of verifiable,
suitable claims above the floor; the [budget](accounting.md) reserve-before-dispatch
throttles it and the floor reduces it. A high floor's skipped claims shall stay
visible rather than reading as checked and clean.

## Implementation and tests

- [Claim overlay](../../src/claims.rs) and [its unit tests](../../tests/claims.rs).
- [Resolver, gate, and verifier](../../rules-standard/src/evaluation/fact_check.rs).
- [Provider dialects](../../src/decisions.rs) and the
  [dialect and grounding contract](decisions.md).
- [End-to-end omnicaliber/fact-check tests](../../tests/fact_check.rs) cover the two
  verifiers, the egress gate, the salience floor, and retrieval failure against a
  mock decision server. Fragment tests cover Markdown emphasis, HTML inline markup,
  decoded entities, Unicode, grounded evidence, and suppression.

## Attribution to a supplied source

[Citation integrity](references.md#citation-integrity) checks the specific source
that an author cites through a separate opt-in API. It reuses host decision
execution, caching, budgets, and accounting. It shall not inherit the open-world
suitability gate or retrieve substitute evidence. A supported attribution means
that the supplied source supports the assertion; the source's factual truth
remains a separate question. Source snapshots, incomplete coverage, and both
locations shall remain visible in attribution results.
