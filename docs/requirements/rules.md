---
visibility: public
---

# Local rules and configuration

## Built-in rules

`omnicaliber/no-em-dash` shall report each eligible decoded em dash. `omnicaliber/em-dash-frequency`
shall report one finding when eligible em dashes exceed the configured rate per
1,000 prose words. Both use the [prose scope](prose.md).

Both rules shall exclude numeric ranges when the original source around the
dash has Unicode decimal digits, allowing horizontal whitespace between the
dash and digits. A line break shall prevent this exception. Entity spelling
shall remain intact in reported source spans.

A finding shall include a stable rule ID, a message, and a primary source span.
Frequency findings shall anchor at the first eligible occurrence and include
all supporting occurrences, word count, measured rate, and policy. Passing
frequency checks shall produce no finding. Neither rule proposes an autofix.

The Rust synchronous runner shall run duplicate rule IDs once and sort findings
by source offset, then rule ID. Requesting `omnicaliber/unslop-jev` through that runner shall
fail; it requires the [async runner](decisions.md).

The `rules-unslop` suite owns its prose definitions, including preferred terminology.
The `rules-standard` suite owns the other content definitions. Each definition
supplies its identity, documentation, options, validator and typed factory. Core
owns the suppression finalizer and shared analysis. Composition roots assemble
[immutable registries](../../src/rule_definition.rs) explicitly. The
[configuration defaults](#rule-selection-and-defaults) determine which rules run.
See [ADR 0047](../decisions/0047-self-contained-rule-definitions.md).

### Native structured rule results

Native record and collection checks shall return the same `CheckResult` contract.
Findings and evaluation errors may coexist in one invocation. The
[structured check contract](structured.md#independent-work-and-failed-prerequisites)
defines explicit independent boundaries, target attribution, and handling of
failed prerequisites. The runnable record and collection examples demonstrate
partial results without treating incomplete evaluation as clean.

### Relation to established linters

Rule IDs shall be descriptive names such as `omnicaliber/no-em-dash`, not the opaque
alphanumeric codes common in Python linters, so a reader can tell what a finding
means without a lookup. Unlike ESLint, whose rules are synchronous, this project
separates a synchronous runner from an [async runner](decisions.md):
deterministic checks need neither a network nor credentials, while model-backed
rules run only on the async runner. That separation is why `omnicaliber/unslop-jev` fails on
the synchronous runner.

## Built-in applicability

Each rule definition shall declare its identity, locality, required analysis,
provider requirements, typed options, documentation, and evaluator stage.
Composition roots shall build an immutable registry from suite descriptors.
Configuration selection and `--list-rules` shall use those descriptors;
selection shall have no fallback rule. Configured rules retain normalized
options and their prepared evaluators. Execution shall check the declared
requirements against the runner's available services and input before dispatch.

Full runners shall reject an unsupported selection before extracting prose,
running OCR, or requesting remote judgments. HTML and email shall accept their
own structural rules and synchronous prose rules only. Markdown, SVG, images,
and selected structured fields shall also support remote prose rules. Custom
`ProseArtifact` adapters shall use the shared synchronous or async prose runner;
providing prose alone shall not enable format-specific rules.

Structured prose checks shall require explicit field selectors, including for
empty input. Schema-only checks shall not require field selectors. Disabled
rules shall remain a configuration decision, separate from applicability.
Reference checks shall remain restricted to Markdown.

Execution shall dispatch each selected rule to its own capability evaluator,
looping over the selection rather than re-deciding applicability in a second
match. A rule outside an entry point's capability contributes nothing there; the
runner above has already rejected it. Dispatch therefore cannot disagree with
applicability, so an unsupported rule is a rejected selection, never a panic.

Every runner shall live in `execution` and return a `RunReport` that keeps
each failed or unsupported check beside the findings of the others. A
selection evaluates each rule once, in selection order. `rules::*` defines
checks and shall not import `execution::rule_executor`; the `pup.ron` rule
`rules_do_not_run_rules` enforces this boundary.

[Rule definitions](../../src/rule_definition.rs),
[runner contract](../../src/execution/applicability.rs), and
[agreement tests](../../omnicaliber-cli/tests/applicability.rs) define and verify these boundaries.

## Rule documentation

Every built-in rule shall declare its documentation alongside its identity in its
definition as three fields: a **trigger** (what triggers a finding), a **rationale**
(why it matters), and a **fix** (how to address a finding). These are the
[`Rule` vocabulary](../../UBIQUITOUS_LANGUAGE.md)'s promise made legible and the
three-part shape the per-rule docs research
found tools converge on. A repository self-check shall require all three present
and nonblank for every rule, so a rule can never ship undocumented, and the
rationale shall say more than restate the trigger, which is the field that study
found most often missing. Documentation shall stay concise and low-jargon:
readability, not volume, is what the evidence shows helps.

The documentation shall be generated from those definitions so every
surface renders the same text and cannot drift. The CLI `--explain <RULE>` command
([CLI spec](cli.md)) and the MCP `list_rules` tool
([MCP spec](mcp.md#list_rules)) render it, with MCP carrying documentation as tool
output per [ADR 0017](../decisions/0017-local-mcp-server.md). Model-backed rules
describe the judgment the provider makes rather than a deterministic trigger.

Both [SARIF reporters](cli.md#machine-readable-output) shall also render catalog
help in each built-in rule's `reportingDescriptor`: the trigger in
`shortDescription.text`, and all three fields in `help.text`. Unknown or custom
rules shall keep their original IDs without catalog help. `helpUri` is omitted
until a published rule-specific page has a canonical URL.

Carrying documentation into findings, a per-rule fix-unsafety reason, generated
per-rule pages, and a rule-identity/deprecation redirect policy are follow-ups.
The fix engine now exists
([ADR 0019](../decisions/0019-fix-application-and-validation.md)) and
`omnicaliber/repeated-sentence` is the first built-in rule to declare a fix (an `unsafe`
deletion of a contiguous duplicate; see [Repeated sentences](#repeated-sentences)).
The research note records the full contract and tracks the remaining open items.

[Generated rule documentation](../../docs-site/src/content/docs/reference/rules.md) and the
[documentation self-check](../../omnicaliber-cli/tests/applicability.rs) define and verify this
contract.

## Shared public execution results

Public execution runners shall return the library-owned `RunReport` contract.
Built-in and extension checks shall finalize through `ArtifactAccumulator`.
Format-specific evaluators may use representation-relative `Finding` values and
small check batches internally. These values are intermediate evaluation data;
callers shall receive captured evidence and explicit run state.

Finalization shall retain valid findings alongside extraction, evaluation, and
mapping failures. Failures shall retain request context, shared-request origin,
and local stage attribution. Claim-analysis captures shall remain available to
in-process consumers. Accounting shall continue through the existing shared
account ledger, without reexecuting checks to render or finalize their results.

Planning shall remain observable even when a failure makes completion partial.
A planned result shall never establish a clean evaluation. Captured local
findings shall remain in planned results; display policy may omit them from an
estimate. Each artifact shall retain selected and completed checks and its
original byte identity, including clean evaluations with no findings.
Diagnostic IDs shall use `omnicaliber/rule-name` for built-ins and retain qualified
custom IDs. Request and local-error contexts shall retain the identifiers
supplied by their evaluators. Frequency diagnostics shall preserve decoded
occurrence ranges and each occurrence's supporting fragments.

### Comparisons and rejected alternatives

The following projects inform the boundary between check evaluation and run
reporting. These observations concern their documented APIs and source inspected
on 2026-12-08; their contracts do not define OmniCaliber's evidence requirements.

| Project                                                                                                                                                  | Adopted idea                                                                                                                                                                                 | Rejected idea and reason                                                                                                                                                                        |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Clippy](https://doc.rust-lang.org/clippy/development/adding_lints.html) and [rustc diagnostics](https://rustc-dev-guide.rust-lang.org/diagnostics.html) | Lint passes feed shared diagnostic infrastructure. Early phases may use buffered types before entering that infrastructure. Keep small internal check results and one finalization boundary. | Do not make a compiler session or implicit diagnostic sink the public result contract. Hosts need an owned result that retains independent failures and can be inspected after execution.       |
| [Oxlint diagnostic service](https://github.com/oxc-project/oxc/blob/main/crates/oxc_diagnostics/src/service.rs)                                          | Centralize diagnostic collection and reporting rather than assigning output responsibility to each rule.                                                                                     | Do not reduce a completed run to diagnostic counts or couple finalization to rendering. Counts cannot establish which inputs or checks completed, and reporters must not own completion policy. |
| [Ruff linter results](https://github.com/astral-sh/ruff/blob/main/crates/ruff_linter/src/linter.rs)                                                      | Preserve analysis validity alongside findings. Distinguish a local linter result from orchestration and fix accounting.                                                                      | Syntax validity alone is insufficient completion evidence for asynchronous, multi-artifact checks. Retain per-check coverage, failures, and planning state.                                     |
| [ESLint result API](https://eslint.org/docs/latest/integrate/nodejs-api#-lintresult-type)                                                                | Return per-file result envelopes with diagnostics and explicit failure information, independently of formatter output.                                                                       | Do not infer execution completeness from error counts or an empty message list. Missing extraction, unresolved dependencies, and planned checks require explicit state.                         |

Small check functions retain their own result types. Public execution runners
capture those results once, while their input adapters are still available.
Reporters consume the captured result without accessing the original adapters.

## Rule locality and incremental execution

`Rule::metadata().locality` declares the smallest independent judgment supported by the
runner. Locality describes dependencies, not the highlighted diagnostic span.
The conservative default is `Document`.

| Rule                              | Locality     | Inputs that can change the result                                                               |
| --------------------------------- | ------------ | ----------------------------------------------------------------------------------------------- |
| `omnicaliber/no-em-dash`          | `Occurrence` | Decoded dash eligibility, source spelling, adjacent numeric-range context, current suppressions |
| `omnicaliber/em-dash-frequency`   | `Document`   | Eligible occurrences, suppressions, word count, frequency policy                                |
| `omnicaliber/front-matter-schema` | `Document`   | Parsed metadata and compiled schema                                                             |
| `omnicaliber/unslop-jev`          | `Document`   | Sentence judgments, segmentation, suppressions, word count, provider settings                   |

`execution::incremental::IncrementalLint` retains occurrence judgments for one document
and a fixed set of synchronous rules. A host must create a new runner when rule
configuration changes. The initial run performs all checks. Later runs may
supply a single-file Git unified diff from the last successful snapshot to the
current snapshot. The host owns Git invocation and document parsing. For a
previously checked revision `OLD`, a suitable command is
`git diff --no-ext-diff --no-textconv --no-color --unified=0 OLD -- FILE`.
The diff must include both staged and unstaged changes when the current snapshot
comes from the working tree.

The runner verifies every unchanged interval against both source snapshots.
It also compares hunk prefixes and suffixes at Unicode character boundaries,
allowing an unrelated edit on the same line to preserve an occurrence judgment.
Context within a hunk may cause extra checks. Missing or incompatible diffs
cause full occurrence checking. Empty diffs permit reuse only when the source
snapshots match. Unsupported combined or binary diffs and diffs containing
multiple Git file headers cause full checking. Diff text is an optimization
hint; it cannot authorize reuse of changed source bytes.

For an em dash, the dependency range includes its original source spelling,
all adjacent horizontal whitespace, and the first other Unicode scalar on each
side, when present. This covers the numeric-range exception without depending
on an entire sentence. There is no fixed context window: horizontal whitespace
can have any length. Passing numeric ranges are retained as well as violations.
The installed `rules-unslop` providers share one static occurrence policy for
eligibility and its source dependency range. Registry construction shall reject
conflicting policy registrations when both em-dash identities are present,
without changing the installed set. A single identity may be installed alone.
The incremental runner caches those judgments. The shared default policy retains
all candidates and requires the whole source for reuse.
A change to either neighboring digit must invalidate the judgment even when the
dash itself is unchanged.

Every run derives eligible occurrences from the current parsed document and
reapplies current suppressions. Adding a code fence, changing reference
resolution, or changing the parsing mode can alter eligibility outside the
edited lines. Deleted or newly excluded occurrences disappear from retained
state. Reused judgments receive current source locations. The returned findings
must equal a fresh synchronous run on the current document, including findings
outside the diff, ordering, duplicate rule selection, and aggregate evidence.

Document-scoped synchronous rules run in full on every invocation. The frequency
rule shares retained dash judgments but always recomputes its denominator and
aggregate. A failed run leaves the previous successful state intact. `counts()`
reports evaluated and reused occurrence judgments and distinct document rules
for the last successful run; these counts do not measure parsing work.

This API retains state in memory. The CLI and SDK runners keep their existing
full-run behavior. Async rules are rejected by this synchronous runner, and
cross-artifact reference checks remain with the full execution runner. This
synchronous API has no persistent cache. Remote runners use the separate
[decision cache](decisions.md#persistent-decision-cache).

### Comparison and rationale

| Approach                                                                                                                                                        | Behavior                                                                                                                                | Choice for OmniCaliber                                                                                                                                           |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Clang-Tidy diff script](https://clang.llvm.org/extra/clang-tidy/#running-clang-tidy-on-diff)                                                                   | Analyzes the whole file, then filters findings to changed lines.                                                                        | Reuse unaffected judgments and return all current findings. An edit can cause a frequency violation anchored on an unchanged line.                               |
| [ESLint file cache](https://eslint.org/docs/latest/use/command-line-interface#--cache)                                                                          | Reuses file results using file content or metadata and configuration; does not track dependencies between files.                        | Retain occurrence judgments within changed files. Keep configuration fixed per runner and leave cross-artifact checks with their full runner.                    |
| [Roslyn incremental member analysis](https://github.com/dotnet/roslyn/blob/main/docs/ide/api-designs/Diagnostic%20Analysis.md#incremental-member-edit-analysis) | Eligible built-in analyzers recheck a changed member, adjust retained diagnostics, and fall back to full analysis when conditions fail. | Adopt an explicit dependency contract, current locations, and conservative fallback. Our first unit is a dash with its source context rather than a method body. |

We keep full Markdown parsing because a small syntax edit can change prose
eligibility far from its location. Local judgments are reusable only after that
eligibility has been established. Separating parsing, judgment reuse, and
reporting gives us a full-run correctness check without introducing incremental
parser state or persisting snapshot-bound node IDs.

The em-dash ban is a small deterministic case for proving this contract. It
also demonstrates why an occurrence's dependency range can be larger than its
finding span. This implementation makes no end-to-end speed claim: full parsing,
prose extraction, suppression processing, and aggregation still run. The
research report discusses sentence
judgment caching as a further opportunity; that requires keys covering every
provider input and a refresh policy before remote results can be reused.

### Incremental acceptance cases

Inserting a line before an unchanged dash shall reuse its judgment and move its
finding to the new byte offset. Editing unrelated text after `a` followed by an
em dash and `b` on the same line shall also permit reuse. Changing a neighboring
digit to a letter shall rerun the numeric-range check. Deleting clean words shall
recompute frequency even if all dash judgments are reusable. Removing a dash
shall remove its finding. Adding a code fence or suppression shall update
findings beyond the changed lines. Stale diffs shall produce the same results as
a full run.

[Incremental implementation](../../src/execution/incremental.rs) and
[parity tests](../../tests/locality.rs) cover these cases, including actual Git
patches with and without context, Unicode entities, CRLF, and absent final
newlines.

## Compiled-in registry composition

Composition roots shall construct an immutable `Registry` from the core,
standard, and unslop suite descriptors and handle construction errors. The core
owns the definition and execution contracts; suite crates depend on the core
and supply definitions through those contracts.

Registry construction shall reject duplicate identities and conflicting shared
occurrence policies atomically. Independent registries may contain different
suites without process-global installation or test-order dependencies. Registry
clones share validation and preparation caches. Equivalent configurations shall
validate and prepare once per registry, including concurrent callers.

Metadata and option schemas shall be available without preparing an evaluator.
The registry shall retain metadata for rules unavailable on the selected host,
validate their options even when disabled, and reject attempts to execute them.

Implementation: [registry](../../src/registry.rs),
[standard suite](../../rules-standard/src/lib.rs), and
[unslop suite](../../rules-unslop/src/lib.rs).
Tests: [registry contracts](../../tests/registry.rs).

## Rust JSON and JSON5 configuration

### Rule selection and defaults

- Without a configuration file, exactly two rules shall be enabled:
  `omnicaliber/no-em-dash` and `omnicaliber/unused-suppression`. Other built-in rules require explicit
  configuration.
- A configuration's `rules` object shall replace that default. Omitted rules
  shall be disabled; an empty object shall run no rules.
- Each rule entry shall default to enabled. `enabled: false` shall disable it.
- Each rule entry may set `severity` (`error`, `warning`, or `info`) to override
  the rule's declared default. The visual rules and `omnicaliber/ubiquitous-language-jev` may set
  `confidence_threshold` in `0.0..=1.0`; other rules shall reject it. See
  [Finding severity and confidence](#finding-severity-and-confidence).
- `omnicaliber/em-dash-frequency` shall require a finite, non-negative
  `max_per_1000_words`, even when disabled. `omnicaliber/no-em-dash` and `omnicaliber/unslop-jev` shall
  reject that option.
- Unknown rule IDs and unknown configuration fields shall fail validation.
- Selection shall restrict the configured, enabled set. Selecting an unknown,
  disabled, or unconfigured rule shall fail. Duplicate selections shall run
  once. An empty selection shall run every enabled rule.

### Configuration schema

Configuration validation has two complementary stages:

- [schemas/omnicaliber.schema.json](../../schemas/omnicaliber.schema.json) uses
  JSON Schema draft 2020-12 to check the supplied configuration's structure. It
  shall list supported rule IDs, reject unknown fields and options that do not
  apply to a rule, and constrain numeric limits and provider settings. Base rule
  entries shall include their required options even when `enabled` is `false`.
- Runtime validation shall check numeric representation while loading settings.
  `Config::compile` shall validate the base rules and each override applied to
  those base rules, compile the override globs, and validate inline schemas.
  Passing the authoring schema alone does not establish that compilation will
  succeed. See [path-scoped overrides](#path-scoped-overrides) for per-input
  resolution and validation of effective combinations.

Override entries are patches to base rule settings. The authoring schema shall
accept partial patches because omitted or null fields inherit their base
values. The merged rule must still satisfy its required options. A patch that
introduces a rule without the required options can therefore pass the schema
and fail compilation. Options that do not apply to a rule shall remain invalid
in the authoring schema, including when their value is null.

Optional settings may be omitted. The schema shall validate supplied provider
settings regardless of whether any selected rule makes remote calls.

The `config_schema` integration test shall use `rules_standard::evaluation::front_matter::JsonSchema` to validate
the repository config and every top-level JSON or JSON5 rule config in
`examples/`. Data fixtures, budget assumptions, and model-fix proposal policies
belong to separate formats and shall be excluded. New example configs shall be discovered without
editing a file list. Each validated config shall also pass `Config::compile`.
The check shall run in CI without requiring the `run-tests` label.

JSON inputs shall retain original source spans. The test shall decode JSON5 to
JSON before validation and report instance pointers; it shall not claim that
normalized offsets locate values in the original JSON5 source. This does not
add JSON5 input support to the standalone CLI schema rule.

## Finding severity and confidence

Severity and confidence are separate finding axes; neither substitutes for the
other, for relevance, or for fix safety. See
[ADR 0014](../decisions/0014-finding-severity-and-confidence.md) and the
[ubiquitous language](../../UBIQUITOUS_LANGUAGE.md).

- **Severity** shall be one of `error`, `warning`, or `info`, ordered
  `info < warning < error` and aligned with SARIF `level` (`info` maps to
  `note`). Each built-in rule shall declare a default severity. A rule entry's
  optional `severity` shall override it, and a path override's `severity` shall
  replace it for matching files. Severity is policy: the rule declares a
  default, configuration decides the value.
- **Default severities** shall follow the kind of problem, not its loudness:
  correctness and security rules (schema validation, most email checks,
  `omnicaliber/svg-aspect-ratio`, `omnicaliber/svg-unique-ids`, `omnicaliber/pdf-covered-text`,
  `omnicaliber/pdf-unapplied-redaction`) default to `error`; best-practice and SEO rules (the
  `html-*` rules, `omnicaliber/svg-viewbox`, `omnicaliber/repeated-sentence`, `omnicaliber/no-em-dash`,
  `omnicaliber/ubiquitous-language-jev`, the visual rules, accessibility checks) default to
  `warning`; subjective stylistic rules (`omnicaliber/em-dash-frequency`, `omnicaliber/unslop-jev`,
  `omnicaliber/pdf-title-required`) default to `info`. `omnicaliber/no-em-dash` defaults to `warning`;
  this repository raises it to `error` in its own configuration.
- **Confidence** shall be an optional raw probability the check produces: present
  for single-judgment model checks (`omnicaliber/svg-visual-jev`, `omnicaliber/image-visual-jev`,
  `omnicaliber/ubiquitous-language-jev`) and absent for deterministic and aggregate checks.
  Confidence shall never be derived from severity nor severity from confidence.
- **A confidence threshold** shall be configurable per rule only for rules that
  declare support. `omnicaliber/svg-visual-jev` and `omnicaliber/image-visual-jev` default to `0.8`;
  `omnicaliber/ubiquitous-language-jev` has no reporting threshold unless configured.
  The optional `confidence_threshold` shall be in `0.0..=1.0`. A model finding below its
  rule's threshold shall be treated as low-confidence: excluded from the gate and
  omitted from output unless `--show-low-confidence` is passed.
  `omnicaliber/ubiquitous-language-jev` keeps its glossary-policy threshold for detection;
  its reporting threshold filters the resulting captured probabilities.
  `omnicaliber/unslop-jev` keeps its per-detector thresholds and rejects a central threshold
  because its aggregate findings have no single confidence. See [ADR 0046](../decisions/0046-browser-result-policy.md).
- **The quality gate** shall fail the run (exit 1) only when at least one
  reported finding resolves to `error` severity and passes its confidence
  threshold. Warning and info findings shall be reported without failing the run.
  Input and configuration errors shall remain exit 2. Uncatalogued rule ids (the
  reference checker's `omnicaliber/references-exist`) shall resolve to `error`.
- **Reporting** shall print the resolved severity before the rule id, and shall
  append a space and then `(confidence X.XX)` when a finding carries one.
  Whole-image visual findings instead surface the same value inline as
  `(probability X.XX)` in their dedicated message. See the [CLI spec](cli.md).

## Acceptance cases

`Pages 10&#8212;20` passes the numeric exception; `Café&#8212;an aside` reports a dash.
A zero frequency limit fails any eligible dash in a document with words.
Selecting `omnicaliber/em-dash-frequency` without configuring it is an error.

## Evidence

[Rules](../../src/rules.rs), [configuration](../../src/config.rs),
[rule tests](../../tests/rules.rs), and
[frequency cases](../../examples/frequency-cases.json).

## Front-matter schema validation

`omnicaliber/front-matter-schema` validates YAML metadata against the inline JSON Schema in
its `schema` setting. The validator compiles the schema once during configuration
selection and reuses it across files. Invalid schemas fail configuration even
when the rule is disabled. Rules other than `omnicaliber/json-schema` reject `schema`; this rule rejects
`max_per_1000_words`. The schema setting is required and may be an object or a
boolean.

The validator uses the Rust `jsonschema` crate. `$schema` selects the draft;
omitting it uses draft 2020-12. Internal `$ref` references work. External file
and HTTP retrieval are disabled, so unresolved external references fail during
compilation. `format` follows the selected draft's default behavior, including
annotation-only behavior in draft 2020-12.

The rule converts decoded YAML values into JSON values. Missing or empty front
matter becomes an empty object, allowing `required` to enforce field presence.
YAML infinity and NaN cannot be represented as JSON and produce a rule error.
Plain CommonMark snapshots passed by Rust callers are reparsed for metadata;
malformed YAML produces an error rather than a clean result.

Schema `properties` determines which fields have constraints. For example,
`maxLength` on `Summary` limits that field, and `items.maxLength` on
`CardHeadlines` limits each list item. Length counts Unicode code points in the
decoded value, including whitespace. Quotes and YAML escape spelling do not
contribute to length. Fields without constraints remain allowed unless the
schema says otherwise.

Each validator violation produces a finding containing its JSON Pointer and
message. The pointer resolves through mappings and sequence indexes to an
original Markdown byte span. Escaped pointer tokens `~0` and `~1` resolve to
literal `~` and `/` in YAML keys. String findings underline the whole scalar
source envelope, including quoted or multiline spelling. Collection violations
and missing-property errors point to the containing collection's start. With no
front matter, the anchor is byte zero. Findings use the existing source ordering,
suppression, and baseline mechanisms; YAML comments do not introduce suppression
directives.

The example configuration in
[omnicaliber/front-matter-schema.json](../../examples/front-matter-schema.json) requires
`Title` and `Summary` and applies illustrative limits of 60, 160, and 80 characters
to `Title`, `Summary`, and each `CardHeadlines` item. These are configurable example
policies, not built-in SEO requirements.

[Schema rule tests](../../tests/front_matter_schema.rs) cover value conversion,
length boundaries, pointer mapping, required fields, references, and invalid
configuration. [CLI tests](../../omnicaliber-cli/tests/cli.rs) cover diagnostics and exit codes.

## Standalone vocabulary example

The Rust [unslop vocabulary example](../../examples/unslop-vocabulary.rs) reports
case-insensitive whole-word matches from its bundled word list in body prose.
It uses decoded prose and maps findings back to original UTF-8 byte spans. When
formatting splits a word, the primary diagnostic uses its first source fragment.
Metadata and code are excluded by the existing prose API.

An optional `--allowlist PATH` supplies project exceptions, one term per line,
ignoring blank lines and lines beginning with `#` after trimming. The document's
`unslop_allow` front-matter field supplies additional exceptions as a list of
nonempty strings. Other types are errors. Both sources use trimmed,
case-insensitive exact-term matching; document exceptions apply only to that
document. Missing project files and malformed front matter are input errors.

The example exits 0 without findings, 1 with findings, and 2 on errors. It does
not register a built-in rule or change the main CLI configuration. Its unit tests
cover combined exceptions, document isolation, word boundaries, decoded source
locations, prose exclusions, and invalid metadata.

## Path-scoped overrides

Configuration accepts an optional ordered `overrides` array. Each entry requires
nonempty `files` and a `rules` object, and may supply `excluded_files`. Both
pattern fields contain arrays of strings. Unknown entry fields fail validation.
Provider settings cannot be overridden per file.

Patterns use `globset` with literal separators and no backslash escaping. They
are case-sensitive and relative to the configuration directory. `*` and `?`
do not cross `/`; `**` supports recursive matching, including zero intermediate
directories in `docs/**/*.md`. Character classes and brace alternatives use
`globset` syntax. Empty patterns, leading `/`, backslashes, and `.` or `..` path
components are rejected. Input paths are made absolute and normalized lexically;
symlinks are not resolved. Files outside the configuration directory receive base
rules only. Stdin has no path and receives base rules only.

An override matches when at least one include pattern matches and no exclusion
matches. Exclusions affect that entry only. Apply matching entries in array order.
Within a rule, supplied common controls replace earlier values independently.
A supplied `options` object replaces the entire previous options object; omitted
or null values inherit. Option fields are never merged individually. A newly introduced rule defaults
to enabled and must supply its required options.

Validate base rules and every override before checking input. Each override must
be valid when applied to base rules alone, including disabled rules. Invalid
patterns, unknown rules, invalid schemas, and invalid limits fail even if the
override matches no input. An override cannot rely on an earlier override to
supply a required option. Effective combinations are also validated. Explicit
rule selection retains the existing strict semantics for each input: an unknown,
unconfigured, or disabled selection fails rather than enabling that rule.

`Config::select` retains base-only selection. `Config::compile` validates all
entries and compiles patterns against an absolute configuration directory.
It compiles each distinct schema once and shares its validator across inputs.
`ScopedConfig::select` resolves rules for an absolute path or `None` for stdin.
A caller must rebuild its configuration when options change. This does not add
general front-matter rule overrides; the standalone vocabulary example owns its
own document allowlist convention.

### Precedents and rationale

[ESLint flat config](https://eslint.org/docs/latest/use/configure/configuration-files#cascading-configuration-objects)
uses ordered objects selected by file patterns. We adopt that ordering so a later
entry can refine an earlier one. Common controls inherit independently; a supplied options object replaces its predecessor;
we do not copy ESLint's severity-array representation.
[ESLint rule configuration](https://eslint.org/docs/latest/use/configure/rules)
also distinguishes changes to severity from changes to options.

[Prettier overrides](https://prettier.io/docs/configuration#configuration-overrides)
provide include patterns, exclusions, and option objects. Our exclusions likewise
restrict an override rather than removing inputs from the run. We require explicit
`**/` for descendant matching so `*.md` has one consistent directory scope.

[Ruff configuration](https://docs.astral.sh/ruff/configuration/)
uses the nearest configuration with explicit parent inheritance.
This implementation reads one selected configuration; it adds neither ancestor
search nor implicit directory merging.
[Quarto metadata](https://quarto.org/docs/projects/quarto-projects.html#shared-metadata)
merges objects and combines arrays across scopes. We replace schema values as a
whole because combining two schemas' fields could produce an unintended validator.
The same whole-object replacement applies to all rule options.

[Configuration tests](../../tests/configuration.rs) cover ordered matching,
exclusions, inheritance, new rules, normalized paths, stdin, outside paths, invalid
unmatched entries, and strict selection. [CLI tests](../../omnicaliber-cli/tests/cli.rs) cover JSON5
discovery, ambiguity, strict JSON, matching from another working directory,
per-input metadata parsing, and avoiding credentials for unmatched remote rules.

## Format-independent prose rules

`omnicaliber/no-em-dash` and `omnicaliber/em-dash-frequency` shall share their detector and policy across
Markdown and HTML through `ProseArtifact` and the shared execution runners. Numeric-range
exceptions shall inspect original source immediately around the mapped dash.
For example, `10&mdash;20` passes, while `1<em>&mdash;</em>2` reports a finding
because markup interrupts source adjacency. This retains Markdown semantics.

Format adapters supply decoded prose, evidence, and parsed comments. Rule
implementations shall not inspect a filename or branch on Markdown versus HTML.
`execution::lint_document_sync` shall add Markdown-specific checks to the
shared prose stages. See the [shared prose contract](prose.md).

## Fact-checking

`omnicaliber/fact-check` shall extract verifiable claims from decoded prose, gate each one
locally, and report a verdict for the claims that clear the gate. It is opt-in,
has `Prose` analysis and `Document` locality, and requires the async runner and a
decision provider. The full contract, including the claim overlay and the egress
gate, is in [fact-checking](fact-checking.md); this section records its rule
surface.

Its `fact_check` option shall carry a `salience_floor` in `[0, 1]` (default
`0.0`), a `verifier` of `jev` (default) or `parallel`, and inclusive
`suitability_threshold` and `verdict_threshold` in `(0, 1]` (default `0.5`), and
a nullable `prior_contradiction_threshold` in `(0, 1]` (default `0.9`).
Validation shall apply to disabled rules, and other rules shall reject the
option. A path override shall replace the whole `fact_check` object. The rule
shall reject schema, length, and frequency settings.

The rule shall report, per claim: a verdict of `supported`, `contradicted`,
`insufficient-evidence`, or `ambiguous`; `withheld-internal` for a claim the gate
judged unverifiable against the open web, which shall never be sent to the
verifier; `skipped-low-salience` for a claim below the floor; and
`retrieval-failure` when the verifier call fails or a grounded verifier returns
no evidence, which shall remain distinct from any verdict. When a claim's
background-knowledge prior meets `prior_contradiction_threshold`, the rule
shall report `prior-contradicted` without a verifier call and say the finding
has no retrieved evidence. A verdict shall carry
the model probability behind its direction as confidence; the non-verdict states
shall carry none. Severity is a single `Info` default applied to every finding by
policy and overridable per rule. With `verifier: parallel`, a verifier verdict
shall ground in web evidence and carry its citations; selecting `parallel` without a
web-grounded provider shall fail fast.

## SVG policies

The four [SVG rules](svg.md) shall be recognized in configuration, overrides,
and CLI selection. They accept only `enabled`; schema and frequency options
shall fail even when disabled. Their locality is `Document`. They require the
SVG runner; Markdown and shared synchronous prose runners shall reject them.
SVG prose shall also support the shared em-dash rules and async `omnicaliber/unslop-jev`.

## HTML SEO rules

These rules shall be opt-in, document-local checks over static HTML. Title and
description elements shall be direct children of the recovered HTML head.
HTML element names, attribute names, and the description `name` value shall
match without ASCII case sensitivity. SVG titles and template content shall
not satisfy these checks.

| Rule                                    | Behavior                                                                                                                    |
| --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `omnicaliber/html-title-required`       | Report an absent title and each title with whitespace-only decoded text.                                                    |
| `omnicaliber/html-title-single`         | Report each additional title.                                                                                               |
| `omnicaliber/html-title-length`         | Report each nonempty title exceeding the configured inclusive `max_chars`.                                                  |
| `omnicaliber/html-description-required` | Report an absent description meta and each description with missing or whitespace-only `content`.                           |
| `omnicaliber/html-description-single`   | Report each additional description meta.                                                                                    |
| `omnicaliber/html-description-length`   | Report each nonempty description exceeding the configured inclusive `max_chars`.                                            |
| `omnicaliber/html-img-alt`              | Report each HTML image without an `alt` attribute, excluding template contents and hidden subtrees. Empty `alt` shall pass. |

Length rules shall require a non-negative integer `max_chars`, including when
disabled. Other rules shall reject that option. HTML rules shall reject `schema`
and `max_per_1000_words`. Path overrides shall replace `max_chars` when supplied
and inherit it when omitted or null. Unknown options and rule IDs shall retain
the existing validation behavior.

The shared `CharacterLimit` policy shall count Unicode scalar values. Its
`Preserve` mode shall count the supplied decoded string unchanged. HTML length
rules configured through JSON shall use `CollapseHtml`, trimming and collapsing
runs of space, tab, LF, CR, and form feed before counting. Other characters,
including nonbreaking spaces and combining marks, shall remain unchanged.
Required-field checks shall separately recognize Unicode whitespace-only text
as empty. Empty values shall not generate length findings.

The [example configuration](../../examples/html-seo.json) sets illustrative
limits of 60 title characters and 160 description characters. These are
editorial policies, not search-engine character limits. The existing finding
and exit-status behavior shall apply to every selected rule, which default to
`warning` severity (see
[Finding severity and confidence](#finding-severity-and-confidence)); this
implementation adds no automatic truncation. A passing run shall make no claim
about search ranking, rendered snippets, HTTP responses, or crawl coverage.

`HtmlRule` shall own HTML policy selection. The HTML adapter shall own structure
and field extraction. `CharacterLimit` shall remain independent of HTML and
source reporting. `Suppressions::from_comments` shall accept an adapter-selected
comment scope over any `TextSource`, without requiring a prose capability.

### Comparison and rationale for HTML rules

Compared on 2026-12-01. These comparisons explain the implemented boundaries;
they do not make the other tools' behavior part of this contract.

| Comparison                                                                                                          | Established approach                                                                                                            | OmniCaliber behavior and tradeoff                                                                                                                                                                                                                                                    |
| ------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [Spectral custom functions](https://github.com/stoplightio/spectral/blob/develop/docs/guides/5-custom-functions.md) | A rule selects values with `given` and applies a reusable function with `then`; functions receive values, options, and context. | HTML extraction supplies decoded `TextField` values with source evidence. `CharacterLimit` separates measurement from extraction and reporting. Selection, presence, and cardinality remain built into the HTML rules, so this implements only part of Spectral's composition model. |
| [HTML-validate rule authoring](https://html-validate.org/dev/writing-rules.html)                                    | Custom rule classes subscribe to parser or DOM events, query elements with selectors, and report through a shared rule context. | `Structure` exposes typed element queries. SEO definitions construct typed HTML evaluators. Generated suite registration exposes new rules without a core configuration or dispatch edit.                                                                                            |
| [HTML-validate reporting](https://html-validate.org/dev/writing-rules.html#error-context)                           | Rule reports can carry diagnostic context, while the engine handles enablement and severity.                                    | HTML checks use the shared findings, suppressions, baselines, exit statuses, and configurable severity (defaulting to `warning`). Findings still have no general related-location collection, which limits duplicate groups across pages.                                            |
| [HTML-validate title length](https://html-validate.org/rules/long-title.html)                                       | The documented example uses a 70-character limit and supports an inclusive `maxlength` option.                                  | Length rules require an explicit inclusive `max_chars`; our example chooses 60 for titles. Neither that threshold nor 160 for descriptions is a search-engine requirement.                                                                                                           |

The reusable boundary is a decoded value plus source evidence, followed by a
policy that measures or validates that value. HTML structure remains
format-specific. This allows titles and descriptions to share measurement
without adding metadata to body prose or changing the existing prose rules.
Source-backed fields and reusable validators follow established patterns; they
are not unique to omnicaliber.

The current rules test whether these boundaries preserve missing, empty, and
multiple values and produce useful diagnostics. They do not yet establish a
complete interface for authoring new rules without changing the core. The
research catalog records broader SEO checks,
and the [HTML comparison](html.md#comparison-with-source-linters-and-page-auditors)
explains parsing and analysis scope.

## Someday

### Composable structural rules

Consider separating field selection from reusable presence, cardinality, and
length validators. Title and description policies could then become small rule
definitions using the same validators. Preserve the distinctions between absent
fields, empty fields, and multiple occurrences, together with their evidence.
This would move rule authoring closer to Spectral's composition model.

External rule registration needs a separate contract before implementation, and
the current SEO rules do not commit the project to that interface. A relationship
selector and cross-artifact related locations now have a contract
(see [ADR 0022](../decisions/0022-relationship-check-contract.md)), though the SEO
rules do not yet use it. Configurable severity is now implemented
(see [Finding severity and confidence](#finding-severity-and-confidence)).

### Structural worker extensions

These are possible extensions to the
[structural worker capabilities](#structural-worker-capabilities), not implemented
behavior or a committed roadmap. Named inputs, policy projections, and one-round
planning have contracts below.

- Add further adapter-supported combinations, such as headings and metadata.
  Define dependency scheduling, completeness for each input, and the effect of
  one failed dependency before combining payloads.
- Add document or record evidence anchors for missing-field findings. An absence
  claim needs a known target and complete extraction of its dependency scope;
  it must not acquire a fabricated field span.
- Extend structured facts to record populations, CSV, and JSONL. Preserve record
  identity, partial parse failures, and per-operand precision. Any skip policy or
  aggregate threshold needs explicit accounting for excluded and failed records.
- Share parsing across different projections, or reuse extraction across runs,
  only with defined invalidation for source, adapter semantics, selectors, and
  dependencies. Measure the benefit before adding persistent storage.
- Add package-part evidence, structural fixes, provider dependencies, or custom
  concept schemas through separate contracts driven by concrete consumers.
  Provider callbacks and cross-artifact graph transfer remain separate work.

These extensions must preserve snapshot identity, host-validated evidence, and
explicit uncertainty. Changes to an existing capability's meaning require a
deliberate contract decision and updates to workers and tests. The
comparison research explains the
tradeoffs behind these choices.

## Rule-testing harness for plugin authors

Plugin authors shall have a host-side harness that drives a worker's `check`
through the real adapter and compares findings against declared cases
([ADR 0012](../decisions/0012-rule-testing-harness.md)). The harness shall be a
language-agnostic driver over the `check` process seam, usable against any rule
language, and shall not bind to any one SDK's test runner.

A case suite is JSON with a `policy` path, the qualified `rule` under test, and
`cases`. Paths resolve relative to the suite file. Each case shall name exactly
one of a `fixture` artifact or inline `text` with a `format` suffix, and shall
carry the complete `expect`ed findings; an empty `expect` asserts silence. Each
expectation is a qualified `finding` id and a `substring`. Loading shall reject a
suite whose rule has no negative (silent) case, a case that sets both or neither
of `fixture`/`text`, and inline `text` without a `format`.

Findings shall be identified by stable rule id plus the substring their span
covers in the original source, never by message text, which may hold
model-generated prose. The harness shall canonicalize findings by source line,
column, rule id, then excerpt before comparison, and shall require an exact
multiset match: every expectation matches a distinct finding and no finding is
left over. A fixture whose adapter or check fails shall fail its case with the
recorded failure detail rather than silently reporting no findings.

The harness shall be reusable from the library (`execution::harness`) and
surfaced as `omnicaliber plugins --test FILE...`, exiting non-zero when any
case fails. It tests a rule in isolation and does not certify policy selection,
applicability, or adapter wiring; the host-side
[contract tests](../../omnicaliber-cli/tests/plugins.rs) remain the integration backstop. No
blessing command is committed. A case may assert autofix output through an
optional `fixed` field (see [Applying fixes](#applying-fixes-adr-0019)), and
record/replay of non-deterministic paid model decisions is
[ADR 0013](../decisions/0013-decision-record-replay.md). The
rule-testing and fixture-harness research
compares the commercial, open-source, and academic prior art.

Evidence: [`src/execution/harness.rs`](../../src/execution/harness.rs),
[`src/plugin_cli.rs`](../../omnicaliber-cli/src/plugin_cli.rs),
[`tests/harness.rs`](../../tests/harness.rs), and the polyglot suites in
[`examples/plugins`](../../examples/plugins/README.md).

## Content splitting and parallel files

File workers shall parse whole inputs before rules select eligible content.
`Occurrence` locality permits independent judgments only with the dependency
context described above. It does not permit parsing arbitrary byte ranges as
standalone documents. Current local checks remain serial within a file.

Sentence judgments for `omnicaliber/unslop-jev` already use a bounded async queue after
prose extraction and suppression filtering. The runner shall combine results
using the whole document's word count and policy. Its `Document` locality
continues to describe the final finding, even though individual sentence
requests can overlap. Neither frequency rule may average independently
computed chunk rates.

### Comparison with other analysis boundaries

| Comparable implementation                                                                                                                                       | Where we match                                                                                                        | Where we differ and why                                                                                                                                                                                                                                                                  |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint file workers](https://eslint.org/blog/2025/08/multithread-linting/)                                                                                     | Use complete files as the default parallel work unit so parsing and rules retain document context.                    | Our semantic runner also overlaps independent sentence requests after parsing. The final frequency judgment remains document-scoped; the smaller request unit does not make the aggregate rule sentence-local.                                                                           |
| [Roslyn incremental member analysis](https://github.com/dotnet/roslyn/blob/main/docs/ide/api-designs/Diagnostic%20Analysis.md#incremental-member-edit-analysis) | Allow smaller analysis units only when their dependencies permit it, with conservative fallback to complete analysis. | Roslyn supports eligible member edits. Our incremental API reuses occurrence judgments with verified source context after full parsing. It does not incrementally parse documents or schedule local occurrences on separate threads.                                                     |
| [Clang-Tidy diff filtering](https://clang.llvm.org/extra/clang-tidy/#running-clang-tidy-on-diff)                                                                | Preserve whole-file analysis where checks need complete context.                                                      | Clang-Tidy's diff script filters diagnostics to changed lines after analysis. Our incremental API returns all current findings, including document aggregates anchored outside the diff. A diff identifies possible reuse; it does not define content chunks or limit reported findings. |

These precedents support separating parsing, independent judgments, and final
aggregation. They do not establish that arbitrary prose chunks are independent.
Keep numeric-range context and suppressions with occurrence checks, and retain
the full denominator and evidence when combining frequency results. See the
[locality contract](#rule-locality-and-incremental-execution) for the current
reuse rules and the [CLI comparison](cli.md#comparison-and-rationale) for file
scheduling and traversal differences.

## Standalone schema validation

`omnicaliber/json-schema` shall require an inline `schema` and reject frequency and HTML
length options. Configuration validation, path overrides, and compiled schema
reuse shall follow the same rules as `omnicaliber/front-matter-schema`. Schema compilation
shall reject invalid schemas and unresolved references without file or HTTP
retrieval. Internal references and draft selection via `$schema` are supported.

`artifacts::structured::StructuredData` shall expose a decoded JSON value and
source locations by JSON Pointer. `rules_standard::evaluation::front_matter::JsonSchema::validate` shall accept any
implementation of that capability. The built-in `Document` shall parse strict
JSON and single-document YAML. Objects, arrays, and scalar roots are supported;
empty YAML is null. YAML keys must be strings, numbers must be finite, and
nesting beyond 128 levels shall fail. JSON retains serde_json's numeric and
nesting limits. JSON5 and TOML input are not supported.

Each violation shall include its instance pointer and a half-open UTF-8 byte
span in the original source. JSON spans cover the complete value, including
quotes or collection delimiters. YAML scalars retain their source envelope;
collections use an empty span at their start, as in front matter. An aliased
collection and its descendants use the alias occurrence as their source envelope. Missing fields
and collection constraints anchor at their parent value. Escaped property names,
array indices, Unicode, CRLF, and YAML aliases shall retain source coordinates.
Unknown pointers fall back to the nearest located ancestor. Findings shall be
sorted by source offset. YAML comments do not define suppression directives.

`omnicaliber/front-matter-schema` shall use the shared compiled `JsonSchema` validator. Front-matter parsing, empty-object semantics, and suppressions remain
unchanged. Rust and the CLI expose standalone validation; the existing Python
and JavaScript Markdown entry points do not parse structured inputs.

Evidence: [structured snapshots](../../src/artifacts/structured.rs),
[schema validation tests](../../tests/json_schema.rs), and
[CLI tests](../../omnicaliber-cli/tests/cli.rs).

Record selection, JSONL schema execution, and field-selected prose follow
[the structured-input contract](structured.md).

## Repeated sentences

The opt-in `omnicaliber/repeated-sentence` rule reports exact repetition in eligible prose.
It splits at `.`, `!`, and `?`, retaining only terminated segments with at least
8 whitespace-separated tokens. It trims the segment, collapses whitespace,
and lowercases Unicode text for comparison. Punctuation remains significant.
Abbreviations and decimals split segments too. This is a mechanical check;
it does not identify paraphrases, repeated claims, or rhetorical roles.

Each later occurrence receives one finding anchored at its first source
fragment. `Finding::related` retains the remaining fragments and every fragment
of the first unsuppressed occurrence. Reporters print these fragments, and
baseline fingerprints include them. A suppressed occurrence neither receives a
finding nor establishes an earlier occurrence. Duplicate rule selections run
once. Locality is `Document`; incremental execution recomputes the comparison.

A finding whose later occurrence maps to a single source span whose bytes are
exactly the matched sentence shall carry an `unsafe` fix (see
[Applying fixes](#applying-fixes-adr-0019)) that deletes that span: removing a
verbatim duplicate loses no information, but automatically deleting prose is
conservatively `unsafe`, applied only on explicit opt-in. A later occurrence
split across markup into several source fragments, or backed by a coarse segment
whose span covers a whole field rather than the match (a YAML block scalar or CSV
cell, which must never be auto-edited), has no exact deletion, so its finding
carries no fix. This is the first built-in rule to declare a fix.

For example, repeating "These eight ordinary words make this sentence long
enough." produces a finding. "Short refrain." repeated twice passes. Code is
excluded according to the adapter's prose scope. Quotations and required
refrains remain eligible and can be suppressed. The rule works through the
shared Rust prose interface, including Markdown, HTML, SVG, and OCR transcripts.
It has no policy options and does not change the default rule selection.

This check implements a narrow, measurable part of the repetition concerns in
the slop survey. The eight-token
minimum is an editorial heuristic to skip short labels, not a validated quality
threshold. Tests cover mapping, near misses, exclusions, suppression, and
relational evidence in [slop tests](../../tests/slop.rs).

## Acronym expansion

The opt-in `omnicaliber/acronym-expansion` rule checks the order of acronyms in
eligible prose. An expansion takes one of two forms:

- One to six words followed by two or more capital letters in parentheses,
  optionally with a plural `s`, as in "Static Analysis Results Interchange
  Format (SARIF)".
- The acronym followed by two to six words in parentheses whose first word
  starts with the acronym's first letter, as in "SARIF (Static Analysis Results
  Interchange Format)". "API (see below)" is not an expansion.

Any other whole word of two or more capitals, optionally plural, is a bare use,
including capitals inside or just before a long form. A capitalized word that
directly follows `[!`, as in a GitHub alert marker such as `[!WARNING]`, is not
an acronym. Emphasis, links, and line breaks around the long form do not matter,
because the rule reads decoded prose. Code is excluded according to the
adapter's prose scope.

The rule evaluates two ordering patterns over the document's prose:

- `expand-before-use`: a bare use with no earlier expansion of the same acronym.
  The message says whether the acronym is expanded later or never.
- `expand-once`: a second or later expansion of the same acronym.

Each acronym receives at most one finding per check, anchored at its first
unsuppressed occurrence. An expansion is anchored at its acronym, not at the
long form. `Finding::related` retains the other occurrences and any further
source fragments of the first. Suppressed occurrences are omitted. A span that
cannot be mapped to source is reported as an error alongside the other
findings.

The prose view holds the whole document, so the trace is complete and a missing
expansion is a definite finding. An inconclusive ordering result is reported as
an error, not dropped. The rule does not support comment bodies, because each
comment is checked as a separate document and an expansion in one comment
would not count for the next. Locality is `Document`.

The heuristics have known limits. The rule does not check that the words spell
the acronym, so a parenthesized acronym after any words, as in "5pm (UTC)",
counts as an expansion. Emphatic capitals such as `NOTE` or `IMPORTANT`, Roman
numerals, and words such as `OK` are reported as bare uses. List these in the
`known` option.

The `known` option lists acronyms that need no expansion, such as `API`. Each
entry must be two or more ASCII capital letters, and the configuration schema
enforces the same pattern. Bare uses of a known acronym are not checked, but a
repeated expansion is. The project enables the rule for its glossary with a
known list in `omnicaliber.json`. The rule is available in the browser. The
playground enables it by default with a known list of common acronyms, such as
`PDF` and `JSON`. Its two acronym examples replace that list to show reported
and clean cases. Tests are in [acronym tests](../../tests/acronym_expansion.rs).

## Email validation rules

The eleven rules in [Email snapshots](email.md#core-rules) shall be registered
for configuration, path overrides, selection and listing. Each accepts only
`enabled`; limits, schema and language options shall fail even for disabled
rules. These policies are opt-in and require the email runner. Shared synchronous
prose rules may run alongside them. The [email profile](../../examples/email.json)
shows the complete selection.

## PDF policies

The four [PDF rules](pdf.md) shall be opt-in, document-local checks available
through configuration, overrides, and `--list-rules`. Their only setting shall
be `enabled`. Shared prose runners shall reject them.

## Worker plugin policy

The host and plugin workers shall communicate through the
[Plugin Communication Protocol](../../UBIQUITOUS_LANGUAGE.md#extension-vocabulary).
The `plugins` CLI workflow shall load explicit JSON policies and manifests for
Plugin Communication Protocol version 1 without publishing packages. Manifest
paths shall resolve relative to the policy; installed packages shall use the same convention through explicit
paths. The host shall not install dependencies or discover packages.

Manifests shall declare identity, exact release version, protocol compatibility,
exports, capabilities, and option schemas. Policies shall pin versions and
select qualified rule IDs explicitly. Unlisted rules shall remain disabled
across upgrades. There shall be no implicit policy bundles. The version-controlled
policy file records bundle selection; package lockfiles record dependencies.

The host shall advertise the range of protocol versions it speaks and negotiate
against it when loading. A policy or manifest declaring a protocol outside that
range shall fail preflight with an error naming the supported range. The host
shall stamp each request with the negotiated protocol and reject any response
whose protocol, identity, or version does not match the loaded manifest. The
protocol version is the rule author's contract version and is independent of the
engine version. The project is experimental: version labels identify the current
contract without promising backward compatibility. Breaking changes shall update
workers, schemas, examples, and tests together. The future evolution concerns in
[ADR 0015](../decisions/0015-protocol-version-negotiation.md) remain design context;
[ADR 0034](../decisions/0034-named-worker-inputs.md) supersedes its requirement to
preserve old interfaces during the experimental phase.

The host shall construct all eight request operations and their capability
payloads with schema-derived Rust types. Operation enums fix request tags;
transport serialization stamps the negotiated version and rejects unsupported
versions. Caller options, report content, and extraction metadata remain open
JSON objects. Missing or invalid prepared fields shall fail dispatch explicitly.
Generated types do not enforce every schema constraint: capability constants,
completeness requirements, and collection limits still rely on preparation checks
and debug schema validation. Projection and planning digests shall retain their
existing inputs. See [typed request serialization](../../src/plugins/requests.rs)
and [prepared capability conversion](../../src/plugins/facts/prepared.rs).

In builds with debug assertions, the host shall validate outgoing worker requests
against the generated protocol schema before sending them. The host shall compile
the validators once and return validation failures as host errors naming the
schema file, instance path, and schema path. Release builds shall omit this
validator. This checks host-authored payloads during integration and CLI tests
without adding validation cost to release builds. See the
[transport serializer](../../src/adapter_process.rs) and its
[validation tests](../../src/adapter_process/request_validation.rs).

Rule options shall replace as whole values in ordered matching path overrides.
Unmentioned rules shall retain their earlier values; null shall disable a rule.
CLI selection shall restrict enabled rules. All schemas and configured options
shall validate before input reads or worker execution, including unmatched
path overrides. Invalid versions, duplicate identities, unknown rules, and
unsupported capabilities or file formats shall fail preflight.

Prose rules using version 1 shall require `prose`. Markdown, HTML, and explicitly
configured UTF-8 adapters shall supply that capability. Adapters shall echo the original
snapshot and provide validated source fragments through `ProseBuilder`.
Prose rules shall return decoded UTF-8 ranges; the host shall capture their original
source evidence, including entities and fragments split across markup. Missing
or invalid mappings shall fail. Adapter interpretation remains trusted; valid
coordinates do not prove correct format semantics. A finding may additionally
carry an optional machine-applicable fix, as specified in
[Applying fixes](#applying-fixes-adr-0019).

The Plugin Communication Protocol shall preserve existing synchronous Rust,
Python, and JavaScript contracts. Workers may await asynchronous work before responding.
Named-input rules may declare the host-managed decision service below.
See the [runtime decision](../decisions/0008-worker-plugins.md),
[authoring guide](../../examples/plugins/README.md),
[loader](../../src/plugins/mod.rs), [runner](../../src/execution/plugins.rs), and
[contract tests](../../omnicaliber-cli/tests/plugins.rs).

### Mixed built-in and worker selection

Worker policies shall accept `omnicaliber/rule-name` entries alongside worker rules.
Built-in options shall use the ordinary Rust rule settings. Root `structured`
settings shall configure built-in structured selection. The `omnicaliber` and retired `builtin` plugin
identities shall be reserved. Base rules shall be followed by ordered matching
path overrides, then an optional CLI subset. Each override replaces the rule's
whole option object. `null` shall disable a rule; a
CLI subset shall not enable disabled rules. Unknown IDs, invalid options, and
unsupported capabilities shall fail before execution. Model-backed built-ins
shall share the host model service with semantic worker checks.

Built-ins shall share suppression consumption in one evaluation pass. Captured
results shall retain qualified identity, severity, confidence, original evidence,
fixes, and dependencies. The library result contract shall be independent of the
worker protocol envelope. See
[ADR 0037](../decisions/0037-shared-run-results-and-baselines.md).

### Structural worker capabilities

A fixed structural export shall require `omnicaliber/fact-inputs@1` and declare a
nonempty `inputs` map. A planning export shall instead require
`omnicaliber/plan-inputs@1` and omit fixed inputs. Unknown names,
versions, combined `requires` entries, and empty requirements shall fail loading. The host shall reject an enabled rule
when the selected adapter lacks its capability, including during planning.
Adapters declaring only `prose` remain prose-only, including explicitly configured
adapters for JSON/YAML extensions. Code-comment adapters may explicitly provide
[`omnicaliber/code-comments@1`](#code-comment-extractor-plugins).

`omnicaliber/headings@1` shall expose the complete native heading sequence for Markdown and
HTML. Each item shall carry its snapshot-local ID, scope, positive rank, and
original UTF-8 envelope. Array order and outline semantics shall follow
[omnicaliber/heading-increment](#heading-increment). Package-part evidence is unsupported.

`omnicaliber/structured-fields@1` shall expose named scalar projections from a single
JSON/YAML root record. Each input's required `fields` map shall associate nonempty
identities with JSONPath expressions. Manifest and policy selectors shall compile during loading,
including disabled exports. Each selector shall yield one scalar or explicit
`missing`; multiple matches and collections shall fail extraction. Explicit null
shall remain `null`. Strings, booleans, and exact decimal spellings shall remain
distinct types. Numeric extraction shall validate the native
[decimal contract](structured.md#code-written-record-checks), with no rounded
fallback. Present fields shall carry original spans, escaped JSON Pointers, and
precision; missing fields shall have no invented evidence. Field-array order
shall have no semantic meaning. CSV, JSONL, and record-population selection are
unsupported by this capability.

The host shall send `check-inputs@1` to structural exports with protocol, export,
options, and an `inputs` map of typed fact payloads. Each payload shall name its
capability, original snapshot, and `complete: true`. A successfully empty heading
sequence is complete; failed extraction shall never become an empty sequence.
Source text and prose are not part of this request. Prose exports use `check`.

A fact payload shall also carry a digest identity over its source role and path,
capability, snapshot,
completeness, and domain payload before adding the identity field. Selectors and
aliases shall participate, so different projections of the same snapshot cannot
reuse each other's results. A structural result shall echo this identity,
capability, and snapshot, including for zero
findings. Each finding shall contain a message and nonempty fact references:
primary first, followed by related evidence. The host shall reject malformed
results, mismatched identities, unknown or absent evidence references, arbitrary
spans, and fixes. It shall resolve accepted references against the supplied facts
and retain structured addresses and coarse precision in report fragments.

Execution shall prepare only selected capabilities. Identical capability and
selector maps shall share extraction, including extraction errors, within one
captured-source evaluation. For fixed exports, predicate options shall not change extraction.
A new source evaluation or fix pass shall start a fresh cache. Different selector
maps may parse independently. Independent successful rules shall retain findings
when another rule fails. Within a structural result with valid envelope identity,
malformed findings and invalid evidence references shall become failures while
valid sibling findings remain reportable. A response with mismatched identity
shall contribute no findings. Any failure shall prevent a clean gate and leave
the affected rule incomplete. Structural workers
shall use the existing timeout, cancellation, process-failure, and response-envelope
checks. Model services require the separate declaration described under
[host-managed decisions](#host-managed-decisions); external graph transfer is unsupported.

Evidence: [fact transport](../../src/plugins/facts.rs),
[execution](../../src/execution/plugins.rs),
[TypeSpec contract](../../schemas/worker-protocol/main.tsp),
[native/worker fixtures](../../tests/worker_facts.rs),
[payload validation](../../tests/worker_protocol.rs), and
[runnable workers](../../examples/plugins/facts.py).

#### Named fact inputs

Each `inputs` entry shall declare a `capability` and, for scalar projections, a
`fields` map. The supported names are `omnicaliber/headings@1`,
`omnicaliber/structured-fields@1`, `omnicaliber/structured-records@1`, and `omnicaliber/code-comments@1`. The `omnicaliber/` namespace belongs to the
host. Unqualified capability names are unsupported.
Input names are local to an export, and fact IDs are local to an input. These
maps shall reject duplicate or invalid names. Disabled exports shall also have
all capabilities and selectors validated.

The host shall preflight every fixed input against its source adapter.
It shall send `check-inputs@1` only to exports opting into
`omnicaliber/fact-inputs@1`. Its `inputs` object shall contain complete typed
payloads in lexical input-name order. Each payload shall carry its namespaced
capability, source role and path, snapshot, completeness, and projection digest. Empty successful
extractions shall remain distinct from unavailable inputs.

The result shall echo an `inputs` map with exactly the supplied names and each
input's identity, capability, and snapshot, even with zero findings. Any mismatch
shall invalidate the whole response. Finding references shall contain `input`,
`identity`, and `fact`. The host shall resolve each reference only against that
input's supplied projection. Invalid references or malformed findings shall fail
that item while preserving valid siblings. No arbitrary spans or fixes are
accepted.

Extraction shall proceed in lexical input-name order and stop that rule on its
first failed dependency, without invoking its worker. Independent rules shall
continue. Within one primary evaluation, identical source roles, paths, snapshots,
capabilities, and selector maps shall share extraction successes and failures,
across input names and exports. Predicate options shall not affect this cache.
The cache shall expire before the next evaluation or fix pass.

The [sale-price example](../../examples/plugins/README.md#sale-price-comparison)
compares two scalar projections with the same local field ID. Comparisons and
combinators remain ordinary worker code. Manifests select inputs; they do not
encode predicates, branching, joins, or provider workflows. Image-caption
relevance needs a future image evidence contract and is described separately in
that example guide.

#### Policy projections

Fixed exports may list scalar input names in `configurable_inputs`. Names shall
be unique and refer to declared scalar inputs. Manifest `fields` provide defaults
and define the required aliases. Policy `projections` maps qualified rule IDs to
input names and complete replacement selector maps. Overrides shall preserve the
exact alias set and may change only allowlisted inputs. Unknown inputs, changed
aliases, invalid selectors, and overrides on prose or planning exports shall fail
loading, including for disabled rules.

File overrides may supply `projections` alongside `rules`. Matching overrides
replace each mentioned rule's projection configuration in order; omitted rules
retain their earlier configuration. Unmentioned inputs use manifest defaults.
Predicate `options` remain separate. The resolved selectors and aliases shall
participate in projection identity and extraction cache keys. Inspect output shall
include the effective projection overrides without reading sources or running
workers. The configured-date example checks campaign JSON and subscription YAML
with one installed export.

#### Bounded worker planning

A planning export shall receive exactly one `plan-inputs@1` request per selected
source evaluation before extraction. The manifest requirement negotiates this
operation; fixed exports retain their current callback. The request shall contain
validated predicate options, the captured snapshot, a request digest, capability
descriptions, available named sources with paths and capabilities, and limits.
Each primary capability description shall state whether the
selected adapter supports it. Advertising a vocabulary does not imply support
for the current source. Adapters declaring only `prose` shall advertise no
structural support. Code-comment adapters shall advertise their declared capability. Planning receives no source contents or extracted facts.

The worker shall echo `request_identity` and return a `requests` array containing
`name`, optional `source` (default `primary`), `capability`, and `fields` for each
required input. Record projections shall also supply `records`, a JSONPath whose
matches define the selected records. The host shall reject
unknown versions, malformed selectors, unsupported adapters, duplicate names or
JSON object keys, invalid names, empty plans, and unknown result properties.
Validation of the entire plan shall finish before extraction starts.
All fact requests shall fit 32 inputs, 128 total scalar fields, 16384 total selector
bytes, and 64 bytes per input, source, or field name. Source captures shall obey the configured source-memory budget below. Planning
and all fact-evaluation requests, stdout, and stderr shall each fit 8 MiB.
Workers remain trusted local executables, not sandboxed processes.

The request digest shall cover the operation, protocol, export, options, snapshot,
capability descriptions, named source paths and capabilities, and limits. The resolved plan digest shall cover that
request digest and the validated input map in lexical name order. Planned
`check-inputs@1` requests and results shall carry this digest as `plan`, in addition
to each input's projection identity and snapshot. A missing or stale plan digest
shall invalidate the result, including an otherwise empty success. Fixed results
shall omit `plan`. The host shall validate evidence against the resolved inputs.
Identical projections may share cached extraction across fixed and planned rules;
plan identity remains separate from projection identity.

Each callback shall use the policy timeout and cancellation signal. Timeout,
cancellation, malformed responses, failed planning, unsupported requests, and
failed extraction shall leave the rule incomplete with an error gate. The host
shall not evaluate a failed plan or substitute empty facts for a failed required
input. Cancellation shall be checked between extractions and before evaluation.
Independent rules shall retain valid findings; a valid result envelope shall also
retain valid findings alongside invalid sibling references. A structural result
may include an `errors` array of evaluation-failure messages. Each entry shall
leave the rule incomplete with an error gate while preserving valid findings.
Absent or empty `errors` shall add no failures; identity validation shall still
apply to the entire result. An unavailable scalar
remains `missing`, with no invented evidence; the example workers reject missing
required operands.

`--plan` and `--inspect` shall not invoke planning workers. They show declared
configuration and adapter capabilities; dynamic dependencies remain unresolved
until execution. Planning shall not iterate, inspect facts and request more,
fetch external artifacts, or schedule provider dependencies. These extensions
need separate budgets, termination, snapshot consistency, dependency accounting,
and completeness contracts before implementation.

Evidence: [planning and resolution](../../src/plugins/planning.rs),
[wire validation](../../src/adapter_process/json.rs),
[contract tests](../../tests/worker_facts.rs), and
[domain workers](../../examples/plugins/planning.py).

#### Code analysis over captured sources

A JSON code inventory shall map portable relative file paths to named policy
source roles and may declare terminal dependency boundaries. It shall contain
1–512 files. Policy `code_extractor` shall select one adapter and its options.
The adapter shall provide `omnicaliber/code-dependencies@1` or
`omnicaliber/code-diagnostics@1`. These capabilities shall use the same source
capture, evidence, evaluation identity, and outcome contracts as other facts.

The host shall send captured contents to the extractor. It shall validate the
request identity, producer identity, captured-file accounting, and original
UTF-8 byte spans before exposing evidence. Graphs shall have unique node IDs,
known edge endpoints, and captured source files for module nodes. Unresolved
nodes and extraction failures shall remain visible alongside valid findings.
Graphs shall contain at most 10,000 nodes and 50,000 imports.

Dependency facts shall distinguish runtime and type-only edges. The ownership
worker shall report a runtime path from a declared root to a forbidden module.
An absent root shall fail evaluation. Explicit terminals and standard-library
modules shall bound traversal; the check shall not claim to inspect their
implementation. Dynamic loading outside the adapter's supported static syntax
shall make evaluation incomplete when detected.

Diagnostic facts shall preserve the scanner's stated coverage and each located
message. Cargo-pup shall supply named `pup.ron` diagnostics for the selected
library and Cargo feature configuration. It shall not claim graph completeness.
Compiler errors, timeout, and missing completion output shall fail evaluation
while preserving valid ownership diagnostics.

Each run shall recapture the inventory and its sources. Evaluation metadata shall
include capture snapshots, adapter selection, producer, and terminal boundaries
where applicable. Persistent graph reuse is outside this contract.

Evidence: [host validation](../../src/plugins/code_dependencies.rs),
[adapter scope and dogfooding](../../plugins/dependencies/README.md), and
[host contract tests](../../tests/code_dependencies.rs).

#### Separate local sources

Policy `sources` shall map at most 512 named roles to local paths, resolved relative
to the policy directory. Role names shall be valid identities of at most 64 bytes;
`primary` is reserved for the current selected artifact. A fixed or planned input's
`source` defaults to `primary`. Unknown roles and unsupported source capabilities
shall fail before extraction. Policy projection overrides change selectors only.

The host shall capture reference files before invoking workers. Each primary
artifact shall be captured when its bounded evaluation slot starts. Captured text
shall be shared by reference and shall remain stable through evaluation even if
its original path changes. This does not promise an atomic snapshot across files.
Business freshness and identity checks remain explicit rule predicates. Adapter
selection shall use the declared locator, including its extension; resolving
symlinks for capture identity shall not change the selected parser.

Policy `jobs` shall default to four and accept 1–16. Independent primary artifacts
shall run concurrently up to this limit, with sequential rule callbacks inside
each artifact and reports in caller input order. Completing an artifact shall
release its primary source buffer and projection cache. The cumulative size of
project inputs shall not be subject to the active-buffer limit.

Policy `source_memory_mib` shall default to 256 and accept positive values that
fit the platform address space. Shared references and active primary buffers
shall consume this pool in whole MiB rounded up per capture. A primary shall
reserve its capacity before reading, wait cancellably for capacity occupied by
other primaries, and release capacity after its buffers and facts are dropped.
An input that cannot fit with the shared references shall fail without waiting.
Growth beyond reserved capacity during reading shall fail. There shall be no
fixed 1 MiB source-file limit; large sources may supply small projections.

JSON-LD (`.jsonld`) shall use the JSON scalar adapter without remote context
fetching, RDF expansion, or graph-wide completeness claims.

Each evaluation's fact cache shall fit 16 MiB of serialized payloads, and one
scalar projection shall select at most 1 MiB of spans, counting duplicates.
One rule response shall retain at most 8 MiB of evidence excerpts. Limits shall
produce explicit failures, preserving independent successes. These limits exclude
parser/object overhead and do not constrain trusted workers' process memory.
The whole-run report retains output metadata and excerpts proportional to results.

Each report artifact shall retain `inputs` keyed by rule and input name, including
clean checks and capture failures after dependency planning. Each dependency shall
carry source role, path, captured snapshot or capture error. A failed plan has no
resolved dependency set. Evidence fragments shall carry their source role and
original path; locations and excerpts shall use that source's captured bytes.
Unexecuted planning shall read no artifact contents and leave dependencies unresolved.

See [ADR 0036](../decisions/0036-multi-artifact-worker-sources.md) for alternatives,
resource accounting, and comparisons with Clang, rust-analyzer, Pants, and Bazel.

#### Known limitations

- Named inputs can combine projections from separate local sources. Each source
  must support its requested capability. Prose cannot be a named input. The host
  has no public registry for arbitrary fact schemas or chains of semantic providers.
- Scalar extraction covers named selections from one JSON/YAML root record.
  Completeness applies to those selections, not an entire dataset. Collections,
  multiple distinct matches, CSV/JSONL populations, and aggregate acceptance
  thresholds are outside this capability.
- Workers can report only evidence attached to supplied, present facts. A
  `missing` field has no reportable anchor, and structural findings cannot carry
  arbitrary locations or fixes. The example date worker treats missing and null
  operands as errors; it does not implement the native rule's skip options.
- Projection reuse lasts for one primary evaluation. Reference source buffers are
  shared across concurrent evaluations, but derived projections are not. Different
  projections may parse separately. There is no persistent cache or incremental
  invalidation.
- Heading facts use the native Markdown/HTML eligibility rules and UTF-8 source
  envelopes. They do not represent a rendered accessibility tree or package-part
  coordinates. Custom prose adapters cannot supply native heading or scalar
  capabilities. Code-comment adapters have a separate extraction contract.

Possible extensions and the contracts they would need are listed under
[Someday: structural worker extensions](#structural-worker-extensions).

## Applying fixes (ADR 0019)

A finding may carry an optional `fix`: a `safety` tier and an ordered list of
`edits`, each replacing a half-open UTF-8 source byte range. The `fix` field is an
additive, optional protocol extension, so a rule that only diagnoses is unchanged
and a host that ignores fixes still reports the finding. Safety is one of `safe`,
`unsafe`, or `display`, orthogonal to severity and confidence: `safe` is applied
by default, `unsafe` only on explicit opt-in, and `display` is shown but never
applied automatically.

Edits shall address original source bytes, never decoded or normalized prose
offsets. A worker emits edits in the analyzed representation's coordinates; the
host shall remap each to a byte-exact source range and shall drop the fix,
keeping the finding, when an edit has no such target. A zero-width (insertion)
edit maps to a source point through an adjacent literal fragment and is dropped
when the point lies inside a decoded entity or escape, which has no interior byte
mapping. A non-literal fragment maps only when the edit covers it whole; an edit
landing part-way into one is dropped rather than widened to the fragment's whole
source envelope. A fix is atomic: its own edits shall not overlap.

`omnicaliber plugins --fix` shall apply the safe tier and rewrite changed files
in place; `--unsafe-fixes` shall additionally apply the unsafe tier; and
`--fix-dry-run` shall print a diff and write nothing. `--unsafe-fixes` without
`--fix` or `--fix-dry-run` shall be rejected. A run shall gate fixes to the
requested tier, accept non-overlapping fixes in source order with the lowest
offset winning a conflict, defer the rest, and apply accepted edits highest-offset
first so no splice invalidates a pending offset. Conflicting fixes with the same
lowest offset retain input order. Insertions at either boundary
of a replacement are accepted; insertions strictly inside it conflict. At a
shared start, the replacement shall apply before the insertions. Multiple
insertions at the same offset shall appear in reverse acceptance order, including
within an atomic fix. These rules apply regardless of the inserted text's UTF-8
width or the input order of an insertion and replacement.
Applying produces a new source;
the host shall re-check it and iterate to a fixed point, capped at ten passes and
stopping on a repeated source state. The findings surviving on the final source
are the result; a fixed finding shall not fail the run.

The testing harness shall accept an optional `fixed` field on a case: the expected
source after the rule's fixes reach a fixed point. When set, the harness shall
apply the rule's safe and unsafe fixes, and shall fail the case unless the result
equals `fixed`, the loop converged, and no finding survives on the fixed source.

### Conflict-policy rationale

Edits address an immutable source snapshot. Keeping half-open ranges lets an
insertion at a replacement boundary compose with the replacement without changing
which original bytes either edit addresses. Replacement-before-insertion at a
shared start preserves that invariant during end-to-start application. The
lexicographic `(start, end)` ordering is a total order; it avoids rule-specific
pairwise priorities, which caused a non-transitive comparator panic in
[Ruff #12469](https://github.com/astral-sh/ruff/issues/12469).

The competitor comparison
records the source revisions, release history, and limitations behind these choices:

| Approach                                                                                                                                         | Decision and reason                                                                                                                                                                                                                            |
| ------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rustfix permits insertions at replacement boundaries and assembles output from original bytes.                                                   | Adopt the boundary semantics. OmniCaliber uses end-to-start splicing with a defined equal-start order to preserve the same original-source invariant.                                                                                          |
| Ruff and ESLint defer separate fixes whose ranges merely touch.                                                                                  | Reject that stricter predicate here. It would defer mechanically compatible boundary edits and adjacent replacements. It also would not establish semantic independence for disjoint edits.                                                    |
| Rustfix rolls back a whole suggestion on conflict; ESLint combines a diagnostic's edits into one replacement.                                    | Preserve atomic fixes. One conflicting edit defers the entire fix; accepting only its other edits could leave a partial rename or other incomplete transformation.                                                                             |
| ESLint's replacement envelope, Ruff isolation groups, and RuboCop incompatible-cop declarations prevent some conflicts beyond overlapping bytes. | Do not infer these scopes from byte ranges. They need explicit semantic information that the current edit contract does not carry. Rule authors must supply self-contained fixes and use the appropriate safety tier.                          |
| LLVM merges supported order-independent overlaps; RuboCop composes some deletions and wraps.                                                     | Reject general overlap merging. OmniCaliber's replacement strings carry no proof that competing transformations commute or preserve meaning. Defer a conflicting fix and reevaluate the changed source instead.                                |
| Rustfix rejects competing same-point insertions; RuboCop defines order-sensitive composition for repeated wraps.                                 | Retain explicit reverse-acceptance ordering for same-point insertions. Repeated inserted text can be intentional; the engine shall not silently deduplicate it. Producers that require a particular combined string should emit one insertion. |

The bounded reanalysis loop follows the common Ruff, ESLint, RuboCop, and Cargo
pattern of applying a compatible subset and reevaluating the result. Both the
pass cap and repeated-state detection remain necessary: oscillation repeats a
state, while a faulty rule can grow the source indefinitely without repeating.
Safety-tier admission precedes conflict selection. Mechanical compatibility does
not establish that a fix preserves meaning, as the RuboCop and Ruff safety-default
reversals in the comparison demonstrate.

CLI writes follow the [guarded fix writeback contract](cli.md#fix-writeback).

The deterministic engine runs on both the worker surface and the built-in `check`
command. Built-in rules may declare a fix on their domain `Finding`
(`omnicaliber/repeated-sentence` is the first; see [Repeated sentences](#repeated-sentences)).
On the `check` command, `--fix`, `--unsafe-fixes`, and `--fix-dry-run` reach the
surface that carries baselines and suppressions; that interaction is specified
under
[Autofix interaction](finding-management.md#autofix-interaction). The read-only
[MCP `fix` tool](mcp.md#fix) returns proposed content for an agent to review and
apply. Native model-generated suggestions follow the separate
[review-only proposal contract](finding-management.md#model-generated-suggestions).
The main CLI and MCP do not yet request generation. Evidence:
[`src/execution/fix.rs`](../../src/execution/fix.rs),
[`src/execution/plugins.rs`](../../src/execution/plugins.rs),
[`src/plugin_cli.rs`](../../omnicaliber-cli/src/plugin_cli.rs),
[`src/main.rs`](../../omnicaliber-cli/src/main.rs), the
[protocol schema](../../schemas/worker-protocol/main.tsp), and the
[`phrases-fix` suite](../../examples/plugins/phrases-fix.cases.json). The
autofix survey compares the
prior art.

## Preferred terminology

The opt-in `omnicaliber/preferred-terms` rule evaluates explicit disallowed-to-preferred
literal mappings over the eligible prose selected by its policy. The compiled-in
`rules-unslop` crate owns its definition, options, identity, and evaluation.
Markdown and HTML share the evaluator and retain their existing exclusions.
Other prose adapters can report findings but must opt in to replacement encoding
before this rule offers edits.

Configure `options.terms` as an object mapping strings to strings.
`case_sensitive` defaults to false and uses Unicode simple case folding.
`whole_words` defaults to true and requires Unicode regex word boundaries at
both ends. Regex word characters include letters, numbers, combining marks,
and underscore. Hyphens and apostrophes are boundaries. With `whole_words: false`, substrings match. Terms and replacements are literal, with no regex
expansion, Unicode normalization, whitespace collapsing, or case transfer.
Multiword terms require the configured spacing, including any separators that
the prose adapter inserts.

`scope` optionally selects structural regions using the shared
[prose scope contract](prose.md#structural-occurrence-selection).
For example, `"scope": {"exclude": ["quotation", {"section": "Technical definitions"}]}`
exempts quotations and that named section with its nested subsections. Scope
selection runs before overlap resolution and fix construction. It does not
change whole-word boundaries or remove surrounding read-only context.

`allow` exempts exact mapping keys under the configured case policy. It does
not exempt longer phrases containing a key. Allowlisting removes that mapping
before overlap selection. Matches select the earliest start, then the longest
match at that start; later overlapping matches are discarded. Suppressions
apply to the first original source fragment after overlap selection.

Empty maps, blank keys or replacements, blank allow entries, and keys equivalent
under the case policy are configuration errors. A replacement that matches any
active key is also an error. This rejects chains, self-replacements, and cycles;
policies must map directly to their final wording. Validation applies to disabled
rules too. Path overrides replace the entire `options` object. Rule
selection, severity, and suppression use the normal rule configuration contract.

Every finding names the preferred wording. An `unsafe` fix is attached only when
`ProseView::edit_target` maps the complete match to one exact contiguous source
target and the adapter approves the replacement. Markdown and HTML currently
approve nonempty Unicode alphanumeric text with internal ASCII spaces and no
leading or trailing spaces. Punctuation and newlines remain diagnostic-only.
Adapters validate eligible edits as one batch, reparsing once and requiring
exactly the expected decoded prose. Markdown also preserves all non-text syntax
nodes, including resolved link and image targets and reference labels. This
rejects changes to autolinks, shortcut references, and list markers. If the batch
fails validation, all its candidate fixes are omitted; findings remain.
An approved batch is one atomic multi-edit fix attached to its first eligible
finding. Other findings keep their wording suggestions without duplicate fixes.
When the fix contains several edits, its finding explicitly describes that
scope. Selecting a quick fix or resolving a conflict must never split the batch. Complete entity spellings
can be replaced; partial entities and words split across formatting cannot.
Coarse or unsupported adapters retain findings without edits. The unsafe tier
requires explicit opt-in because terminology changes can alter meaning.
Suppressed findings carry no edit. The existing fix loop reparses and rechecks
the resulting document and guards against contextual non-convergence.

Evidence: [policy validation](../../rules-unslop/src/preferred_terms.rs),
[evaluation](../../rules-unslop/src/preferred_terms.rs),
[adapter opt-in](../../src/artifacts/text.rs),
[behavior tests](../../tests/preferred_terms.rs), and
[example policy](../../examples/preferred-terms.json).

## Heading increment

`omnicaliber/heading-increment` is an opt-in synchronous rule for Markdown and static HTML,
also available through the asynchronous Markdown runner. It reports an increase
of more than one rank between consecutive eligible headings in the same scope.
The first heading may have any positive rank. Empty documents, equal ranks, and
decreases pass. Every heading updates the previous rank, even when its own
increase was invalid: `1, 3, 3` yields one finding, and `1, 4, 2, 4` yields two.
This rule does not require a level-1 title or limit the number of level-1 headings.
It offers no automatic renumbering.

The shared native contract supplies an original snapshot identity and ordered
heading facts. Each fact has a unique opaque ID, positive rank, scope ID, and
original evidence. IDs are local to that immutable snapshot and are not stable
across edits. Vector order is document order. A new scope starts with no previous
heading; returning to an existing scope resumes its previous rank. A reset uses
a fresh scope ID. The two shipped adapters use one scope for the whole document.

Markdown includes CommonMark ATX and Setext headings, including headings inside
lists and block quotes. Code and raw HTML do not supply headings. Recognized front matter is excluded
when using `parse_with_front_matter`, as the CLI does; plain `parse` retains
CommonMark interpretation of the entire source.
A front-matter title does not seed an implicit level-1 heading. Heading evidence
is the original parsed heading envelope, including its markup.

HTML includes HTML-namespace `h1` through `h6` in recovered tree order, which can
differ from source order after parser repair. Template content and elements with
an HTML `hidden` attribute on themselves or an ancestor are excluded. Empty
headings still contribute rank. `section`, `article`, dialogs, and other
containers do not reset the sequence. ARIA heading roles and `aria-level` do not
supply or override ranks. CSS and `aria-hidden` do not filter headings. This is a
static structural check, not a computed accessibility-tree check. Evidence is the
original element envelope; missing evidence fails extraction.

A complete empty sequence is distinct from unsupported or incomplete extraction.
The latter return errors before adjacency evaluation and cannot count as clean
results. Custom adapters must validate original source envelopes and declare
complete coverage of their eligibility contract. Partial selections cannot bridge
missing headings. Suppressions hide findings after evaluation and leave heading
context intact. Findings highlight the offending heading and include the previous
heading as related evidence. Selecting the rule in a prose-only runner fails.

Package evidence can carry a member name and structural selector under the
original binary snapshot digest. The native evaluator preserves those witnesses
without requiring UTF-8 text. This does not implement DOCX text parsing or binary
finding rendering. The separate [DOCX extraction adapter](docx.md) provides
derived text without original heading evidence. Package-part worker serialization
remains outside this contract; see [ADR 0031](../decisions/0031-shared-heading-facts.md).

Implementation: [facts](../../src/artifacts/headings.rs),
[policy](../../rules-standard/src/evaluation/headings.rs),
[Markdown extraction](../../src/artifacts/markdown/mod.rs),
[HTML extraction](../../src/artifacts/html.rs).
Acceptance tests: [heading behavior and evidence](../../tests/headings.rs).

The repository enables this rule at error severity in its `**/*.md` override.
The project's self-lint checks its Markdown with the existing fixture/vendor
exclusions and no heading baseline entries. The
[example configuration](../../examples/heading-increment.json) runs against
[Markdown](../../examples/heading-increment.md) and
[HTML](../../examples/heading-increment.html) versions of the same passing outline.

### Host-managed decisions

Named-input rules may declare `services: ["omnicaliber/decisions@1"]` in their
manifest. Unknown services and service declarations on prose-only rules shall
fail preflight. Planning and inspection shall execute no model calls and require
no provider configuration. Input-planning callbacks shall have no model service.

During `check-inputs@1`, a semantic worker shall read the initial request as one
JSON line. It may write `decide@1` requests with a unique string `id`, text
`state`, and `questions`, a map of names to yes/no instructions. The host shall
reply with the same ID and either `result: {model, answers}` or `error`.
Probabilities shall be finite and within `[0, 1]`. The host shall accept 1 to 64
nonblank questions, at most 1,024 callbacks, and IDs of 1 to 128 bytes. Callbacks
shall be sequential. After the last reply, the worker shall write its ordinary
result envelope as one line and exit successfully.

The host shall attribute each request to the selected qualified rule and all
captured named inputs, including source role, path, digest, and byte length.
Workers shall not supply billing identity, provider credentials, or model
selection. Built-ins shall carry qualified rule and primary snapshot attribution.
Both kinds of check shall use one shared provider, account, cache, cooldown, and
concurrency limit. Service setup shall reject clients with an attached verifier
before execution; separately configured verifier clients are unsupported. Admission and uncertainty follow the
[accounting contract](accounting.md#semantic-worker-calls).

The total worker deadline shall include provider queueing, retries, and pipe I/O.
Timeout and cancellation shall stop waiting and terminate the direct worker.
A failed callback shall make the check incomplete even if the worker ignores its
error reply. Valid findings in a final result shall survive callback failures.
An invalid envelope, process failure, or missing final response shall fail that
check; independent checks shall retain their results. Early exits and protocol
failures shall retain captured stderr in the failure diagnostic, subject to the
8 MiB stderr limit. A protocol failure shall terminate the direct worker before
waiting for its remaining diagnostics. Workers shall report
unresolved semantic judgments through result `errors`, never a successful empty
result.

The sales-proposal example shall validate product and plan identities before
requesting judgments. A clear contradiction shall produce a finding with both
claim and catalog evidence. Support shall produce no finding. Missing evidence,
ambiguous probabilities, and conflicting answers shall leave the check incomplete.
The example's 0.9/0.1 thresholds are provisional and have no measured accuracy
claim. Host-managed accounting covers only calls through this service; trusted
workers retain ambient environment and network access.

Evidence: [ADR 0038](../decisions/0038-host-managed-worker-decisions.md),
[protocol](../../schemas/worker-protocol/main.tsp),
[example](../../examples/plugins/proposal.py), and
[offline regressions](../../tests/worker_models.rs).

## Documentation policies

`documentation` and `omnicaliber/documentation-jev` accept a `documentation` policy object.
Both require `edition`, `document_type`, and `mode`. Configuration validates
these options even when the rule is disabled. Overrides replace the whole
policy object. Other rules reject this option. Both rules require Markdown
input and use document locality.

The local rule needs no provider. The semantic rule requires the async runner
and the shared decision provider. Unsupported adapters reject selection.
The documentation specification
defines supported checks, exceptions, vocabulary provenance, and omissions.
The [example](../../examples/documentation.json) enables the local rule.
A successful selected check does not certify full standard conformance.

## Code comment extractor plugins

An adapter declaring `provides: ["prose", "omnicaliber/code-comments@1"]`
shall receive `extract-comments@1` requests with original UTF-8 source, options,
and snapshot identity. Its response shall echo the snapshot and return ordered
comment envelopes, literal body fragments, optional syntax-context spans,
documentation flags, context completeness, and extraction errors. The host shall
reject invalid UTF-8 ranges, overlapping comments, fragments outside their
comment, nonliteral text, and complete context without a context span.

Fixed and planned worker inputs may request `omnicaliber/code-comments@1`
without field selectors. The host shall supply comment text and context read
from the captured source, opaque evidence IDs for both, extraction errors, and
snapshot and projection identities. Rules may use the existing host decision
service. Repeated comment projections within one artifact run shall reuse their
extraction. Requests and responses shall be capped at 8 MiB; retained comment
extractions shall have a separate 16 MiB per-artifact cache limit. Errors shall remain errors even if a worker returns no findings and
omits the extraction errors. Valid sibling findings shall remain reportable.

Built-in prose and URL-reachability rules shall run on each comment body as
Markdown, with findings mapped to the original code file. Measurement denominators
and suppressions shall be local to the comment body. Fixes shall be removed.
The reference-aware library runner shall accept `CommentReferences`, containing
an explicit inventory, code-file target, and optional documentation resolver.
Ordinary comments shall use source-relative file and symbolic reference resolution.
Documentation file links shall require renderer-aware resolution and shall never
be treated as source-relative paths by default. Unavailable resolution shall
remain incomplete. A supplied documentation resolver shall verify coverage for
bodies containing possible links, including unresolved shortcut syntax. Rustdoc
symbol destinations containing `::` shall be offered to this resolver rather
than discarded as external URL schemes. The project Rustdoc adapter shall bind
comments to compiler declaration spans and verify original comment ranges and
source digests. Matching text in another declaration shall not establish
coverage. Source lint allowances shall not disable the compiler's unresolved
intra-doc-link checks. The project's documentation policy shall resolve `.md`
links relative to the source file against the current checkout. This does not
claim that a generated HTML site publishes those documents. Other rendered paths
shall remain incomplete without a rendered-document inventory.
Metadata, heading, structured, and omnicaliber/fact-check
overlay rules shall fail explicitly, including on files without comments.

The bundled Tree-sitter plugin supports Rust, JavaScript, TypeScript, JSX, and
TSX. It groups adjacent standalone line comments of the same documentation kind, strips
comment delimiters and block-comment stars, and selects bounded nearby syntax.
Syntax association does not establish semantic ownership. Context truncation,
parse errors, unsupported languages, and missing context shall remain explicit.
The example semantic policies shall treat uncertain or insufficient evidence as
incomplete evaluation. The project calibration shall report labeled outcomes separately from broader
accuracy claims. Semantic checks shall remain informational and outside the required gate for now.
Refinement shall use project findings and reviewer feedback, adding regression
examples as issues arise, without a fixed dataset or benchmark prerequisite.

Evidence: [extractor guide](../../plugins/tree-sitter/README.md),
[host validation](../../src/plugins/comments.rs),
[comment runner](../../src/execution/comments.rs), and
[integration tests](../../tests/code_comments.rs).

## Managed inventory inputs

A named `omnicaliber/relationships@1` input selects a JSON inventory through
`graph.scope` and `graph.kinds`. The host requires an exact scope match and
registered kinds. Policy `relationship_declarations` authorizes producer namespaces
and contracts; inventory declarations must match those registrations exactly.
Planning can request the same bounded input. Workers traverse the supplied nodes
and edge occurrences in ordinary code.

The inventory contains `scope`, `complete`, `declarations`, `requirements`,
`verifications`, and `links`. Requirements have unique `id` strings. Verifications
have unique IDs, a literal `approved` boolean, and a `reviewer` string. A link names
`verification`, `requirement`, and `kind`. Record and link JSON Pointers ground
assertions in the immutable inventory capture. Validation establishes provenance;
it does not establish that a real-world approval occurred.

The reader admits at most 10,000 nodes, 50,000 links, 128 declarations, and 8 MiB
of inventory bytes. Existing wire and fact-cache limits also apply. Duplicate
edge occurrences remain distinct. Unknown endpoints produce failed target outcomes
and invalidate absence coverage for the affected requirement. Independent targets
retain their own `absence_complete` status. An explicitly incomplete inventory
cannot authorize an absence finding for any target.

`InputsChecked.outcomes` carries input-qualified failed or inconclusive targets,
projection identities, and nonempty reasons. The host validates target attribution,
retains valid sibling findings, and marks the rule incomplete. Host extraction
failures survive an empty worker response. Reports retain these outcomes in each
artifact's `outcomes` array.

[The coverage worker](../../examples/plugins/coverage.py) counts distinct approved
reviewers. [Integration tests](../../tests/worker_facts.rs) exercise its findings,
uncertainty, and host-owned failures through the worker and report path.

## Named mapped prose

Native Rust rules can request the same captured mapped prose through
`Host::prepare_prose_check`. The [native evidence contract](evidence.md#native-managed-prose)
owns its typed references, grounding, and completion behavior. The
[native authoring example](../../examples/native/README.md) compares statements
with separately captured reference text.

`omnicaliber/mapped-prose@1` supplies native segments from DOCX, PDF, audio, or
plain `.txt` sources. Policy `prose_extractors` selects `docx`, `pdf`, and `audio`
commands relative to the policy directory or by absolute path. Only audio accepts
an optional `language`. The host uses Xberg for DOCX, Poppler for PDF, and the
existing transcription command contract for audio. Unsupported formats fail
preflight; a missing or failed executable fails the dependent check.

Each input carries original and representation digests, extraction settings,
executable digest, provider identity, segments, coverage, and target outcomes.
The host checks that the executable did not change during extraction. Workers
may return an optional absolute representation `span` within a referenced segment.
Ranges cannot cross segment boundaries or split UTF-8 characters. Result conversion
resolves native evidence against the retained mapping and original capture.

The source-memory allowance covers original bytes, retained provider output, and
derived text and navigation strings. Extraction reserves available capacity before
starting and limits each output pipe to one quarter of that reservation. It releases
unused capacity after conversion and retains the remaining reservation with the
mapped input. Fact payloads retain their separate wire and cache limits.

DOCX coverage remains unverified. Missing PDF text, unsupported DOCX nodes, audio
omissions, and empty extraction remain explicit. The host retains these outcomes
even when a worker returns no findings. See [evidence provenance](evidence.md#evidence-for-managed-cross-format-inputs)
for the capture and reporting contract.

The [comparison example](../../examples/plugins/compare_prose.py) compares a DOCX
statement with a PDF reference or a spoken promise with written terms. It uses the
existing metered decision service. Ambiguous answers and unassessed audio confidence
remain inconclusive. Offline tests verify execution and evidence, not model accuracy.

Mapped-prose and dynamically planned worker runs evaluate artifacts serially so
primary and derived reservations cannot compete while each holds source memory.
Other runs use the configured `jobs` limit.

## Relationship execution and reruns

The bounded inventory and mapped-prose inputs described above implement
[ADR 0042](../decisions/0042-managed-relationship-inputs.md) and
the delivery plan. Rules perform joins,
comparisons, and traversal in ordinary code. Configuration selects inputs and
parameters; it does not encode predicate programs or validator workflows.

Every requested named input retains its source role, resolved path, original
snapshot or capture error, and selector request in the shared run report, even
when the check returns no findings. Prepared inputs also retain the plan and
projection identities, representation identity when present, evidence IDs and
selected ranges, target coverage, negative field lookups, context completeness,
and extraction warnings or omissions. Extraction failures retain the attempted
request and its error. Failed planning retains an unresolved planning record;
it does not claim that a dependency set was resolved.

The artifact's semantic identity covers effective rules, manifests, configured
projections, source bindings, formats, overrides, relationship declarations,
extractor settings, declared executable/script contents, and model settings.
Implementation changes detected during an artifact evaluation keep its gate in
error. Ordinary checks and fix-mode checks use the same per-artifact semantic
identity; unrelated artifacts in a batch do not change it. Baseline
acceptance is conditional on the actual runtime and extractor implementation;
a different executable build can make prior acceptance unassessed even when
the source and finding text match. Input requests and producer revisions are
part of semantic compatibility, while source snapshots and evidence positions
remain available for correspondence across source edits. Captures
check metadata before and after reading, including file identity on Unix;
a detected mutation or replacement fails capture and requires a fresh run.
Mutation after a completed capture does not change its bytes or evidence.

On Unix, a host may reuse declared implementation digests while device, inode,
size, modification time, and change time agree, including nanosecond fields.
Each validation point shall recheck metadata. A digest is cacheable only when
both timestamps precede the start of hashing by more than two seconds. Recent
observations shall never enter the cache or become reusable merely by aging.
Future timestamps and clock errors shall disable reuse. Cache misses shall check
metadata before and after hashing; detected changes shall fail that evaluation. Missing
or non-regular files and cancellation shall remain errors, including on cache
hits. Hosts shall bound the cache and retain no digest cache on disk.
Other platforms shall hash contents at each validation point. This reuse assumes
reliable local clocks and change metadata with at most one-second resolution. It does not provide an atomic filesystem
snapshot or protect against privileged manipulation of that metadata.

Inventory consistency is an **observed set**, not an atomic project snapshot.
The initial graph producer reads an explicitly supplied inventory and does not
discover repository membership. Its coverage describes eligible records in that
inventory. Registered target coverage and failures remain attributable beside
valid findings. Missing or failed required inputs never become successful empty
projections; absence still requires complete coverage for the registered target.

The `plugins --watch` CLI rebuilds all selected work on each observed change.
It observes declared source directories, external references, policy and manifest
locations, worker directories, explicit executable/script paths, extractor paths,
and resolved symlink targets. Directory observation includes membership changes
and replacement of missing inputs. Any event other than file access, including
an event with no classified path, invalidates the run. Watcher errors force a full
refresh; registration failures stop the session explicitly.

A filesystem event wins when it and a completed evaluation are both ready.
Events queued during synchronous capture also discard that evaluation before
publication. Superseded work is cancelled and drained, including subprocess and
temporary-input cleanup. Ctrl-C follows the same cleanup path. A cancelled or
superseded evaluation does not replace the last published report.

Idle periodic refresh reloads provider settings and reruns all inputs; it does
not cancel a long evaluation merely because the interval elapsed. Trusted workers'
indirect imports, network calls, clocks, and other undeclared effects are not
automatically tracked. Reports mark external dependencies as untracked and verdict
reuse as disabled. Each publication states its observed-input scope. Atomic
project-wide claims require an immutable checkout or stronger caller-owned capture.

Working graphs, mapped text, and dependency caches live only for the active run.
Reports retain attribution and coverage summaries, not complete extracted text,
graph payloads, or resumable state. Watch introduces no persistent intermediate
store, selective verdict cache, or internal-state migration.

### Document consistency review

The [proposal worker](../../examples/plugins/proposal.py) shall expose
`proposal/review` for explicitly selected structured records and
`proposal/review-local` for deterministic comparisons without a model service.
The [workflow](../../examples/plugins/document-consistency.md) defines supported
record fields and runnable policies. The caller shall designate authority and
scope per target. Supplied files alone shall not imply authority.

Before comparing values, the worker shall require complete records with exact,
nonempty product, plan, entity, context, unit, and qualification identities.
Missing values, mismatched identities, malformed values, and incomplete records
shall remain errors. Number comparison shall use finite decimal equality, dates
shall use strict YYYY-MM-DD calendar equality, and terms shall compare exactly
within the matched context. No unit conversion or tolerance shall be inferred.
Disagreeing approved values shall remain unresolved.

Semantic review shall check reference coherence without the claim, then submit
all selected references and the complete claim to the host decision service.
It shall require reference coherence before reporting
support or contradiction. Full support shall cover every material clause and
qualification. Partial support, absent facts, conflicting sources, and uncertain
answers shall leave the target incomplete. Only an explicit contradiction shall
produce a finding, with original value evidence from both sides. Scores are
uncalibrated; the example uses 0.9/0.1 acceptance thresholds. Context exceeding
32,768 UTF-8 bytes shall fail without truncation. Policy shall bound targets to
32 and references to eight per target. The host's aggregate 128-field and
16,384-selector-byte limits shall also apply; each record requires eight fields.

Target-local value and decision failures shall retain independent findings.
Host extraction failures follow the existing named-input failure boundary and
shall retain other independently evaluated checks. Model requests shall use
shared accounting, caching, and cancellation. Selected text on either side,
identity, authority, scope, and questions shall participate in semantic cache
inputs. Managed input changes shall participate in dependency-aware reruns.

This workflow shall not infer claim coverage for an entire document or map
pre-extracted records back to absent originals. Automatic claim discovery,
chart and formula analysis, arbitrary PDF/DOCX extraction, and open-web checks
remain outside its scope. It shall share host services with citation integrity
without treating unrelated text or an unsupported claim as a contradiction.

`just document-consistency` shall check the committed proposal examples through
the Python worker and Rust host without credentials. These regression examples
shall not be described as a benchmark or model accuracy study.
Evidence: [worker tests](../../python/tests/test_proposal_review.py),
[host tests](../../tests/worker_models.rs), and
research and dogfooding assessment.

#### Direct document review

The source repository's `document-review` recipe runs the live README/spec
review. Its planning mode shall make no model calls; its execute mode shall use
the explicit shared budget.
The [native review contract](decisions.md#approved-document-retrieval) defines
claim selection, bounded discovery, Jev judgments, coverage, and failure behavior.
This opt-in command shall remain separate from the structured regression command
and shall not become a recurring paid CI gate.

#### Entity joins for approved records

A review target may replace its single `selector` with `records`, a nonempty
`match` list of identity fields, and optional field selectors. Every reference
shall then supply its own `records` selector and may supply field selectors for
its schema. Default fields shall select the eight documented record properties.
Explicit fields shall supply all eight aliases. Configuration shall describe
schemas and sources, without enumerating entity IDs or array positions.

For each primary record, the worker shall select exactly one record from each
reference input by exact, nonempty string keys. Compound keys shall match all
configured dimensions. Duplicate references, including identical duplicates,
and missing matches shall leave that primary record unresolved. A reference
with an unreadable key shall invalidate the target's join because uniqueness
cannot be established. A matched record with malformed fields shall remain
unresolved; unrelated records with readable keys shall not block valid joins.
All six identity/context fields and completeness shall still agree before
property comparison. Repeated primary keys shall be checked independently.

The checker shall report contradictions with original value evidence from each
matched source. It shall not infer numeric key conversions, normalize case,
choose the first match, or infer coverage of unselected records. Array selection
shall use the bounded record projection contract. Reference membership changes
shall be observed on the next run. Empty enumerations shall be preparation
errors, not successful empty checks.

## Live-page scanner providers

A plugin manifest shall declare exactly one execution entry: a nonempty `command`
argv for a worker or a `browser_module` path relative to the manifest. Browser
modules shall export rules requiring only `omnicaliber/live-page@1`; worker fact
inputs, decision services, adapters, and reporters are not supported on this entry.
The usual identity, protocol version, exact package version pin, option-schema,
selection, and ordered override validation shall apply to both execution entries.

`Host::browser_plan` and `plugins --browser-plan` shall resolve a policy for one
capture HTML path without executing plugin code or reading the page. The plan
shall identify selected browser modules, native analyses and resolved options,
and file-worker selections. The ordinary file runner shall reject live-page
requirements rather than run them against serialized HTML. Browser modules are
trusted local code loaded only when selected by the browser host.

A module shall export `createProvider({rules})`, receiving qualified selections
and their effective options. The instance may implement `prepare({page})` before
saved observations. It shall implement `analyze({page, renderedHtml, elements, save})` afterward and `finish({manifest})` after capture. `save` shall retain
namespaced artifacts with byte lengths and SHA-256 hashes. `finish` shall return
`{report, details}` with RunReport v2 and optional provider-specific provenance.
The host shall check selected-rule coverage and retain exceptions as failures.
Provider results shall be written to `providers/PROVIDER/report.json`, with references in
`manifest.providers`. Available findings shall survive other provider failures.

A live-page module runs in the host process, without worker isolation. Each asynchronous hook has the configured capture timeout; expired hooks fail
and cannot start further artifact writes. The page also shares the capture
deadline. CPU-blocking module code cannot be interrupted by these timers. The [website specification](websites.md) defines capture scope and
routing. [ADR 0044](../decisions/0044-third-party-scanner-providers.md) records the
execution boundary and rejected scanner integration designs.

## Self-contained rule definitions

Driving issue: internal/414.
Architecture: [ADR 0047](../decisions/0047-self-contained-rule-definitions.md).
Definitions in `rules-standard` and `rules-unslop` own the content contracts.
Core provides the authoring interfaces, immutable registry and typed execution
stages. The implementation sketch
records the design that preceded this implementation.

### Identity and definition ownership

Every first-party rule shall use `omnicaliber/<descriptive-kebab-name>` as its
canonical ID. The scope shall include separately distributed first-party rules
and `omnicaliber/unused-suppression`. Package names, suite membership, categories,
providers and loading mechanisms shall not determine identity. Third-party
manifests and caller-authored callbacks shall not claim the `omnicaliber` scope.

Qualified IDs shall compare exactly and case-sensitively. Existing manifest/local
name character validation shall continue to apply; first-party local names shall
use lowercase kebab-case. Registration shall reject duplicate canonical IDs,
including duplicate references to the same definition within one assembly.
Configuration and native public rule arguments shall reject bare first-party IDs
and `builtin/<name>` without aliases. Data describing the same rule shall use
its canonical ID throughout a run, including errors and selected/completed checks.

Each definition shall own its docs, options/defaults/schema, semantic validator,
factory, requirements, locality, severity, confidence policy and fix capabilities.
The existing trigger/rationale/fix documentation fields shall remain mandatory.
Schema and documentation projections shall derive from definitions. Structural
schema validation shall agree with deserialization; additional semantic checks
may reject schema-valid settings and shall report the rule ID and option path.

### Native configuration and typed construction

A native rule entry shall contain common `enabled`, `severity`,
`confidence_threshold`, and conceptual-type `requires` controls, plus `options`
for rule-owned settings. Existing applicability restrictions on common controls
shall be declared by the definition and enforced by core. The authoring schema
shall reject unknown common fields and unknown rule-specific fields, including
on disabled rules. Rules without options shall accept only an empty options
object. An omitted `options` object shall be treated as `{}` and succeed only
when the rule's required settings and defaults permit it.

Preferred terminology declares its settings directly in the options object:

```json
{
  "rules": {
    "omnicaliber/preferred-terms": {
      "severity": "warning",
      "options": {
        "terms": {"whitelist": "allowlist"},
        "case_sensitive": false,
        "whole_words": true
      }
    }
  }
}
```

Without configuration, the enabled set shall remain the same two checks, now
named `omnicaliber/no-em-dash` and `omnicaliber/unused-suppression`. An explicit
rules map shall replace that default. Selection shall restrict enabled,
configured rules and shall not enable rules. Duplicate selections shall run
once. Duplicate registrations remain errors.

Native path overrides shall preserve omitted or null common controls from the
previous effective entry. Omitted or null `options` shall likewise inherit;
a supplied options object shall replace the entire previous options object.
Thus `{}` explicitly resets to rule defaults, subject to required fields.
This replaces the existing per-rule-field patch implementation. Validate base
entries, every override against its base, and each effective combination before
running checks, including settings on disabled or unmatched rules.
Every descriptor shall retain target-neutral parsing, semantic validation,
normalization and effective-requirement derivation when its evaluator is
unavailable. These operations shall construct no evaluator and perform no host
I/O. Invalid settings shall fail before selection availability is checked.
Valid disabled entries shall be accepted on unavailable targets; selecting an
enabled unavailable rule shall fail preflight. Executable preparation shall
occur only for selected runnable entries.

Mixed worker policies shall keep their existing whole-entry replacement and
null-disables behavior. Their first-party entries shall use the native envelope
above with canonical IDs; third-party option objects and wire payloads shall
remain governed by the existing worker contract. Configuration shall compile
both forms through the same first-party definition factory, without translating
legacy first-party spellings or supporting two first-party options formats.

Typed Rust construction and serialized configuration shall use the same semantic
validator and defaults. Factories shall compile reusable patterns and schemas
once per distinct effective configuration. They shall perform no artifact reads,
worker starts, network calls or paid judgments. Describe and run shall use the
same normalized effective settings and requirements. Options with errors shall
never fall back to defaults.

### Registry and availability

A composition root shall assemble an immutable registry and supply it to
configuration, introspection and execution. Independent registries in one
process shall not affect each other. Configuration compiled against one registry
shall retain that registry or reject execution with an incompatible registry.
Failed construction shall expose no partially usable registry.

A suite shall declare its complete catalog for each supported host, including
known rules whose evaluators are unavailable there. Such entries shall carry
explicit unavailability reasons. A claimed available rule with a missing factory
or an incompatible typed evaluator shall fail registry construction. Selecting
an explicitly unavailable rule shall fail preflight; listing its metadata shall
not execute the evaluator or require credentials.

The host shall derive runnable availability from the selected definition's
input requirements, configured options, execution mode, required services and
host support. It shall distinguish unknown identity, unavailable implementation,
incompatible input, missing service, disabled selection, and invalid options.
These failures shall precede extraction, OCR, remote calls and worker startup.

### Dispatch and completion

Every configured rule shall bind to a typed execution stage with declared
analysis and service requirements. Core shall dispatch by those interfaces,
without rule-ID or concrete-rule-variant switches. Adding an evaluator for an
existing capability shall require no changes to core configuration parsing,
description rendering, or execution switches. New capabilities may require new
core contracts and runner support.

Core shall prepare compatible shared analysis once and preserve the complete
source dependency scope. Configured evaluators shall hold immutable prepared
settings; mutable evaluation state shall belong to the invocation. Running one
rule shall not depend on another selected rule's side effects. Concurrent runs
or successive artifacts shall not share suppression consumption or transient
rule state.

The registered suppression finalizer shall execute after eligible selected
checks have contributed results and consumption. It shall preserve the current
scope restrictions and shall not infer that a directive was unused from a
failed or incomplete check. It shall not be registered as an empty prose check.

An evaluation shall retain findings, errors, dependency/completeness information,
claims and accounting through the existing shared result contract. A failure
shall not erase independent findings or mark its check completed. Planning shall
not count as completed evaluation. Missing evidence or unsupported capabilities
shall not produce a successful empty result. Cache and acceptance semantics
shall include the definition's semantic revision and normalized effective
options, together with their existing dependency inputs; canonical ID alone
shall not establish equivalent evaluations.

Rule authors shall be able to run `bash tools/rule-codegen/generate.sh` in any
fresh checkout. The command shall regenerate source
registrations, inventories, native and browser catalogs, option and configuration
schemas, and `docs-site/src/content/docs/reference/rules.md`. Its `--check` mode shall fail on missing
or stale outputs without rewriting them. Repeated generation with unchanged
inputs shall leave the tree clean. Just recipes shall use the same script, and
CI shall check its outputs.

### Acceptance cases

- A new declared prose rule is selectable and describable through each intended
  host after suite generation, with no core rule-specific match added.
- An independent source inventory detects a declaration omitted from generated
  registration. A generated-file check detects drift. Each host's expected suite
  inventory agrees with its available and explicitly unavailable descriptors.
- Duplicate IDs and metadata/evaluator mismatches fail construction atomically;
  two differently composed registries coexist without interference.
- Typed and JSON construction agree on defaults, semantic failures and normalized
  settings. Override tests cover replacement, reset, inheritance, disabled
  validation and combinations of matching overrides.
- A browser-unavailable rule accepts valid disabled options, rejects invalid
  disabled options through semantic validation, and rejects enabled selection
  before host requests. These cases construct no evaluator. The descriptor
  exposes the unavailability reason. Missing factories cannot become an empty
  catalog or clean run.
- A test rule package registers a distinct occurrence policy without core edits.
  Existing em-dash consumers retain agreement on their shared policy.
- One failing evaluator preserves sibling findings and its own independently
  produced findings, while leaving affected coverage incomplete. Partial analysis
  cannot justify an absence claim or an omnicaliber/unused-suppression judgment.
- Native, mixed-worker and SDK results identify first-party rules identically.
  No first-party constructor, config example, error, suppression or stored
  acceptance fixture depends on bare names or `builtin/` aliases.
