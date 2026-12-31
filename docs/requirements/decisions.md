---
visibility: public
---

# Async decisions and semantic rules

## Pangram detection

With `decisions.provider` set to `pangram`, the native host shall use
`PANGRAM_API_KEY` for [text](https://docs.pangram.com/api-reference/ai-detection)
and [image](https://docs.pangram.com/api-reference/image-detection) tasks.
The rules select their models. Custom endpoints, redirects and general decision
questions are unsupported. On a cache miss, submit once and poll under the same
deadline and concurrency limit. Respect cancellation. [Budgeting](accounting.md#pangram-tasks) covers each submission.

`omnicaliber/ai-generated-prose` shall evaluate one decoded prose view.
It shall skip empty views and record an unread region for nonempty views below
`options.min_characters` (positive, default 300). Count Unicode scalar values
except whitespace. A suppression at the first prose position skips the request.
Later suppressions hide findings at their positions. The submitted context
includes the entire view.

Use the [persistent decision cache](#persistent-decision-cache) before admission.
The task identity shall include the namespace, adapter version, model selector
and digest of the exact decoded prose or original PNG bytes. Coalesce concurrent
requests. Retain only the model version, validated probabilities, and byte ranges
in decoded prose alongside ordinary cache accounting. Never cache input text,
image data or a partial detection. Reapply thresholds, assistance policy and
source mappings on every hit. A markup change that preserves the view shall
not cause a new charge while the entry is valid. Planning bypasses reuse.

Each window's confidence shall use the AI-generated class probability.
With `options.include_ai_assisted` (default false), add the AI-assisted
probability. Never substitute the fraction of the document that Pangram flagged.
Reject decision cassettes before submission. Map returned offsets through
whitespace changes. Report the first source span as the finding and any
remaining spans as related locations.
Unmapped text, incomplete coverage, invalid probabilities and failed requests
shall leave the check incomplete. Keep findings from valid windows.

## Provider contract

`OpenRouter::decide` shall accept JSON state and named `NoulQuestion`s. Requests
shall contain `model`, `state`, and `questions`; each question has type `noul`
and instructions. Every requested answer shall have type `noul` and a finite
probability in `[0, 1]`. Missing or invalid answers shall fail. An empty question
map shall make no request. Execution shall return `DecisionOutcome::Evaluated`
with validated probabilities, including an empty map for empty questions.
Planning shall return `DecisionOutcome::Planned` with no probabilities, even for
empty questions. Callers must match the outcome before using answers.

| Setting           | Default             | Valid values            |
| ----------------- | ------------------- | ----------------------- |
| `model`           | `typesafe/jev-1.14` | Nonempty after trimming |
| `concurrency`     | 4                   | 1 through 1024          |
| `max_retries`     | 3                   | 0 through 10            |
| `timeout_seconds` | 120                 | 1 through 3600          |

Hosted client construction shall reject invalid settings and blank credentials.
The default endpoint shall be `https://openrouter.ai/api/alpha/decisions`.
An explicit endpoint shall require HTTP or HTTPS without embedded credentials.
The client shall not follow redirects. Errors shall omit credentials and
provider response bodies.

Client clones shall share active-request limits and retry cooldowns. HTTP 429
and 5xx shall retry up to the configured limit. `Retry-After` shall accept seconds
or an HTTP date; otherwise delays shall start at 250 ms and double per retry.
Cooldown delays shall be capped at one hour. Transport failures, invalid answers,
and other HTTP errors shall not retry. The total deadline shall include
queueing, cooldown, HTTP, and response decoding. Waiting through cooldown shall
release request capacity and yield to other futures.

### HTTP failure diagnostics

After the last attempt, report the provider and HTTP status. For OpenRouter
and System One, include `decisions.model` so the caller can check the exact
identifier sent. Parallel omits the model on the wire, so omit it in the error.
Display at most 128 bytes of ASCII letters, digits, dots, underscores, hyphens
and colons in nonempty slash-separated components. Replace the whole value
with `[redacted]` if it exceeds that limit, fails that check, contains the
native client's key or has a component starting with `sk-` in any case.
This keeps terminal controls, query strings and common key formats out of
errors. A model name is public configuration. Syntax alone cannot distinguish
an arbitrary secret from a model name.

Adopt the [OpenAI Python SDK's status categories](https://github.com/openai/openai-python/blob/main/src/openai/_client.py)
for request, access, rate and service failures. Its
[error formatter](https://github.com/openai/openai-python/blob/main/src/openai/_base_client.py)
can append server text. Reject that approach because an endpoint can echo
credentials, prompts or source text. Use only local advice, even for malformed
or unknown responses. Keep reading error bodies for accounting when required.

[OpenRouter's error guide](https://www.openrouter.ai/docs/api_reference/errors-and-debugging)
lists several causes for 400. Its numeric request error code repeats the status.
An allowlist of those numbers adds no detail. The guide describes more specific
codes for other APIs, but we found no guarantee they apply to Decisions or
custom endpoints. Ignore body codes and metadata. In
the reported trial,
changing the identifier coincided with success. That observation cannot
establish the cause of a 400.

### Provider dialects and grounded decisions

A client shall speak one wire **dialect**, selected at construction. The default
`Jev` dialect shall authenticate with `Authorization: Bearer` and return
ungrounded answers. The `ParallelGrounded` dialect shall authenticate with
`x-api-key`, target the Parallel Decisions endpoint
`https://api.parallel.ai/v1/decisions`, and may return request-level web
citations alongside its answers. Both hosted dialects send `state` and
`questions`. Jev also sends `model`. Parallel keeps `model` and the grounded
`dialect` tag in the cache identity and omits both from the HTTP body.
The tag separates grounded answers from Jev answers even when the endpoint
and model match. Both dialects share retries, concurrency limits, deadlines,
metering, caching, cancellation and `[0, 1]` answer validation.

Questions shall be a `noul` (a yes/no judgment) or a `score` (a bounded ordinal
judgment). A `score` answer shall have type `score` and a finite value in
`[0, 1]`; a `noul` answer shall have type `noul` and a finite probability in
`[0, 1]`. Each answer's type shall match its question's type, or the request
fails. `decide_grounded` shall accept mixed `noul` and `score` questions and
return the validated answers with any citations the dialect supplied; an
ungrounded dialect shall return no citations. A missing provider capability that a
rule requires shall fail fast, as a missing provider already does.

### Configured providers and local System One

The top-level `decisions` configuration shall select `provider: openrouter`
(default) or `provider: system-one`, alongside the model and request limits
above. The former `openrouter` configuration key shall be rejected.
An optional `endpoint` shall override the full request URL for OpenRouter;
System One shall require an explicit endpoint. Credentials shall remain outside
configuration.

CLI and MCP calls shall use this selection. System One shall send
no authentication headers and shall not load OpenRouter credentials or dotenv
files. The separate Parallel verifier shall retain its credential requirement.
OpenRouter shall retain blank-key rejection.

System One shall accept text or JSON state. State containing an `image_url`
part shall fail before network access, including during planning. Valid findings
from other checks shall remain reportable with that failure.

Noul questions and answers shall keep their existing shape. Both OpenRouter
and System One Choice requests
shall map option names to null descriptions in a `criteria` object; responses
shall supply `probabilities` for exactly the requested options. Each value shall
be finite and in `[0, 1]`. Both providers' Score requests shall supply two ordered criteria,
`Minimum (0)` and `Maximum (1)`, so the returned ordinal expectation fits the
core's `[0, 1]` contract. Missing, mistyped, or out-of-range answers shall fail.

The System One dialect and original question versions shall participate in
cache and cassette identity without adding protocol metadata to the wire body.
Local calls shall share existing retry, deadline, cancellation, and accounting
behavior. Explicit budget assumptions shall include the selected local model;
zero API prices shall be allowed, and missing assumptions shall remain errors.

The browser transport shall reject System One selection and custom endpoints.
It shall continue to use its host-owned OpenRouter transport.

## Host transport

A host may supply `DecisionTransport` instead of the native HTTP client.
The transport owns credentials and one HTTP attempt. Rust retains candidate
selection, answer validation, retries, concurrency, deadlines, cancellation, and
budget accounting. Browser calls use browser timers and no persistent decision
cache. The native client keeps its existing HTTP configuration and cache.
See [ADR 0030](../decisions/0030-browser-hosted-decisions.md) and the
[browser contract](bindings.md#browser-playground).

## Semantic rule

`lint_async` shall run local rules and, when selected, `omnicaliber/unslop-decision-model`. A missing
provider for that rule shall produce an error. Local-only runs shall require no
provider. Markdown `lint_async` and `execution::lint_document` accept
`execution::Services`, which carries the optional model provider and host-owned
URL retrieval service. Other artifact entry points accept their model provider
directly. `lint_async`, `lint_prose_async`, `execution::lint_svg`, and `execution::lint_document`
shall return `RunReport`, with explicit completion and planning state and
per-artifact findings and failures. A planning
report shall retain local findings and errors but contain no remote findings.
It shall remain planned for empty or fully suppressed input, so an empty plan
cannot count as a completed clean check. Execution maintainers own exhaustive
outcome handling and the regression tests for this distinction.
Failed sentences shall preserve completed findings. Findings shall be sorted
by source position regardless of response order.

By default `omnicaliber/unslop-decision-model` asks all detectors about each
eligible sentence. Use the same [sentence boundaries](#sentence-boundaries-for-vocabulary-and-claims)
and source mapping as the glossary rule. This keeps dotted tokens intact
and stops a heading from joining the paragraph below it. A suppression at
the first source fragment removes the sentence from judgment and context.
Report mapping failures and keep independent results.

The optional `detectors` object selects only the listed finding codes.
Reject unknown codes, an empty object and blank `candidate_contains`
entries, including in disabled rules. Omission or null enables all detectors.
For each enabled detector apply the glossary rule's case-insensitive substring
test to the sentence alone. An empty list or omitted filter selects every
sentence for that detector. Ask the matching questions together once per
sentence. Skip sentences with no matching questions. Missing requested
answers remain errors. A detector outside the request contributes no score.

The `context` option defaults to `sentence`. For `paragraph`, supply the
unsuppressed sentences in the same adapter block in order and identify
the target by its zero-based index. The other sentences can establish
meaning even if none of their detectors matched. Only the target receives
scores. A change to this context or the requested questions changes cache
identity. Reuse outside the block still requires identical request inputs.

We follow the glossary rule's separation of candidate and evidence scope.
The [AutoCommenter study](https://arxiv.org/html/2405.13565v1) reduced comment
volume by filtering after generation. We filter before dispatch to reduce
model work. Combining questions about one sentence keeps its evidence and
source location together. We avoid combining different sentences into a
single judgment because [BatchPrompt](https://arxiv.org/abs/2309.00384)
found that ordering affected accuracy on its language tasks. The effect
on these detectors remains unmeasured.

A sentence shall count as a match when its probability is at least the check's
threshold. A detector's optional `threshold` overrides its default for this
rule. Accept finite values in (0, 1\]. Omission or null keeps the default.
Apply this cutoff after receiving or reusing scores. Keep the model request
and frequency limit unchanged.
Each check shall produce one frequency finding only when its matching
sentences per 1,000 eligible words strictly exceed the maximum.
Filtering narrows the numerator. Keep the prose view's word count unchanged
so a filter cannot inflate the rate. A result scoped to listed phrases
cannot establish the absence of other wording.

| Finding code                     | Probability threshold | Maximum per 1,000 words |
| -------------------------------- | --------------------- | ----------------------- |
| `reduced_object_relative`        | 0.82                  | 2                       |
| `long_dependency`                | 0.82                  | 2                       |
| `low_frequency_phrasing`         | 0.82                  | 2                       |
| `inanimate_subject_animate_verb` | 0.80                  | 2                       |
| `nouns_verbed`                   | 0.82                  | 2                       |
| `stacked_nouns`                  | 0.82                  | 2                       |
| `puffery`                        | 0.75                  | 1.5                     |
| `false_revelation`               | 0.75                  | 1.5                     |
| `name_gesturing`                 | 0.80                  | 2                       |
| `goal_as_object`                 | 0.80                  | 2                       |

Findings shall include the finding code and every supporting source fragment.
Model judgments may vary between fresh calls. Exact requests can reuse prior
probabilities through the decision cache below. There is no run checkpoint. The Python and JavaScript SDKs expose local rules only.

## Model output in saved comparisons

A verdict or score can stand alone. The host shall explain
[uncertainty in a comparison](finding-management.md#when-a-clean-gate-leaves-a-finding-uncertain)
from recorded checks. For example, report a changed evaluation identity even
if a model returned only a score. Never request hidden reasoning or call
a model to explain a saved result.

Follow [Jacovi and Goldberg](https://aclanthology.org/2020.acl-main.386/)
in distinguishing plausibility from faithfulness. Their criteria cannot
establish why a particular model returned a score. Reject a persuasive
explanation as proof of a repair. If a saved finding explicitly supplies
`model_explanation`, preserve that field in JSON and label it as model
output in text. Even a claim that the author fixed the problem shall leave
the host's reason and classification unchanged. A rule message or a
confidence value alone doesn't identify model prose.

## Evidence

[Provider](../../src/decisions.rs), [semantic runner](../../src/semantic.rs),
and [tests with a local HTTP server](../../tests/decisions.rs).

## SVG decisions

`semantic::lint_prose_async` shall expose the same local prose and sentence
judgments for any `ProseArtifact`. The SVG runner shall use its drawing-text
view and preserve source evidence through inline elements and entities.

The opt-in [SVG visual rule](svg.md) shall send a rendered PNG as an inline
image part in the JSON state array, using the existing Noul response validation,
retry, concurrency, and deadline behavior. No TypeSafe-specific opt-in header
shall be sent through OpenRouter. A rendering or provider failure shall retain
completed local SVG findings.

## Sentence boundaries for vocabulary and claims

Unslop, vocabulary checks and claim extraction shall end a candidate after `!`, `?`
or `.`, except when the period sits directly between two Unicode alphanumeric
characters. Keep the punctuation and trim surrounding whitespace. Keep any
remaining text at the end of the block or claim paragraph.

For example, `Read CLAUDE.md. Check Python 3.12.` yields two candidates,
even with a line break after the first sentence. Each uses its original
source ranges. In approved-source review, each takes one `max_claims` slot.
The rule treats `Done.Next` as one token and can still split after `Dr.`.

Like [spaCy's Sentencizer](https://spacy.io/api/sentencizer), we use local
punctuation rules so planning needs no trained model. We follow
[Unicode sentence rules SB6 to SB8](https://www.unicode.org/reports/tr29/#Sentence_Boundaries)
in protecting internal periods. We limit the exception to immediate neighbors
because even a lowercase word after a space can start a new claim.
[Kiss and Strunk](https://aclanthology.org/J06-4003/) use corpus statistics to
identify abbreviations. We need the same requests when checking one file
alone or as part of a project, so we avoid learning from the input collection.

[Azure Translator](https://learn.microsoft.com/azure/ai-services/translator/text-translation/how-to/use-rest-api)
returns sentence lengths. We also need positions, but compute byte ranges
locally so suppression can keep text out of remote requests. These sources
give no accuracy or cost comparison for our Markdown examples.

## Ubiquitous language

`omnicaliber/ubiquitous-language-decision-model` checks decoded prose against a project-supplied glossary.
It is opt-in. Its `language` option requires a `glossary` and a finite `threshold` in `(0, 1]`. Validation applies to disabled
rules too. Other rules reject this option. Path overrides replace the complete
`language` object; omitted or null objects inherit it. The rule rejects schema,
length, and frequency settings. The default rule selection remains unchanged.

The rule asks one Noul question per candidate through the async provider client.
It applies the
[sentence boundaries](#sentence-boundaries-for-vocabulary-and-claims) to each
[prose block](prose.md) and skips empty candidates.
A heading without punctuation and the paragraph below it produce separate
candidates, so suppressing one leaves the other eligible. By default each request
includes the candidate, glossary and all eligible unsuppressed prose as context.
Code and other content excluded by the prose adapter stay excluded. Suppression
uses the candidate's first source fragment, as with `omnicaliber/unslop-decision-model`; suppressed
candidates make no requests and do not appear in context. Empty eligible input
makes no requests. Async invocation still requires a provider when selected.

For [tables](prose.md#table-cells), judge sentences within cells. Headers
participate like other cells. A context window can exclude them. Attaching
the header to every candidate would repeat labels and could reintroduce
suppressed text. Unslop paragraph context stays inside the cell. Shared
claim extraction uses the same boundaries and skips punctuation-only text.
The approved-source review below selects Markdown paragraphs, so it skips
tables. Its recovery of inline code does not apply to glossary requests.

[TaPas](https://aclanthology.org/2020.acl-main.398/) selects cells in the
context of a table and can aggregate their values. We likewise separate the
target from the evidence around it. Aggregating answers would lose the
location of each violation. The authors evaluated question answering, so
their results cannot tell us whether row context improves glossary accuracy.

Glossary diagnostics anchor at the first fragment and retain the remaining
fragments as related evidence. Text and JSON messages quote the decoded
candidate and, when different, the original source excerpt. Treat reports
as source material. The excerpt can include inline code excluded from
the request.

The [example table](../../examples/docs/glossary/table.md) has ten eligible
cells. Without cell boundaries its unpunctuated text formed one candidate.
Filtering for `rule package` selects three sentences. With full context
and no cache hits, batch sizes 1, 2 and 3 require three, two and one
requests respectively. At a test price of $1 per request with no token
charges, the plans cost $3, $2 and $1. Real prices also depend on how
often requests repeat context.

Two optional fields in `language` control which sentences to judge and what
evidence to send. For example, a policy about how instructions address an
agent could use this configuration.

```json
{
  "glossary": "Call the reader the agent. Allow vendor names in product references and quotations.",
  "threshold": 0.9,
  "candidate_contains": ["Claude", "GPT", "Codex", "Cursor"],
  "context_radius": 1
}
```

With `candidate_contains`, judge a sentence once if its decoded text contains
any listed substring after Unicode lowercasing both strings. Reject blank
entries. An empty or omitted list selects every eligible sentence. The list
defines the scope of the policy. A clean result says nothing about unmatched
sentences. Leave it empty when an unexpected synonym can violate the glossary.

`context_radius` counts eligible unsuppressed sentences on each side in
document order, crossing block boundaries. Keep the candidate itself even
at zero. Omission or null uses the entire eligible document. Unmatched
sentences remain available as context. A short window can miss a definition
several paragraphs away. Keep full context when that definition matters.

Set `language.batch_size` to an integer from 1 through 8. The default is 1.
Group selected sentences in document order within one prose input.
A singleton, including a final remainder, asks `terminology`.
For larger groups, send the glossary and eligible sentences once. Ask
`terminology_N` for each selected zero-based index N in that sentence list.
In the ordered `sentences` array, replace each target in this request with
an object such as `{"id":"terminology_3","candidate":"Each agent answers."}`.
Keep other sentences as context strings. Each question names its own ID.
The model can read the candidate beside that label without counting array
positions. Keeping prose in the data also keeps it out of the instructions.

Match scores by question ID even when replies arrive in reverse order.
Apply the threshold and report the first source fragment independently.
Reject a numeric `context_radius` with a batch size above 1 because neighboring
targets could reveal prose outside the configured window.

Cache only a complete set of valid answers. The ordered context, glossary
and indexed questions determine reuse. A missing or invalid score fails
that target and leaves valid sibling findings reportable. A transport
failure affects every target in that request. See [accounting](accounting.md#planning).

Like [spaCy's matcher](https://spacy.io/usage/rule-based-matching), we
retain the location of each occurrence. A lookup by sentence text would
merge identical passages. We follow the [OpenAI Batch API](https://developers.openai.com/api/docs/guides/batch)
in pairing answers by ID because response order can vary. OpenAI groups
separate requests. We share context within one request to save input tokens.
Neither comparison establishes whether a model follows the labels.

[BatchPrompt](https://arxiv.org/abs/2309.00384) found that order can affect
accuracy. We keep grouping opt-in and compare against size 1. We omit
permutation voting because it repeats paid work and we lack evidence that
it helps this model on glossary checks. Filtering can exclude a synonym entirely.

We adapt [Vale's explicit scope](https://vale.sh/docs/scopes) to individual
sentences and separate selection from reporting. Filtering after analysis
as [reviewdog](https://github.com/reviewdog/reviewdog#filter-mode) does
would leave request costs unchanged. [SWE-PRBench](https://arxiv.org/abs/2603.26130)
found lower detection with more context in its code review experiments.
That result leaves glossary accuracy open. Short windows remain opt-in.
Use [selection counts](accounting.md#planning) to compare costs and check
misses against labeled examples before adopting a narrower policy.

The question asks whether a candidate misnames a defined concept or conflates
concepts. It allows ordinary word uses, third-party names, literal API names,
attributed quotations, historical descriptions, and explanations of terminology.
It does not check whether proposed capabilities have been implemented. Ambiguous
meaning should produce a negative judgment. These instructions describe the
intended classification; actual accuracy depends on the model and glossary.

A score at or above the configured threshold produces one finding for that
candidate, with detector ID `terminology`. The message quotes the decoded
candidate, reports the score and threshold, and asks the author to compare its
terms with the glossary. The primary span is the first original source fragment,
which may cover only part of a sentence split by markup. No frequency aggregate,
autofix, or model-generated source offset is produced. Existing baseline matching
uses the rule and detector IDs and source evidence as usual.

[Vale](https://vale.sh/features/markup) lets rules select headings separately.
We use the same structural distinction but check both headings and body text
because either can misuse a term. A line wrap inside a paragraph stays within
the candidate. [Where's the Point?](https://aclanthology.org/2023.acl-long.398/)
uses newlines as training signals for sentence boundaries. We use the adapter's
known block breaks here because authors can wrap a sentence at any word.
The paper measures segmentation and translation, leaving the effect on glossary
judgments open.

[Grammarly style rules](https://support.grammarly.com/hc/en-us/articles/360043832652-Create-style-rules)
let authors specify words and phrases to flag. We share the goal of consistent
project vocabulary. Searching the candidate for a glossary entry would guess
which use the model judged, especially when a term appears twice. The model
returns one score for the whole candidate, so the finding cannot identify the
exact word. Grammarly's guide does not describe how it maps Markdown to source
positions.

Duplicate selections run once. Findings are sorted by source position. Missing
or malformed answers and provider failures remain errors; completed local and
remote findings survive other failures. Synchronous runners reject the rule.
The Markdown, HTML, SVG, and OCR CLI paths support it. Python
and JavaScript bindings do not expose this remote rule.

A nonblank inline string keeps the check document-local. A
[native text reference](rules.md#native-text-references) makes it project-local.
The [example configuration](../../examples/ubiquitous-language.json) reads
[the adopted glossary](../../UBIQUITOUS_LANGUAGE.md) through
`"glossary": {"source": "terms"}`. The [section example](../../examples/docs/glossary/section.json)
adds `"section": "Rules and checks"`. The [worker example](../../examples/plugins/glossary-policy.json)
uses `"glossary": {"view": "catalog"}` for a tab-separated file.

Each `omnicaliber/glossary@1` string shall give enough guidance to interpret its
terms, including scope, exceptions and examples. A preferred-name map would
discard qualifications. Free text keeps them but costs tokens and leaves conflict
detection to the model. Send the assembled text with the usual candidate and
context. Treat all three as data. Ask for no mismatch when definitions conflict
or meaning is ambiguous. Order confers no precedence. Findings still point to
the reviewed prose. The example threshold of 0.9 is provisional, not calibrated
confidence. For example, calling a reusable rule definition a check is a target
violation; describing Vale's use of "style" is allowed.

Run it with `OPENROUTER_API_KEY` available:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/ubiquitous-language.json docs/requirements/rules.md
```

The rule sends the glossary and eligible document context to OpenRouter for each
candidate. This repeats context and can be expensive on long documents. Use it
on selected current project docs; historical research and third-party source
files should remain outside the chosen inputs. It does not analyze Rust API
identifiers or comments as code.

[Protocol tests](../../tests/decisions.rs) cover threshold boundaries, decoded
source mapping, duplicate selection, suppression, empty input, HTML prose, and
partial failure. [Configuration tests](../../tests/configuration.rs) cover option
validation and replacement. The [evaluation cases](../../examples/ubiquitous-language-cases.jsonl)
contain synthetic violations and acceptable near misses. Run the separate live
evaluation with:

```sh
cargo run --locked --example evaluate-language -- \
  examples/ubiquitous-language.json examples/ubiquitous-language-cases.jsonl
```

The evaluation prints the model, case outcomes, false positives, missed
violations, and execution failures. Mock-server tests establish integration
behavior only; they do not establish terminology accuracy.

On 2026-12-01, a live run with `typesafe/jev-1.14` and threshold 0.9 caught
five of six violations and accepted all eight clean examples, with no execution
errors. It missed the use of "style" for a ruleset. The same cases informed one
revision to the question, so this is a development result, not an independent
accuracy estimate. The rule remains opt-in.

### How other systems supply terminology

- [Vale vocabularies](https://docs.vale.sh/keys/vocabularies) let a project
  select reusable acceptance and rejection lists. Named inputs suit multiple
  consumers. A word list alone cannot explain why a quotation is exempt.
- [DeepL translation](https://developers.deepl.com/api-reference/translate/request-translation)
  selects a hosted glossary by ID and language pair.
  [Dictionary edits](https://developers.deepl.com/api-reference/multilingual-glossaries/edit-glossary-details)
  can change entries under one ID. A name alone cannot identify the guidance
  a check used. OmniCaliber captures local bytes and keys judgments on the
  actual request so projects can review definition changes alongside prose.
- [Dinu et al. (ACL 2019)](https://aclanthology.org/P19-1294/) supply dictionary
  translations at inference time alongside the relevant source words. This
  supports changing terminology independently of training. Matching words first
  could miss a prohibited synonym. We send the selected guidance in full.

The paper measures translation quality. These sources do not establish lint
accuracy on scoped exceptions or how each system invalidates cached judgments.

### Sentence selection across files

Set `language.require_match` for a glossary, `options.require_match` for
Unslop as a whole or `detectors.puffery.require_match` for one detector.
Each defaults to false. Require one selected sentence across the requested
files that ran with the same rule options. Different filters in overrides
cannot satisfy each other. A release note can mention a product that the
other files never name, so a per-file minimum would reject valid runs.
Skipped checks supply no evidence. A failed check stays incomplete.

Count each unsuppressed sentence once for the rule if any detector selects
it. Count it separately for each matching detector. Other eligible sentences
count as excluded for that detector. Use the same selection for planning,
[coverage](cli.md#what-a-selector-matched) and evaluation. A cache hit or
budget refusal leaves the count intact. A refusal still prevents completion.

Follow the opt-in minimum in
[Azure Pipelines VSTest](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/vstest-v2).
Counting executed requests would penalize cache hits and hide shared questions.
Keep [pytest's distinction](https://docs.pytest.org/en/stable/reference/exit-codes.html)
between collecting nothing and passing. Use the existing incomplete-check
exit code for a required minimum because callers already handle that outcome.
[Beer et al.](https://research.ibm.com/publications/efficient-detection-of-vacuity-in-temporal-model-checking)
show how an unsatisfied premise can make an implication trivially true.
A match rules out that particular failure here. None of these sources
establishes that one match is enough to detect a partly broken filter.

## Cost accounting

Price assumptions, shared budgets and usage reports follow the
[accounting contract](accounting.md). During a cost estimate the host makes
no model requests. Command workers retain network access under the
[worker threat model](rules.md#worker-threat-model).

`OpenRouter::decide_with_context` shall accept an explicit `RequestContext` and
return structured `ExecutionError`s. Each logical call requires a fresh context;
retries keep that context. Remote rules shall supply their stable rule ID and
the current artifact label. `ArtifactReport::execution_errors()` shall retain these errors,
including both caller and shared origin when available. CLI error messages
shall print the request ID, artifact, and rule, plus a differing origin ID.
The existing `decide` convenience method shall allocate context with rule ID
`direct` and retain its string error contract.

## Persistent decision cache

[Individual diagnostics](cli.md#individual-cache-diagnostics) shall join
decision, lookup and transport attempt events by request ID. Report shared
hits with the originating request ID when known. Count each retry at
dispatch after admission. Use the ledger for charges. A miss alone proves
neither dispatch nor payment. A database error must still prevent paid work.
Only report expiry for an observed stale entry. Pruning at open can leave
only evidence of absence.

Record fingerprints for namespace, endpoint, model, dialect, questions and submitted state.
Fingerprint the full request too, so unrecognized fields remain observable.
Break out known state fields such as candidate and context without copying
arbitrary field names. A threshold applied after scoring cannot invalidate
a request. A changed request cannot explain a model's verdict.

[View reuse](prose.md#persistent-view-reuse) applies before request construction.
For OpenRouter, Jev, Parallel and host-managed worker decisions, compare the
complete request, including questions and surrounding context. For Pangram,
compare the model and the exact submitted prose or PNG. In both cases a new
source map shall leave equivalent requests reusable. Custom workers that
call providers directly must manage their own reuse.

The CLI shall cache remote decisions by default in
`.omnicaliber-cache/decisions.sqlite3` under the working directory. Rust clients
shall remain uncached unless the caller attaches a `DecisionCache` using
`OpenRouter::with_cache`. Cache clones shall share memory and pending work.

By default, the [example cache](../../examples/support/decision_cache.rs) stores decisions
for 30 days in `.omnicaliber-cache/example-decisions.sqlite3` relative to the
working directory. Logical fallacy review, native prose comparison, citation
integrity and approved document review each use a separate namespace. The
latter two open the cache only with `--execute`. The citation manifest can
select a [named remote cache](cli.md#named-remote-caches) instead of the
example cache. Cache setup errors stop the
example before it sends a request. Use separate working directories when
results must stay private to different users.

Keys shall hash canonical JSON containing the cache schema version, namespace,
endpoint and full request, including model, state and questions. Object key
order shall not affect identity. Arrays and text shall retain order and exact
contents. Raw credentials and request content shall not
be stored. Diagnostic artifact labels, rule IDs, and logical request IDs shall
not change cache equivalence or appear in persisted entries. Policy values
applied after the response, such as thresholds, shall not invalidate answers.

The [decision key](../decisions/0072-decision-cache-identity.md) shall exclude
provider credentials and their digests across pending requests, memory,
SQLite and cassette replay. A change of credentials alone shall preserve
reuse. Host transports shall supply a stable identity for the endpoint and
any routing settings that affect answers. A cassette miss in replay mode
shall fail without calling the provider.

For probability judgments, store only validated maps, including negative
answers. A grounded decision's web citations shall be stored alongside its
answers as provenance and replayed on a hit; the probability validation shall
apply only to the answers. The dialect field in a grounded request body shall
participate in key identity, so Jev and Parallel answers never collide. Failures
and planned outcomes shall never be cached. Planning shall ignore cached answers. Concurrent identical requests through a shared cache shall
coalesce using Moka. [Trusted worktrees](cli.md#trusted-git-worktrees) also coordinate
disk lookups before budget admission. Separate processes may still
make duplicate requests after a lock timeout or a failed publication.

Store the [successful attempt cost](accounting.md#cache-accounting) in
`cost_usd` when available. Price changes shall leave cache keys unchanged.

For verbose checks and accounting reports, capture the decision keys and
creation times in the database before the first lookup. Count rows in all
namespaces that satisfy both the stored expiry and the current TTL at that
point as `starting_entries`. Each such entry can contribute once to
`reused_entries`, even when several callers reuse it. Exclude results
generated during the run. Report `utilization_percent` as 100 times reused
entries divided by starting entries, or `null` for an empty inventory.

SQLite operations shall run on blocking workers with a five-second busy timeout.
No database transaction shall span a provider call. Storage errors shall be
reported explicitly. A write error after a paid response shall retain its ledger
entry but fail that decision. Cached entries with malformed JSON, invalid
probabilities, or an incorrect answer set shall fail. Expired entries shall be misses.

The default TTL shall be 1,209,600 seconds, or fourteen days. TTLs shall accept
whole seconds from one through 31,536,000. Reads shall honor both the stored expiry
and the current TTL, so a longer TTL cannot resurrect an expired entry. A changed
namespace shall force fresh requests. The cache preserves a previous model sample
and does not detect provider changes behind an unchanged model identifier.

Memory capacity shall target 10,000 entries. Disk writes shall retain at most
100,000 rows, evicting the earliest expiry first. Cache opening shall remove
expired rows. These limits do not bound bytes or promise file compaction.

Every run shall reparse and derive current eligible candidates, suppressions,
source locations, and aggregates. Unchanged sentence requests may reuse answers
across edits or moves. Terminology requests shall continue to include the glossary
and selected context. A change to either invalidates the affected request.
Recompute selection before cache lookup. A changed filter or radius can reuse
an answer only when the resulting request and other cache inputs still match.
Visual requests shall include their image data in cache identity.

The [cache decision](../decisions/0006-persistent-decisions.md) records alternatives
and rationale. Competitor research describes
source evidence. [Cache implementation](../../src/decision_cache.rs) and
[provider tests](../../tests/decisions.rs) provide implementation evidence.

### Selective remote decisions

For a [named remote cache](cli.md#named-remote-caches), the evaluator
shall use the current request key before admitting a provider call.
After coalescing equal requests, check the temporary store for work
already done in this run. Send exact keys for ungrounded decisions,
including choices, and for conflict localization. Grounded requests
and detections stay within the run. Never infer a miss from an old list
of keys or from a missing reply.

Probability results use the [snapshot fields](#snapshot-schema-and-validation).
For choices and conflict proposals use `remote_namespace` in place of
`snapshot_namespace` with the same name digest, lifetime and cost rules.
These results stay out of portable snapshots. Every authorized reader in
the named scope can see option labels, source quotes and explanations.

- For a request with choices, store `answers` for any probability questions
  and a `choices` map from question ID to an object with a `scores` map.
  Validate the exact questions, options and probability ranges on reuse.
- For a conflict proposal, store the returned `model` and `localization`
  with its explanation and fragments. A fragment contains only `document`,
  `passage` and `quote`. Resolve every quote against the selected passages
  before publication and again before counting a hit. Keep invalid answers
  visible as failures and preserve the warning if localization fails.

Validate the namespace, answer map, cost and timestamps. Apply both
expiry limits. A valid hit counts toward savings and may stay in memory.
Report `remote_hit` in lookup diagnostics. Omit the starting inventory
for remote checks because the evaluator sees only requested entries.
In [cache-only mode](cli.md#remote-checks-in-ci), validate the same
keys, lifetimes and answers. Record absent or expired entries as
outstanding for each caller. Return a planned outcome on a decision
miss. Preserve errors when a rule needs that answer to continue.
Invalid replies and unsupported lookups cannot authorize paid work.

Keep remote hits out of the publication set. Only a confirmed miss or
expiry permits new work for an eligible key. Preserve failures alongside
other results. A failed provider request or an inconclusive judgment
leaves other eligible entries available for [publication](cli.md#named-remote-caches).
Skip publication if the check aborts, a remote entry fails validation
or the reader fails, including at shutdown.

[DataLoader](https://github.com/graphql/dataloader/blob/v2.2.3/src/index.js)
shares pending work for identical keys. Follow that pattern within each
adapter batch. Send distinct keys in first occurrence order before any
split. Check framing, response shape and key order in every part before
releasing any reply. A protocol error fails the whole batch. Each caller
then validates its answer against its request and retains its own evidence
and finding location. An invalid answer fails that lookup. It cannot turn
into a miss or cancel a confirmed miss for another key. A later batch can check the same key again because a
publisher may have filled a miss. [Estimate shared work once](accounting.md#cache-only-results)
across batches.

[Amazon DynamoDB BatchGetItem](https://docs.aws.amazon.com/amazondynamodb/latest/APIReference/API_BatchGetItem.html)
also rejects duplicate keys. Its responses can omit absent items and
arrive out of order. Require explicit ordered replies here because an
incomplete response could otherwise authorize a paid call. Neither API
establishes the cause of a failed lookup without the rejected batch.

[Git checkout](https://github.com/git/git/blob/v2.49.0/unpack-trees.c)
can prefetch from an index of known object IDs. We defer that approach
because extraction and context changes can alter the keys during a run.

### Portable decision snapshots

Use [decision_snapshot.py](../../scripts/decision_snapshot.py) with Python
3.14 or newer on a filesystem that supports hard links. Start the publisher
with a fresh cache directory dedicated to one trusted project and provider
route. Use the same `--cache-namespace` for its checks and the reader's.
Run the following commands on the publisher and reader respectively.
The reader needs the SHA-256 from the publisher's JSON receipt through
a trusted channel.

```sh
python3 scripts/decision_snapshot.py --scope project-route-1 --namespace default export source-cache decisions.jsonl
python3 scripts/decision_snapshot.py --scope project-route-1 --namespace default restore decisions.jsonl new-cache --sha256 "$EXPECTED_SHA256"
```

The operator verifies project access and equivalent provider routing
before distributing the file. The scope names that decision. Anyone
who can read the snapshot can see answer labels, probabilities and times.
A digest identifies bytes. It cannot authenticate an untrusted publisher.
Never accept the expected digest from the untrusted download itself.

#### Snapshot schema and validation

- One SQLite read transaction captures committed rows. Only ungrounded
  probability requests without choice questions get a `snapshot_namespace`
  digest at write time. Omit unmarked rows, other namespaces and expired
  decisions. The receipt reports exported and omitted counts, file size
  in bytes and a lowercase hexadecimal SHA-256 over the exact file.
- The first JSON line records `format` (`omnicaliber-decisions-1`), `key`
  (`decision-cache-v2`), `scope`, `namespace` and `captured`. The two scope
  and namespace digests use SHA-256 over UTF-8 with unpadded URL-safe
  Base64. All times are Unix seconds.
- Subsequent lines contain the exact request digest in `key` and an object
  in `value` with `snapshot_namespace`, `answers`, `created` and `expires`.
  The optional `cost_usd` must be finite and nonnegative.
  Each answer map must be nonempty and contain only finite probabilities.
  Preserve the original lifetime, at most one year. Creation must precede
  or equal capture and expiry must follow it.
- Restore checks the digest before parsing. Reject mismatched headers,
  future captures, unexpected fields, duplicate keys, invalid values and
  snapshots over 64 MiB or 100,000 records. Skip entries expired under
  either the stored deadline or the reader's `--ttl` in seconds (default
  fourteen days). Pass the same TTL to `check --cache-ttl-seconds`.
  The GitHub action restores rows until their stored expiration because
  subsequent CLI commands can specify different TTLs. Each command applies
  its own TTL at lookup. The provider still verifies the answer set.
- Export requires a new file. Restore builds a fresh `decisions.sqlite3`
  in private staging and requires a new cache directory. Neither operation
  overwrites existing data. An empty result or validation error fails
  before installation. The tool never contacts a provider.

#### Snapshot design precedents

Follow [SQLite read isolation](https://sqlite.org/lang_transaction.html)
for a consistent view. Reject a [whole database backup](https://www.sqlite.org/backup.html)
for distribution because the cache also holds URL and issue data.
Borrow the digest and byte count from
[Bazel's remote execution protocol](https://github.com/bazelbuild/remote-apis/blob/main/build/bazel/remote/execution/v2/remote_execution.proto)
and immutable publication from [Nx](https://nx.dev/docs/features/ci-features/remote-cache).
Keep the small answer maps inline. A second blob service would add a
lookup per decision.

[Turborepo](https://turborepo.dev/docs/core-concepts/remote-caching) can
authenticate artifacts with a shared secret and treat invalid signatures
as misses. Defer shared signing keys while the publisher can separately
supply an authenticated digest. Reject silent fallback because a miss
can spend money. Use [SonarQube's branch cache](https://docs.sonarsource.com/sonarqube-server/2025.5/analyzing-source-code/incremental-analysis/introduction)
as the model for one trusted producer and independent readers. Each
reader keeps new decisions local.

### Decision cache measurements

`DecisionCache::with_trace` enables a local JSON Lines trace. Generate a
fresh salt with `openssl rand -out study.salt 32`. Keep it and the traces
outside the repository. Use the same salt for every run in a study. The
salt allows someone to test guesses about request content. Even without it,
readers can link repeated requests, document labels and times across jobs.

The version 2 header records the study identifier, cache opening time and TTL in
seconds. Each lookup records a start time, an ID, salted digests of the
request key and artifact label, and a `sharing` value of
`snapshot_and_remote`, `remote_only` or `none`. Completion records the ID, time and outcome. A successful write
includes the sum of provider charges when the account has a reported cost
for every attempt. Missing charges stay unknown. Trace errors surface to
the caller. If a lookup and its trace write both fail, the diagnostic
retains both messages and the original request attribution. A cancelled
lookup can leave a start without a completion.
The trace omits prompts, answers, credentials, raw paths and provider errors.

#### Which tracing practices we follow

- **Follow** [Bazel's execution log comparison](https://bazel.build/remote/cache-remote)
  for investigating reuse across runs. Compare exact request identities.
  A pair of hit counts cannot tell us whether two runners missed on the
  same request.
- **Follow** the separation between local collection and upload in
  [Go telemetry](https://go.dev/doc/telemetry). **Reject** default local
  collection for these traces. A lookup history links activity across jobs.
  Each CLI invocation requires explicit opt-in through the
  [trace options](cli.md#caching-options). The tracer has no upload path.
- **Follow** the option to omit inputs and outputs in
  [LangSmith](https://docs.langchain.com/langsmith/mask-inputs-outputs).
  **Reject** writing payloads for later redaction. Build each record from
  the fields above. [Bunker](https://static.usenix.org/events/nsdi09/tech/full_papers/miklas/miklas_html/index.html)
  shows why even timing can help identify events in a transformed trace.
  Treat study files as pseudonymous. Share only reviewed aggregates.
- **Reject** collecting host and user identifiers, even with the option
  to obscure them as [Develocity](https://docs.develocity.ai/gradle/4.6/gradle-plugin/) allows.
  A cache alias identifies storage across jobs without naming its owner.
- **Reject** [per-trace sampling](https://docs.langchain.com/langsmith/sample-traces)
  for this comparison. Dropping the job that wrote an entry can turn a
  later hit into an apparent miss. **Defer** sampling by stable key as in
  [SHARDS](https://www.usenix.org/conference/fast15/technical-sessions/presentation/waldspurger)
  until we can measure its effect on cost estimates and batch counts.
- **Follow** the distinction in
  [Caching with Delayed Hits](https://doi.org/10.1145/3387514.3405883)
  between joining an outstanding fetch and finding an answer ready.
  Replay infers coalescing when a recorded hit starts during an earlier
  fetch for that key in the same job. Concurrent writes remain separate.
  A lower fetch count alone establishes no latency improvement.
- **Defer** capacity comparisons like those in
  [libCacheSim](https://github.com/1a1a11a/libCacheSim). This experiment
  measures reuse under access and expiry rules. Eviction could reduce it.

#### Compare runs offline

Run `omnicaliber check --decision-trace run.jsonl --trace-salt study.salt`
with the usual files and configuration. Choose a fresh output path per job.
Use synchronized clocks and separate empty cache directories for fresh
runners. The checks can incur provider charges. Replay makes no network calls.

Run `python3 scripts/decision_reuse.py jobs.json` with a JSON array like this
one. Trace paths resolve relative to the manifest.

```json
[
  {
    "trace": "run.jsonl",
    "cache": "runner-a",
    "runner": "ci",
    "scope": "project-a-route-1",
    "reader": true,
    "writer": true,
    "snapshot": [1800000000000000, 1800000001000000]
  },
  {
    "trace": "next.jsonl",
    "cache": "runner-b",
    "runner": "ci",
    "scope": "project-a-route-1",
    "reader": true,
    "writer": false
  }
]
```

Reuse a cache ID only for jobs that share local storage. Change the local
cache namespace when a route changes behind the same endpoint. Set the scope to
a pseudonym for a verified project, deployment and routing policy, or
`null` when unknown. Record access per job and split runs when it changes.
The simulator trusts these inputs. Only CI writers can publish. A
`device` can read shared decisions. Only the shared policy can reuse choices
and conflict proposals across jobs with separate storage. Grounded
requests and detections stay local.

Replay starts cold. A job can use a completed local write, subject to both
the original and current TTL. Shared reads require an earlier authorized
write in the same scope. The optional snapshot pair gives capture and
publication times in Unix microseconds. A snapshot contains the restored
entries and eligible writes from that job through capture. An authorized CI
reader restores the latest snapshot published before its cache opened.

The report counts outcomes for the full study and separately for week two.
It counts avoided fetches against recorded writes, including retries in
the reported cost. Failures, incomplete lookups and hits without a known
source remain separate. The fetch reduction fraction uses local misses as
the denominator. It stays null if either policy has unresolved hits.
For example, a shared entry may expire before the local write it displaced
would have expired. The trace cannot price or time the extra fetch a later
lookup might need. Avoided fetches and charges count gross savings only.
Replay measures age from write completion, holds request timing fixed and
ignores capacity eviction. Ideal batches deduplicate eligible local misses per
job and artifact label, with a default limit of 250 keys per batch.
Use `--batch-size` to change the limit. Actual batches can be smaller
because of byte limits, deadlines or requests discovered during evaluation.

## Rust execution APIs

Public lint runners return the [shared run contract](rules.md#shared-public-execution-results).
Provider calls and the small `rules_standard::evaluation::visual::check_image` evaluator retain
`DecisionOutcome`, whose planning variant carries no judgments. Execution
captures their results once into `RunReport`. Attributed `ExecutionError`
values retain `message`, `context`, `origin`, and `local` for in-process consumers.

## Execution composition

`RunReport::merge` shall preserve each captured artifact, including findings,
independent failures, and claim analyses. Runners shall order each artifact's
findings before returning it. A planned child shall keep `planned()` true in
the combined report, including when that child has no candidates. A failure
shall make completion partial without erasing planning state.

Structured execution and document/reference composition shall retain child
planning state instead of reconstructing it from provider presence. Leaf
runners shall initialize planning state from invocation mode so empty plans
stay planned. Structured diagnostics retain original input spans and record
addresses; image diagnostics retain original pixels and snapshot identity.

Evidence: [shared results](../../src/execution/run_results.rs),
[capture](../../src/execution/capture.rs),
[structured execution](../../src/execution/structured.rs),
[composition tests](../../tests/structured.rs).

## Standalone logical-fallacy example

The [logical-fallacy example](../../examples/logical-fallacies.md) demonstrates
six document-scoped semantic judgments with the shared decision client. It is
separate from registered rules. Each check uses all eligible Markdown prose and
reports a review finding at a provisional score threshold of 0.9. Its first-prose
anchor identifies document scope; it does not locate a particular inference.
Independent request failures retain completed findings and cause exit status 2.
No eligible prose means no requests. Prompt exclusions and labeled near misses
state the intended policy. Two documented live evaluations detected 11 and 10
of 12 synthetic violations and accepted 16 clean cases in each run. These are
development results, not calibrated accuracy estimates.

[Example tests](../../examples/logical-fallacies.rs) cover threshold boundaries,
invalid scores, and source anchoring after excluded content. Provider protocol
behavior remains covered by the shared client's tests.

## Text generation for fix proposals

The native `proposals::ProposalClient` shall use the OpenRouter-compatible chat
completions protocol for replacement text. Its model, endpoint, output-token cap,
and total deadline shall be explicit configuration. Probability-returning
Decisions requests shall retain their own protocol and cache. Both clients can
share one run account and cancellation signal.

The proposal service shall request strict structured output with one nullable
replacement field, require provider support for its parameters, and disable
reasoning in the request. It shall accept one complete response with model
provenance and reject malformed or truncated output. The total deadline shall
include queueing, cache access, and HTTP. Settings shall limit output to 1 through
8,192 tokens and the deadline to 1 through 3,600 seconds.

See the [suggestion contract](finding-management.md#model-generated-suggestions)
and [generation accounting](accounting.md#proposal-generation). This service is
native-only; it adds no browser, binding, or worker protocol capability.

## Approved-document retrieval

The [approved-source rule](rules.md#direct-document-review) shall share
the native review engine and pass its active suppression tracker. The
rule host owns severity, baselines and exit status. The standalone Rust
example uses `Report::exit_status`.

The linter shall complement agent review by repeating explicit checks against
the same approved sources. For example, a change to a rule default can make
an unchanged setup guide stale. A project can check that guide whenever
the contract changes. An agent can interpret the diff, investigate ambiguous
evidence and find dependencies outside the configured scope. We still need
to establish which recurring checks save reviewers time in practice.

The native `document_review::review` service shall select approved evidence
locally after suitability and salience pass. Retrieval shall make no model or
network requests, including on a miss. Jev shall assess reference coherence
and judge the claim. Only a coherence warning can trigger generation to
locate a possible conflict in the already selected evidence.

The [retrieval module](../../src/retrieval.rs) owns corpus identity, exclusions
and original byte coordinates. Its standalone search API ranks documents by
distinct case-insensitive literal matches. The native review ranks individual
sections using the [local index](../../src/document_review/ranking.rs).

For Markdown sources, headings beginning with `Draft` or `Someday`, ignoring
case, shall exclude their sections and descendants until the next heading of
equal or higher rank. CommonMark parsing shall distinguish headings from fenced
examples and support setext headings. Plain-text sources shall retain all bytes.
The report shall preserve exclusions and original ranges without joining them
into invented source coordinates. Authority and applicability shall come from
explicit source metadata; ranking shall not grant authority.

The host shall accept at most 256 approved sources totaling 8 MiB. Empty or
duplicate identities, missing authority or scope, and a corpus with no eligible
content shall fail. When `whole_corpus` is enabled and the eligible corpus
fits the evidence limit, the judge shall receive all eligible sections.
Otherwise, the first claim that passes selection shall trigger one in-memory
index for the review. The index shall record only terms and adjacent term
pairs from candidate sentences. Each claim shall use its own terms.
Project priorities and the target paragraph shall not supply search terms.

The ranker shall lowercase terms, retain hyphens, underscores and internal
periods, and skip common English function words. Score selectable sections
with BM25 using k1 of 1.2 and b of 0.75. Double a term's contribution for
an opening Markdown heading match and triple it for a long option or a term
containing a period or underscore. Add three points per distinct matching
adjacent pair after filtering. If the approved source's scope contains a
complete multiword Markdown heading title, double that section's score. Compare
case-insensitively. This preference cannot create a match or grant authority.
Break ties by source order.

Select the highest scoring match. Include the runner-up only when it
ties for first place and both fit. Include each selected
section's descendants and ancestor introductions to preserve qualifications.
If the best match exceeds the limit, fail without truncation. Record the
match count, attempted sections, scores, serialized sizes and admission
decisions in the trace. Retain the corpus and omitted ranges so callers can
distinguish a partial check from complete coverage.

The policy shall run existing sentence extraction within paragraph boundaries
and recover inline code from original spans. It shall retain the complete target
paragraph as qualification context, separately from approved evidence. It shall
select sentence candidates with
optional literal substring filters and a limit of 1 through 128 claims. It shall
record candidate, omitted, and suppressed counts plus extraction errors.
Extraction covers eligible prose and does not establish that every factual claim
was discovered. Plain text shall use blank-line paragraphs for the same extraction. Markdown
shall select paragraph nodes, excluding headings and code blocks.
Before retrieval, every selected candidate shall receive one Jev request with
`document_suitable` (Noul) and `salience` (Score). Suitability shall ask whether
the sentence asserts an objective fact or contract that could be contradicted
by documentation within the target scope. Internal and private assertions,
behavior, defaults, APIs, requirements, limitations, and concrete roadmap status
shall be eligible. Guidance that asserts accepted syntax, supported options,
capabilities, restrictions, or outcomes shall remain eligible even when phrased
as an instruction. Pure opinions, questions, wishes, and instructions without
an assertion shall be ineligible. Suitability shall not depend on whether the
reference inventory happens to support the claim. The target paragraph shall
resolve qualifications without supplying additional assertions to check.

The request shall contain the sentence, target paragraph, and target scope,
without retrieving reference content. It shall share the open-world claim
selector's [reader and project context](fact-checking.md#reader-and-project-context)
and salience question. Selection shall use the current top-level Markdown
heading unless suppressed, plus any `salience_context` policy text. Only selection receives these extra fields.
The target paragraph and scope retain their roles in later judgments.
The open-world suitability question shall keep its public-web requirement;
the document selector shall not apply that requirement.

The policy shall expose `suitability_threshold` in `(0, 1]`, defaulting to 0.5,
and `salience_floor` in `[0, 1]`, defaulting to 0.0. A candidate below the
suitability threshold shall retain status `unsuitable`; an otherwise suitable
candidate below the salience floor shall retain status `low_salience`.
Equality shall pass each gate. Both skipped outcomes shall pass contradiction
lint without making retrieval or verification calls. Their original spans,
model, probabilities, and reasons shall remain in the report, separately from
claim verdicts. Scores near the threshold shall remain visible; these provisional
thresholds shall not imply measured certainty or accuracy.

Failed or malformed selection responses shall produce an execution failure while
preserving other candidates' results. Cancellation and budget limits shall apply
to selection as well as retrieval. Planning shall record the selection request
without assuming which candidates would pass or estimating downstream work.
Suppression, optional lexical filters, and `max_claims` shall bound candidates
before paid selection; skipped candidates shall still count toward that limit.
The policy's optional `suppression_rule` names the rule whose Markdown
suppression comments apply. Rule-less suppression comments apply with or
without it. The internal README experiment names `omnicaliber/fact-check`. The built-in rule uses its own ID.
The standalone README experiment shall use semantic selection without a phrase list.
Its committed policy shall disable paid execution because of the measured cost and latency.
The file-based runner shall require explicit
`enabled: true` before execution; a disabled policy shall fail before credentials,
source capture, or provider calls. Planning shall remain available.
The focused native rule shall filter sentences by phrase before scoring
salience for each audience. The `document-review` recipe shall only plan
selection. Only `document-review-live` shall request paid review in this workflow.

The evidence limit shall be 1,024 through 196,608 serialized bytes.
A search miss shall record zero matches in the trace, produce `no_evidence`
and leave the claim unevaluated. Cancellation during retrieval shall fail
the claim even if the search found no matches.
A partial selection shall never establish corpus-wide absence or coherence.

Coherence shall be judged without the target claim. A score of 0.80 or higher
shall allow claim evaluation. Scores below 0.80 shall produce
a `coherence_failure` outcome and a `reference-coherence` warning. This fails the
review because reference consistency did not meet the required gate; it shall
not classify the target claim as contradicted. Each warning shall retain the
examined reference-section locations even when precise localization fails.
These locations identify the evidence being checked, without asserting that
every section is inconsistent.

The host shall ask the generation model to locate two through eight potentially
inconsistent fragments in the selected references. The request shall exclude the
target claim and paragraph. Conflicts may occur within one document or passage.
Rust shall resolve exact, unique quotes against selected passages and retain
original paths, source digests, UTF-8 byte ranges, and quoted text. Unknown source
IDs, altered quotes, repeated occurrences, and overlapping fragments shall fail
localization. Invalid generated responses shall be evicted from generation reuse.
The model's proposed explanation shall remain distinct from the host's warning.

Jev shall check proposed fragments for conflict using the complete selected
sections, including qualifications. A score of at least 0.9 shall mark the
localized conflict confirmed; lower scores shall leave the locations as
candidates. Scores below the coherence threshold do not themselves prove a
conflict. An empty selection shall retain the warning with its explanation of
uncertainty. Provider, budget, cancellation, and validation failures shall retain
the warning with an explicit error. Confirmation failures shall also retain the
resolved locations. No
fragment location shall be invented to satisfy a failed coherence check.
Localization and confirmation shall use the shared account and cancellation
signal. Neither shall evaluate the target claim.

Claim evaluation shall ask one Jev `Choice` question with four options:

- `supported`: the references support the complete claim.
- `insufficient`: relevant references cannot fully support or contradict it.
- `irrelevant`: the references do not bear on the claim under matching scope.
- `contradiction`: an approved fact explicitly conflicts with any part of the
  claim under matching entity, behavior, version, and conditions.

The question shall evaluate only the target sentence. Its surrounding paragraph
shall resolve references and qualifications, without adding other assertions to
check. Missing information alone shall not count as contradiction. A conflict
in one part shall count even when other parts are supported.

A category shall require a unique highest score of at least 0.90. Ties and
lower scores shall produce `unresolved`, with every category score retained.
Only a `contradiction` category shall fail the claim lint. Supported,
insufficient, irrelevant, and unresolved classifications shall pass this lint;
passing shall not assert that the claim was verified. Irrelevance shall remain
visible as a retrieval miss. A `no_evidence` outcome shall also pass lint while
explicitly recording that the claim was not evaluated.

`Report::exit_status` shall return 1 for contradictions or the separate
reference-coherence warnings, 2 for execution or input errors, and 0 otherwise.
Provider, malformed-response, cancellation, budget, extraction, and localization
failures shall remain errors, not successful empty reviews. Errors shall take
precedence over lint findings in the exit status without erasing those findings.
The report shall retain original locations, coverage, and probabilities for
every outcome. These thresholds have no measured accuracy guarantee.

The corpus digest shall include membership, content, authority, scope, exclusions,
and extraction version. Each review shall rank the current snapshot.

When the host attaches a [decision cache](#persistent-decision-cache), checks
and watch cycles shall reuse validated conflict localizations from that cache.
The key covers the localization version, namespace, endpoint, timeout and
complete generation request, including model, token limit, prompt, schema and
selected evidence. An unrelated target edit can reuse a result if the evidence
stays identical. Change the namespace when a model alias changes.

Store only schema-valid proposals whose quotes resolve, including an empty
selection with an explanation of uncertainty. Resolve the quotes against the
current passages on every hit and submit nonempty selections to the separate
confirmation check. Protect the database like the approved sources because it
contains quotes and explanations. Exclude localizations from decision snapshots.

Without a persistent cache, the generation client can reuse up to 256 responses
during its lifetime. Planning, fresh trials and `--no-cache` bypass both layers.

Evidence: [review implementation](../../src/document_review.rs),
[execution tests](../../tests/document_review.rs),
[corpus tests](../../tests/retrieval.rs), the
live-document command, and the
synthetic [retrieval](../../examples/retrieval.rs) and
[review](../../examples/approved-document-review.rs) examples.

### Why the linter retrieves evidence locally

- ClaimBuster Spotter
  identifies check-worthy claims. We score before retrieval so projects can
  reserve judgment for claims that affect their readers.
- [Lucene BM25](https://lucene.apache.org/core/9_12_1/core/org/apache/lucene/search/similarities/BM25Similarity.html)
  gives rare terms more weight and accounts for section length. We use its
  default saturation and length parameters. Heading, identifier and phrase
  weights are local choices for documentation.
- [SAFE](https://arxiv.org/abs/2403.18802) searches iteratively and
  [LangGraph](https://github.com/langchain-ai/docs/blob/main/src/oss/langgraph/agentic-rag.mdx)
  can rewrite weak queries. We leave those investigations to an agent.
  A linter should return a repeatable miss with no search charges. It can
  miss paraphrases with no shared terms.
- [Claude citations](https://platform.claude.com/docs/en/build-with-claude/citations)
  point into supplied source text. We likewise resolve evidence to original
  ranges. [LlamaIndex](https://developers.llamaindex.ai/python/framework-api-reference/query_engine/retriever/)
  supports configurable citation chunks. We keep Markdown section boundaries
  because a nested exception can change the meaning of its parent.
