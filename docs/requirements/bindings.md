---
visibility: public
---

# Python and JavaScript SDKs

The ownership matrix assigns responsibilities
across the Rust core, native bindings, standalone worker SDKs, and rule code.

## Documents and rules

Both SDKs shall expose an immutable document snapshot with original source,
node kinds, parent IDs, UTF-8 byte spans, and decoded text. They shall validate
source slices and provide line context using one-based lines and byte columns.
They shall retain original line endings. The current projection does not expose
heading levels, resolved link metadata, or reference definitions.

Rust shall own source-range validation, slicing, line lookup, and context
extraction for the native Python and Node SDKs. Each native snapshot retains an
owned original UTF-8 string and a lazy line index for its lifetime. Parsing
happens once; location queries reuse that source and index. Host wrappers retain
the snapshot and construct their existing location objects without source-byte
buffers or line indexes.

Locations shall include exact source spelling, one-based line and byte column,
the starting line without its trailing line ending, and the prefix from that
line's start to the span's start. LF, CRLF, and lone CR each end a line. Empty
input, EOF, empty spans, and multiline spans are valid. A boundary between CR
and LF belongs to the preceding line; its prefix includes CR. Tabs count as one
byte, and Unicode spelling remains unchanged, including combining characters.

Reversed ranges, out-of-range offsets, and offsets inside UTF-8 characters shall
fail. PyO3 converts source offsets to `usize` with checked extraction and maps
conversion and range errors to `ValueError`. Node bindings accept numeric offsets
without N-API's integer truncation, then reject nonfinite, fractional, negative,
and above-`u32` values. Returned coordinates also use checked `u32` conversion.
The TypeScript wrapper converts binding failures to `RangeError`.

Python copies the UTF-8 source into Rust once; Node moves the string that N-API
converted into the snapshot. The host's original string remains available.
Each lookup crosses the binding once and copies the requested strings into host
values. Rust borrows those strings internally. Location lookup builds the line
index on first use, then uses binary search; it still copies spelling, context,
and prefix on each binding call. No performance improvement is claimed.

[Shared location fixtures](../../tests/fixtures/source-locations.json) run in
Rust, Python, and TypeScript. Standalone worker `LocatedText` helpers remain
native-independent. Browser editor navigation continues to use its separate
UTF-16 coordinate contract; this operation adds no browser API.

Each document shall return the same prose view across calls. Custom rules shall
use `check(document)` to yield findings in Python or return findings in
JavaScript. The runners are synchronous. They shall expose `NoEmDash` and
`EmDashFrequency` with the [local rule semantics](rules.md), plus shared
[prose matching and frequency measurements](prose.md).

The native bindings shall compose the first-party suites and evaluate their em-dash rules
against the retained prose snapshot. SDK classes and occurrence-location helpers
shall only adapt those findings to host objects. Numeric-range exemptions,
messages, and frequency decisions shall come from the Rust rule crate. Frequency
messages shall retain Rust's full-precision number formatting. Inline suppression
comments shall remain ignored by these SDK helpers.

[Shared em-dash fixtures](../../tests/fixtures/em-dash-rules.json) shall check
Rust, Python, and TypeScript messages, original spans, and frequency measurements,
including non-BMP decimal digits beside a dash.

Diagnostics shall retain original UTF-8 byte locations in both languages even
though custom prose match indexes use Python characters or JavaScript UTF-16
units. The SDKs shall reject occurrences belonging to another prose view.

### Relation to established linters

The in-process Rust core shared through PyO3 and napi-rs mirrors how Ruff and
Oxc keep analysis in Rust, but exposes that core to Python and JavaScript rule
authors rather than keeping rules in Rust ([ADR 0001](../decisions/0001-shared-rust-core.md)).
SDK custom rules are synchronous, like ESLint's; the asynchronous model-backed
path ([ADR 0003](../decisions/0003-async-decisions.md)) is a Rust-runner
capability the SDKs do not expose today.

## Shared run results and baselines

Python `run(document, rules, path=..., baseline=..., generate_baseline=...)` and
TypeScript `run(document, rules, {path, baseline, generateBaseline})` shall accept
an explicit map of qualified rule IDs to callbacks. They shall invoke each
callback once and pass captured results to Rust for source validation, baseline
matching, and gate computation. Baselines shall be JSON strings; callers own
storage. Existing `lint` helpers remain low-level callback conveniences.

The return value shall contain `report`, `baseline`, and `baseline_error`.
Reports shall retain evidence, failures, selected/completed coverage, and
acceptance flags. Each SDK run finding shall include `producer: {"runner": "sdk"}`.
Browser JSON findings, including extracted text and structured records, shall
include `producer: {"runner": "browser"}`. Producer metadata shall not affect
rule identity or baseline matching. Callback failures shall preserve already-yielded
findings and make the run partial with an error gate. Invalid source spans shall remain
execution failures. Incomplete generation shall return no baseline and an
explicit baseline error alongside the report. Deterministic confidence shall be
absent; severity shall default to error. Callback findings may specify severity,
confidence, and detector identity. Nonfinite values shall fail the affected
finding while retaining valid siblings. Frequency findings shall retain count,
word count, rate, normalization scale, threshold, and exceedance alongside their
original supporting fragments. Python and TypeScript shall not implement
independent baseline matching algorithms.

Evidence: [shared capture and policy](../../src/execution/sdk.rs),
[Python wrapper](../../python/omnicaliber/run.py),
[TypeScript wrapper](../../javascript/src/run.ts), and
[parity tests](../../tests/unified_runs.rs).

## CLI scope

The Python and JavaScript demonstration CLIs shall accept one file and default
to `NoEmDash`. `--max-em-dashes-per-1000-words LIMIT` shall select frequency
checking instead. They shall print source context, original byte spans, and
all supporting locations for frequency findings.

Both shall exit 0 for clean input, 1 for findings, and 2 for invalid input or
options. Invalid UTF-8 shall be an input error. These CLIs do not expose Rust's
JSON configuration, inline suppression handling, baselines, or remote decisions.

## Evidence

[Python SDK](../../python/omnicaliber), [JavaScript SDK](../../javascript/src),
[Python tests](../../python/tests), and [JavaScript tests](../../javascript/tests).

The Rust-only `parse_with_front_matter` API is not exposed by either SDK.
SDK parsing continues to use plain CommonMark.

## Evidence API migration

The additive Rust `GroundedFinding` API retains original and analysis identities.
Existing Python and JavaScript finding schemas remain unchanged; their supported
text spans still address the original source. This change does not add audio,
OCR, or PDF bindings. See [evidence provenance](evidence.md).

## Browser playground

The dedicated `omnicaliber-browser` Wasm binding shall compose the first-party suites
and run the shared Rust parser and rules. The static page shall run this binding
in a module Worker. The catalog determines browser availability from the required
analysis and provider capability. The Markdown entry point accepts prose rules
with local execution or a decision model. URL fetching remains unavailable.
Browser fact-checking shall support the ungrounded decision verifier through
OpenRouter or Chrome Decisions API. Selecting the Parallel
verifier shall return an explicit unsupported error.
Unsupported rules, path overrides, and conceptual-type classification shall
produce an explicit error. Native configuration validation and severity settings
shall apply to the supported subset.

The page shall preload an example and offer one example dropdown labeled by
format and purpose, one file uploader with drag-and-drop, and a shared file queue.
It shall accept at most 10 files. UTF-8 text and structured records shall be limited
to 256 KiB per file; binary inputs shall be limited to 10 MiB. Text files shall use
the CLI's Markdown interpretation. Unsupported formats, invalid UTF-8, oversized
inputs, and per-file failures shall remain visible. Results from an older input
or configuration snapshot shall not replace current results.

Selecting an example shall replace input, enabled rules, and rule configuration
with that example's presets. Uploads shall preserve rule settings. OpenRouter
credentials, model, and budget shall persist across example selection within the
session. One explicit Run checks action shall process the loaded files. Editing
input or settings shall invalidate results without starting checks or provider
requests. Unchecked inputs shall display Not run. Cancellation shall stop remaining
work, retain completed file results, and mark unfinished files explicitly.

Input and findings shall retain a consistent layout. Structure and claims,
baselines, exports, and native walkthroughs shall remain secondary disclosures.
Native references shall identify execution requirements and distinguish their
capabilities from browser evaluations. Repository links shall disclose that access
is required. The
competitor workflow review
records the observations and alternatives behind this design.

### On-device decision models

The page shall check `DecisionModel.availability()` without creating a model
session or starting a download. It shall show whether Chrome Decisions API is
available, needs a download, is downloading, or is unavailable. A failed probe
shall remain distinct from confirmed unavailability. When the API is unavailable, the page shall provide an enablement link and put
trial-flag instructions in AI settings. A downloadable model shall instead show
one Download AI model action, without flag instructions or a redundant status
check. Preparation shall show progress and a Cancel setup action. The Checks
header shall show both local AI availability and OpenRouter configuration, identify
the selected provider, and count active checks. Provider states shall open AI
settings, which contains download and enablement actions. A configured key does
not imply verified OpenRouter connectivity. Applicability details belong in the rule list.

The header shall provide an AI provider selector: Automatic (the default), Local
AI, and OpenRouter. In Automatic mode, an OpenRouter session key shall take
priority. Without a key, enabled AI checks shall use Chrome Decisions API when
its model is available. An explicit provider choice shall use only that provider,
even when the other provider is ready. If the chosen provider is unavailable, AI
checks shall remain blocked or report incomplete evaluation; local checks remain usable. Provider detection
shall not run inference. AI checks shall be checked by default, including when
the provider is unavailable. Unavailable checks shall be disabled and marked with
the setup action needed; they become runnable when the chosen provider is ready.
User-disabled checks shall stay off across provider changes. Runs shall omit
unavailable AI checks and list them explicitly in results, coverage, overlays,
and finding exports. Baselines shall cover executed checks only and disclose omissions. A failed OpenRouter request shall not
silently switch providers. Chrome failures shall retain local findings and
incomplete claim evaluations. Cancellation shall abort inference and release
model sessions.

The browser adapter shall use the shared Rust evaluation pipeline with a host
transport. Chrome sessions shall run in the page context. Boolean answers shall
use the probability of `true`, not the confidence of the winning label. Score
questions shall use the shared minimum/maximum rubric with explicit numeric
endpoints, and return its expected value between 0 and 1. Choice answers shall retain each
option's probability. Missing or invalid distributions shall fail evaluation.
Requests exceeding Chrome's 16-question schema limit shall be split without
omitting questions. Reports shall identify `chrome/decisions-api` as the model
and record zero API charges; they shall not attribute these answers to Jev.

The adapter follows the [Chrome Decisions API contract](https://chromium.googlesource.com/chromium/src/+/HEAD/third_party/blink/renderer/modules/ai/decision_model.idl).
The [developer trial](https://chromestatus.com/feature/5155080092385280) can change
before release. Its judgments use model knowledge, without web evidence.

### Rule and finding controls

One Checks panel shall load rule descriptions, availability, and option schemas
from `listRules()`. It shall distinguish active, disabled, OpenRouter-dependent,
and inapplicable checks, with reasons for unavailable execution. Mixed selections
shall show applicability per file. Experimental browser model checks shall appear
in this panel with their execution and interpretation limits. Catalog loading
failures shall remain visible.

Each check shall have a compact settings icon with an accessible name. A single
AI settings button shall serve all checks; blocked checks shall explain whether they need an OpenRouter key or a ready local
model.

A Show non-applicable filter shall default to off. When shown, inapplicable checks
shall use muted styling in the same continuous list, without a separate heading,
section, or disclosure. Each shall explain why it does not apply. A search field
shall filter by rule name, purpose, file types, and analysis scope. Filters shall
only change visibility, preserve rule settings, and display the number of matching
checks and an empty state. Every rule shall show an Applies to line naming its
file types and analysis scope, independently of the current input. Browser
execution limits shall remain separate from that scope.

Check configuration and shared OpenRouter settings shall open in right-side
drawers. Each drawer shall have a labeled close button, support Escape, contain
keyboard focus while open, and restore focus to its opener when closed. Drawers
shall fit narrow screens and preserve edits when dismissed. Rule toggles and
applicability shall remain in the Checks panel. Configuration errors shall remain
visible on the relevant check without opening a drawer automatically.

The review workspace shall identify the selected file once above the source and
results panels. A file switcher shall appear only for multiple inputs, with
finding counts or incomplete status per file. Binary inputs shall separate the
original file and extracted text into keyboard-accessible tabs. Documents shall
open the extracted-text view after checking; selecting a finding shall reveal its
source evidence. Images shall preserve bounding-box evidence in the original view.
Structured records shall separate the editable source from highlighted evidence.
Extraction prompts shall reflect whether a run has completed.

Editable text uses Edit source and Highlighted source tabs, showing one view at a
time. Selecting a finding opens Highlighted source; Edit source returns to the
editor. A Results / Semantic overlay toggle selects the right-hand inspector.
Both inspectors reference the source on the left; selecting a finding or semantic
item opens Highlighted source. The semantic inspector shows structure and claims
beside the document. Each item with properties provides a Properties action that
opens a right-side drawer; selecting the item itself only highlights its source.
The overlay uses compact filters and one collapsed Extraction details section.
PDF originals use a local page preview with page navigation.

The semantic overlay also shows claim candidates from image OCR, audio
transcripts, and PDF or DOCX text. Selecting a claim highlights its extracted
text and mapped image boxes, audio intervals, or PDF pages when available.
DOCX locations remain derived text only. OpenRouter claim analysis uses the same
literal text as local checks; Markdown syntax does not exclude claims.
Candidates remain unverified until an enabled check evaluates them. Extraction
omissions and failures remain visible in the overlay.

The brand-ad image example checks configured preferred terms and exposes its
claims for inspection. Visitors can enable Fact Check with a session key.
These checks review extracted wording, not visual branding or tone of voice.

Results shall show readable check names, severity, source locations, and selected
state. Errors and incomplete status shall remain visible beside valid findings.
Coverage, extraction limits, model identity, and input fingerprints shall appear
together in a collapsed Run details disclosure. The workspace shall identify
extracted-text checking separately from original-file review; collapsed details
must not imply that the original file's layout or other omitted content was checked.

Configurable rules shall expose JSON editors and schema descriptions. Editors
shall prefill valid example settings, using registry defaults where sufficient.
The initial selection shall enable supported local checks, excluding overlapping
alternatives. Em Dash Frequency shall use an example limit of one per 1,000 words;
No Em Dash shall stay off. The scoped-suppression example shall select No Em Dash
instead to demonstrate per-occurrence suppression. Record examples shall include
stable IDs for uniqueness checks without rounding numeric source values. Example
settings shall be labeled and editable. Decision-model checks shall be checked by default and run only when the selected
provider is ready. Browser extraction and relationship models shall still require
explicit selection of their dedicated examples. `validateRuleOptions` shall validate options through
the engine registry without evaluating content or calling a provider. Invalid
options for enabled, applicable rules that can run shall block execution and show a correction
message. Unavailable AI rules shall not block local checks; provider availability
changes shall revalidate their settings. Missing required configuration shall not silently become a default.

Visitors shall configure per-rule severity. Confidence controls shall appear only
for rules declaring `supports_confidence_threshold`. Configuration exports shall
retain the active file's applicable native rule options and policies. Experimental
browser models shall not be exported as native rules.

Visitors shall accept current findings only after complete evaluation, download
the baseline, paste baseline JSON, and clear acceptance. Baselines shall apply
separately to each open file using its filename as the artifact path. The page
shall preserve accepted and low-confidence findings with visible labels.
Malformed JSON shall leave the previous baseline in effect. Engine validation
failures shall remain visible in the findings panel. Baseline import shall accept
at most 256 KiB of UTF-8 JSON. Incomplete or planned work shall not produce a
baseline for acceptance or download.

### Additional local demonstrations

Browser record checks shall resolve format names and extension aliases through
[the core format registry](../../src/formats.rs), including `jsonld`, `ndjson`,
and `yml`, with ASCII-insensitive case matching. They shall continue to reject
formats other than JSON, JSONL, CSV, and YAML. Native CLI input detection and
worker fact planning shall use the same identities; each entry point shall
retain its own execution limits.

`lint_records` shall accept original UTF-8 source, an explicit JSON, JSONL, YAML,
or CSV format, and a JSON policy string. Source and policy shall each be limited
to 256 KiB. It shall use the shared structured runner and permit cataloged local
rules supported by that runner. Remote rules, path overrides, and facets shall
fail explicitly. Numeric spelling shall reach
Rust without JavaScript JSON parsing. Malformed sibling records shall remain
errors alongside findings over usable records. Native evidence shall retain
primary and related field identities and coarse-location flags.

`lint_extracted` shall accept literal text, an explicit JSON policy string, and
run options. It shall run the selected local prose rules with their configured
options and finding policy. Selected provider-dependent rules shall report
missing-provider failures alongside completed local findings. It shall not
interpret Markdown or suppression comments.
`BrowserRun.execute` and `lint_remote_json` shall accept `extracted_text: true`
in run options to evaluate literal extracted prose with the shared remote pipeline.
Both local and remote extracted runs shall return claim overlays without Markdown
structure. Remote failures and unevaluated properties shall remain visible.

Its offsets shall address only the extracted representation. The browser host
shall retain the original input digest and attach extraction-time locations
separately, never claim these offsets address binary files. The shared report's
snapshot shall identify the supplied transcript bytes. It establishes coverage
only for that transcript, not for the parent binary artifact.

Browser lint responses shall include the captured `RunReport` under `report`.
Display findings, UTF-16 offsets, and coverage shall be projections of that
report. The display error list shall show repeated messages once; the report
shall retain their per-check attribution. Rendering shall not reevaluate checks
or discard execution failures. One serializer shall serve Markdown, records, and
extracted text. Every path shall apply shared severity and confidence policy.

Browser entry points accept run options with an optional logical `path`, serialized
`baseline`, and `generate_baseline` flag. Their baseline application and generation
shall use the same finalization as native SDK callbacks. Native CLI baselines match
when the host supplies the same path, input, and rule configuration. Accepted
findings remain in the report and display projection with `accepted: true`.
Low-confidence findings retain `low_confidence: true` and never block the gate.
Baseline generation failures retain the report beside `baseline_error`.

A local run with selected remote rules shall retain local findings and report
missing-provider failures for those rules. It shall be partial rather than clean.
The synchronous core text entry points own this behavior.

The page shall accept binary files up to 10 MiB. Tesseract.js shall recognize
English image text, limited to 16 million pixels, and retain OCR word boxes and
scores. Missing boxes shall remain explicit omissions. Whisper Tiny English shall
transcribe recordings of at most 30 seconds and retain supplied time intervals.
Invalid or missing intervals shall leave text usable but disclose missing audio
locations. PDF.js shall extract native text from at most ten pages, retaining page
and text-run locations. Missing text, page failures, and omitted pages shall remain
visible. Mammoth shall extract DOCX text while explicitly disclaiming original
node mappings, layout, images, and revision coverage. Extracted prose longer than
256 KiB shall report incomplete checking.

MobileCLIP-S0 shall compare five chart/content labels against the whole image.
MobileBERT-MNLI shall compare complete reference and statement passages, limited
to 2,000 combined characters and 512 tokens without truncation. Their scores shall
be labeled experimental and uncalibrated, separately from production findings.
Neither an uncertain classification nor an empty extraction shall certify a clean
artifact. These models shall not substitute for the production Jev provider.

Quantized model weights shall load only after an explicit run, from pinned public
revisions. Inference shall execute in a local WASM worker without uploading inputs.
Model caching shall not store user content. Cancellation or an input change
shall terminate model work and prevent late results from replacing current state.
OCR runtime and language files shall be served from the site's own static assets.

### Text findings and remote decisions

Findings shall show messages, rule identities, severity, and source navigation.
Rust byte ranges shall remain in exports. Editor selections shall use UTF-16
ranges derived from the original source, including emoji and combining marks.
Native evidence objects shall accompany findings. The page shall show rule
documentation and distinguish completed, not-run, planned, and incomplete checks.
An empty result from a failed or skipped check shall not certify a clean run.

Deterministic execution shall require no provider and send no document content
over the network. It shall continue with network disabled after assets load.
Offline reopening is not promised. The page shall expose the effective
configuration, a matching CLI invocation, and JSON downloads of configuration
and per-file results. Credentials shall never appear in those artifacts.

Remote checks shall require a session key, rule selection, and the shared Run
checks action. They shall run only for applicable text files. The page shall explain the text/context sent to OpenRouter and the account
charges. The masked credential shall remain in page-session memory, with a
clear-key action. It shall not enter local/session storage, URLs, logs, errors,
or exported configuration. A new page session shall not restore it.

The page shall expose the model, glossary, per-file budget, and editable cost
assumptions. Planning shall make no remote request. Rust shall apply shared
candidate selection, budget admission, retries, cancellation, and answer
validation. Provider-reported usage shall remain distinct from estimates.
Authentication, rate-limit, network, malformed-answer, and budget failures shall
retain completed local findings and identify incomplete remote coverage.
Cancellation shall abort browser fetches and signal the Rust runner. The
TypeScript `BrowserRun.execute` wrapper shall accept an optional final
`{ signal: AbortSignal }` argument. A signal aborted before execution shall
prevent remote dispatch. Cancellation during execution shall resolve with
completed local findings, incomplete remote coverage, and retained accounting,
rather than rejecting and losing the report. Cancellation is permanent for a
`BrowserRun`; callers shall create a new run after cancellation. The wrapper
shall remove its abort listener when execution settles. Rust shall notify
cancellation waiters without timer polling. Dropping a Rust request shall still
abort its host request, including pending response-body reads.

The structure-and-claims disclosure shall inspect ephemeral captures from the
shared Rust extractor independently of findings. An explicit run shall extract
sentence candidates even when omnicaliber/fact-check is disabled, with
model-derived features marked not requested. Source edits and settings changes
shall clear stale captures until the next run. Selecting OpenRouter checks shall
not start planning or execution. When enabled and supplied with a key, those
checks shall evaluate suitability, salience, and eligible verdicts under existing
budgets. The page shall identify verdicts as ungrounded model judgments.

The viewer shall also expose existing Markdown parser structure: headings, links,
images, paragraphs, lists, quotes, code, emphasis, and HTML nodes. It shall show
parser provenance and properties such as heading level and link destination,
with source navigation and parser-parent navigation. It shall distinguish these
parsed facts from claim candidates and model-derived properties. Viewing links
and images shall not fetch their targets. This presentation shall not add a
persistent overlay schema or a project relationship graph.

The inspector shall list type, text, feature status, verification outcome, and
generic properties with provenance. It shall expose extraction scope and status,
suppression counts, and failures. Filters and selection shall read captured data
without invoking extraction or providers. Selecting a concept shall highlight all
navigable supporting fragments. Selecting source text shall find overlapping
concepts. Unicode navigation shall use Rust-derived UTF-16 offsets, while the
payload retains UTF-8 ranges and original evidence. Missing mappings shall remain
explicit and shall not produce invented highlights.

The page shall scope selection to the file and result request. Editing source,
changing settings, or replacing inputs shall invalidate displayed analysis and
selection. Late results shall not replace the current capture. Switching files
shall clear selection even when their bytes are identical. The transient overlay
payload shall be excluded from findings downloads. This version shall provide no
saved-overlay format or reload operation.

Disposing the page's worker client shall settle every pending request with a
disposal error. Later requests shall return the same error without posting work.

Starting or stopping a worker shall not interrupt engine loads in the page or
other workers, including capability switches before the first load completes.
Callers within each context shall share pending initialization and reuse a
successful initialization. A failed load shall allow retry.

Evidence: [composition root](../../bindings/browser/src/lib.rs),
[browser transport](../../bindings/browser/src/wasm.rs),
[page](../../playground/src/app.tsx), [Worker](../../playground/src/worker.ts),
[parity fixtures](../../bindings/browser/tests/fixtures.json), and
[browser tests](../../playground/tests/demo.spec.js).

## Obsidian plugin

The Obsidian plugin shall compile its bundled Wasm asynchronously during startup
before registering check commands. Note checks shall run locally without fetching
the module. Initialization shall support unoptimized modules larger than the
browser limit for synchronous Wasm compilation.

The [Obsidian plugin](../../obsidian/README.md) shall expose a Check current note
command for Markdown editors. It shall check the current unsaved text with the
browser/Wasm binding and enable `omnicaliber/no-em-dash`, `omnicaliber/repeated-sentence`, and
`omnicaliber/prose-placeholder`. The engine shall be bundled for local execution without
network access or native addons. The browser binding's 256 KiB input limit and
CommonMark parsing shall apply.

Findings shall appear as severity-marked underlines in the editor. Hovering,
clicking, or navigating to a finding shall show its message, rule ID, severity,
and source line in a tooltip. Escape shall dismiss a keyboard/click tooltip.
Next finding and Previous finding commands shall select UTF-16 source ranges and
wrap at the ends of the note.

Show findings shall open a reusable sidebar with messages, source context, rule
IDs, severity, and source navigation. The sidebar shall remain open during
navigation. A ribbon action and desktop status item shall also open it. Merely
running a check shall not open the sidebar or interrupt editing with a modal.

Findings shall belong to an editor and file snapshot. Editing the note or loading
a different file in that editor shall clear obsolete findings and tooltips.
Cleared, failed, incomplete, and not-yet-checked states shall be distinguishable
from a completed clean result. The sidebar shall follow the current Markdown
editor and retain that editor when the sidebar receives focus. Clear findings
shall remove diagnostics without changing text. Unloading shall remove the
editor extension and sidebar. The plugin shall not modify note content.

This version shall check on demand only. It shall not apply fixes or expose
persistent ignores, rule settings, or automatic checking. Obsidian-specific
syntax shall retain the browser binding's CommonMark interpretation.

Evidence: [plugin](../../obsidian/src/main.ts) and
[bundled plugin tests](../../obsidian/tests/plugin.test.mjs).

## Python structural worker authoring

The pure-Python `omnicaliber_worker` package shall expose `Rule`, `Scalars`,
`Facts`, `Field`, `Finding`, `ResultCollector`, and `Worker` without importing the native Markdown
extension. A rule shall pair a deterministic function from validated options to
named scalar requests with a checking function over resolved facts and options.
Both functions shall use ordinary Python control flow and libraries. This API
shall use the existing [bounded planning contract](rules.md#bounded-worker-planning).
It shall not introduce a new worker operation or a policy expression language.

`Worker` shall dispatch planning without running a predicate, then rederive and
validate the requested inputs before checking. It shall reject incomplete facts,
changed aliases or selectors, unsupported capabilities, duplicate fields,
malformed identities, inconsistent snapshots, and invalid evidence spans.
Evaluation shall echo all supplied identities and the resolved plan identity.
The host shall remain authoritative for extraction and evidence validation.

`Field` shall retain distinct missing and null states. Typed accessors shall
reject incompatible states; decimal access shall preserve the exact value.
`Field.date()` shall return a `datetime.date` from an ASCII `YYYY-MM-DD` string
with a valid Gregorian calendar date in years 0001 through 9999, matching Rust
`Cell::date()`. Both representations cover that entire range. Compact dates,
week dates, whitespace, datetimes, and non-string states (including missing and
null) shall raise `ValueError` naming the input and field alias. Conversion shall
leave the field available for evidence; comparisons and interval policy remain
in rule code.
A missing field shall have no diagnostic anchor. Findings shall reference fields
from the current `Facts` instance; fields retained from an earlier invocation
shall be rejected even when their serialized identities match. Evidence shall be
validated when collecting or encoding findings. An invalid finding shall produce
an evaluation error without discarding valid siblings. The SDK shall send these
errors through the structural result's `errors` array; the host shall preserve
them as failures alongside valid findings.

`Facts.results` shall own an invocation's result collector. Its `add(finding)`
method shall validate evidence immediately and retain valid findings even if
later evaluation raises. Checks may collect findings and return `None`, or return
an iterable whose findings pass through the same validation. Findings yielded
before a generator fails shall also survive. Invalid evidence shall record an
error and leave other findings reportable.

`results.independent(label, catch=(ValueError,))` shall provide an explicit boundary for
author-declared independent work. Only the specified exception types shall be
handled there. A handled failure shall skip the remaining block, retain prior
findings, and add an error prefixed by the target label. Nested labels shall retain
their enclosing context, including when an outer boundary handles a propagated
error. Other exceptions shall propagate. The SDK shall not infer
independence, resume failed generators, or suppress arbitrary exceptions at these
boundaries. At the outer worker boundary, ordinary exceptions shall stop the
check and become evaluation errors alongside collected and yielded findings.
Unvisited work shall remain unvisited. Process-control exceptions such as
`KeyboardInterrupt` and `SystemExit` shall propagate.

Shared prerequisites shall be validated before dependent target blocks. A failed
prerequisite shall stop dependent judgments; unvisited work after an evaluation
failure shall not count as completed. Errors shall keep the rule incomplete and
the host gate in error, including when valid findings remain. Scalar labels shall
appear in error messages, without inventing registered targets or target coverage
for the structured-fields capability. The collector shall not track target
completion or detect work that the author silently omits.

Equivalent requests from independent rules shall use the host's existing cache
within one source evaluation. Different predicate options alone shall not prevent
reuse. The SDK shall not cache arbitrary predicate code or promise cross-run
invalidation. Input declaration functions shall not depend on source reads,
network calls, time, or mutable state. Both callbacks run in separate processes.
A failed predicate shall fail its rule; independently evaluated rules shall retain
their findings under the host's existing failure semantics.

The Python `Worker.serve` boundary shall catch ordinary `Exception` failures
from request decoding, input setup, and dispatch and return a protocol error
with the worker identity and version. Its error string shall use
`ExceptionType: message`, including the exception type for ambiguous messages
such as `KeyError: 'x'`. `KeyboardInterrupt` and `SystemExit` shall propagate.
Failures already contained by evaluation shall retain their existing findings
and error arrays. TypeScript transport errors retain the JavaScript error message.

Evidence: [worker SDK](../../python/omnicaliber_worker/__init__.py),
[SDK tests](../../python/tests/test_worker_sdk.py),
[host integration tests](../../tests/worker_facts.rs), and
comparison research.

## Semantic worker authoring

The Python worker SDK shall expose `Facts.decide(state, questions)` during
semantic checks. It shall send a correlated host callback and return named
probabilities or raise on failure. Rules may yield findings before an exception;
the worker shall retain those findings and append the exception as an error.
Input declarations shall remain independent of the model service.

TypeScript shall expose `WorkerDecisions` with an injected JSON-lines exchange.
It shall validate reply identity, answer names, and probability bounds, and reject
host failures. This helper serves external workers; native in-process SDK `run`
callbacks remain deterministic. The generated
[protocol types](../../schemas/worker-protocol/main.tsp) describe callback messages
for both languages.

## Revision-aware baseline inputs

Both `run` entry points shall accept `semantics` and optional `revision` inputs.
`semantics` defaults to `source-check-v1`; callback authors must change it when
rule behavior or settings change. An explicit revision shall provide logical
identity, extraction compatibility, dependency coverage, every required operand,
and occurrences in diagnostic order. Shared reports use version 2 and preserve
comparison states and mapped display context. See the
[baseline contract](finding-management.md#shared-run-policy).

## Shared Python worker invocation services

`Decisions` shall implement the same sequential `decide@1` exchange for scalar
`Facts` and non-scalar `Invocation` checks. It shall reject mismatched callback
identities, host errors, missing or extra answers, booleans, nonnumeric answers,
and probabilities outside the finite interval [0, 1]. Prompts and judgment
thresholds remain in rule code. The host retains budgeting and cancellation.

`InputRule` shall register checks over fixed manifest inputs with `Worker`.
`Invocation` shall issue evidence handles for mapped prose segments, relationship
node and edge evidence, and comments and their supplied syntax contexts. Findings
and explicit `Outcome` values shall belong to the current invocation. Unknown
facts, unknown outcome targets, and handles from another invocation shall fail
validation. Valid findings and outcomes shall survive invalid siblings and later
predicate failures. Scalar and non-scalar checks shall share result assembly,
input identity echoes, and response transport. Both shall expose `results.add()`
and `results.independent()` through the same result collector, preserving target
labels when failures reach the worker boundary.

The SDK shall preserve extraction errors and report incomplete mapped prose or
comment projections alongside any valid findings. It shall not infer graph
absence from projection completeness: the coverage example shall use each node's
`absence_complete` flag. Comment rules shall require local syntax context; the
consistency policy shall also require sufficient evidence for its factual claim.
The prose comparison shall retain ambiguous or unsupported judgments as
inconclusive and reject empty operands. Audio comparisons shall retain their
completeness and confidence requirements. These policies remain ordinary Python.

Evidence: [invocation services](../../python/omnicaliber_worker/__init__.py),
[SDK tests](../../python/tests/test_worker_sdk.py),
[graph coverage tests](../../python/tests/test_coverage_worker.py),
[prose tests](../../python/tests/test_compare_prose.py), and
[comment tests](../../plugins/tree-sitter/test_extractor.py).

## Evidence-bearing worker views

Both standalone SDKs shall construct projection views from the invocation's
captured inputs without extraction, provider calls, or I/O. Mutating supplied
inputs or the public protocol copy shall not change view values or captured
identities. Evidence from a view shall belong to that invocation, even when
another invocation has identical serialized IDs.

`Invocation.prose(name)` shall expose typed segments with `id`, `text`, optional
`confidence`, and `evidence`, plus projection `format`, `complete`, and extraction
`outcomes`. Missing confidence shall remain `None` in Python and `undefined` in
TypeScript. Supplied confidence shall be a finite probability in [0, 1];
malformed text or confidence shall fail view construction. Empty segments shall
remain empty; iteration shall not establish
absence coverage or erase extraction failures.

The existing consumers also use three focused views:

- `records(name)` shall return rows with `id`, `pointer`, `errors`, and `fields`
  mapping aliases to `Field` objects. The proposal review uses these fields for
  joins and findings. Missing and null retain their distinct scalar states.
- `comments(name)` shall expose completeness, errors, and comments with evidence.
  A supplied context shall pair its text with its own evidence. Missing context
  evidence shall produce an absent context, independently of `context_complete`
  (`contextComplete` in TypeScript). The comment policies require both.
- `relationships(name)` shall expose completeness, extraction outcomes, nodes,
  and edges. Each node retains its `id`, attributes, and `absence_complete` flag;
  its evidence handle retains the separate evidence identity. The coverage
  example uses that flag to decide whether missing reviewers prove a violation.

These views shall use the existing finding and outcome collectors. Constructing
an outcome still requires a known target and does not collect it. Valid results
shall survive invalid siblings and later callback failures. The Rust host remains
authoritative for extraction, source mapping, and final evidence validation.

Evidence: [Python views](../../python/omnicaliber_worker/__init__.py),
[TypeScript views](../../javascript/src/worker/invocation.ts),
[Python view tests](../../python/tests/test_worker_views.py), and
[TypeScript view tests](../../javascript/tests/worker-views.test.ts).

## TypeScript worker authoring

The `javascript/src/worker.ts` entry point shall expose `Worker`, `scalarRule`,
`inputRule`, `Scalars`, `Invocation`, `Field`, `Finding`, `Outcome`,
`ResultCollector`, `WorkerDecisions`, and `LocatedText` without loading the native
Markdown addon. `scalarRule` shall accept an options decoder, a pure input
function, and a check. The decoder's return type shall determine the options
type for both callbacks. `inputRule` shall accept a decoder and a check over
fixed manifest inputs. Input declarations and decoders shall be deterministic.

Planning shall run without executing predicates. Checking shall rederive scalar
requests and reject changed input names or selectors, duplicate fields,
incomplete projections, invalid identities or spans, and inconsistent snapshots
for the same source role. Missing and null shall remain distinct. Scalar text and
boolean access shall reject incompatible states. Decimal access shall retain the
exact spelling as a string, without conversion through a JavaScript number.
Calendar-date access shall validate the same ASCII Gregorian date domain as
Python `Field.date()` and return a sortable `YYYY-MM-DD` string with no timezone.

Checks shall accept synchronous or asynchronous iterables, or collect results
and return nothing. Both SDK collectors shall accept findings and outcomes.
Constructing an outcome shall not report it until it is collected, returned,
or yielded. Foreign evidence and outcomes shall become evaluation errors while
valid siblings survive. Later callback failures shall preserve collected and
already-yielded results. Failures shall remain errors, never successful empty
checks. Returned identities shall come from the original invocation inputs.

TypeScript `results.independent(label, action, catches)` shall await the action
and handle only errors accepted by the supplied predicate. Nested labels shall
survive propagation to an enclosing boundary or the worker. Rule authors shall
await independent blocks and other asynchronous work before returning. The SDK
shall not infer target completion or independent dependencies.

`Invocation.prose`, `relationships`, and `comments` shall validate the requested
capability and expose the evidence-bearing views described above. Handles shall belong to the
current invocation. Incomplete prose or comment projections and extraction errors
shall remain visible alongside findings. Graph absence policy shall still require
sufficient evidence from the individual node.

`Worker.handle` shall support direct testing with injected decisions.
`Worker.serve` shall own the one-invocation JSON-lines transport, including model
callbacks. Decision calls shall be sequential even when callers invoke them
concurrently, and shall validate correlation, answer keys, and finite probability
bounds. The host shall retain budgeting and cancellation authority. Native
in-process `run` remains synchronous.

Evidence: [worker API](../../javascript/src/worker.ts),
[behavior tests](../../javascript/tests/worker-sdk.test.ts),
[Python collector tests](../../python/tests/test_worker_sdk.py), and
[runnable examples](../../javascript/README.md).

### Exact scalar comparisons for native rules

Rust `artifacts::structured::compare_decimal` and `compare_dates`, Python
`omnicaliber.compare_decimal` and `compare_dates`, and JavaScript/TypeScript
`compareDecimal` and `compareDates` shall use the same Rust scalar parsers and
ordering. Rust shall return `Ordering`; the native SDKs shall return -1, 0, or 1.
Both operands shall be strings so JavaScript number rounding cannot erase the
original decimal spelling before comparison.

Decimals shall follow the existing finite JSON-number grammar, 4096-byte limit,
and exponent bound of ±10000. Dates shall use strict ASCII YYYY-MM-DD Gregorian
calendar dates in years 0001 through 9999. An invalid operand shall raise an
error, never return equality. These functions shall not infer entity identity,
authority, units, context, tolerances, or conversion policy. Callers shall establish
those conditions before comparing values.

These exports require the native Python or Node binding. The standalone worker
SDKs shall remain usable without loading native bindings; their existing field
accessors and host services remain available. Browser WASM exports are unchanged.

Evidence: [shared comparators](../../src/artifacts/structured/scalar.rs),
[Python bindings](../../bindings/python/src/lib.rs),
[Node bindings](../../bindings/javascript/src/lib.rs), and the
[shared behavioral cases](../../tests/fixtures/scalar-comparisons.json), consumed
by Rust, Python, and JavaScript tests.

### Code-analysis worker inputs

Python and TypeScript worker SDKs shall expose `code-dependencies@1` and
`code-diagnostics@1` inputs through their ordinary invocation APIs. Dependency
edges and scanner diagnostics shall register evidence IDs. Extraction outcomes
shall register targets so incomplete evaluations remain reportable. The host
shall own source capture and byte-range validation; worker SDKs shall not load
inspected files themselves. See the [code-analysis contract](rules.md#code-analysis-over-captured-sources).

## Approved-corpus discovery

Python `search_corpus(sources_json, query, limit)` and JavaScript
`searchCorpus(sourcesJson, query, limit)` shall delegate to Rust
`retrieval::search_json`. The JSON source list shall contain `path`, `text`,
`markdown`, `authority`, and `scope` for each immutable source. The returned JSON
shall contain the corpus digest, original evidence ranges, exclusions, matching
document IDs, and total matches before the result limit. Invalid or empty corpora
shall raise errors. Native rule authors can use the same Rust `Corpus` directly.

Python `select_corpus(sources_json, passages)` and JavaScript
`selectCorpus(sourcesJson, passages)` shall delegate section expansion to Rust
`retrieval::select_json`. Selection shall include descendants and ancestor
introductions, preserve original coordinates, and record eligible omissions.
Unknown or duplicate passage IDs shall raise errors.

These functions perform no model calls or file reads. Full adaptive review runs
through the native Rust host and its shared model account. This delivery adds no
worker-protocol or browser generation service. The
[retrieval contract](decisions.md#approved-document-retrieval) defines eligibility
and search behavior. [Python tests](../../python/tests/test_retrieval.py) and
[JavaScript tests](../../javascript/tests/retrieval.test.ts) verify delegation and
original UTF-8 coordinates.

## Composed rule registries

Driving issue: [#414](https://example.org/contribution).
[ADR 0047](../decisions/0047-self-contained-rule-definitions.md) defines explicit
composition for native and browser hosts. The [rule contract](rules.md#self-contained-rule-definitions) owns
identity, construction, availability and failure semantics.

Python, Node and browser composition roots shall assemble their intended suites
and retain an immutable registry. Helpers shall obtain configured built-in rules
through its typed factories. Hosts may cache a registry, but loading another host
or constructing another registry shall not change an existing host's rules.
Native SDKs remain synchronous where specified; this change does not expose a
new async API or grant browser access to native processes or filesystem services.

First-party constructors, results, errors, coverage, baselines and introspection
shall use `omnicaliber/<name>`. User-supplied callback maps shall reject that
reserved scope. SDK-owned built-in handles shall carry registration provenance
through the shared runner; a caller-provided string or callback cannot create
that provenance. This is an API validation rule, not a sandbox for native code.
Third-party callbacks shall retain their own qualified identities.
Configured built-in options and each definition's evaluation semantics shall
contribute to SDK baseline identity alongside the caller's semantics token.

Python `list_rules()`, Node `listRules()`, and browser `listRules()` shall return
entries sorted by canonical ID. Each entry shall include its documentation,
`options_schema`, declared analysis and services, `supports_confidence_threshold`,
fix safety, evaluation semantics, and `availability`. Unavailable entries shall include a reason. The native Rust
browser facade exposes the same data through `rule_catalog_json()`.

Metadata and schema listing shall require neither credentials nor evaluator
execution. Browser builds shall retain descriptions of known suite rules that
are unavailable on the target and explain the missing capability. Availability
and dispatch shall use the same declared requirements. SDK wrappers shall not
maintain separate lists of individual rule names to decide support.

Cross-host fixtures shall verify qualified IDs, effective options, findings,
errors and explicit completion for shared supported rules. Target-specific
fixtures shall verify that unavailable selections fail before extraction or
remote calls. These tests shall coexist with source-coordinate and evidence
parity tests; registration changes shall not alter either contract.

## Standalone worker conformance

The Python and TypeScript workers shall remain independent implementations with
no native binding dependency. Both test runners shall consume the same
[conformance corpus](../../tests/fixtures/worker-sdk-conformance.json) in
`just test`. Each case selects a base host request, applies shallow request
replacements, declares rule inputs and actions, and supplies an expected result
or error. A `records` count expands the record projection into distinct rows and
null fields so boundary cases need no large copied payloads. The runners shall
compare complete results, including identity echoes, findings, outcomes, errors,
and plan identity. Error expectations shall match exact messages. Python
transport errors shall additionally retain their exception type prefix.

The corpus fixes these contracts:

| Behavior                    | Intended behavior                                                                                                                                                                            |
| --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Setup exception in `serve`  | Ordinary exceptions become protocol errors. Python process-control exceptions still propagate.                                                                                               |
| Unknown rule export         | Fail with `unknown rule export`.                                                                                                                                                             |
| Plan with no inputs         | Reject it before predicate evaluation.                                                                                                                                                       |
| Missing plan source         | Report the required scalar capability as unavailable.                                                                                                                                        |
| Options                     | Deliberate API difference: Python passes the host-validated dictionary to callbacks; TypeScript requires a decoder to infer callback types. The decoder may return the dictionary unchanged. |
| Decimal access              | Accept finite ASCII JSON-number spelling only; reject whitespace, leading plus, underscores and leading zeroes. Python returns `Decimal`; TypeScript retains the exact string.               |
| Snapshot comparison         | Compare digest and byte length for inputs sharing a source role. Host schema validation rejects unknown wire fields.                                                                         |
| Missing extraction outcomes | Reject missing or non-array outcomes for prose, relationships, code dependencies and code diagnostics. An empty array remains valid.                                                         |
| No decisions channel        | Deliberate API difference: Python defaults to the sequential stdio exchange; TypeScript requires an injected channel for direct invocation. Both `serve` methods supply a channel.           |
| Record limit                | Generate `MAX_RECORDS` from the protocol schema's `StructuredRecords.records.maxItems`; reject empty enumerations and counts above that limit.                                               |

The language-specific tests shall retain coverage for options decoding, decision
transport, process-control exceptions, async iterators and evidence ownership.
The shared corpus shall cover returned, yielded and collected findings, partial
results after predicate failures, explicit outcomes and incomplete projections.

Evidence: [Python runner](../../python/tests/test_worker_conformance.py),
[TypeScript runner](../../javascript/tests/worker-conformance.test.ts),
[limit generator](../../schemas/worker-protocol/scripts/gen-limits.mjs), and
[protocol schema source](../../schemas/worker-protocol/main.tsp).
