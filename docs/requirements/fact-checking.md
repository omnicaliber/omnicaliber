---
visibility: public
---

# Open-world fact-checking

Open-world fact-checking asks whether a claim is true, judged against the open
web. [ADR 0023](../decisions/0023-open-world-fact-checking.md) architects it as a
claim overlay, an egress gate, a configurable salience floor, and a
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

Extraction shall identify claim candidates from decoded prose using the
[sentence boundaries for vocabulary and claims](decisions.md#sentence-boundaries-for-vocabulary-and-claims). A
candidate shall not span a block break or a blank line, so a heading and the
paragraph after it are separate candidates;
[suppressed](finding-management.md) candidates shall make no request. The claim
detector described in the ADR is deferred, so extraction is candidate-level for
now.

The host enforces the gate locally. The configured selection provider may
run remotely and receives candidates before the gate can withhold them.
For each candidate the resolver shall make one decision request carrying an
`open_world_suitable` `noul` question, a `salience` `score` question, and a
`prior_contradicted` `noul` question, reusing the decision cache. The gate shall be a hard precondition and shall fail closed:
a claim shall be cleared to reach the verifier only when it is verifiable and its
suitability probability is at or above the configured `suitability_threshold`
(default `0.5`). A missing suitability judgment shall leave the claim uncleared,
so the verifier never receives an uncleared claim. A gate request that fails shall leave the feature unset and
record an error, so the run reads as incomplete rather than clean.

The question builder shall share the salience question with approved-document
review. Its evidence-scope-specific suitability questions shall remain distinct:
public-web verifiability for this rule, objective project assertions for document
review. Internal assertions shall remain withheld from this rule's web verifier.

## Reader and project context

Salience shall estimate how an error would affect the intended reader's
decisions, actions or conclusions. Projects can describe their audience,
company and priorities in `salience_context`. For example, a library team
might care most about defaults that affect upgrades. The selector shall trim
this optional text and omit it when blank, null or absent.

```json
{
  "rules": {
    "omnicaliber/fact-check": {
      "options": {
        "fact_check": {
          "salience_context": "Customers use our guides to choose a plan. Pricing and usage limits affect that choice.",
          "salience_floor": 0.6
        }
      }
    }
  },
  "overrides": [
    {
      "files": ["docs/api/**/*.md"],
      "rules": {
        "omnicaliber/fact-check": {
          "options": {
            "fact_check": {
              "salience_context": "Developers upgrade in place. Defaults and supported versions affect deployments.",
              "salience_floor": 0.4
            }
          }
        }
      }
    }
  ]
}
```

### How a file selects its audience

Apply [path-scoped overrides](rules.md#path-scoped-overrides) in array order.
In this example, `README.md` uses the customer priorities and a floor of 0.6.
`docs/api/client.md` uses only the developer priorities and a floor of 0.4.
A heading can help the model interpret a sentence within either file. It
cannot switch the file's policy.

An override that changes only severity keeps the previous options. Supplying
`options` replaces them in full. If the API override supplied only
`salience_context` inside `fact_check`, its floor would default to zero.
Repeat any settings the file still needs, including `verifier` if the base
policy uses `parallel`. The same replacement rule applies to
[approved-source review](rules.md#direct-document-review), where the override
must also supply `references` and `scope`.

### What the selector receives

The gate shall include the previous and next eligible sentences when they
belong to the same paragraph as the claim. Markdown and HTML shall also
supply the most recent top-level heading when available. Suppression on
any line of that heading shall omit the whole heading without falling back
to an earlier one. A heading directive shall count as used for context only
when the heading would accompany a selected candidate. Suppressed candidates shall not supply
neighboring sentences. Other adapters can omit headings.

The selection provider receives this context in the existing request. It may
run remotely. Only supply text that the configured provider may process.
Changes to the context shall participate in the decision cache key.
The suitability and prior questions shall assess the claim on its own.
The verifier shall receive only the claim, without added context.

### Precedents and tradeoffs

[CodeRabbit path instructions](https://docs.coderabbit.ai/pr-reviews/review-instructions)
pair file patterns with review guidance. We follow that approach so a project
can name different readers for API guides and sales pages. We use
[ESLint's ordered overrides](https://eslint.org/docs/latest/use/configure/configuration-files#cascading-configuration-objects)
and its [severity-only behavior](https://eslint.org/docs/latest/use/configure/rules)
so authors can change reporting without rewriting the audience.

[GitHub Copilot](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/customize-copilot/configure-custom-instructions/add-repository-instructions-in-your-ide)
uses both repository and path instructions when both apply. We reject automatic
concatenation. In the example above, a developer guide would inherit purchasing
priorities even when its author meant to replace them. Whole-object replacement
costs some repetition, but authors can see exactly which priorities accompany
the claim. To keep both audiences, describe both in the matching override.

[ClaimRank](https://aclanthology.org/N18-5006/) learns which claims different
organizations select from their past decisions. We share its premise that
priorities vary by organization. We use explicit text so a new project can
set priorities without collecting labels or training a model.
[Full Fact](https://fullfact.org/blog/2025/feb/how-ai-can-help-fact-checkers/)
ranks claims by topic for a daily shortlist. We likewise score importance
separately from truth. For linting, we reject a fixed shortlist size.
Adding a more important claim elsewhere in a file should not displace a
claim that still meets the floor. A floor alone cannot guarantee a spending cap.

[VeriScore](https://arxiv.org/html/2406.19276v1) uses nearby sentences to
extract claims. We borrow the surrounding context for scoring and keep the
original candidate intact so findings still point to the author's words.
[Markup AI](https://docs.markup.ai/developer/agents/fact-checker) separates
brand documents from factual sources. We keep that boundary too. A company
can say that response times matter to its customers. Only evidence can
establish whether its support contract promises a two-hour response.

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
gate shall reject web-grounded selection providers. Only the verdict
request may use web grounding. With `jev`, the rule declares no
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
