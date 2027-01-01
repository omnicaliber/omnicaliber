---
visibility: public
---

# Python and JavaScript SDKs

The ownership matrix assigns responsibilities
across the Rust core, native bindings, standalone worker SDKs, and rule code.

## Supported Python versions

The native `omnicaliber` package and the standalone `omnicaliber-worker`
package shall support Python 3.14 and later. Only the latter shall install
`omnicaliber_worker` and expose the optional `msgpack` extra.
Projects using both APIs must install both distributions. The native module shall use the stable ABI of the oldest supported version,
so one wheel per platform serves every supported version of standard CPython.
Free-threaded 3.14 cannot load that wheel. Python CI shall run the test suite on
the development version in `.python-version`, then on the oldest supported version
with the same wheel.

Evidence: [package metadata](../../pyproject.toml),
[binding manifest](../../bindings/python/Cargo.toml), and
Python workflow.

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
JavaScript. `run` is the only SDK evaluation entry point; the SDKs provide no
separate `lint` helper. Runs are synchronous. The SDKs shall expose `NoEmDash`
and `EmDashFrequency` handles with the [local rule semantics](rules.md), plus
shared [prose matching and frequency measurements](prose.md).

Built-in handles carry only configuration and have no `check` method. `run`
passes them to the native binding, which composes the first-party suites. Rust
evaluates them against the submitted source and records them in the same report
as callback results. Numeric-range exemptions, messages, and frequency decisions
shall come from the Rust rule crate. Frequency messages shall retain Rust's
full-precision number formatting. SDK runs shall ignore inline suppression
comments for built-in and custom rules alike.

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
an explicit map of qualified rule IDs to custom callbacks or built-in handles.
They shall invoke each callback once and pass captured results to Rust for source
validation, baseline matching, and gate computation. Built-in handles shall be
evaluated by Rust in the same run. Reserved `omnicaliber/` IDs require the
matching SDK-owned handle; subclasses do not inherit that provenance. Baselines
shall be JSON strings; callers own storage.

The return value shall contain `report`, `baseline`, and `baseline_error`.
Reports shall retain evidence, failures, selected/completed coverage, and
acceptance flags. Each SDK callback finding shall include `producer: {"runner": "sdk"}`;
findings from built-in handles shall include `producer: {"runner": "builtin"}`.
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

## Checking file bytes

Python
`check_file(data, config=..., config_dir=..., path=..., format=None, baseline=None, generate_baseline=False, allow_config_commands=False)`
and TypeScript
`checkFile(data, {config, configDir, path, format, baseline, generateBaseline, allowConfigCommands})`
shall check one
file's bytes through `execution::views::lint_file`, the entry point the CLI uses
([ADR 0055](../decisions/0055-core-owned-format-views.md)). They accept every
format with a file representation, including PDF, DOCX, audio, and images; a website
capture is a directory and is rejected. `format` defaults to the one the
extension of `path` implies. A missing or unknown extension shall fail the call
unless `format` is set, as in [`check`](cli.md#unknown-extensions).

`config` shall have the schema `check` reads, as a mapping or object. Its rules,
path overrides, structured selection, severity and confidence policy, and
[extractors](cli.md#extractor-configuration) apply. `config_dir` anchors
override globs and extractor commands, as the directory of a configuration file
does; a relative directory resolves against the working directory. `path` is
relative to `config_dir` or absolute. It selects overrides and names the report's
artifacts. A requested rule that the format can't reach fails the call. A
[default rule that the configuration doesn't name](rules.md#default-rules-that-cant-check-a-file)
is skipped instead, and the artifact's `skipped` array gives the rule and the reason.

The return value has the shape `run` returns, and baselines work the same way.
A baseline that can't apply to the run becomes a baseline-stage failure in the
report, as in `check`; matching and generation together are rejected.
Findings carry `producer: {"runner": "builtin"}` and, on derived routes, their
`derivations`. Route failures and extraction outcomes stay in the report beside
valid findings. Bindings supply no linked files, so `lint_file` fails each linked-source rule
by name, for every format, and leaves the
[directives it might have used](finding-management.md#directives-and-linked-source-rules)
unjudged. They pass no model provider, URL retrieval, or project
inventory. The call is synchronous: Python releases the GIL while it runs, and
Node blocks its thread until extractors finish.

This follows linters whose library APIs read the CLI's own configuration:
ESLint's [`lintText`](https://eslint.org/docs/latest/integrate/nodejs-api) with
a virtual `filePath`, and Stylelint's
[`lint`](https://stylelint.io/user-guide/node-api/) with `config` and
`configBasedir`. Custom Python and JavaScript callbacks run through `run` over
Markdown documents only.

Evidence: [core entry point](../../src/execution/sdk.rs),
[Python wrapper](../../python/omnicaliber/run.py),
[TypeScript wrapper](../../javascript/src/run.ts),
[Python tests](../../python/tests/test_check_file.py), and
[TypeScript tests](../../javascript/tests/check-file.test.ts).

### Programs named by configuration

`check_file` shall accept `allow_config_commands=False`, and `checkFile` shall
accept `allowConfigCommands`, with the same default
([ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md)). Unless it's
true, the call shall start no `extractors` entry that sets `command`, whether a
path or a bare name. Each rule that needs one shall fail by name, the message
shall name the argument, and other rules shall still report. Extractors that use
their usual tool from `PATH` shall run in either case.

The argument is a boolean where the
[MCP flag](mcp.md#executables-named-by-configuration) names a folder. The caller
passes one configuration in each call, so the argument already applies to that
configuration alone. This follows
[Deno](https://docs.deno.com/runtime/fundamentals/security/)'s explicit grants.
We don't follow
[ESLint's Node.js API](https://eslint.org/docs/latest/integrate/nodejs-api),
which lists no option for this, because an application may lint files from a
repository that it doesn't trust.

### Worker plugins in `check_file`

Bindings have no worker host, so they can't run workers or adapters. Each enabled
worker rule, and each built-in rule whose view comes from a
[`formats`](rules.md#custom-formats) adapter, shall fail by name, whatever
`allow_config_commands` says.

## Command-line scope

The SDKs shall not provide command-line interfaces. Projects check files with
the Rust CLI and add Python or JavaScript rules to it as workers.

## Evidence

[Python SDK](../../python/omnicaliber), [JavaScript SDK](../../javascript/src),
[Python tests](../../python/tests), and [JavaScript tests](../../javascript/tests).

The Rust-only `parse_with_front_matter` API is not exposed by either SDK.
SDK parsing doesn't look for metadata.

## Evidence API migration

The additive Rust `GroundedFinding` API retains original and analysis identities.
Existing Python and JavaScript finding schemas remain unchanged; their supported
text spans still address the original source. The `GroundedFinding` API itself
adds no audio, OCR, or PDF bindings; `check_file` reaches those formats
([checking file bytes](#checking-file-bytes)). See [evidence provenance](evidence.md).

## Browser playground

The dedicated `omnicaliber-browser` Wasm binding shall compose the first-party suites
and run the shared Rust parser and rules. The static page shall run this binding
in a module Worker. The catalog determines browser availability from the required
analysis and provider capability. The text entry points accept rules that read prose,
headings, email addresses, frontmatter, linked files, or
[source text](rules.md#line-limit). Prose rules can use a decision model. URL fetching
remains unavailable.
Browser fact-checking shall support the ungrounded decision verifier through
OpenRouter or Chrome Decisions API. Selecting the Parallel
verifier shall return an explicit unsupported error.
Apply [sentence requirements](decisions.md#sentence-selection-across-files)
to the input of each browser run, including plans, before baseline matching.
Keep selection counts in the report even when a requirement fails.
The browser shall skip and report unrequested defaults that cannot check
the input, including frontmatter checks on code and plain text.
Explicitly requested unsupported rules, path overrides, and conceptual-type classification shall
produce an explicit error. Native configuration validation and severity settings
shall apply to the supported subset.

The page shall preload “One rule, three views” with only the preferred terms
check enabled. The example picker shall start with the quick examples in
button order, followed by the remaining examples. Each example appears once.
The page shall offer one example dropdown labeled by
format and purpose, one file uploader with drag-and-drop, and a shared file queue.
The frontmatter example shall use the first case and field selection from the
[CLI suite](../../examples/docs/frontmatter/suite.json). Loading another
example shall reset the field selection.

Quick examples shall load inputs and checks without starting inference.
“One rule, three views” shall check the same term in Markdown prose, Rust
comments and OCR text. Each finding shall point to its source. “Inspect a
claim” shall show claim candidates even without a provider. “Try a local
model” shall let visitors edit two passages and compare the scores across runs.

It shall accept at most 10 files. UTF-8 text and structured records shall be limited
to 256 KiB per file; binary inputs shall be limited to 10 MiB. The extension
shall select the same reader as in the CLI. `.md` and `.markdown` files are
Markdown. `.mdx` files are [MDX](markdown.md#mdx) for every rule, and a malformed one
fails. `.txt` files are [plain text](cli.md#plain-text). Prose rules shall show as
inapplicable to TOML. Rules that read headings, email addresses, or frontmatter shall
show as inapplicable to every file except Markdown and MDX. `omnicaliber/max-lines`
shall apply to every text and record file and show as inapplicable to text
extracted from images, audio, PDF, and DOCX files. Rust, JavaScript, TypeScript, TSX, and Python files shall
use the same linked grammars as the CLI's worker host: checks run on comment bodies with
findings mapped to the source file, and checks that do not support comment bodies
shall show as inapplicable. An example loads a Rust file whose comments and string
literal both contain em dashes; only the comments produce findings. An MDX example
checks prose nested in components.
`Markdown · Front matter, headings, addresses, and length` has one finding for each of
`omnicaliber/front-matter-schema`, `omnicaliber/heading-increment`,
`omnicaliber/email-address-policy`, and `omnicaliber/max-lines`.

For the same file and rules, these four rules shall give the same findings as the CLI,
including the effect of [suppression comments](finding-management.md#directives-and-source-text-rules).
Both hosts run the same [source-text stage](../../src/execution/source_text.rs) and
[linked-source stage](../../src/execution/linked_source.rs), so the same shall hold for
linked-source rules whose targets are loaded. If a
file doesn't parse, the result shall keep the findings of both stages and report the rules
that need the parsed file as failed. This shall hold with and without an AI provider.
`BrowserRun.execute` shall read a record file as records, chosen by its path, so that
its record rules run beside rules that use the provider. [Parity tests](../../bindings/browser/tests/cli_parity.rs)
compare the engine with `lint_file`.

The page shall omit suppression checks, baseline management and file exports.
Each content check has a switch. Users can search for a suite or
maturity label. Each rule's settings show its suite, maturity, maintainer
and original attribution. Its configuration shall therefore set
`enabled: false` for each [default rule](rules.md#rule-selection-and-defaults) that is
switched off or that can't check the file. It shall find the default rules from
`on_by_default` in the catalog.

General examples shall enable local checks with example settings.
They shall use `omnicaliber/em-dash-frequency` in place of `omnicaliber/no-em-dash`.
Checks that require a project's schema, email policy, section names or file pairs
shall start disabled. For example, `omnicaliber/name-sets` needs two files to
compare. `omnicaliber/version-pins` starts enabled because its default group
checks only the root `.pre-commit-config.yaml`.

A parser crash [can't be caught in WebAssembly](markdown.md#mdx). The page shall report
the file as failed and use a new Worker for the next request. The Worker shall parse an
`.mdx` file, checked or linked by a sync directive, before the Chrome provider's
engine does, because that engine runs on the page's thread. Unsupported formats, invalid UTF-8, oversized
inputs, and per-file failures shall remain visible. Results from an older input
or configuration snapshot shall not replace current results.

[`omnicaliber/references-exist`](references.md) shall check Markdown and MDX
links locally against a snapshot of the queue. The browser shall pass the current
path and text, plus the other loaded text and record files by project-relative
path. Binary files supply paths and snapshot IDs for existence checks.
Use the supplied relative path when present. A basename alone puts the file
at the root. Editing a file or replacing the queue invalidates all results.

Uploads cover only the paths supplied. A unique loaded file can answer an exact
path lookup, including a check of its GitHub-style Markdown headings. For an
unloaded target, the browser shall name the file to add and report the check as
incomplete alongside any findings. It shall show read failures, duplicate paths
and the file limit. Count duplicates across the entire selection before dropping
files so that a rejected copy cannot make a path unique.

The "Broken page and stale heading" example declares a complete project and
maps `/guide/` to `docs/` through [site routes](references.md#published-site-routes).
Only complete projects can establish that a page is absent or choose between
a page and a directory index. A link that escapes the project root always
produces a finding. Selecting a finding highlights the original link in `README.md`.
Adding a Start heading to `docs/install.md` clears the fragment finding on the
next run and leaves the missing upgrade page.

"Markdown · Misplaced and missing ADR sections" uses the
[ADR policy](../../examples/docs/adr-sections/omnicaliber.json) to check for
level-two headings. The check points to `### Decision` on its own line and
reports the missing `Consequences` section at the start of the file.

For `omnicaliber/name-sets`, loading a peer in `RunOptions.files` supplies
evidence. A single call checks both directions of an equality comparison.
A host that checks peers separately with the same options lists their paths
in `checked_peers`. The playground lists the other files in its queue so
each occurrence appears once, in its own file. For an unrecognized
[exact text input](rules.md#exact-text-inputs), run only the rules that
name the path. Treat Markdown comments as literal text whether the file
is the checked input or a loaded peer.

[`omnicaliber/sync`](rules.md#synced-values) shall run its existence and value
checks on loaded code, JSON, YAML, TOML, Markdown, and MDX files. The host passes the other
loaded text and record files to the engine by name, and the queue acts as the
checkout: a target resolves to the loaded file whose name equals its
root-relative path. A target that isn't loaded is an execution failure saying so, not `missing-file`, because the playground doesn't hold the repository. When two loaded files share a name, neither is a target. Each linked file
keeps the 256 KiB limit. Each sync example loads a pair of files.

"Rust and TypeScript · Out-of-sync limit" links one constant in both directions,
so both files report `value-mismatch`. "YAML and JSON · Out-of-sync limit"
reports `value-mismatch` for one key and `missing-name` for a key that the JSON
file doesn't declare. "Python and TOML · Out-of-sync timeout" links two Python
constants to TOML keys; `10_000_000` matches `1e7`, so only the timeout reports
`value-mismatch`, once in each file.

"TypeScript and Python · List order and duplicates" checks checkout steps in
order. Its `unordered` link allows coupons in any order but counts each copy.
"TypeScript and Python · Nested retry settings" compares `client.retry.delayMs`
with `HTTP.retry.delay_ms` and ignores the different timeouts.

Co-change needs repository history, so the browser
doesn't run it. The native workflow reference for text files shows the
`--base` command with recorded output.
"Two Markdown files · Event list out of date" links a table of webhook events
that includes `archived` to a guide's list that doesn't.
[`omnicaliber/sync-consistency`](rules.md#model-consistency) reports it with the
page's AI provider, Chrome Decisions API or OpenRouter; without one, the check is
listed as unavailable, like other AI checks. The rule's thresholds are calibrated
with the OpenRouter model, so Chrome's on-device model can leave this example
not determined. The page shall say so when that model is in use.

The [TODO condition rules](todo-conditions.md) run in the same stage.
`omnicaliber/todo-date` uses the page clock and is enabled by default with the
other local checks. `omnicaliber/todo-issue` looks issues up through
`setIssueTransport`, a page callback that sends one unauthenticated `GET` to
the GitHub REST API with `fetch`. The callback rejects a network failure. A
browser hides a redirect's status and `Location`, so the callback reports a
redirect as a 301 without a destination, and the rule reports the issue as
moved without naming where. The engine keeps one issue-state service with
memory storage for the page session, so a rerun reuses observations and the
rate limit. The worker's local runs use `lintAsync`, which awaits the lookups;
the synchronous `lint` entry point reports the rule as unsupported, and
`BrowserRun.execute` also uses the session service. A missing callback, a
network failure, or a rate limit leaves the TODO not checked.
"Markdown · TODOs waiting on upstream issues" holds HTML-comment TODOs that
name an open issue, an issue closed as completed, an issue closed as not
planned, and a malformed reference, plus one past and one future date. Its text
says that running it contacts GitHub. "TypeScript · TODOs waiting on upstream
issues" holds the same references in TypeScript comments and a string literal
that the rule ignores. Playwright tests answer GitHub from fixtures.
"Markdown · TODOs waiting on the world" enables
`omnicaliber/todo-world-claim`, which runs the local gate with the page's AI
provider. The browser has no web-grounded verifier, so each cleared condition
is reported as not checked. The example's native workflow reference shows the
CLI command and output recorded from a native run with the Parallel Decisions
verifier.

Selecting an example shall replace input, enabled rules, and rule configuration
with that example's presets. Uploads shall preserve rule settings. Show upload limits before
file selection. If no selected check can run, direct visitors to the check picker.
OpenRouter
credentials, model, and budget shall persist across example selection within the
session. One explicit Run checks action shall process the loaded files. Editing
input or settings shall invalidate results without starting checks or provider
requests. Unchecked inputs shall display Not run. Cancellation shall stop remaining
work, retain completed file results, and mark unfinished files explicitly.

Input and findings shall retain a consistent layout. Structure, claims
and native walkthroughs shall remain secondary disclosures.
Native references shall identify execution requirements and distinguish their
capabilities from browser evaluations. Selecting a native walkthrough shall leave
the browser input, checks, and findings intact. Loading a browser example shall
select its associated walkthrough. Repository links shall disclose that access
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
shall not run inference. General examples shall check
every AI check, including when the provider is unavailable. An example that
demonstrates specific checks shall select only those checks, even when a visitor
picks it before the catalog loads. Uploaded files shall keep the current selection. Unavailable checks shall be disabled and marked with
the setup action needed; they become runnable when the chosen provider is ready.
User-disabled checks shall stay off across provider changes. Runs shall omit
unavailable AI checks and list them explicitly in results, coverage and overlays.
A failed OpenRouter request shall not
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
state. They shall group what happened under separate headings, in this order:

- Findings.
- Not determined: the check ran, but its evidence supports neither a pass nor a
  finding, such as an unsure model. This group shall not use error
  styling. Model scores shall appear in Run details.
- Couldn't finish: failed work, shown as an error.
- Not run: AI checks without a provider, files that no enabled check applies to,
  and files left unchecked by a cancelled run.

For a browser finding, `path` names the file that supplies `span`, `utf16`,
`line` and `column`. A comparison can cite a loaded peer even when the
host checks only the active file.

Each entry shall name its check when one is known, and its source line when the
engine reports one. Selecting an entry with a location shall highlight its
source. An entry that cites text in another loaded file shall show that text, up
to 12 lines, with its path and line. The panel heading and the file list shall count every group that isn't
empty. They shall say "No findings" only when every check finished.
A failure that stops several checks shall appear once and name them all.
The engine response shall supply these entries as `unresolved`, with `rule_id`,
`stage`, `status` (`failed` or `inconclusive`), `message`, `detail`,
`related_locations`, and `location`. `errors` is a list of distinct messages for hosts that only show
text; a located entry's message names its check, line, and scores.
Coverage, extraction limits, model identity, and input fingerprints shall appear
together in a collapsed Run details disclosure. The workspace shall identify
extracted-text checking separately from original-file review; collapsed details
must not imply that the original file's layout or other omitted content was checked.

Configurable rules shall expose JSON editors and schema descriptions. Editors
shall prefill valid example settings, using registry defaults where sufficient.
General examples shall enable supported local checks, excluding overlapping
alternatives and checks that require project settings.
Em Dash Frequency shall use an example limit of one per 1,000 words;
No Em Dash shall stay off. Record examples shall include
stable IDs for uniqueness checks without rounding numeric source values. Example
settings shall be labeled and editable. Decision-model checks shall run only when the selected
provider is ready. Browser extraction and relationship models shall still require
explicit selection of their dedicated examples. `validateRuleOptions` shall validate options through
the engine registry without evaluating content or calling a provider. Invalid
options for enabled, applicable rules that can run shall block execution and show a correction
message. Unavailable AI rules shall not block local checks; provider availability
changes shall revalidate their settings. Missing required configuration shall not silently become a default.

Visitors shall configure per-rule severity. Confidence controls shall appear only
for rules declaring `supports_confidence_threshold`. Findings below
the threshold shall stay visible with a label.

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
and text-run locations. A page without native text shall be rendered at the
CLI's 1,568-pixel size and read with the same OCR, retaining its page number and
word boxes on the rendered page. Missing text and omitted pages shall remain
visible. A page that fails to extract, render, or be read shall be reported as an
error that leaves the run incomplete beside findings from other pages. Mammoth shall extract DOCX text while explicitly disclaiming original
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
OCR runtime and language files, and the PDF.js decoders for JBIG2 and JPEG 2000
scans, shall be served from the site's own static assets.

Each extracted segment shall record its extraction steps in order, using the
[derivation names](cli.md#format-views) of the native registry: `pdf-text`,
`pdf-rendered-pages` then `image-ocr`, `image-ocr`, `docx-text`, or
`audio-transcript`. Findings shall show the steps behind the text they cite. The page chooses these steps and performs
the extraction, because the browser binding doesn't call `lint_file`; it ignores
a rule's `derivations` setting and configured extractors. Unlike the CLI, which
checks each rendered page separately, the page checks all of a PDF's text as one
document. "Scanned PDF · Read pages, then check the text" loads
`examples/pdf/scanned.pdf`, which has one page of native text and one scanned
page. Its native workflow reference shows the CLI configuration with
`derivations`.

### Text findings and remote decisions

Findings shall show messages, rule identities, severity, and source navigation.
Editor selections shall use UTF-16
ranges derived from the original source, including emoji and combining marks.
Native evidence objects shall accompany findings. The page shall show rule
documentation and distinguish completed, not-run, planned, and incomplete checks.
An empty result from a failed or skipped check shall not certify a clean run.

Deterministic execution shall require no provider and send no document content
over the network. It shall continue with network disabled after assets load.
Offline reopening is not promised.

Remote checks shall require a session key, rule selection, and the shared Run
checks action. They shall run only for applicable text files. The page shall explain the text/context sent to OpenRouter and the account
charges. The masked credential shall remain in page-session memory, with a
clear-key action. It shall not enter local/session storage, URLs, logs or errors. A new page session shall not restore it.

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
`omnicaliber/prose-placeholder`. It shall turn off the other
[default rules](rules.md#rule-selection-and-defaults), because the plugin has no settings
that could turn them off later. The engine shall be bundled for local execution without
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

## Document rule authoring

Both worker SDKs shall supply a class for rules that check a whole document:
`DocumentRule` in Python and `documentRule` in TypeScript. The rule shall be a
function of a `Document` and its options that returns or yields findings. A rule may
be asynchronous in TypeScript.

- `Document` shall have the path, root, prose, source, and frontmatter of the
  [request](rules.md#document-rules). Reading an input that the manifest doesn't
  require shall raise an error that names the missing requirement.
- With `source` and `markdown_tree@1`, documents and file-set members shall
  expose the [Markdown tree](rules.md#markdown-tree-input) as
  `markdown_tree` in Python and `markdownTree` in TypeScript. Each immutable
  node has `kind`, `parent`, `level`, `start` and `end`. Links and images also
  expose `destination`, `link_kind` and the optional pair `definition_span`
  (`linkKind` and `definitionSpan` in TypeScript). Missing fields are `None`
  or `undefined`. The SDK shall convert all byte offsets to Python
  character indexes or UTF-16 indexes once per document on first access.
- With `source` and `comment_spans`, Python's `document.comment_spans` and
  TypeScript's `document.commentSpans` shall give ordered, immutable comment
  ranges. Unsupported formats return `None` or `undefined`. Each range has
  `start`, `end`, `documentation`, an optional `context` pair and
  `context_complete` (`contextComplete` in TypeScript). Both ranges use
  half-open source indexes, in Python characters or UTF-16 code units.
  `comment_errors` and `commentErrors` shall expose extraction errors.
- Frontmatter shall be a new copy of the decoded fields in source order, or
  `None` or `undefined` for a document without any. JavaScript puts keys such as `1`
  before the others.
- A finding constructor for fields shall take a JSON Pointer and report the value.
  For a list, a mapping, or an empty value, it shall report the nearest key. A field
  that doesn't exist shall raise an error, so a mistyped pointer can't report the
  wrong place.
- Field ranges shall give a value's string indexes in `source`, so that a fix can
  replace it. A list, a mapping, or an empty value has none.
- Finding constructors for prose, source, and the whole file shall take string
  indexes and return UTF-8 byte locations. The edits of a fix shall use the same
  indexes as their finding.
- `Worker.serve()` shall answer requests until standard input ends. An exception in
  one rule shall fail that rule on that document, and the process shall go on.
- `serve()` shall recognize the [encoding](rules.md#message-encodings) from the first
  request and answer in the same one, so a rule works with either. MessagePack needs
  the `msgpack` package in Python and `@msgpack/msgpack` in TypeScript. The SDKs shall
  load it only for a plugin that selects MessagePack, and an error shall name the
  missing package. Other workers shall need no package. In TypeScript, a MessagePack
  request fails if its options or frontmatter have a key named `__proto__`, which the library rejects.
- While `serve()` runs, output that a rule prints shall go to standard error. In
  Python that includes the output of programs that the rule starts. Node can't
  redirect those, so a TypeScript rule must not let a program inherit standard
  output.

Evidence: [Python documents](../../python/omnicaliber_worker/document.py) and
[tests](../../python/tests/test_worker_document.py),
[TypeScript channel](../../javascript/src/worker/channel.ts) and
[tests](../../javascript/tests/worker-channel.test.ts), and
[TypeScript documents](../../javascript/src/worker/document.ts) and
[tests](../../javascript/tests/worker-document.test.ts).

Rules that construct protocol spans directly can use
[LocatedText](prose.md#worker-string-indexes) on the string they searched.

Python document rules that require `source` shall have `Document.ast_span(node)`.
It shall reuse the document's source index and follow the
[Python AST location contract and comparison](prose.md#python-ast-locations).
The pair can go directly to `Edit` or, for a nonempty range, `source_finding`.
Both helpers belong to `omnicaliber_worker` and require only the standard library.

## File-set rule authoring

Both worker SDKs shall supply a class for [rules over file sets](rules.md#rules-over-file-sets):
`FileSetRule` in Python and `fileSetRule` in TypeScript. The rule shall have two functions.

- `collect` shall take a `Member` and the options, and return or yield facts. A `Member`
  shall be a [`Document`](#document-rule-authoring) that also names its set. Its fact
  constructors shall take the same positions as the finding constructors.
- `compare` shall take the sets by name and the options, and return or yield findings. Each
  set shall have its files, its facts, and whether it's complete. A finding shall be made
  from a fact or a file, so a rule can't point at one that the host didn't send.
- Either function may return or yield `Incomplete` with a reason, which becomes an entry in
  `errors`. An exception shall become one too. Results from before it shall stay.

Evidence: [Python file sets](../../python/omnicaliber_worker/file_sets.py) and
[tests](../../python/tests/test_worker_file_sets.py), and
[TypeScript file sets](../../javascript/src/worker/file-sets.ts) and
[tests](../../javascript/tests/worker-file-sets.test.ts).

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
an execution failure without discarding valid siblings. The SDK shall send these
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
check and become execution failures alongside collected and yielded findings.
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
network calls, time, or mutable state. The two callbacks may run in different processes.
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
`semantics` defaults to `source-check-v1` and applies to the callback rules in the
call; their authors must change it when rule behavior or settings change. An explicit revision shall provide logical
identity, extraction compatibility, dependency coverage, every required operand,
and occurrences in diagnostic order. Shared reports use version 4 and preserve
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
[comment rule tests](../../plugins/code-comments/test_comment_rules.py).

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
or yielded. Foreign evidence and outcomes shall become execution failures while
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

### Temporal checks for native rules

Python `evaluate_ordering` and TypeScript `evaluateOrdering` evaluate a batch
of checks in Rust. The native SDK is optional for workers. Importing the
standalone worker SDK must not load a native library. A worker that uses these
helpers keeps its evidence locally and sends ordinary findings to the host.

The caller supplies `events` in trace order, an explicit `complete` boolean and
a list of `checks`. Each event has a string `proposition`, an optional string
`subject` and an optional coordinate `at`. A coordinate is an object with one
key, `milliseconds`, `bytes` or `frames`, and a nonnegative integer value.
JavaScript rejects numbers outside its safe integer range.

Each check selects `scope` and `pattern`. Scope is `"global"`, `{"after": "start"}`
or `{"before": "stop"}` with the chosen boundary proposition. The first
matching boundary starts the scope inclusively or ends it exclusively.
A missing start disables the scope. A missing stop leaves the full trace.

| Pattern `kind`         | Required fields                    | Optional fields |
| ---------------------- | ---------------------------------- | --------------- |
| `precedence`           | `cause`, `effect`                  | `within`        |
| `response`             | `stimulus`, `response`             | `within`        |
| `absence`, `existence` | `proposition`                      | None            |
| `bounded_existence`    | `proposition`, `at_most`           | None            |
| `within_window`        | `proposition`, `window`, `at_most` | None            |

`within` and `window` use the coordinate format. Omit `within` for an unbounded
check. An explicit null bound is invalid. The result contains a report
per check in input order. Both `violations` and `inconclusive` contain zero-based
event indices. An existence miss uses null because no event can anchor it.
Malformed batches fail the call.

See the [Python worker example](../../python/tests/test_ordering.py) and
[TypeScript worker example](../../javascript/tests/ordering.test.ts).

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

### Declaration trees in workers

Both SDKs shall expose [declaration facts](rules.md#declaration-facts)
through `declarations(name)` and file-set members. Read `parts` for an
initializer and `operator` and `operand` for a possible write. The latter
tree has its own root. An empty tree supplies no evidence of an empty
collection. A named leaf carries `reference` even for a dotted path.
Use `computed_key_text` and, when available, `computed_key_reference`
on the value part. Its `evidence` still cites the value. Cite the key
with Python's `computed_key_evidence` or TypeScript's `computedKeyEvidence`.

We keep the ordered parts instead of decoding every object to a native
dictionary. A dictionary would discard duplicate keys and a failed
conversion could hide a known URL. A future strict decoder would need
to return the offending part and reason for a duplicate, spread,
computed key or unknown leaf, and preserve exact decimal strings.
Neither SDK supplies that conversion. The [Python tests](../../python/tests/test_worker_views.py)
and [TypeScript tests](../../javascript/tests/worker-views.test.ts) check
the separate evidence handles.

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

Driving issue: internal/414.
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
Configured built-in options and each definition's evaluation semantics shall set
that rule's [evaluation identity](finding-management.md#evaluation-identity). The
caller's semantics token shall apply only to callback rules.

Python `list_rules()`, Node `listRules()`, and browser `listRules()` shall return
entries sorted by canonical ID. Each entry shall include its documentation,
`options_schema`, declared analysis and services, [`locality`](rules.md#rule-locality-and-incremental-execution), `supports_confidence_threshold`, `supports_comment_bodies`,
fix safety, evaluation semantics, and `availability`. Unavailable entries shall include a reason.
`supports_comment_bodies` tells hosts which rules the comment runner accepts on
source-code files; the [rules specification](rules.md#code-comment-extraction)
gives the reasons for it. The native Rust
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
