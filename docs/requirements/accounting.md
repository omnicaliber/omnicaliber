---
visibility: public
---

# Accounting and budgeting

## Assumptions

`--budget FILE.json5` shall load a separate JSON5 file. Comments may explain
sources, measurements, and uncertainty. The required `source` string shall name
the provenance and effective date for the assumptions. Reports shall preserve
that string and all parsed assumptions. Comments remain in the original file.
Strict JSON is also valid JSON5. YAML is not supported for this file.

The `models` map shall use exact provider model IDs. Each model shall specify
`per_request`, `input_per_million`, `output_per_million`, `bytes_per_token`, and
`output_tokens`. Prices are USD. Numeric values must be finite and nonnegative;
`bytes_per_token` must be positive. Unknown fields, blank sources, empty model
maps, and missing assumptions for the selected model shall fail before requests.
The optional `budget_usd` shall set a best-effort limit for one run.

The estimate for one attempt shall be the fixed request charge plus input and
output token charges. Estimated input tokens shall be serialized request bytes
divided by `bytes_per_token`, rounded up. This includes questions, repeated
context, and inline image data. Output tokens shall use the supplied assumption.
This heuristic is not a tokenizer or an image billing model. Callers should
calibrate assumptions against their workloads. No live price lookup occurs.

## Pangram tasks

Pangram execution requires a budget file. For `pangram-4.1`, estimate the
number of whitespace-separated words in the submitted prose, round up to the
next multiple of 100 and apply `input_per_million` per million billable words.
For `pangram-image-1`, use `per_request` per PNG. Set output charges to zero.
The [example assumptions](../../examples/docs/pangram/budget.json) use the published
rates on the date recorded in the file. Provider word counts can differ.

On a cache hit, record reuse and the estimated savings from the original
request. Do not reserve a new charge. On a miss, reserve once before
submission. Polling incurs no additional reservation.
Record both completed and failed task responses. Keep the estimate in
accounted spend and leave provider usage and reported cost unset. The provider's monthly totals can include other runs using the same key.
Planning needs no credentials and skips short prose before estimating.

## Planning

For glossary and Unslop checks, both plans and execution ledgers include a `selections`
array with one record per evaluated prose input, even when nothing matches.
Each record identifies the rule and artifact in `context`. Count each
mapped sentence once as `selected`, `excluded` or `suppressed`. Report
mapping failures as errors. Omit the array if no rule reported selection.

- `filtered` indicates a substring filter or a restriction on enabled detectors.
- `context_kind` is `document` or `window` for the glossary rule and
  `sentence` or `paragraph` for Unslop. Only a window has a numeric
  `context_radius`. Other scopes report null.
- `question_counts` maps each enabled question to the number of sentences
  selected for it, including zero. A glossary judgment asks `terminology`.
  Count each selected glossary sentence under that name even when the
  provider receives indexed questions. Each batch uses one reservation
  per attempt and one cache entry on complete success. A batch hit counts
  as one reused request. For multiple targets, `prose_targets` maps question
  IDs to half-open byte ranges in the extracted prose.
  Unslop can ask several questions in one request. Removing a question
  reduces the request count only if no other question needs that sentence.

These counts precede cache lookup and budget admission. A selection record
carries no charge. Inspect the attempt ledger, reuse, budget skips and run
failures separately. As [CodeRabbit's custom checks](https://docs.coderabbit.ai/pr-reviews/custom-checks)
illustrate, policy edits can invalidate a prior pass even on unchanged files.
A small window reduces repeated input bytes but can hide relevant evidence.
Compare estimated costs against actual charges and review quality separately.

`--plan --budget FILE.json5` shall run the same input adapters, rule selection,
suppressions, and remote candidate construction as execution. It shall record
one estimate per eligible native request without contacting the model provider or
loading model credentials. Local parsing and OCR still run. Planning shall ignore
admission limits so the report describes all selected remote work.

Planning offers a decision model, approved document review and web search, and no other
[service](rules.md#services-that-rules-need). It shall leave out a built-in rule that
needs another one, such as `omnicaliber/url-reachability`, because that rule has no
model spend to preview. Standard error shall name the rule and the service.
Core shall also withhold URL retrieval and issue states from every rule in a planning
run, so a library host that supplies them makes no request.

Planning shall print a JSON report to stdout and suppress lint findings. Exit
zero means the estimate completed; it does not mean the documents passed lint.
Input or rule errors shall exit with code 2. Planning shall reject finding-baseline
options and `--accounting-report`. Estimates cover first attempts only; retries
can increase spend. Planning bypasses the local decision cache and makes no
calibration call.

Rust planning clients shall return `DecisionOutcome::Planned` after recording
an estimate, without fabricated probabilities. Empty question maps shall return
the same outcome without recording an estimate. Async lint runners shall expose
`RunReport::planned()`, including when no remote candidates are eligible. Callers
shall also inspect completion because planning failures make a report partial. Local findings and errors
remain available in the planned report; they do not establish remote coverage.
Planning failures remain errors and shall not be hidden by the planned outcome.

### Comparing a full plan with the cap

Compare the full base estimate before cache lookup with `budget_usd`.
Dry runs and alerts
explain why we warn immediately and leave admission to execution. For $0.19
against $0.01, print a $0.18 overage and exit 0 if planning succeeds.
An overage alone shall never fail planning. A cache hit can reduce spend.
Retries, variable output and later judgments can exceed apparent headroom.

The CLI ledger shall include `summary` with scope `full_base`,
`estimated_requests`, `priced_requests`, `partial`, `budget_usd`,
`over_budget` and either `headroom_usd` or `overage_usd`. Leave comparisons
null without a cap. Set `budget_skipped`, `reported_usd` and `accounted_usd`
to null during planning. Only execution can report those values.
The full plan says nothing about outstanding work after cache lookup.

For incomplete evaluation or unpriced workers, set `partial` to true.
Keep the priced subtotal in `priced_estimated_usd` and null the estimate,
estimated request count and headroom. Warn if even that subtotal exceeds
the cap. Otherwise leave `over_budget` null. List missing base model prices
in `missing_prices` when a request needs them. Missing prices and evaluation
errors shall exit 2. A worker with unknown cost alone can still exit 0.

For fact checks and TODO conditions, show the verifier that receives claims
after selection. Include the configured web verifier price when applicable.
Missing verifier prices make the estimate partial even though planning cannot
decide which claims need verification.

For approved sources, price selection in the base. List coherence, judgment
conflict localization and confirmation under `conditional_stages` with their triggers,
models, rates and token assumptions. Include the generation limit and flag
missing prices, insufficient output allowance or a missing cap as a partial
plan with exit 2. Leave conditional counts and costs null. The
comparison of cascades and usage estimates
explains why charging every branch would overstate Open Agent Guide's work.

### Optimization estimates against Git

Every planning report shall include an `optimization` object with the full
estimate, optimized estimate, estimated savings in USD and percent, and full,
remaining, and avoided request counts. Without a reuse strategy, optimized cost
shall equal full cost and savings shall be zero. A zero-cost plan shall report
zero percent savings. The existing `estimated_usd` total and ledger shall retain
all selected work so users can inspect the full estimate.

`--estimate-reuse-from REF` shall require `--plan`. It shall resolve REF to a commit
in the current repository before checking files and include that commit in the
report. An invalid reference or unavailable Git repository shall fail. The
planner shall compare current file bytes with the same path in that commit.
It shall include both staged and unstaged edits by comparing the working file
directly. Renamed paths, new files, stdin, symlinks, and files outside the
repository shall receive no reuse savings. Missing inputs shall remain errors.
The comparison assumes files remain stable during the planning run.

When a selected native rule uses a [text reference](rules.md#native-text-references),
the planner shall charge the full estimate for that document. Comparing the
target alone cannot establish that the guidance stayed the same. This can
overestimate the cost of independent checks on the same document.

For other identical files, the planner shall mark their eligible requests as reuse
candidates. Changed files shall retain their full cost, even if only one sentence
changed. Both estimates shall use the current rules, suppressions, and prices.
The report shall preserve per-request `reuse_candidate` markers. File concurrency
shall not mix reuse candidates with requests for changed files.

These savings are hypothetical avoided spend. The report shall state the
assumption that earlier checks succeeded with identical rules, model, extraction
settings, and external dependencies. Git content equality does not verify those
conditions. This option estimates a proposed strategy; it does not load cached
judgments or skip checks in execution mode. Provider prompt-cache discounts remain
unknown until a response reports its charge and shall not be counted here.

The existing `--baseline` option filters accepted findings after checking. It
supplies no result cache and earns no estimated request savings. Whole-file
comparison also differs from exact decision caching used during execution. A
terminology judgment depends on the glossary and selected context, so reusing
unchanged sentences within a changed file could produce stale judgments.

Compared with Promptfoo's response caching, this feature supplies a cost scenario
without a cache of prior responses. We expose its prerequisites rather than
claiming cache hits. Compared with BigQuery dry runs, the optimized estimate
requires an additional assumption about reusable work; it is not a verified
billing bound. These differences let users price a proposed incremental workflow
independently of the execution cache and its current contents.

```sh
omnicaliber check --config examples/unslop-jev.json --budget examples/budget.json5 \
  --plan --estimate-reuse-from HEAD docs/requirements/*.md
```

## Cache-only results

For [remote checks in CI](cli.md#remote-checks-in-ci), report
`cache_only` as `complete` when evaluation and reader shutdown succeed
with no outstanding work, `outstanding` when they succeed with confirmed
misses, and `failed` on evaluation or reader failure. Preserve completed
lookups on failure. Check `cache_savings.hits` separately when proving
readback. A check can finish without needing any decisions.

In `outstanding`, `misses` counts every confirmed miss for an artifact.
Count each distinct decision key once in `requests` across
all batches and files. Assign the request and its first-attempt estimate
to the lexicographically first artifact label with a miss for that key.
This keeps totals stable when workers finish in a different order. Omit
files with no misses.

For example, suppose `a.md` needs the same $0.01 decision twice and
`b.md` needs it once. The report retains all three selections.

```json
{
  "outstanding": {
    "a.md": { "misses": 2, "requests": 1, "estimated_usd": 0.01 },
    "b.md": { "misses": 1, "requests": 0, "estimated_usd": 0 }
  }
}
```

Mokhov, Mitchell and Peyton Jones
define minimal builds in part by executing each task at most once per
build (§2). Apply that principle to estimates because a normal run
shares identical work. Pricing each selection would overstate the budget.
The paper does not address attribution across files or provider retries.

Set `estimated_usd` to `null` if any assigned price is unknown. Use
the same request body and assumptions as admission. Exclude retries
and downstream work that depends on an unavailable answer. Keep
`entries` empty and charges at zero even for a zero-priced provider.
Findings retain their usual exit status. Check exit 2 before using any
report and use a fresh path since setup errors can precede accounting.

## Remote reader and publication results

For ordinary and cache-only remote checks, write `reader.status` to the
accounting report. Set it to `complete` when the reader answers all
submitted lookups and shuts down cleanly. Set it to `failed` on exchange
or shutdown failure, even if the budget also blocked work. Exit 2 on
reader failure and skip publication. Keep confirmed hits, misses, budget
skips and request entries. Exclude adapter output because it can contain
secrets.

An ordinary check can print findings before the reader exits. Use the
exit code for the whole check and a fresh report for reader status.
Two misses and one budget skip can accompany either reader outcome.
A missing status leaves the outcome unknown. Never authorize spending
from an exit 2 or a missing report. Use a successful `--cache-only`
check with `outstanding` and review its estimates before approving paid
work. A clean reader alone says nothing about evaluation or write access.

Follow [gRPC](https://github.com/grpc/grpc/blob/master/doc/PROTOCOL-HTTP2.md)
in reporting final status separately from streamed replies.
[Amazon S3](https://docs.aws.amazon.com/AmazonS3/latest/API/API_EndEvent.html)
also requires a completion event. An extra message here could precede a
failed exit, so the host checks EOF and process status instead.
[Saltzer, Reed and Clark](https://web.mit.edu/Saltzer/www/publications/endtoend/endtoend.pdf)
place the final file transfer check at the application endpoints.
Apply that reasoning to the host deciding whether the read succeeded.
None of these sources defines when a cache miss justifies spending.

On remote checks with accounting, `publication.status` is `skipped`
when publication is disabled, the check aborts or the reader fails.
A partial check can publish eligible entries and still exit 2. On `published`,
include `inserted` and `existing`. Two zeros acknowledge an empty batch.
Report `missing_receipt` for empty output, `invalid_receipt` for malformed
counts or oversized output and `failed` for a failed publication process.
All three errors return 2 with the available ledger. Missing counts leave
the write outcome unknown.

## Accounting and admission

A shared Rust `Account` shall record one entry per dispatched HTTP attempt,
including retries. Provider clones and CLI file workers shall share that account.
Admission shall atomically compare previous charges plus outstanding estimates
and the new estimate against the limit. Refused work shall make no HTTP request,
increment `budget_skipped`, and produce an incomplete-coverage error. Completed
findings shall survive. The CLI shall exit with code 2 on incomplete coverage.

A finite nonnegative numeric `usage.cost` in a decoded response shall replace
the reservation for admission purposes, including a reported zero. Raw `usage`
shall be retained, including any cache details. A discounted charge can therefore
make room for later requests. Accounting shall capture charges before validating
answers and shall also inspect error responses. It shall not treat missing,
negative, or malformed costs as zero, nor infer an actual charge from list prices.

Transport failures, deadlines, cancellations, and responses without valid cost
shall retain the original estimate. A late reported charge may exceed its
reservation and the run limit. This limit is best effort, applies within one
account in one process, and cannot enforce a provider billing ceiling.

Reports shall distinguish pre-dispatch estimates, provider-reported charges,
and accounted spend. Accounted spend combines reported charges with estimates
for attempts without reported cost. When any charge is unknown,
the CLI ledger shall set `reported_usd` to null, count `unknown_charges`
and give `reported_subtotal_usd` for the known attempts, if any. Reports
shall preserve model, retry index, raw usage, and whether a response body was
received. They shall omit request content and credentials. Each entry shall
include the logical request context defined below.

When a known total is exactly zero, the JSON ledger shall write `0.0` for
`estimated_usd`, `reported_usd`, `accounted_usd` and the USD totals in
`optimization`. This includes empty runs and runs served entirely from cache.
Keep the full precision of nonzero amounts and leave unknown charges unset.

For an ordinary `check --budget`, print one cost line on stderr after processing
files, including runs with rule or input failures. Each ledger entry counts as
one request attempt, including retries and attempts without a response. Count
cache hits and budget refusals separately. Neither adds a request. For Pangram
count the submission once, regardless of polling.

Show the accounted USD total and, when any charge is known, the original
estimate across attempts. Without a budget, show reported decision charges
when available and label the estimate unavailable. The
settlement comparison explains
why Personal Blog needs both figures. When all attempts have reported charges, label
the total as reported. Otherwise show how many charges are unknown, the sum
of their estimates and any reported subtotal. Even a zero estimate leaves
the charge unknown. With no attempts show zero requests and zero cost. Use
the cache summary's eight decimal places at most, with a positive upper bound
for smaller nonzero amounts. For example, one retry without a charge could give

```text
2 requests (1 retry), cost $0.012 ($0.01 reported + $0.002 estimated for 1 unknown charge)
```

`--accounting-report FILE.json` shall also write the full JSON ledger, replacing
an existing file. Fatal setup or output errors can prevent report writing.
The ledger requires `--budget`. The [cache summary](#cache-accounting) also
works without it. See [CLI output](cli.md#cost-accounting) for other modes.

The ledger path shall be separate from selected files (including other
members of a selected file set), the rule and project
configurations, budget, input list, baseline, dotenv file, trace salt and
other CLI outputs. Reject a collision before dispatch with exit 2 and name
the conflicting paths. For example, using the same path for `--save-run`
and `--accounting-report` would erase the saved run. When checking a
directory, put the ledger outside the selected files so a later run can
replace it. Check aliases without opening input streams again. After discovery,
the CLI may briefly reserve a new ledger name to detect aliases. Remove the
probe before evaluation.

Before dispatch, the CLI shall check that it can create a temporary file in
the report directory. Users must create the directory first, even when the report goes
under `.omnicaliber-cache`. An existing destination must be a writable regular
file. The CLI shall reject directories and symbolic links. On setup failure
it shall name the failing path, exit 2 and leave the previous ledger intact.

The CLI shall write the ledger to a temporary file in the same directory and
replace the destination only after the write succeeds. If the write or
replacement fails, it shall exit 2 and print the path, the error and the
`estimated_usd`, `reported_usd` and `accounted_usd` totals to stderr.
The diagnostic shall omit request content, credentials and raw provider data.

### Why separate charges and estimates?

[Aider v0.86.1](https://github.com/Aider-AI/aider/blob/v0.86.1/aider/coders/base_coder.py)
shows message and session costs with extra precision below a cent. It can
calculate cost from token prices and omit dollars when pricing is missing.
We keep sub-cent precision but aggregate once per run. Omitting an unknown
charge would make a failed request look free.

[Claude Code](https://code.claude.com/docs/en/costs) labels its locally priced
session total as an estimate. We use that label only for attempts without
a reported charge. Like [Langfuse](https://langfuse.com/docs/observability/features/token-and-cost-tracking),
we prefer supplied costs to inferred costs. A provider response can report
zero, and even a reported amount can differ from a final invoice.

[Kapoor et al., AI Agents That Matter](https://arxiv.org/pdf/2407.01502)
recommend publishing token counts alongside dollar costs so readers can
recalculate costs when prices change. We keep assumptions and available usage
in the ledger. The paper studies benchmarks and gives no guidance on terminal
layout. Some providers supply no token counts.

## Comparison and rationale

These choices follow the paid-check research.
The comparisons describe documented product behavior, not measured equivalence.

| Precedent                                  | Shared behavior                                                                                                   | Difference and reason                                                                                                                                                                                                                               |
| ------------------------------------------ | ----------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Langfuse usage and cost tracking           | Provider-reported cost takes precedence over inferred cost; historical assumptions remain attached to the report. | We retain an estimate when the provider omits cost, with actual cost explicitly unknown. This supports admission without mislabeling list-price calculations as charges. A local JSON5 file supplies provenance instead of a managed price catalog. |
| LiteLLM budgets and reservations           | Reserve before dispatch and reconcile responses; concurrent callers share admission state.                        | Our estimates are workload assumptions, so the limit is explicitly best effort. We have no organization-wide balance, external reservation store, or guaranteed output bound. Those require provider controls or coordination beyond this process.  |
| Promptfoo cost assertions and caching      | Record response cost and allow caller-supplied pricing assumptions.                                               | Admission happens before an attempt, whereas a post-response cost assertion cannot prevent that attempt. Exact decision caching includes each rule's submitted context in the key. Provider discounts are recorded through reported cost.           |
| BigQuery dry runs and maximum bytes billed | Estimate the selected workload without paid requests.                                                             | Serialized bytes approximate tokens; they do not establish a billing bound. Planning reports first attempts, and execution may retry. We therefore do not present the estimate as a guaranteed maximum charge.                                      |
| Palimpzest and LOTUS execution planning    | Make the cost of selected work visible before execution.                                                          | We do not sample, route models, or build cascades. Those decisions need labeled quality measurements and a separate calibration budget. Planning preserves the configured model and rules.                                                          |
| Grammarly and ProWritingAid allowances     | Give users an explicit spending scope.                                                                            | We account for provider attempts and USD rather than words or AI actions. One request may answer several questions, and retries can incur additional charges. An action allowance would hide those differences.                                     |

The first implementation uses JSON5 because rule configuration already supports
it and the dependency is present. A separate file lets teams revise prices and
explain their sources without changing rule semantics. It avoids embedding a
price snapshot in the executable. YAML could supply the same commenting ability,
but would add another parsing contract without changing accounting behavior.

### Why check the report path twice?

[Click](https://click.palletsprojects.com/en/stable/handling-files/) normally
delays opening output until the first write to avoid truncating a file during
setup. Waiting that long can cost a user money. We probe the directory early
and follow Click's atomic mode for the final write. Replacing a symbolic link
would discard the link, so we reject it up front.

[Amazon Athena](https://docs.aws.amazon.com/athena/latest/ug/querying.html)
stores query results separately from [execution statistics](https://docs.aws.amazon.com/athena/latest/APIReference/API_QueryExecutionStatistics.html)
such as bytes scanned. We keep spend visible separately when the ledger fails.
Printing only totals limits what ends up in CI logs. Athena's documentation
doesn't establish which statistics survive a failed result write.

A directory can change or fill up after the probe.
[Pillai et al.](https://www.usenix.org/conference/osdi14/technical-sessions/presentation/pillai)
also found that crash recovery depends on filesystem behavior. We check the
final write and replacement for errors. We make no guarantee that the ledger
survives a power loss. The study didn't test this CLI or its supported platforms
as a group.

### Why zero spend has no sign

[Goldberg's analysis of signed zero](https://docs.oracle.com/cd/E19957-01/806-3568/ncg_goldberg.html)
shows how the sign can preserve information about underflow. An empty sum has
no such information. Like [BigQuery](https://docs.cloud.google.com/bigquery/docs/reference/standard-sql/data-types),
which permits signed zero in arithmetic but cannot store negative zero in a
table, we drop the sign on zero totals. We keep the original provider data
so callers can inspect each charge.

[Python's `z` format option](https://peps.python.org/pep-0682/) removes the
minus sign after rounding. We follow that display convention only for exact
zero. Rounding to cents would hide small charges. These sources describe
numeric behavior. They give no evidence that the sign affected billing.

## Usage and evidence

```sh
omnicaliber check --config examples/ubiquitous-language.json \
  --budget examples/budget.json5 --plan document.md
omnicaliber check --config examples/ubiquitous-language.json \
  --budget examples/budget.json5 --accounting-report costs.json document.md
```

The [example assumptions](../../examples/budget.json5) are illustrative and need
verification before use. [Accounting](../../src/accounting.rs),
[provider integration](../../src/decisions.rs), and [CLI](../../omnicaliber-cli/src/main.rs)
implement this contract. [Provider tests](../../tests/decisions.rs) exercise
reconciliation, unknown costs, admission and estimates without model requests.

## Cache accounting

Execution reports shall include `cached_decisions`, counting logical decisions
served from disk, memory, or another caller's coalesced successful request. Hits
shall make no budget reservation and create no HTTP ledger entry. Historical
charges shall not be replayed as current spending. A warm cache can therefore
serve decisions with a zero admission budget. Only the caller that performs a
new request shall record its attempts. Planning shall report zero cached decisions
and continue to estimate all selected logical requests.

Each cached decision, proposal or generation result shall retain the cost in
USD of the successful attempt. Use the provider's `usage.cost`, including
zero. If the provider omits a valid cost, use the estimate reserved for that
attempt. Leave the price unknown if neither exists. Exclude failed attempts
because a fresh request might succeed on its first try.

Each reuse record shall show that price as `estimated_savings_usd`. The
`cache_savings` summary shall count `hits` and `unpriced_hits` and sum
`estimated_savings_usd` over priced hits. With no priced hits the sum is
`null`. For example, if two callers reuse a $0.01 result and a third reuses
an unpriced result, the estimate is $0.02 with one unpriced hit. The estimate
uses historical prices. A new call could cost more or less.

Increment `misses` when a lookup needs a fresh result, even if the
budget blocks the request or the provider fails. Retries add spend but no
extra misses. Each caller that shares a successful fetch counts as a hit
except the caller that fetched it. If a shared fetch fails, count a miss
for each caller that receives the failure. Only the caller that sent the
request records spend. Bypassing the cache contributes neither hits nor misses.

- `hit_rate_percent` is 100 times hits divided by hits plus misses.
- `savings_percent` is 100 times estimated savings divided by the sum of
  accounted spend and estimated savings. With no hits, use zero savings for
  this calculation. Without a ledger, use provider charges only when every
  miss succeeded on the first attempt with a known price.

Return `null` for a percentage with no lookups or a zero denominator.
An unpriced hit or unknown spend also leaves the savings percentage unknown.
For example, one $0.03 hit and one $0.01 miss give a 50% hit rate and an
estimated 75% cost reduction.

## Request attribution

Accounting maintainers own `RequestContext` and its regression tests. Each
logical decision shall have a process-local `request_id`, an `artifact` label,
and a `rule_id`. Every retry shall retain the same context. Planning entries
shall carry the same fields as dispatched attempts. IDs distinguish calls
within a process; they are not durable identifiers across runs.

The CLI shall use the input path as the artifact label. Rust hosts can set a
label on a cloned client with `OpenRouter::with_artifact`. Async prose, structured, SVG, and mixed-image
runners shall allocate an opaque artifact label per invocation when the host
provides none. An unnamed direct or image call shall allocate its own label.
Labels must identify inputs without including document content or credentials.
Context shall stay outside the HTTP body and semantic cache key.

Only the caller that dispatches shared work shall own its attempt entries.
Successful reuse shall add a separate `reuse` record containing the receiving
caller's context. Its `origin` shall identify the request that populated the
shared memory cache, including when that request belongs to another account.
An origin does not transfer its charges into the receiving account. Answers
loaded from disk shall have no origin. Diagnostic context shall never be
persisted in the decision database. `cached_decisions` shall equal the number
of reuse records, and reuse records shall contribute no spend.

Execution failures shall preserve the affected caller's context. A shared
provider failure or cache write failure shall also identify the request that
performed the work in `origin`. Its attempts remain charged only to that
request's account. Failed callers shall not count as successful reuse. Budget
refusals shall carry context without creating attempt entries. Deadlines shall
retain caller context; an interrupted waiter may have no known shared origin.
Local errors and failures before a decision starts may have no request context.

[Context types](../../src/accounting/context.rs),
[execution failures](../../src/execution/results.rs), and
[concurrent attribution tests](../../tests/decisions.rs) define and exercise
this contract across retries, multiple rules, shared failures, and disk reuse.

## Semantic worker calls

Mixed runs shall attach one execution account before enabling model services.
Built-in and custom requests shall reserve from the same account, including each
retry. Concurrent workers shall not receive separate allowances. Missing price
assumptions shall fail provider setup. The existing optional `budget_usd` ceiling
and best-effort estimate semantics shall apply.

Request context shall include named source snapshots for mixed-run calls.
Cache reuse shall preserve caller and available origin attribution while counting
paid attempts once. Cancellation, timeout, malformed answers, and discarded
results shall not erase dispatched costs. Missing usage shall remain unknown;
estimates shall continue to consume admission capacity until known costs replace
them. A received response shall be reconciled before answer validation.

Worker rules shall share the run's account, so `--accounting-report` shall include
their calls, including those of failed checks. Under the
[worker threat model](rules.md#worker-threat-model), `--plan` runs deterministic
workers and prepares fixed and dynamic inputs for model rules. It shall skip
the worker operation that needs model answers. Later requests can depend on
those answers, so the cost of the rule remains unknown. A failure to prepare
inputs shall fail the estimate. These guarantees cover host-managed calls only.

## Proposal generation

Native proposal generation shall use the caller's shared `Account`. Execution
shall require an explicit finite `budget_usd`, pricing for the configured model,
and an `output_tokens` assumption at least as large as the generation token cap.
This remains best-effort admission under supplied prices and input-token estimates.
It is not a provider billing guarantee. Each cache miss shall reserve before its
single HTTP attempt. The initial service shall make no automatic retries.

Provider usage and reported cost shall settle the reservation when available.
Missing cost shall remain unknown; cancellation, timeouts, and transport failures
shall retain the outstanding estimate. Clones shall serialize generation and
observe the host's cancellation signal while queued or in flight. Superseding
snapshots require the host to cancel the old request. Cancellation promises no
refund. Planning shall bypass proposal reuse and record estimates without HTTP.

Proposal caching shall use a separate namespace and SQLite table. Identity shall
include endpoint, credential digest, model, prompt, complete source, editable
span, finding, style, validator configuration/revision/scope, and output settings.
Only candidates that passed deterministic validation shall be written. Cache hits
shall be revalidated and attributed as reuse without a new charge. Failures and
rejected candidates shall not become successful empty suggestions.

Caches shall require an explicit namespace and TTL of 1 through 31,536,000 whole
seconds, respect both stored expiry and the current TTL, and retain at most
10,000 rows. Replacements contain source-derived text and require the same access
controls as source files. Credentials and raw prompts shall not be stored.
Clones share a queue; separate clients or processes may dispatch duplicate work.
Model aliases can change behind a stable ID; hosts shall change the namespace or
expire entries when fresh generation is required.

The [example configuration](../../examples/model-fix-proposals.json) selects
`google/gemini-3.1-flash-lite` and a 1,024-token output cap. The
[budget file](../../examples/model-fix-budget.json5) sets a $0.10 shared run limit;
the documented CLI invocation limits generation to two candidates. Changing the model requires matching budget assumptions.
Its one-byte-per-token input estimate is deliberately conservative but remains
an estimate. There is no live pricing lookup.

Evidence: [service](../../src/proposals.rs),
[proposal cache](../../src/proposals/cache.rs), and
[tests](../../tests/proposals.rs).

## Approved document review costs

The [generation service](../../src/generation.rs) shall share the run account
with Jev evaluation. Execution shall require explicit model pricing, a finite budget,
and an output reservation at least as large as the configured output-token cap.
Each conflict localization request shall reserve cost before HTTP and settle reported usage
even when the response is malformed. Unsettled calls shall retain their estimate.
Cancellation and deadlines shall cover queueing and HTTP. The proposal generator
shall use the same bounded HTTP completion transport.

Conflict localization and confirmation shall share the judgment
account. An exhausted budget shall preserve the reference-coherence warning and
report localization or confirmation as incomplete.

A validated localization hit shall record reuse under the localization stage
with the original reported cost or, if unavailable, the original estimate.
It shall incur no reservation or charge. Coherence and confirmation each
account for their own requests and hits. A failed localization retains its
ledger entry and leaves the next check free to retry.
Planning shall record suitability and salience requests without HTTP. Both
retrieval and whole-corpus modes shall stop there, because downstream work
depends on which candidates pass selection. Neither path shall present its
estimate as the cost of the complete review. Local retrieval incurs no provider charges.

The [approved-source rule](rules.md#direct-document-review) shall share the
check command's budget with other rules. Selection, coherence, judgment,
localization and confirmation shall retain their stage labels in the ledger.
The example budget sets a USD 0.10 admission limit. The provider can report
a different cost from an estimate.

The focused native review shall share the example budget across the README
and the CLI reference. The standalone README experiment shall cap each
invocation at $1.50. Its committed policy shall disable paid execution.
The file-based runner shall require explicit
`enabled: true` before executing, checking it before credential loading,
accounting setup, source capture, or provider calls. Missing `enabled` shall mean
disabled. Planning shall remain available. Successful execution shall print the
shared accounting report alongside all review outcomes.
