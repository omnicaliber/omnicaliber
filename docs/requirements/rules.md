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
by source offset, then rule ID. Requesting `omnicaliber/unslop-decision-model` through that runner shall
fail; it requires the [async runner](decisions.md).

Each [native suite](#where-a-rule-belongs) groups checks by purpose. Each definition
supplies its identity, documentation, options, validator and typed factory. Core
owns shared analysis and the two rules about suppression directives,
`omnicaliber/suppression-reason` and `omnicaliber/unused-suppression`. Composition roots assemble
[immutable registries](../../src/rule_definition.rs) explicitly. The
[configuration defaults](#rule-selection-and-defaults) determine which rules run.
See [ADR 0047](../decisions/0047-self-contained-rule-definitions.md).

### Native structured rule results

Native record and collection checks shall return the same `CheckResult` contract.
Findings and execution failures may coexist in one invocation. The
[structured check contract](structured.md#independent-work-and-failed-prerequisites)
defines explicit independent boundaries, target attribution, and handling of
failed prerequisites. The runnable record and collection examples demonstrate
partial results without treating incomplete evaluation as clean.

### Relation to established linters

Rule IDs shall be descriptive names such as `omnicaliber/no-em-dash`, not the opaque
alphanumeric codes common in Python linters, so a reader can tell what a finding
means without a lookup. A rule ID shall stay the same across decision models and
providers. For example, `omnicaliber/documentation-decision-model` distinguishes
the semantic checks from `omnicaliber/documentation`. Both hosted and local
models use the same semantic rule ID.

Unlike ESLint, whose rules are synchronous, this project
separates a synchronous runner from an [async runner](decisions.md):
deterministic checks need neither a network nor credentials, while model-backed
rules run only on the async runner. That separation is why `omnicaliber/unslop-decision-model` fails on
the synchronous runner.

## Built-in applicability

Each rule definition shall declare its identity, locality, required analysis,
provider requirements, typed options, documentation, and evaluator stage.
Composition roots shall build an immutable registry from suite descriptors.
Configuration selection and `rule list` shall use those descriptors;
selection shall have no fallback rule. Configured rules retain normalized
options and their prepared evaluators. Execution shall check the declared
requirements against the runner's available services and input before dispatch.

Full runners shall reject an unsupported selection before extracting prose,
running OCR, or requesting remote judgments. Hosts that check files
[leave those rules out](#rules-that-cant-check-a-file) first.

HTML and email shall each accept their own structural rules and synchronous
prose rules. Asynchronous runners shall also support remote prose rules for
[HTML](html.md#rules-and-hosts), Markdown, SVG, images and selected structured
fields. Email shall reject remote prose rules. Custom `ProseArtifact` adapters
shall use the shared synchronous or async prose runner. Providing prose alone
shall not enable format-specific rules.

Structured prose checks shall require explicit field selectors, including for
empty input. Schema-only checks shall not require field selectors. Disabled
rules shall remain a configuration decision, separate from applicability.
Reference checks shall remain restricted to Markdown.

A source-text rule reads a file's text as written, whatever its format. No format
runner shall accept one. [`lint_file`](cli.md#format-views) runs it for every text file.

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

### Rules that can't check a file

One configuration covers files of many formats, so a host shall narrow each
file's rules before it calls a runner. `check`, MCP, and the editor server shall
skip a selected rule for a file when:

- the rule doesn't support the file's format; or
- it is a prose rule, the file holds structured data, and its effective
  configuration selects no fields.

[Comment rules](#synced-values), such as `omnicaliber/sync` and
`omnicaliber/todo-date`, read Markdown, MDX, and source files whose syntax has
comments. They shall be skipped for other files and for stdin. JSON has no
comments, so they shall be skipped for `.json` files, although a directive in
another file can link to a JSON value. The `omnicaliber/name-sets` rule
gets its selectors from configuration, so it can check JSON directly.

The file's other rules, and other files, shall still run.

When a host skips a rule for a file, and no remaining rule reads the file's
[parsed view](cli.md#format-views), the file shall not be parsed. Malformed input
then doesn't fail the run. The report records the skip. This
also applies to a rule that is skipped for the file's
[conceptual type](#conceptual-types). A remaining rule that can't read the file
shall still fail, such as a source-text rule on a file that isn't UTF-8. So shall a
file that the host can't open.

Two skips don't allow malformed input to pass. A file-set rule skipped because the run
has none of its files says nothing about this file, whose result shall not depend on the
run's other files. The editor server doesn't show skips, so it shall
[report the failure](lsp.md#diagnostics) instead.

When every linked-source rule that ran on a JSON or YAML file reports
[no targets](#scope-and-evidence), that explains why the records went
unread. Hosts that report skips shall omit the record parser if no remaining
rule needs it. The [editor](lsp.md#diagnostics) still reports parse errors.

Otherwise a file with no rule skipped shall still be parsed, even if its configuration
selects no rules or only source-text rules. Nothing else in the report would say
that its content went unread. An image's signature shall then be checked without
decoding its pixels. Source code shall not be parsed, and a custom format's adapter
shall not start. DOCX and audio have no parser in core, only extractors, and TOML is
parsed only for comment rules and directives, so those files shall be read but not
checked.

Every input shall keep its artifact in the report. A skip shall neither fail
the run nor make it incomplete. File selection and parsing shall be the same
at every verbosity.

The first matching row determines which routine skips the CLI prints on
standard error. [Finding severity](cli.md#quiet-checks) has no effect here.

| Condition                           | Skip output                                                                                         |
| ----------------------------------- | --------------------------------------------------------------------------------------------------- |
| `--verbose` or `--plan`             | List every skip. Group format skips by format, rules and reason. List type skips per file and rule. |
| Ordinary check, including `--quiet` | Omit details and counts for named files, hook inputs, stdin, directories and globs.                 |

`--watch` shall repeat verbose details only when they change.
An explicit [coverage report](cli.md#rule-coverage-for-one-run) shall count
skips independently of this table.

A [coverage warning](cli.md#named-files-without-a-content-check) shall
identify a named file when no content rule applies. If a prose rule lacks field selectors and no
other rule needs the parsed view, even malformed JSON can pass without
parsing. Use `omnicaliber check --verbose data.json` to see why the rule
skipped it or `omnicaliber check --rule-coverage readme.md data.json` to
compare completed and skipped checks. A clean exit alone proves neither
that a file was parsed nor that the intended rule ran.

- JSON and SARIF output shall carry each skip, as
  [machine-readable output](cli.md#machine-readable-output) specifies.
- MCP shall return the skips in `skipped`, [grouped](mcp.md#skipped-rules) in the
  same way.
- `describe` shall list only the rules that would run.
- The editor server shall not report skips, because it would repeat them after
  every edit.

A rule that can check the file but needs a service that the host doesn't offer is
different, because the check was due. The
[editor server](lsp.md#rules-that-need-a-service) sends one warning.

These cases shall still fail:

- A rule that the caller names, with `--rule` or an MCP `rules` list, can check
  none of the inputs.
- A rule's `derivations` list names a route from the file's format, and that
  route can't run.
- A service, credential, or extractor that an applicable rule needs is missing.

The command line, MCP, `describe`, and the editor server shall get a file's rules and
skips from [one core function](../../src/execution/target_rules.rs), so they can't differ.
Rule tests shall use it too, and shall treat a skip of the tested rule as a failure. The
[bindings](bindings.md#checking-file-bytes) shall not use it, because `check_file` fails a
requested rule that can't check the file. They skip only
[unrequested default rules](#default-rules-that-cant-check-a-file).

[ADR 0057](../decisions/0057-hosts-skip-inapplicable-rules.md) records the
decision to skip. [ADR 0079](../decisions/0079-verbose-rule-skips.md)
records the output decision. As the comparison of CLI controls
explains, excluding an entire file warrants a different message because
no other rule can check it. Like [Regal](https://github.com/open-policy-agent/regal/blob/6189089eff8c384af8a0e821f2ef9bad594970e9/pkg/linter/linter.go#L453),
we can omit routine notices for aggregate checks. One matching member
still suffices to trigger our file-set check.

These earlier comparisons concern rule selection (reviewed 2026-12-11).

| Tool                                                                      | What it does                                                                                                                                                                        | What we follow                                                                   | What we don't follow, and why                                                                                                                                             |
| ------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Semgrep](https://docs.semgrep.dev/writing-rules/rule-syntax)             | A rule's `languages` key decides which files it reads. The [scan summary](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/output.py) gives the number of rules run. | Each rule declares what it supports, and other files pass it by without an error | The summary doesn't say which rules missed which files. We name them in verbose output.                                                                                   |
| [Vale](https://docs.vale.sh/topics/scopes.md)                             | A rule's `scope` selects parts of a file, and can name a format. A rule with no matching part reports nothing.                                                                      | One configuration works across formats                                           | Vale gives no notice. We retain the skip in the report.                                                                                                                   |
| [ESLint](https://github.com/eslint/eslint/blob/main/lib/config/config.js) | A rule that doesn't support a file's language is a configuration error. The message says to limit the rule with `files`.                                                            | Failing when the caller asked for the rule specifically                          | ESLint's languages come from plugins that each project sets up. We support many formats by default, so the default rules would fail on any project with a `package.json`. |

These tools, checked on 2026-12-12, agree that comments depend on the file type:

| Tool                                                                                         | What it does                                                                                               | What we follow                                | What we don't follow, and why                                                                                                                      |
| -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | --------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Linguist](https://github.com/github-linguist/linguist/blob/main/lib/linguist/languages.yml) | `.json` is JSON. `.jsonc`, `tsconfig.json`, and similar names are a separate language, JSON with Comments. | `.json` has no comments.                      | Its list of names. Our JSON parser is strict, so no rule reads the comments in a `tsconfig.json`. The reported skip is the only sign of its TODOs. |
| [ESLint JSON plugin](https://github.com/eslint/json)                                         | It has separate languages for JSON, JSONC, and JSON5. Each project maps files to them.                     | The file type decides whether comments exist. | A mapping per project.                                                                                                                             |
| [Leasot](https://github.com/pgilad/leasot/blob/master/media/supported-languages.md)          | Its table of languages with TODO comments leaves out JSON.                                                 | A TODO check doesn't apply to JSON.           | Nothing                                                                                                                                            |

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
readability, not volume, is what the evidence shows helps. A rule may also
declare **limitations**: deliberate omissions and input assumptions, each a
nonblank sentence or two, so a clean result is not read as broader coverage
than the rule provides. Every surface that renders the three fields shall
render the limitations after them and omit the heading when a rule declares
none.

The documentation shall be generated from those definitions so every
surface renders the same text and cannot drift. The CLI `rule explain <RULE>` command
([CLI spec](cli.md)) and the MCP `list_rules` tool
([MCP spec](mcp.md#list_rules)) render it, with MCP carrying documentation as tool
output per [ADR 0017](../decisions/0017-local-mcp-server.md). Model-backed rules
describe the judgment the provider makes rather than a deterministic trigger.

Both [SARIF reporters](cli.md#machine-readable-output) shall also render catalog
help in each built-in rule's `reportingDescriptor`: the trigger in
`shortDescription.text`, and all three fields in `help.text`. Unknown or custom
rules shall keep their original IDs without catalog help.

Carrying documentation into findings, a per-rule fix-unsafety reason, and a
rule-identity/deprecation redirect policy are follow-ups.
The fix engine now exists
([ADR 0019](../decisions/0019-fix-application-and-validation.md)) and
`omnicaliber/repeated-sentence` is the first built-in rule to declare a fix (an `unsafe`
deletion of a contiguous duplicate; see [Repeated sentences](#repeated-sentences)).
The research note records the full contract and tracks the remaining open items.

### Links to rule documentation

SARIF `helpUri` and the language server's `codeDescription.href` shall link each
first-party rule to its section of the
[rule reference](../../docs-site/src/content/docs/reference/rules.md),
for example
`https://www.omnicaliber.com/reference/rules/#omnicaliberno-em-dash`.
Rules from other owners shall have no link. `Metadata::documentation_url` shall be
the only source of these URLs, and a browser test shall check that the built page
has every anchor.

GitHub code scanning [doesn't list `helpUri`](https://docs.github.com/en/code-security/code-scanning/integrating-with-code-scanning/sarif-support-for-code-scanning#reportingdescriptor-object)
among the properties that it uses, and it shows `help.markdown` instead of
`help.text`. The SARIF reporter shall therefore put the link in `help.markdown` too.

A section is enough; a page for each rule isn't required. SARIF
[defines `helpUri`](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html#_Toc141791098)
as the absolute URI of the rule's primary documentation, where "absolute" rules
out a relative reference, not a fragment. LSP
[defines `href`](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#codeDescription)
as a URI with more information about the diagnostic. Each section is short and
holds everything that `rule explain` prints. Generate a page for each rule if
sections grow to need examples or their own headings.

The links have no version, so an old build can link to newer text. A rule's link
opens the top of the page until a site deployment includes the rule. We reviewed
how other tools link their rules on 2026-12-11:

| Tool                                                                                              | Where its links go                                               | What we follow                                          | What we don't follow, and why                                                                                                            |
| ------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://github.com/astral-sh/ruff/blob/main/crates/ruff_db/src/diagnostic/render/sarif.rs) | SARIF `helpUri` to a page for each rule, for the newest version  | Setting `helpUri`, with one address for the newest text | A page for each rule, for the reason above                                                                                               |
| [markdownlint](https://github.com/DavidAnson/markdownlint/blob/v0.42.2/lib/rules.mjs)             | A page for each rule, at the release's Git tag                   | Nothing                                                 | The tag. We have no tagged releases yet. Reconsider it when they exist.                                                                  |
| [ESLint](https://eslint.org/docs/latest/extend/custom-rules)                                      | `meta.docs.url`, which each rule's author sets                   | Keeping the link in rule metadata                       | A URL written by hand for each rule, because it can drift from the page. Plugin authors can't set one yet, so custom rules have no link. |
| [ShellCheck](https://github.com/koalaman/shellcheck/blob/master/shellcheck.1.md)                  | By default, up to three wiki links at the end of terminal output | Nothing                                                 | Links in text output. The default layout stays short, and `rule explain` prints the same text offline.                                   |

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

`Rule::metadata().locality` declares which file contents can change a rule's
result ([ADR 0059](../decisions/0059-project-rule-locality.md)). Locality
describes dependencies, not the highlighted diagnostic span. Every definition
shall declare one of three values:

- `Occurrence`: one match and its declared source context.
- `Document`: the checked file. No other file can change the result.
- `Project`: another file can change the result while the checked file stays the
  same. It doesn't say which files, and it doesn't make a run read the whole
  project.

Each execution stage shall state whether it gives rules the contents of other
files, or results that depend on them. Building a registry or configuring a rule
shall fail when the rule's stage does and its locality isn't `Project`. A rule
may declare a wider locality than its stage requires. A stage that states it
doesn't read other files shall not receive a linked-file reader or project
relationships.

Locality covers files only. Models, URLs, issue trackers, the clock, options,
the base revision, and extractor programs can also change a result. A host shall
not reuse a result on the strength of locality alone, and it shall not reuse a
`Project` result without checking the other files it depended on.

[Worker rules](#worker-plugins) shall report `Project`, because a worker can open
any file and the host can't see which. A [file-set rule](#rules-over-file-sets) lists its
files, but it's a worker rule too.

The registry catalog, `describe` JSON, the MCP `list_rules` and `describe`
tools, and the generated rule reference shall give each rule's locality as
`occurrence`, `document`, or `project`. `rule explain` and `describe` text shall say
only when a rule can depend on other files.

| Rule                                                              | Locality     | Inputs that can change the result                                                               |
| ----------------------------------------------------------------- | ------------ | ----------------------------------------------------------------------------------------------- |
| `omnicaliber/no-em-dash`                                          | `Occurrence` | Decoded dash eligibility, source spelling, adjacent numeric-range context, current suppressions |
| `omnicaliber/em-dash-frequency`                                   | `Document`   | Eligible occurrences, suppressions, word count, frequency policy                                |
| `omnicaliber/front-matter-schema`                                 | `Document`   | Parsed metadata and compiled schema                                                             |
| `omnicaliber/front-matter-truncated-value`                        | `Document`   | Parsed metadata and source bytes after each scalar                                              |
| `omnicaliber/max-lines`                                           | `Document`   | Line count, the limit, current suppressions                                                     |
| `omnicaliber/suppression-reason`                                  | `Document`   | Suppression directives and their reasons                                                        |
| `omnicaliber/unslop-decision-model`                               | `Document`   | Sentence judgments, segmentation, suppressions, word count, provider settings                   |
| `omnicaliber/member-names`                                        | `Document`   | Member signatures, schema keys, suppressions and model settings                                 |
| `omnicaliber/name-sets`                                           | `Project`    | The members and selectors on both sides of each comparison                                      |
| `omnicaliber/sync`, `omnicaliber/sync-consistency`                | `Project`    | The file's directives, declarations, and blocks, and the files they link                        |
| `omnicaliber/references-exist`, `omnicaliber/stale-adr-reference` | `Project`    | The document's references, the project inventory, and the records they name                     |
| `omnicaliber/valid-adr-replacement`                               | `Project`    | Record types, replacement declarations and the project identifier inventory                     |
| `omnicaliber/link-text-matches-destination`                       | `Project`    | Link text and the project paths that local destinations resolve to                              |
| `omnicaliber/image-alt-decision-model`                            | `Project`    | The captured image contexts, and the capture's manifest and image files                         |
| `omnicaliber/unused-suppression`                                  | `Project`    | Directives, and which findings of the other selected rules they hid                             |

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

The runner reuses only `Occurrence` judgments. `Document` and `Project`
synchronous rules run in full on every invocation, even when the source is
unchanged. Rules that need linked files or project relationships are rejected,
because this runner receives neither. The frequency
rule shares retained dash judgments but always recomputes its denominator and
aggregate. A failed run leaves the previous successful state intact. `counts()`
reports evaluated and reused occurrence judgments and distinct rules run in full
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

### Declaring cross-file dependencies: comparable tools

Checked on 2026-12-12. [ADR 0059](../decisions/0059-project-rule-locality.md)
records how each tool declares the dependency and what the declaration changes.

| Tool                                                                                                                                                                                                                                                            | We follow                                                                                             | We reject, and why                                                                                                                                                  |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Semgrep](https://docs.semgrep.dev/semgrep-code/semgrep-pro-engine-intro)                                                                                                                                                                                       | Each cross-file rule says so, with `interfile: true`.                                                 | A separate engine for those rules, and falling back to single-file analysis when a scan exceeds its limits. A rule without the files it needs must report an error. |
| [Android Lint](https://android.googlesource.com/platform/tools/base/+/refs/heads/mirror-goog-studio-main/lint/libs/lint-api/src/main/java/com/android/tools/lint/detector/api/Scope.kt)                                                                         | A declared scope decides which checks can run on one edited file.                                     | Separate scopes for each file type. `Analysis` already names the format.                                                                                            |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/main/pkg/goanalysis/runners_cache.go)                                                                                                                                                            | Assume the widest dependency when nothing narrower is proven. Worker rules are `Project`.             | Invalidating every rule's results when any dependency changes. Rules that read one file don't need it.                                                              |
| [RuboCop](https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/base.rb)                                                                                                                                                                               | A rule can have dependencies that its cache key must include.                                         | The `nil` default of `external_dependency_checksum`. A cop that forgets to override it gets stale results.                                                          |
| [Biome](https://biomejs.dev/linter/domains/), [Oxlint](https://oxc.rs/docs/guide/usage/linter/multi-file-analysis)                                                                                                                                              | Users can see which rules need the project.                                                           | Marking a rule domain or a plugin instead of the rule.                                                                                                              |
| [typescript-eslint](https://typescript-eslint.io/troubleshooting/faqs/eslint), [ESLint](https://eslint.org/docs/latest/use/command-line-interface#--cache)                                                                                                      | Nothing.                                                                                              | `requiresTypeChecking` is only documentation, and `--cache` ignores dependencies between files, so typed rules can report stale results.                            |
| [Nx](https://nx.dev/docs/reference/inputs), [Turborepo](https://turborepo.com/docs/reference/configuration), [Bazel](https://bazel.build/concepts/dependencies), [Pants](https://www.pantsbuild.org/2.33/docs/using-pants/key-concepts/targets-and-build-files) | Name the files that work depends on. Sync directives, project roots, and worker `sources` already do. | Glob patterns in the rule definition. A directive can link any file, and reference roots belong to each project. A cache should use the files that a run recorded.  |

The ADR also lists [mistakes that build tools document](../decisions/0059-project-rule-locality.md#mistakes-to-avoid),
such as undeclared reads and patterns that miss a file, and how this contract
avoids each one.

### Parsing and reuse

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
[parity tests](../../tests/locality.rs) cover these cases, and
[registry tests](../../tests/registry.rs) cover rejected
declarations. The parity tests include actual Git patches with and without context, Unicode entities, CRLF, and absent final
newlines.

## Compiled-in registry composition

Composition roots shall construct an immutable `Registry` from the core,
standard, engineering, contrib and unslop suite descriptors and handle construction errors. The core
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
[standard suite](../../rules-standard/src/lib.rs),
[engineering suite](../../rules-engineering/src/lib.rs),
[contrib suite](../../rules-contrib/src/lib.rs) and
[unslop suite](../../rules-unslop/src/lib.rs).
Tests: [registry contracts](../../tests/registry.rs).

### Workflow runtime pins

Enable [`omnicaliber/workflow-pins`](../../rules-engineering/src/workflow_pins.rs)
in the engineering suite to compare each explicit action input with a
project version. The [Bun example](../../examples/name-sets/README.md#check-each-workflow-runtime)
shows how to allow one job to use an older runtime.

Follow [Renovate's uses-with selection](https://docs.renovatebot.com/modules/manager/github-actions/)
by pairing the action with its input. In each input the host reads as YAML, including with `--format yaml`, visit
`jobs.*.steps` and top-level `steps`. Match `uses: owner/action@ref` against
the configured action without its revision. Compare action and input names
without regard to ASCII case. Require each configured action at least once across the selected YAML
files with the same effective options. A typo that leaves no match fails
the run with exit 2. Set `require_match` to false on a pin to allow
zero steps, for example in a staged check. A minimum per file would
reject unrelated workflows.

Every matching step must supply the input under `with`, even when
`require_match` is false. Report a missing declaration at `uses` and
exit 2. A valid step cannot satisfy a second step's obligation.
For [setup-node](https://github.com/actions/setup-node/blob/main/docs/advanced-usage.md)
and [setup-python](https://github.com/actions/setup-python/blob/main/docs/advanced-usage.md),
the literal takes precedence over the file. Use the existing input name
to say whether a job may choose a version itself.

| Action                 | Version policy   | Require the file      | Project file      | Example contents |
| ---------------------- | ---------------- | --------------------- | ----------------- | ---------------- |
| `actions/setup-node`   | `node-version`   | `node-version-file`   | `.nvmrc`          | `24`             |
| `actions/setup-python` | `python-version` | `python-version-file` | `.python-version` | `3.14`           |

With the version input, check the literal and any explicit file reference.
Accept a file alone. Checking both catches a stale path even if the action
ignores it today. With the file input, flag even a matching literal because
it overrides the file. A different concrete path also earns a `source`
finding under either policy. Compare paths exactly and never open the
alternative. Validate each reference to the configured single-version file.
A tool row can supply a comparison value for a literal, but cannot stand
in for a single-version file. Reject a file policy with `tool` and reject
two policies for the same pair of inputs. Other actions have no inferred
file input. A suffix alone cannot establish how an action reads a file.

Like [zizmor](https://docs.zizmor.sh/audits/#unpinned-uses) and
[GitHub's action policies](https://docs.github.com/en/organizations/managing-organization-settings/disabling-or-limiting-github-actions-for-your-organization),
check each action use. A pinned revision alone says nothing about the
runtime it installs. [Xu and colleagues](https://www.usenix.org/conference/atc17/technical-sessions/presentation/xu-tianyin)
study early detection of configuration errors. Their results motivate
checking declarations before deployment but cannot tell us whether an
absent action reflects a typo or a deliberate subset.

Each entry in `options.pins` names a unique action and input pair and an
exact checkout-relative text file. Use the linked reader's limit of 32
entries. Check the workflow to start the comparison. Checking only the
version file does not discover workflows. Read the trimmed file as one
version, or set `tool` to select one case-sensitive tool row. Split rows
on whitespace after removing comments that start with `#`. Require one
matching row with one version. Missing, unreadable or ambiguous evidence
leaves the comparison incomplete.

If five steps depend on a malformed `.nvmrc`, print the source error once
on standard error and list all five workflow locations beneath it. Follow
[Clang's diagnostic notes](https://clang.llvm.org/docs/InternalsManual.html)
to show where the error matters. Keep a failed comparison at every affected
input in JSON and exit 2. Dropping repeated failures would make a workflow
appear fully checked.

Like [Sentry fingerprints](https://docs.sentry.io/concepts/data-management/event-grouping/),
group identical causes across files. Use the rule and exact source diagnostic,
which includes the configured path and optional tool name. Two tools in one
file can need different fixes. Skip similarity matching and the probabilistic
diagnosis used by [Zhang and colleagues](https://www.cs.cornell.edu/andru/papers/tc_diagnost/).
The rule knows which read or version selection failed. Their study measured
Haskell type errors and leaves open how quickly developers fix workflow pins
with grouped diagnostics.

Read one to three decimal components without leading zeros. For the Node and Python inputs above, each omitted
component can vary. The workflow must retain every component the project
specifies, in order. Compare components so that `240` cannot satisfy `24`.

| Project file | Workflow literal | Result                    |
| ------------ | ---------------- | ------------------------- |
| `24`         | `24`             | Pass                      |
| `24`         | `24.12.0`        | Pass, narrower            |
| `24.12.0`    | `24`             | Mismatch, broader         |
| `24.12`      | `24.13.0`        | Mismatch, different minor |
| `24`         | `25`             | Mismatch, different major |
| `24.12.0`    | `24.12.1`        | Mismatch, different patch |
| `3.10`       | `'3.10'`         | Pass                      |
| `3.10`       | `3.10`           | Incomplete, YAML number   |

Follow [npm partial versions](https://github.com/npm/node-semver#x-ranges-12x-1x-12-)
for these numeric lines. [setup-python](https://github.com/actions/setup-python)
also uses semver. [Python package equality](https://packaging.python.org/en/latest/specifications/version-specifiers/#version-matching)
pads missing components with zeros and uses an explicit wildcard for prefix
matching. Applying that convention here would turn `3.14` into a patch pin.
[HCP Terraform](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/settings)
allows an exact version or a constraint for a workspace.
[Renovate](https://docs.renovatebot.com/configuration-options/#allowedversions)
filters candidate updates. Here the workflow itself can admit many releases.
One shared candidate cannot prove containment. Identical spelling would
reject a job testing one patch inside the permitted line and still allow a
copy of the file's value to drift later. The file input covers that case
without a separate switch or a range language.

Decode YAML strings and accept bare decimal integers for majors. Reject
floats because YAML can erase the last zero in `3.10`. Treat duplicate
case variants of an input as ambiguous.
[SelfStarter](https://www.usenix.org/conference/nsdi20/presentation/kakarla)
identifies outliers in network configurations. Here every job could be
wrong, so the configured file decides. An agent can help a maintainer choose the intended line
and write cases. The check never infers intent or resolves a release.
Action documentation cannot establish which versions a runner has available
or how an arbitrary third-party action interprets partial versions.

For other inputs require identical numeric declarations. A custom action
can treat `2026` as one release, so accepting `2026.4` could hide drift.
[Calendar versioning](https://calver.org/) also allows zero-padded months
such as `26.04`. Leave those declarations incomplete. Removing zeros
could change the release identifier.

Like [actionlint](https://github.com/rhysd/actionlint/blob/main/docs/checks.md),
distinguish expressions from literal inputs. Even a well-typed expression
cannot establish the runtime version without its evaluation context.
Report a failed check at each undecodable input, including expressions,
ranges and non-scalar values. Keep findings for other inputs. A regex
capture alone would discard the evidence needed to report this failure.

Report one error per mismatch at the YAML value and cite the project
version. Grouping by release as in the installer rule would tie unrelated
exceptions together. [Snyk IaC](https://docs.snyk.io/developer-tools/snyk-cli/scan-and-maintain-projects-using-the-cli/snyk-cli-for-iac/iac-ignores-using-the-.snyk-policy-file)
can narrow an ignore to a resource. Keep that precision with
[ESLint-style line directives and unused checks](https://eslint.org/docs/latest/use/configure/rules)
so the exception travels with the step. A line directive covers every mismatch
for that rule on the target line. Put declarations on separate lines to
exempt them independently.
Suppress only findings. A corrected value leaves its directive unused.

These comparisons describe design precedents. The network configurations
in the SelfStarter study and the resources in Snyk's documentation give
no measure of recall for workflow pins. The
[CLI tests](../../omnicaliber-cli/tests/version_pins.rs) exercise the
workflow cases directly.

### OmniCaliber release pins

The [version pin rule](../../rules-engineering/src/version_pins.rs) is an
opt-in preview in the engineering suite. It reports errors. Checking any
member of a group shall read its peers through the bounded linked-source
reader. No worker, package resolver, Git history or network is necessary.
The [staged-file tests](../../omnicaliber-cli/tests/version_pins.rs) cover
both directions.

By default, check only `.pre-commit-config.yaml` at the checkout root.
A project can replace that scope with `groups`, a list of disjoint lists of
checkout-relative paths. Each group represents one release choice. Keep
separate environments in different groups. Each group fits the linked-file
budget of one checked file and up to 32 peers. A run needs at least one
selected member to trigger that group. Pass every path explicitly in CI
to catch deletions and files omitted from discovery.

When the checked path belongs to no group, `check` shall stay quiet and
`--rule-coverage` shall report an empty selection for that path. A
[policy test](#project-policy-tests) that expects `lines: []` shall fail
and explain that no pin group matched. For example, a configuration in
`nested/` resolves the fixture path `.pre-commit-config.yaml` to
`nested/.pre-commit-config.yaml`. Matching by basename would let a hook
in another environment stand in for the root hook.

[Open Policy Agent](https://www.openpolicyagent.org/docs/policy-testing)
can fail an empty test run with `--fail-on-empty`.
[Azure Pipelines VSTest](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/vstest-v2?view=azure-pipelines)
can require a minimum number of tests. Follow both tools in checking
that the expected work ran. A run total misses this case because the
test runs even when the rule selects no group. Require a match for each
clean assertion without an opt-in flag. This guards against the kind of
vacuous success [Kupferman and Vardi](https://cris.huji.ac.il/en/publications/vacuity-detection-in-temporal-model-checking-14/)
describe when a property about requests holds because nobody sends one.
Their study concerns temporal logic. Neither it nor the tool documentation
establishes how to resolve fixture paths. Keeping paths checkout-relative
lets the test exercise the same group as an ordinary check.

- In YAML hook files, read the `rev` of the official HTTPS
  `omnicaliber/omnicaliber-pre-commit` installer on GitHub and
  `additional_dependencies` on all hooks, including local test hooks.
  The system hook in the main repository uses the CLI on `PATH`.
- Read `project.dependencies` and every array in `dependency-groups`
  in project TOML, even when the project table is absent. Check each
  requirement at its declaration. Validate every string in a dependency
  group as a Python requirement before filtering by package name.
  An empty string or a missing package name such as `==0.18.0` makes
  the check incomplete even if all known pins agree.
  Validate `include-group` references
  after normalizing names for case and runs of dots, underscores and
  hyphens. Unknown targets, cycles, duplicate normalized names and
  malformed entries leave the check incomplete.
- In Python read the dependencies array in one inline `# /// script`
  block. Exclude `project.optional-dependencies` and shell commands.
- Recognize `.py.lock` as TOML so a lock-only edit can trigger the rule.
  Also accept an exact `uv.lock` basename in any checkout directory.
  Read that file as UTF-8 and parse its TOML in the rule. Listing a project
  lock makes it eligible for an explicit check and a linked read. It does
  not register a reader for `.lock` or add the file to directory scans.
  Use `omnicaliber check uv.lock` to check a lock alone. Staging a
  `uv.lock` listed by the selected rule also triggers the
  [pre-commit hook](cli.md#pre-commit-hook) comparison. The hook skips
  unlisted files with unknown extensions. Require one `[[package]]` entry
  named `omnicaliber-worker` after normalization and read its `version`.
  Ignore manifest requirements and references from other packages.
  Missing or multiple worker entries leave the resolution unknown.
  The rule does not choose an environment from a forked resolution.
- Match the normalized Python names `omnicaliber-worker` and
  `omnicaliber-pre-commit` with unconditional `==` pins. Accept extras
  after the package name, as in `omnicaliber-worker[msgpack]==0.16.0`.
  Compare the package version regardless of the selected extras. An
  empty list, a missing name or an invalid extra makes the check incomplete.
  A named Git requirement for the same installer also participates,
  with or without extras. The rule cannot infer versions of executables on disk.

Compare three decimal release components without leading zeroes, ignoring
a leading `v` or `V`. A full installer commit hash counts only when the
project maps it to a verified release in `revisions`. A frozen tag comment
can be stale. The rule trusts the mapping and never verifies it remotely.

A lone installer needs no worker. The default hook file may contain no
relevant pin. Other configurations require a supported declaration in each
listed file. Missing or unreadable peers, malformed inputs, dynamic
dependencies, ranges, conditional requirements and unresolved revisions
leave the check incomplete. Keep comparisons between exact pins even
when another declaration fails.

Report one mismatch per group in input order. List each normalized
release with its paths and line numbers. Anchor the finding on the
first pin in the checked file, or the file start if only peers disagree.
Cite the remaining spans in their original snapshots. Keep the first
unsuppressed result across equivalent checks. Different input snapshots,
severities or baseline decisions remain distinct. When writing a
baseline, record each checked member's unsuppressed anchor so checking
any of those paths alone still matches the baseline. Preserve failures for
each checked file. With the default severity, agreement exits 0, a known
mismatch exits 1 and incomplete checks exit 2 even with a mismatch.

For a hook and script, `rule explain` shall show a working configuration
with `"groups": [[".pre-commit-config.yaml", "rules.py"]]`. To check a
lock, add `rules.py.lock` to the same list. After aligning the declarations,
run `uv lock --script rules.py` and `omnicaliber check rules.py.lock`.

For a mismatch in a group containing a `.py.lock` path, include the
corresponding `uv lock --script` command for each script lock. Follow
[uv's adjacent lock convention](https://docs.astral.sh/uv/guides/scripts/#locking-dependencies).
Reject automatic repair because the group cannot tell us which release the
author intended. Review the pins before running the suggested commands.

When a check also starts the locked script, the guide shall use
`uv run --locked --script ./rules.py` in the worker manifest. The pin
reader compares files offline. It cannot prevent an external command
from changing them. With a stale worker pin, the combined example shall
show the mismatch and the failed worker check (exit 2), verify that the
lock bytes stayed unchanged and refresh the lock in a separate step.

#### Why compare declarations and locks

[uv can update a script lock on launch](https://docs.astral.sh/uv/guides/scripts/#locking-dependencies).
That can erase the mismatch before the reader sees it.
We recommend [uv's locked mode](https://docs.astral.sh/uv/concepts/projects/sync/#automatic-lock-and-sync)
because it checks freshness and refuses the update. `--frozen` skips
that check and can run the old worker. The CLI leaves the choice to
the manifest author because other workers can use a different launcher.

[Apache Maven Enforcer](https://maven.apache.org/enforcer-archives/enforcer-LATEST/enforcer-rules/dependencyConvergence.html)
reports dependency paths when versions of one artifact diverge. We keep
all locations in one finding but relate different package names by release and group.
Resolving a dependency tree would answer a different question when the
hook and the worker have separate installers.

[Huang and colleagues' LibHarmo](https://arxiv.org/abs/2002.11066)
finds direct dependencies on different versions across Maven modules.
It estimates the work to unify versions from API use. We follow its
focus on direct declarations. The pins alone give us no basis to choose
an upgrade over a rollback or judge overlapping ranges. The study
does not test whether a launcher rewrites a lock.

The [Python dependency group specification](https://packaging.python.org/en/latest/specifications/dependency-groups/)
defines includes as insertion of another list. We check every group
because a development dependency can supply the worker. Expanding each
include would repeat the same source location without adding evidence.

[Snyk Open Source](https://docs.snyk.io/supported-languages/supported-languages-list/python/support-for-uv)
builds a dependency graph from a project's `uv.lock`. We also use the
resolved version. Building a graph would add no evidence about whether
the worker matches the installer. Follow uv's naming for both
[project locks](https://docs.astral.sh/uv/concepts/projects/layout/) and
[script locks](https://docs.astral.sh/uv/guides/scripts/#locking-dependencies).
A universal lock can contain [different resolutions for different environments](https://docs.astral.sh/uv/reference/internals/resolver/).
Choosing the first match could hide a disagreement on another platform.
Explicit membership lets projects check unlocked
scripts without guessing whether an absent lock was deleted. Snyk's
project documentation does not establish support for script locks.
Neither the Maven study nor a lock entry tells us which release the
project intended, what is installed or whether the APIs are compatible.

[GitHub Dependabot groups](https://docs.github.com/en/code-security/tutorials/secure-your-dependencies/optimizing-pr-creation-version-updates)
select packages by name patterns and update level and propose a shared
pull request. That can prevent partial updates. It leaves manual edits
unchecked. Generating both files from one version also prevents drift
when projects control both writers. A native check costs us format
support, but works on hand-edited inputs even when the worker fails.
The sync rule needs directional comments and literal equality, which
would treat `v0.16.0` and `omnicaliber-worker==0.16.0` as different.

### Contributed rules

[ADR 0081](../decisions/0081-native-rule-suites.md) separates suite membership from default selection.

`omnicaliber/no-em-dash` belongs in `rules-unslop` and runs only when
enabled. An em dash is ordinary punctuation in many projects. Checking
`One — two.` without configuration or with an empty `rules` object shall
produce no finding from this rule. Enabling it explicitly shall report
the dash. This repository [enables it](../../omnicaliber.json5).

#### Keeping the 0.15.0 em dash policy

A project that prohibits em dashes can add
`"omnicaliber/no-em-dash": {"enabled": true}` to its existing `rules` object.
Keep the same ID so configurations and suppression comments still refer to
the same check. The [configuration guide](../../docs-site/src/content/docs/reference/configuration.md#keep-the-em-dash-check)
shows how to keep other settings.

With a Markdown file containing only `One &mdash; two.`, the 0.15.0 CLI
reported one warning by default. The new defaults give no finding.
Both runs exit 0, so a script that checks only the exit code can miss the
loss of coverage. With either version, enabling the rule restores the
warning and setting its severity to `error` makes the run exit 1.
`--rule omnicaliber/no-em-dash` only narrows the enabled rules for the file.
With the new defaults alone, that selection fails with exit code 2.

[Ruff's versioning policy](https://docs.astral.sh/ruff/versioning/) treats
promotion to stable, addition to defaults and removal from defaults as
separate changes. We follow that distinction so a stable prose preference
doesn't automatically produce findings for every project.
[RuboCop reports](https://docs.rubocop.org/rubocop/latest/versioning.html#pending-cops)
that enabling new checks on upgrade broke CI builds. It now announces
pending checks before enabling them in the next major release.
We give advance notice but make no such commitment for opt-in rules.
A project's punctuation policy need never become a default.

[ESLint's v9 migration guide](https://eslint.org/docs/latest/use/migrate-to-9.0.0#-eslintrecommended-has-been-updated)
lists both additions and removals from its recommended preset. Its migration
tool can disable new checks while leaving removed checks off. We follow the
guide's two-way review and show the explicit setting for a removed default
so users can preserve coverage even when CI stays green.

Stylelint [deprecated formatting checks](https://stylelint.io/migration-guide/to-15/)
and [removed them in v16](https://stylelint.io/migration-guide/to-16/).
Formatters could handle whitespace, freeing maintainers to work on error
detection. We keep this check available because replacing punctuation can
change a sentence's meaning. An author must choose the wording.

#### Where a rule belongs

Start with a [policy pack](cli.md#sharing-documentation-presets) if existing
rules can express the preference. For example, a team can share a vocabulary
and a punctuation policy without writing a new evaluator. The
`preferred-terms` rule belongs in standard because it checks a project's
configured mappings. The rule supplies no vocabulary of its own.

For independently maintained checks, use a [worker plugin](#worker-plugins)
under the author's plugin ID. Use a command worker for trusted code that
needs the source file. For a prose check that needs isolation and can work
without the source, the CLI can run a sandboxed component.

See the [worker examples](../../examples/plugins/README.md) for runnable plugins and test cases.

Choose a native suite by the purpose of the check.

| Group               | Scope                                                      | Examples                                                    |
| ------------------- | ---------------------------------------------------------- | ----------------------------------------------------------- |
| Core                | Engine behavior                                            | `suppression-reason`, `unused-suppression`                  |
| `rules-standard`    | Broadly reusable checks, including configurable mechanisms | `json-schema`, `references-exist`, `preferred-terms`        |
| `rules-unslop`      | Opinionated writing conventions                            | `no-em-dash`, `em-dash-frequency`                           |
| `rules-engineering` | Software project conventions                               | `todo-date`, `stale-adr-reference`, `valid-adr-replacement` |
| `rules-contrib`     | Specialized checks outside the other suites                | `documentation`, `documentation-decision-model` (Issue 9)   |

Contrib accepts checks for a narrower audience, such as teams that follow a particular writing standard.
A community contribution can go straight into standard. A maintainer's own
rule can belong in contrib. Every suite requires a named maintainer,
documentation and cases that show both a finding and a similar input that
should pass. Contrib rules stay opt-in even when stable.

Give each new native rule an `omnicaliber/<name>` ID. A definition can set
`MAINTAINER` and `ATTRIBUTION` independently. Both default to OmniCaliber.
Generate the suite, maintainer, maturity and original contributor or upstream source in the native
catalog and rule reference. Derive the suite from registration and keep the
attribution with the definition. A suite move or change of maintainer must
preserve the attribution, ID, suppressions and baseline matches. Porting a
worker creates a new native ID. Document the original worker ID so users can
tell which implementation their configuration selects.

Compile accepted suites into all distributions initially. Defer a Cargo
feature until a host has a reason to omit a suite, such as a measured
browser download budget. Each optional suite adds build combinations to test.
If a host omits an evaluator, keep its description and reason in the catalog.
Enabling it must fail before evaluation and name the rule and host. A missing
evaluator differs from a [rule that can't check a file](#rules-that-cant-check-a-file).

New native contributions start in preview (`STABLE` is false). They run only when a configuration or pack
enables them. Before setting `STABLE` to true, the maintainer must review findings on
representative inputs, document known limitations and add regression cases
for false positives found during review. A stable rule stays opt-in. Changing
the defaults requires a separate review of how often users would act on the
findings and the [requirements for default rules](#rule-selection-and-defaults).

#### Which precedents to follow and why

**Academic studies.** [Tricorder](https://research.google.com/pubs/archive/43322.pdf)
tried analyzers with volunteers and reviewed samples before wider use. Follow
that practice for preview rules. Leave its 90% target for perceived accuracy
out of the acceptance criteria. A team can agree on every violation of its
house style while other teams would ignore every finding. The
[FindBugs study](https://findbugs.cs.umd.edu/papers/FindBugsExperiences07.pdf)
found that even real defects can have little impact. Ask reviewers which
findings they would fix as well as which are correct.

**Commercial tools.** [GitHub CodeQL](https://docs.github.com/en/code-security/concepts/code-scanning/codeql/codeql-query-suites)
ships queries beyond its default selection. Follow that separation so a team
can enable a specialized check without changing anyone else's results.
[SonarQube](https://docs.sonarsource.com/sonarqube-server/analyzing-source-code/importing-external-issues/about-external-issues)
shows external findings alongside its own but leaves activation to the
external tool. Keep the shared view and reject separate activation. A reviewer
should be able to see which native and worker rules a project enables in
one configuration.

**Open source.** OpenTelemetry records [component owners](https://github.com/open-telemetry/opentelemetry-collector-contrib/blob/main/docs/new-components.md)
and lists [distribution and stability](https://opentelemetry.io/docs/collector/components/extension/)
separately. Follow both practices. Its three-owner minimum would rule out
checks that one OmniCaliber maintainer can support.
[Ruff](https://docs.astral.sh/ruff/faq/) ports popular plugins into Rust.
Keep that option for rules that need shared analysis. Requiring a port for
every custom check would tie project policies to OmniCaliber releases.
[ESLint](https://eslint.org/docs/latest/use/configure/plugins) uses plugin
namespaces in rule references. Keep namespaces for independent plugins.
A `contrib/` prefix for native rules would force users to rewrite suppressions
when a rule moves suites.

## Rust JSON and JSON5 configuration

### Project cache policy

The optional top-level `cache` object accepts either `scope` or `remote`.
An omitted or empty object means `worktree`. A project can select `repository` for
[native checks in linked Git worktrees](cli.md#trusted-git-worktrees).

```json
{
  "cache": { "scope": "repository" },
  "rules": {}
}
```

To use a [named remote cache](cli.md#named-remote-caches), specify
`"cache": {"remote": "docs-route-1"}`. Start the name with an ASCII letter
or digit. Subsequent characters may also include hyphens. The host maps
the name to an authorized destination and decides whether to publish.

The [configuration schema](../../schemas/omnicaliber.schema.json) and
parser reject both keys together, unknown scopes, paths, URLs, tokens
and worker permissions in this object.
Keep the choice at project level. A file override cannot decide where
other files in the same run store their results. Only a host grant enables
[worker storage](#local-worker-cache), including for sandboxed components.

### Rule selection and defaults

- Each rule definition shall declare whether it's on by default. The defaults are
  `omnicaliber/front-matter-truncated-value`,
  `omnicaliber/suppression-reason`, and
  `omnicaliber/unused-suppression`. The default rules of a host are those that it
  registers. Registration shall reject preview and contrib rules marked on by default.
- A default rule shall accept empty options, need no host service, and be available
  in the browser. Otherwise registration shall fail.
- Without a configuration, only the default rules shall run.
- A configuration's `rules` object shall add to the default rules. An entry for a
  default rule changes its settings. Omitting the top-level `rules` key shall have the same effect as
  `"rules": {}`. Both start with the default rules before overrides apply. Other rules that the object omits shall be off.
- Each rule entry shall default to enabled. `enabled: false` shall turn the rule off,
  and is the only way to turn off a default rule. No setting turns them all off.
- Set `allow_inline_suppression` to `false` to [forbid directives from disabling a rule](finding-management.md#forbidding-inline-suppression). It defaults to `true`.
- Each rule entry may set `severity` (`error`, `warning`, or `info`) to override
  the rule's declared default. Visual, Pangram and terminology checks may set
  `confidence_threshold` in `0.0..=1.0`; other rules shall reject it. See
  [Finding severity and confidence](#finding-severity-and-confidence).
- `omnicaliber/em-dash-frequency` shall require a finite, non-negative
  `max_per_1000_words` when enabled or given options. `omnicaliber/no-em-dash` and `omnicaliber/unslop-decision-model` shall
  reject that option.
- Unknown rule IDs and unknown configuration fields shall fail validation.
- Selection shall restrict the enabled set. By default, selecting an unknown or disabled rule
  shall fail, and so shall selecting a rule that is neither configured nor on by
  default. Duplicate selections shall run once. An empty selection shall run every
  enabled rule.

#### Default rules that can't check a file

A default rule can run on a file without anyone asking for it. It's _unrequested_ if
the `rules` object, the overrides that match the file, and the caller's selection all
leave it out.

Every host shall skip an unrequested rule that can't check the file. The
[reporting rules](#rules-that-cant-check-a-file) omit it from default CLI text
and the editor server. Other outputs include it, even for
hosts that fail a requested rule, which are the
[bindings](bindings.md#checking-file-bytes) and the browser. For example,
`omnicaliber/suppression-reason` can't check text that was extracted
from a PDF. Those hosts shall list each skip in the report's `skipped` array.

A missing extractor is different, because the rule could check the file. If an
unrequested rule needs an extractor that isn't configured or can't start, the rule
shall [fail by name](cli.md#extractor-configuration), as it does without a
configuration. An explicitly enabled rule has the same requirement. For example, `omnicaliber/no-em-dash` needs `docx-text` for a DOCX
file. The rule shall also fail when the extractor runs but can't read the text, as
`pdf-text` can't on a scanned PDF page. A project that doesn't check the prose of such
files can turn the rule off, and one that has OCR can set the rule's `derivations`.
See [the reasons](#why-a-missing-extractor-fails-a-default-rule).

An SDK `run` call takes a map of rules and reads no configuration, so it shall run
only the rules in the map.

#### Comparison with other tools

Reviewed on 2026-12-14, from the documentation and, for golangci-lint and Oxlint, the
source code:

| Tool                                                                                                  | Rules without a configuration | What a configuration does                                                                          | What we follow                                                              | What we don't follow, and why                                                                                            |
| ----------------------------------------------------------------------------------------------------- | ----------------------------- | -------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| [RuboCop](https://docs.rubocop.org/rubocop/latest/configuration/inheritance.html)                     | Its default cops              | Every configuration inherits from the default one. `Enabled: false` turns off one cop.             | Adding to the defaults, and turning off one rule by name                    | `AllCops: DisabledByDefault`, which turns off every default. We have four, so naming them is short and shows the choice. |
| [Cargo and Clippy](https://doc.rust-lang.org/cargo/reference/manifest.html#the-lints-section)         | Several lint groups           | `[lints]` overrides the default level of the lints that it names.                                  | Changing only the named rules                                               | Lint groups. They need selectable presets, which we don't have.                                                          |
| [Oxlint](https://github.com/oxc-project/oxc/blob/main/crates/oxc_linter/src/config/config_builder.rs) | The `correctness` category    | `correctness` stays on unless `categories` sets it. `rules` changes single rules.                  | Keeping the defaults when a configuration doesn't mention them              | Categories, for the same reason as lint groups                                                                           |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/main/pkg/lint/lintersdb/manager.go)    | The `standard` group          | `enable` adds to the group that `linters.default` names, and `disable` removes from it.            | Adding to the defaults                                                      | `linters.default: none`, and separate lists. One entry for each rule also holds its severity and options.                |
| [Biome](https://biomejs.dev/reference/configuration/)                                                 | Recommended rules             | A setting for a rule or a group overrides the preset. Each rule declares whether it's recommended. | The override, and the declaration in the rule itself                        | `preset: "none"`, which turns off every default. We'll reconsider it when we have presets.                               |
| [markdownlint](https://github.com/DavidAnson/markdownlint/blob/main/README.md#configuration)          | All rules                     | `default` applies first, and then each key in order.                                               | Keeping the defaults when a configuration names other rules                 | `default: false`, as for Biome, and having every rule on. Many of our rules need settings or a paid model.               |
| [ESLint](https://eslint.org/docs/latest/use/configure/rules)                                          | None                          | Later objects override earlier ones. A project includes the `recommended` configuration itself.    | The merge, and the declaration in the rule itself (`meta.docs.recommended`) | Starting from nothing. A project that doesn't know about the recommended rules never gets them.                          |
| [Ruff](https://docs.astral.sh/ruff/settings/)                                                         | A selected set                | `select` replaces the defaults, and `extend-select` adds to them.                                  | Nothing                                                                     | Replacement. Selecting one rule drops the defaults, and nothing says so.                                                 |

These tools don't apply one ruleset to several kinds of file as we do, so none has a
default rule that can't check a file. Biome is the closest: it applies each rule only
to the rule's own language, and doesn't mention the others. We skip too, but we report
it, because a skipped rule must not look like a passing one.

#### Why a missing extractor fails a default rule

A skip says that the rule has nothing to check in this kind of file. A missing
extractor, or a page that the extractor can't read, means that the file can have text
that nobody checked. Other tools disagree about that case. Reviewed on 2026-12-14, from
the source code of Vale and actionlint and the documentation of Semgrep:

| Tool                                                                    | When it can't read the input                                                                                                     | What we follow                                                                                                                  | What we don't follow, and why                                                                                      |
| ----------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| [Vale](https://github.com/errata-ai/vale/blob/v3/internal/lint/dita.go) | It needs the `dita` program to read a DITA file. Without it, the file fails with `dita not found; it's needed to read DITA`.     | The failure, and naming what is missing. It's the closest case: a prose linter that needs another program to get a file's text. | Nothing                                                                                                            |
| [actionlint](https://github.com/rhysd/actionlint/blob/main/linter.go)   | It runs `shellcheck` on scripts when it finds the program. Otherwise it turns that rule off, and says so only in verbose output. | An explicit way to turn the check off                                                                                           | Turning it off by itself. The same commit could pass on a machine without the program and fail on one that has it. |
| [Semgrep](https://docs.semgrep.dev/cli-reference)                       | Exit code 3, for a file with invalid syntax, occurs only with `--strict`.                                                        | A separate exit code for a run that didn't finish                                                                               | Making it opt-in. A CI job that reads only the exit code would take unread text for clean text.                    |

We fail for these reasons:

- **It's the least surprising here.** The same file fails without a configuration, and
  when the project names the rule. Configuring an unrelated rule shouldn't change that.
  [ADR 0057](../decisions/0057-hosts-skip-inapplicable-rules.md) already separates a
  rule that doesn't apply from one that the host couldn't run.
- **It's the least error-prone.** An unwanted failure is visible, and one setting fixes
  it. An unwanted skip leaves exit code 0, so a broken extractor installation in CI could
  go unnoticed.

A default rule that required PDF text would impose an extractor on projects that
only check PDF structure. The current defaults do not require PDF text.

### Configuration schema

Configuration validation has two complementary stages:

- [schemas/omnicaliber.schema.json](../../schemas/omnicaliber.schema.json) uses
  JSON Schema draft 2020-12 to check the supplied configuration's structure. It
  shall list supported rule IDs, reject unknown fields and options that do not
  apply to a rule, and constrain numeric limits and provider settings. Base rule
  entries shall include their required options unless disabled.
- Runtime validation shall check numeric representation while loading settings.
  `Config::compile` shall validate the base rules and each override applied to
  those base rules, compile the override globs, and validate inline schemas.
  Passing the authoring schema alone does not establish that compilation will
  succeed. See [path-scoped overrides](#path-scoped-overrides) for per-input
  resolution and validation of effective combinations.

For built-in and worker rules, preserve the schema error's instance path
for [CLI diagnostics](cli.md#rule-option-schema-errors). Resolve each step
against the original rule's `options` in the base or indexed override that
supplied it. Match decoded object keys and zero-based array indexes. If two
keys on that path decode to the same name or the settings have changed
since loading, omit the location. Never search for the value by text.

Override entries are patches to base rule settings. The authoring schema shall
accept partial patches because omitted or null fields inherit their base
values. An enabled rule must still satisfy its required options. A patch that
introduces a rule without the required options can therefore pass the schema
and fail compilation. Options that do not apply to a rule shall remain invalid
in the authoring schema, including when their value is null.

A configuration may name its schema in a top-level `$schema` string, so that an
editor can complete and validate it. Every host shall accept any string there and
ignore it: it shall not fetch the schema or check the value. A value of another
type, a `$schema` in any other configuration object, and every other unknown
field shall still fail. An inline JSON Schema in a rule's options keeps its own
`$schema`, which selects the draft.

The public site shall serve the schema at
`https://www.omnicaliber.com/schemas/omnicaliber.schema.json`.
It shall be the schema from the
deployed revision, with no version in the URL.

We reviewed how other tools do this on 2026-12-11:

| Tool                                                                           | How it names its schema                                                       | What we follow                                               | What we don't follow, and why                                                                                                                             |
| ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------- | ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Biome](https://biomejs.dev/guides/configure-biome/)                           | A documented `$schema` key and a hosted URL that contains the release version | A documented key and a schema on the project's own site      | The version in the URL. We have no tagged releases yet. Add one when releases exist, because a newer schema can accept rules that an older build rejects. |
| [golangci-lint](https://golangci-lint.run/jsonschema/golangci.jsonschema.json) | Hosted URLs for the newest schema and for each minor version                  | One URL for the newest schema                                | The versioned URLs, for the same reason as Biome                                                                                                          |
| [Oxlint](https://oxc.rs/docs/guide/usage/linter/config.html)                   | A documented `$schema` key with a path into `node_modules`                    | Accepting a path, which always matches the installed version | Making it the documented default. The CLI has no package that puts a schema in the project.                                                               |
| [Prettier](https://prettier.io/docs/configuration)                             | A schema at [SchemaStore](https://www.schemastore.org/prettierrc.json)        | Nothing                                                      | Registering in SchemaStore, which finds the schema by filename without a key. It's worth doing after the configuration format is stable.                  |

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
  `omnicaliber/ubiquitous-language-decision-model`, the visual rules, accessibility checks) default to
  `warning`; subjective stylistic rules (`omnicaliber/em-dash-frequency`, `omnicaliber/unslop-decision-model`,
  `omnicaliber/pdf-title-required`) default to `info`. `omnicaliber/no-em-dash` defaults to `warning`;
  this repository raises it to `error` in its own configuration.
- **Confidence** shall be an optional raw probability the check produces: present
  for single-judgment model checks (including Pangram,`omnicaliber/svg-visual-decision-model`, `omnicaliber/image-visual-decision-model`,
  `omnicaliber/ubiquitous-language-decision-model`, `omnicaliber/sync-consistency`) and absent for deterministic and aggregate checks.
  Confidence shall never be derived from severity nor severity from confidence.
- **A confidence threshold** shall be configurable per rule only for rules that
  declare support. The image and SVG defect and pie chart rules default to `0.8`.
  Both Pangram rules default to `0.95` and warning severity.
  `omnicaliber/ubiquitous-language-decision-model` has no reporting threshold unless configured.
  The optional `confidence_threshold` shall be in `0.0..=1.0`. A model finding below its
  rule's threshold shall be treated as low-confidence: excluded from the gate and
  omitted from output unless `--show-low-confidence` is passed.
  `omnicaliber/ubiquitous-language-decision-model` keeps its glossary-policy threshold for detection;
  its reporting threshold filters the resulting captured probabilities.
  `omnicaliber/unslop-decision-model` keeps its per-detector thresholds and rejects a central threshold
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
Selecting `omnicaliber/em-dash-frequency` without configuring it is an error, because
it isn't a default rule.

## Evidence

[Rules](../../src/rules.rs), [configuration](../../src/config.rs),
[rule tests](../../tests/rules.rs), and
[frequency cases](../../examples/frequency-cases.json).

## Truncated frontmatter values

In `description: Fix conflicts on #42`, YAML gives the reader only
`Fix conflicts on`. A schema that requires a string accepts it.
`omnicaliber/front-matter-truncated-value` shall warn at the `#` and show
the text YAML leaves out. Quote the whole value to keep the text, as in
`description: "Fix conflicts on #42"`. Move an intentional comment to its own
line. The rule has no options or automatic fix. Only the author knows which
text belongs in the value.

In Markdown and MDX frontmatter, check each plain scalar value, including
nested fields and list items. One or more spaces or tabs between its end
and a `#` on the same line shall trigger the warning. This includes
`status: accepted # see notes`. A length cutoff would also miss `title: Fix #42`.
Skip keys, aliases, empty values, quoted and block scalars, `issue#42`
and comments on separate lines.

The four-repository scan in internal/741
found two matches in 493 Markdown files with frontmatter. Both lost text.
That's a small sample, but the loss was silent, so the warning is on by default.
In standalone YAML, at least 159 of about 360 matches were intentional,
including version notes after pinned actions. The rule skips standalone YAML.

### How other tools handle the example

| Tool                                                                                                                                                          | What it does                                                        | What we follow and why                                   | What we reject and why                                                             |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- | -------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| [yamllint `comments`](https://github.com/adrienverge/yamllint/blob/96246fb0d5fba8c8cba48747342de3351ea64bea/yamllint/rules/comments.py)                       | Expects two spaces before a comment by default.                     | Point at the `#` where YAML stops reading the value.     | Counting spaces. Adding a second space still loses the text.                       |
| [ansible-lint](https://github.com/ansible/ansible-lint/blob/42cd0481977e35014ec510b35e41be44fcc6f635/src/ansiblelint/rules/yaml.md)                           | Requires yamllint's minimum gap to be one space.                    | Nothing.                                                 | Accepting a single space without warning misses the example.                       |
| [eslint-plugin-yml `plain-scalar`](https://github.com/ota-meshi/eslint-plugin-yml/blob/52e2f0491c749cb8475238040bfc579a0037f095/docs/rules/plain-scalar.md)   | Can require quotes on all strings.                                  | Recommend quotes because they keep the `#` in the value. | Requiring quotes everywhere would flag correct values like `status: accepted`.     |
| [Agent Skills reference parser](https://github.com/agentskills/agentskills/blob/83021e2be457a9b6679148719c1f6074f0ad975e/skills-ref/src/skills_ref/parser.py) | StrictYAML returned the shortened description in the reported test. | Nothing.                                                 | Treating a successful parse as sufficient. A valid string can lose an instruction. |
| [agnix](https://github.com/agent-sh/agnix/blob/8baba70573797342196167020692fd512d3533aa/knowledge-base/VALIDATION-RULES.md)                                   | The reported skill check gave no warning about lost text.           | Nothing.                                                 | Silence leaves authors unaware that agents won't see the rest of the description.  |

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

The rule converts decoded YAML values into JSON values. Missing or empty
frontmatter becomes an empty object, allowing `required` to enforce field presence.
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
source envelope, including quoted or multiline spelling. By default, collection
violations and missing-property errors point to the collection's start.

When `additionalProperties: false` rejects one key, the finding keeps the
object's JSON Pointer and highlights the key in that mapping. The excerpt
preserves the YAML spelling, including quotes. For example, `Install: local`
gives the excerpt `Install`. If the validator groups several keys in one error
or the rule cannot locate a unique key, the finding keeps the validator's
message and points to the start of the mapping with an empty excerpt.

Without frontmatter, the anchor is byte zero. Findings use the existing
source ordering, suppression, and baseline mechanisms. YAML comments and
strings inside frontmatter cannot introduce suppression directives, even in
a plain CommonMark snapshot. When the block is missing, a Markdown directive on the first line can
suppress a finding at byte zero.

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
document. Missing project files and malformed frontmatter are input errors.

The example exits 0 without findings, 1 with findings, and 2 on errors. It does
not register a built-in rule or change the main CLI configuration. Its unit tests
cover combined exceptions, document isolation, word boundaries, decoded source
locations, prose exclusions, and invalid metadata.

## Path-scoped overrides

To choose an additional configuration for one captured file based on a
field in another, use [resource-aware policies](websites.md#resource-aware-policies)
in the API host. The host can use the same configuration even when
the temporary directory falls outside the repository.

Overrides change the rules for a file. The top-level `exclude` array instead
keeps files out of directory and glob discovery. See the
[input contract](cli.md#inputs-and-output).

Configuration accepts an optional ordered `overrides` array. Each entry requires
nonempty `files` and a `rules` object, and may supply `exclude`. Both
pattern fields contain arrays of strings. Unknown entry fields fail validation.
Provider settings cannot be overridden per file.

Patterns use `globset` with literal separators and no backslash escaping. They
are case-sensitive and relative to the configuration directory. `*` and `?`
do not cross `/`; `**` supports recursive matching, including zero intermediate
directories in `docs/**/*.md`. Character classes and brace alternatives use
`globset` syntax. Empty patterns, leading `/`, backslashes, and `.` or `..` path
components are rejected. Input paths are made absolute and normalized lexically.
Files outside the configuration directory receive base rules only. Stdin has no
path and receives base rules only.

A path below the configuration directory shall match as written. Any other path
can reach that directory through a symlink. When one of its parent directories is
really the configuration directory, the rest of the path shall match as written.
Otherwise the file's directory shall be compared by its real location. A symlink
inside the project thus matches where the link stands, whatever the route to the
project. The top-level `exclude`, the exclusions of an override, and the
`paths` signals of a [conceptual type](#conceptual-types) shall match the same
path. [Paths through symlinks](#paths-through-symlinks) compares this with other
tools.

An override matches when at least one include pattern matches and no exclusion
matches. Exclusions affect that entry only. Their patterns follow the same rules
as the top-level `exclude`: a pattern that matches a directory covers everything
below it, and `!` patterns fail. Apply matching entries in array order.
Within a rule, supplied common controls replace earlier values independently.
A supplied `options` object replaces the entire previous options object; omitted
or null values inherit. Option fields are never merged individually. A new rule defaults to enabled.
A disabled rule may omit `options`. Validate every supplied object, including
`{}`, even when disabled. Enabling a rule requires valid effective options.
For example, a draft override can set `"omnicaliber/required-sections": {"enabled": false}` alone, even if only another override supplies headings.

[ESLint configuration objects](https://eslint.org/docs/latest/use/configure/configuration-files)
let authors scope rules to files without a global rule list. We follow that
practice because an empty base adds no information. Keep the required
`rules` key inside each override so an author can distinguish an intentionally
empty patch from a missing rule list. Like [ESLint's severity changes](https://eslint.org/docs/latest/use/configure/rules),
turning a rule off preserves its settings. We keep the switch separate from
severity so an exception can restore the original severity by enabling the rule.

[Yin et al.](https://web.eecs.umich.edu/~ryanph/jhu/cs624/spring21/readings/misconfig-study.pdf)
found parameter mistakes that violated explicit constraints in commercial and
open-source systems. That supports checking supplied options and rejecting
misspelled keys early. The study did not compare lint configuration formats
or measure how often authors miss a policy case or an exemption.

Validate base rules and every override before checking input. Each override must
be valid when applied to base rules alone, including disabled rules. Invalid
patterns, unknown rules, invalid schemas, and invalid limits fail even if the
override matches no input. An override cannot rely on an earlier override to
supply a required option. Effective combinations are also validated. By default,
explicit selection fails on each unknown, unconfigured or disabled rule.

With `check --rule ID --selection configured`, skip a known rule where the effective
configuration disables or omits it. Record the reason as `disabled or unconfigured for this path`. Apply the usual format and service checks.
Each named rule must still have an eligible input. Unknown IDs, invalid
options and unreadable inputs still fail. A file-set rule still requires
an enabled base entry and a requested member. In both modes, a member with
no document format can satisfy a file-set rule alone. It cannot satisfy
a second rule that needs a document.

For example, a disabled `omnicaliber/required-sections` with only
`options.level` fails validation even if an override supplies `names`.
Put both keys in the base and set only `enabled: true` in the override.
[Inspect the policy](cli.md#inspecting-a-disabled-rule) to compare a guide
with an excluded draft. Inspection accepts both paths even when neither
enables the rule. Keeping explicit selection strict prevents an empty
selection from passing as a successful check.

[Ruff distinguishes replacing a selection from extending it](https://docs.astral.sh/ruff/linter/).
Its [migration notes](https://github.com/astral-sh/ruff/blob/main/BREAKING_CHANGES.md)
document a change where `--select F` can re-enable an ignored `F401`.
We reject both replacement and extension for `check --rule`. It filters
the enabled rules. `--selection strict` and `--selection configured` differ
only in how they handle disabled or missing entries. Otherwise a focused
check could turn on a rule the author disabled for drafts. That risk is
our inference from Ruff's example.

### Overrides that match no file

A renamed directory can turn off its rules while the check still passes. When a
run covers the whole project, `check` and `describe` shall therefore name each
`files` pattern that selects no file. They shall print one line for each such
override to standard error, with its position in `overrides` counted from zero.

- A run covers the whole project when one input is a directory that contains the
  configuration's directory, or is that directory. Both are compared after
  resolving symlinks. Other runs shall report nothing unless `check` requests a
  [project inventory](cli.md#focused-override-checks). That includes a glob, files named by a hook, editor
  buffers, and MCP paths.
- A pattern selects a file when it matches an input or inventory path and the
  override's `exclude` doesn't. Files named beside the directory count. Stdin
  doesn't, because overrides never apply to it. Members of selected file-set
  rules also count for overrides that configure those rules, even when
  the batch leaves the rule idle.
- Each pattern counts as a whole. `{docs,old-docs}/**` selects a file while `docs`
  exists, so a stale alternative inside braces goes unreported. Separate patterns
  are each checked.
- The line shall say whether the override still applies through another pattern.
- The line shall give the reason for each pattern. Either no file matches it, it
  matches only files that the run skips, or the override's own `exclude` covers
  every candidate path that it matches. For skipped files it shall name one. A file
  can be skipped because it is ignored, excluded, or of a type that
  discovery leaves out.
- To find the reason, the host shall search the configuration's directory without
  ignore files. It shall leave out `.git` and shall not follow symlinks below that
  directory. When it meets a linked directory that a pattern's path could pass
  through, or one that it can't read, the line may say only that the pattern
  matches no eligible project path.

The report is a warning and shall not change the exit status or the findings.
With `--error-on unmatched-override`, `check` shall exit 2 when it reports a
pattern. It shall still check the files, report their findings, and write the file
that `--write-baseline` names. JSON and SARIF reports from `check` shall list
each pattern as a [command notification](cli.md#command-outcome), at level `error`
with the option and `warning` without it. The document from `describe` shall not,
because it describes rules and has no outcome. The option shall collect project evidence on focused runs. It conflicts with
`--watch`. Watch mode shall report no unmatched overrides, because it fixes its
list of files when it starts.

Two other kinds of pattern get no such report:

- **The top-level `exclude`.** When one of its patterns goes stale, the run checks
  more files, so the mistake shows up in the findings.
- **`documents` in a [reference type](references.md).** It matches files in the
  project inventory, which isn't the list of files that a run checks.

The [ESLint migration guide](https://eslint.org/docs/latest/use/configure/migration-guide#ignoring-files)
documents a change in scope. Matching a nested `temp.js` now requires
`**/temp.js` in flat config. We reuse discovery filters for the extra walk
because a separate matcher could count an ignored file and hide a stale
pattern. [ESLint warns and skips](https://eslint.org/docs/latest/use/configure/ignore#ignored-file-warnings)
when given an ignored file directly. We count explicit inputs because the
CLI checks them. Otherwise an override could appear stale while it applies
to a requested file. `--no-ignore` disables ignore files for the walk.
`--force-exclude` extends top-level exclusions to explicit paths.

#### Unmatched overrides in other tools

We ran these tools on 2026-12-13 with a pattern for a directory that doesn't
exist. The golangci-lint and PHPStan rows come from their documentation.

| Tool                                                                  | Behavior                                                                                                                                        | What we follow                                                   | What we don't follow, and why                                                                                                                                      |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| ESLint 10.17.0                                                        | Says nothing about `files` in a configuration object. An unmatched glob on the command line fails.                                              | The failure for a command-line glob                              | The silence. Both mistakes leave files unchecked, so we report both.                                                                                               |
| Ruff 0.17.7                                                           | Says nothing about `per-file-ignores`, even with `--verbose`.                                                                                   | Nothing                                                          | The silence. A stale ignore in Ruff brings findings back, so people notice it. Our overrides can also enable rules, and losing those is invisible.                 |
| Prettier 3.10.2, Biome 2.6.11, Stylelint 18.2.0                       | Say nothing about `overrides`.                                                                                                                  | Nothing                                                          | The silence, for the same reason.                                                                                                                                  |
| [Knip](https://knip.dev/reference/configuration-hints) 6.56.0         | Prints a hint for each unmatched `entry` or `ignore` pattern and exits 0. `--treat-config-hints-as-errors` exits 1.                             | A warning by default, for each pattern, and an option that fails | Exit status 1, which we reserve for findings. Its `--no-config-hints`, because nobody has needed to hide the warning yet. Its hint gives no reason, and ours does. |
| [mypy](https://mypy.readthedocs.io/en/stable/command_line.html) 2.4.1 | Says nothing unless `--warn-unused-configs` is set. It then names unused sections and exits 0. A run on one file names the sections for others. | Naming the unused entries                                        | The opt-in, because people who don't suspect a stale pattern won't turn it on. Reporting on a partial run, which is wrong about every file that the run left out.  |
| [golangci-lint](https://golangci-lint.run/docs/configuration/file/)   | Logs a warning about unused exclusion rules when `warn-unused` is true. The default is false.                                                   | A warning                                                        | The opt-in, as for mypy.                                                                                                                                           |
| [PHPStan](https://phpstan.org/user-guide/ignoring-errors)             | Reports ignored errors that no longer occur, unless `reportUnmatchedIgnoredErrors` is false.                                                    | Reporting by default                                             | A setting in the configuration. Whether a stale pattern fails depends on the run, so we use a command-line option.                                                 |

We warn instead of failing because projects can share a configuration that lists
directories that only some of them have. A project with its own configuration can
pass the option in CI.

[Pattern tests](../../tests/configuration.rs) and
[CLI tests](../../omnicaliber-cli/tests/unmatched_overrides.rs) cover this section.

### Resolving overrides in the API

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
We also use the nearest configuration, but for the whole run, and we merge nothing
from its parents. See [configuration search](cli.md#configuration-search).
[Quarto metadata](https://quarto.org/docs/projects/quarto-projects.html#shared-metadata)
merges objects and combines arrays across scopes. We replace schema values as a
whole because combining two schemas' fields could produce an unintended validator.
The same whole-object replacement applies to all rule options.

#### Paths through symlinks

A configuration and a file can reach one directory by different routes, for
example when an editor opens a project through a symlink. These tools were run on
2026-12-13 with a pattern for `docs/**`, from the real directory, on a file named
through a symlink to that directory:

| Tool                                                             | Behavior                                                                                      | What we do                                                                     |
| ---------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| ESLint 9.39.5                                                    | Doesn't check the file, and warns that it's `outside of base path`.                           | Depart: the file is in the project, so check it with its settings.             |
| Prettier 3.10.2                                                  | Formats the file without the override, and says nothing.                                      | Reject: different settings would apply with no sign of it.                     |
| Biome 2.6.11                                                     | Checks the file without the override, and says nothing.                                       | Reject, for the same reason.                                                   |
| Ruff 0.17.7                                                      | Finds the configuration from the file's own path, so both take the same route and it matches. | Follow the result. Our configuration comes from the working directory instead. |
| [Git `includeIf "gitdir:"`](https://git-scm.com/docs/git-config) | Matches a pattern against both the path as written and its real path.                         | Follow in part: the path as written decides when it's inside the project.      |

We don't try both spellings for a path inside the project. One file could then
match two patterns, and a link that a project places under `docs/` on purpose
would lose the settings for `docs/`.

[Configuration tests](../../tests/configuration.rs) cover ordered matching,
exclusions, inheritance, new rules, normalized paths, stdin, outside paths, invalid
unmatched entries, and strict selection. [CLI tests](../../omnicaliber-cli/tests/cli.rs) cover JSON5
discovery, ambiguity, strict JSON, matching from another working directory,
per-input metadata parsing, and avoiding credentials for unmatched remote rules.

## Conceptual types

`requires` in a rule entry names the conceptual type that a file must have, and
`facets` declares how to decide it ([ADR
0026](../decisions/0026-conceptual-type-facet.md)). The host
shall decide each file's types once, before any rule reads the file, and shall
apply the result to built-in rules, worker rules, and
[linked-source rules](#synced-values) alike.

- Signals shall decide first: frontmatter, then `paths`, then `filenames`. When
  one matches, the host shall ask no model.
- When the type doesn't match, the host shall [skip and report the rule](#rules-that-cant-check-a-file). A skip shall not make the run incomplete.
- When no signal matches and the namespace has a `question`, the decision model
  shall decide from the file's text, or from the pixels of a PNG file. Other
  binary files need a signal.
- Frontmatter that doesn't parse might declare a type. When the namespace has
  `front_matter` signals and no path or filename matches, the host shall not
  decide the type, and shall not ask the model.
- When the host can't decide a type, each rule that requires a type from that
  namespace shall fail, and the message shall give the reason. Other rules shall
  still run and shall still offer fixes.
- `--plan` shall apply signals. It shall count a rule whose type only the model can
  decide, because the model might admit it.
- `--fix` shall decide types once, from the original text. The check of the fixed
  text shall decide them again.
- Rules on images inside a document shall use
  [each image's type](images.md#classification-and-completion), not the
  document's.

### When classification needs a model

A rule that calls no model can still require a type that only the model can
decide. The CLI, watch mode, and the MCP server shall then connect the model when
the first such file needs it, and not before. A run whose signals decide every
type shall need no credential. If the connection fails, for example because a
credential or a price is missing, only the rules with an undecided type shall
fail. A model rule that applies to an input still needs its credential before the
run starts.

The editor server never calls a model. It shall name a rule whose type only a
model could decide among the [rules that it doesn't
run](lsp.md#rules-that-need-a-service).

Comparable tools, reviewed on 2026-12-13:

| Tool                                                                             | Behavior                                                                                                        | What we do                                                                                          |
| -------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| [pre-commit](https://pre-commit.com/#pre-commit-install)                         | Creates a hook's environment the first time the hook runs, unless `install --install-hooks` creates it earlier. | Follow: set up a service when the first file needs it.                                              |
| [typescript-eslint](https://typescript-eslint.io/getting-started/typed-linting/) | Type information is opt-in, because it makes TypeScript analyze the project before linting starts.              | Depart: the configuration already asks for the type with `requires`, so it needs no second setting. |
| Our own [model rules](cli.md#credentials)                                        | Load their credential before the run starts, if a rule applies to an input.                                     | Depart for classification: nothing shows that a file needs the model until its signals are read.    |

We considered requiring a credential whenever a rule's type has a `question`. A
project whose paths decide every type would then need a credential that it never
uses, in CI as well.

Evidence: [type gate](../../src/execution/file_type.rs),
[worker and built-in rules](../../omnicaliber-cli/tests/worker_run.rs), and
[MCP parity](../../omnicaliber-cli/tests/mcp.rs).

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
through the configured selection provider, and report a verdict for the claims that clear the gate. It is opt-in,
has `Prose` analysis and `Document` locality, and requires the async runner and a
decision provider. The full contract, including the claim overlay and the egress
gate, is in [fact-checking](fact-checking.md); this section records its rule
surface.

Its `fact_check` option shall accept optional
[reader and project context](fact-checking.md#reader-and-project-context)
in `salience_context`. It shall carry a `salience_floor` in `[0, 1]` (default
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
SVG prose shall also support the shared em-dash rules and async `omnicaliber/unslop-decision-model`.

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

Length rules shall require a non-negative integer `max_chars` when enabled
or given options. Other rules shall reject that option. HTML rules shall reject `schema`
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

### Secret options in writing guidance

Let rule authors mark sensitive configuration inputs in their options
schemas. For example, an API key could use `"$ref": "#/$defs/secret"`,
where the shared string schema declares `"format": "secret"` or a dedicated
annotation. The host would follow references and nested schemas after
overrides and withhold any value marked secret. If it cannot resolve the
schema or the annotations disagree, withhold the value too.

Once the host can distinguish these cases, an instruction could include
an unmarked string such as a required title prefix. Quote it as data and
escape Markdown and line breaks so the value cannot add instructions.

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

### Document structure and record indexes

The [spec-driven development guide](../../docs-site/src/content/docs/how-to/spec-driven-development.md)
uses [required sections](#required-sections) to check heading names and levels.
An empty section passes. A separate content check would need to decide
whether a subsection or a template comment counts as content.

The guide leaves these checks to projects. Consider general rules for them.

- The number in a record's filename matches the number in its title.
- An index lists each record once, under the right number.
- A sequence of record numbers has no gaps. This check should be optional.

Index coverage, unique numbers, and gaps need the complete inventory, so that
deleting a record without updating the index is reported.
[ADR 0050](../decisions/0050-host-assembled-project-relationships.md) checks one
document at a time, so a check on the index file could own the coverage
findings. Its follow-up to move this repository's
[ADR numbering check](../../examples/structured/README.md#repository-adr-numbering)
onto project relationships would remove the generated inventory.

Findings should point to the title, field, or index entry at fault. A project
should be able to adopt these rules without renumbering old records, and to
exempt templates and reserved numbers.

## Project policy tests

Use `omnicaliber test suite.json` to check what the project enforces after a
configuration change or an upgrade. Use
[`plugin test-suite`](#rule-testing-harness-for-plugin-authors) to isolate one
rule, check its messages or test its fixes. Selecting only the prose rule
would miss a bug that appears when a second rule reads frontmatter.

For example, suppose the project enables `omnicaliber/no-em-dash` and
`omnicaliber/front-matter-truncated-value`. An override for
`content/articles/*.md` includes `Title` in `structured.front_matter_fields`.
Save this suite beside the configuration.

```json
{
  "config": "omnicaliber.json5",
  "cases": [
    {
      "name": "flag a dash in the title",
      "path": "content/articles/example.md",
      "text": "---\nTitle: Hello — world\nSlug: hello-world\n---\n\nSome text.",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [2] }]
    },
    {
      "name": "allow a comma in the title",
      "path": "content/articles/example.md",
      "text": "---\nTitle: Hello, world\nSlug: hello-world\n---\n\nSome text.",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [] }]
    }
  ]
}
```

For multiline input, replace `text` with `"fixture": "sample.md"`. A single-file case
shall supply exactly one of these fields. Read the selected fixture as UTF-8
relative to the suite. Report the case, logical path, source path and read
error if loading fails. Continue with other selected cases. A missing file
cannot supply evidence for a clean result.

The [example suite](../../examples/rule-cycle/suite.json) checks two versions
of `post.md`. The multiline sample puts the phrase on line four. Inline text
puts it on line one. From the repository root, run both commands and compare
the result for the first case.

```sh
omnicaliber test examples/rule-cycle/suite.json
omnicaliber test examples/rule-cycle/suite.json --case 'runtime wording'
```

The runner shall resolve `config` from the suite directory and each literal
`path` from the configuration directory. Absolute fixture paths and parent
steps are invalid. The host shall never write fixtures to their logical
paths. A single-file case reads other members from the checkout.

### Check several files together

Run the [API suite](../../examples/api-policy/suite.json) from the repository
root. The first case documents every handler. The second adds a handler
for `/teams`. The third adds the missing line to the spec.

```sh
omnicaliber test examples/api-policy/suite.json
omnicaliber test examples/api-policy/suite.json --case 'undocumented route' --verbose
```

To reproduce a failure, change the expected line from 2 to 1 in a copy
beside the suite. The focused run shall report line 2 of `app.ts` and exit 1.
The [policy](../../examples/api-policy/config.json) raises the severity
for TypeScript. The suite uses paths relative to `examples/api-policy`.
The `name-sets` selectors use paths from the Git checkout root, so they
include `examples/api-policy/`. Outside Git, the case uses the configuration
directory as its root. Remove that prefix from both selectors there.
As in `check api.md app.ts` with that configuration in its directory, the
comparison reports one error on the handler and none on the spec.

- Supply `files` and `check` together. Omit case-level `path`, `text` and
  `fixture`. Give each member a distinct configuration-relative path and
  exactly one of `text` or `fixture`. Load every listed source before
  planning. A read failure invalidates the case, including its assertions.
  Continue with later cases. A deliberately omitted member stays absent
  even if the checkout contains it. A required linked read then interrupts
  that rule. Check independent assertions as usual.
- List distinct literal members in `check`. Require at least one. Pass the
  list to one ordinary run plan so each path gets its own overrides and
  each group runs once. Other members supply context only. Rule globs
  match the supplied inventory. Never expand a checked path as a glob
  or discover extra targets from a directory.
- Give each member expectation a checked `path` when several paths run. With one
  target the path is optional. Compare each rule once per checked path.
  The report artifact owns the check. Compare the primary path and line
  together. An omitted primary path means the checked path. Check coverage,
  nonblank input and sentence selection separately for each target.
  Reject `stop` and `--fresh-trials` for multiple targets. A document stop
  has no checked path and trial summaries group by case and rule. Either
  could attribute one file's result to another. Use a single checked
  member with the same peers to test those features.
- Use the suite configuration for all cases. To pin a policy, commit
  that configuration beside the suite. To test the current project,
  reference its configuration directly. Changing it can change the result.
  Reject absolute member and fixture paths and parent steps. Logical
  members never follow checkout symlinks. Explicit fixture sources use
  normal filesystem reads and can follow symlinks outside the suite.
  Trust the suite, configuration and workers. Git, external programs
  and direct filesystem reads can still see the checkout.

For local references, use the configured project inputs and validate the
declared roots as usual. In a `files` case, inventory only the supplied paths
under those roots. Skip the checkout walk, including its ignore files and
symlinks. Use the same logical paths and fixture contents for the source,
target and heading lookup. An omitted target can prove a link is broken.
If the host cannot read a listed fixture as UTF-8, report an
execution failure. A single-file case replaces only the primary file.
Ordinary project checks keep their checkout inventory.

#### Why use an explicit inventory?

TypeScript compiler tests
use filename directives to put several virtual files in one example.
Follow that grouping with JSON fields so a directive cannot shift a line
or invalidate structured data. Reuse long samples by naming the same
fixture in several cases. Inline changes keep a small repair easy to review.

[pytest](https://docs.pytest.org/en/stable/how-to/tmp_path.html) gives each
test a temporary directory. Use that for integration tests of real discovery,
ignore files and symlinks. Reject a second directory format for policy
cases. A walk would pick up stray files and require a copy of the tree for
each small change. The explicit list costs an edit when a file moves,
but travels with the suite. Like [Go MapFS](https://pkg.go.dev/testing/fstest#MapFS),
keep a private map per case. Copying files to disk would still leave
absolute reads by workers outside the test's control.

[JetBrains project fixtures](https://plugins.jetbrains.com/docs/intellij/test-project-and-testdata-directories.html)
copy several files and open the first in an editor. Keep the distinction
between targets and context. Reject list order as a selector because
reordering the example could change which overrides run.
Adapt [ESLint RuleTester](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester)
by keeping filenames and expected lines but running the policy together.
Separate runs could each report the same undocumented route.

[Salesforce Apex tests](https://trailhead.salesforce.com/content/learn/modules/apex-testing-prepare-for-unit-testing/get-data-for-your-tests)
isolate records while retaining setup metadata. Likewise keep the policy
available. Reject per-case configuration overrides because they could
mask a regression in the project configuration. These product guides
give no measurements of the cost of maintaining either fixture layout.

[Research on test dependence](https://homes.cs.washington.edu/~mernst/pubs/deptest-impact-tr150301-abstract.html)
examines how selection and ordering change results. Compare a focused
case with the full suite after editing a namesake on disk. That checks
fixture isolation for this example. It cannot establish that a worker
has no hidden state.

[CheckList](https://aclanthology.org/2020.acl-main.442/) tests specific
capabilities with small examples and controlled changes. Follow that method
when reducing review feedback. For a link test, change the checkout heading
and require the same result. Change the fixture heading and check that the
result changes. Reject automatic label generation from the
current output because it would preserve the false alarm under review.
The paper studies NLP tasks. It cannot settle which exceptions a project
allows. The [regression skill](../../skills/omnicaliber-regression/examples.md#keep-the-server-and-readme-together)
shows how a one-way comparison can pass the allowed case and miss the violation.

Each suite needs at least one case. Give each case a unique name and at
least one expectation. By default the host shall run the rules that `check` would select
for that path, with the same overrides, parsers and workers. Only after the
run shall it compare findings for each named rule on the fixture. List a rule
once per checked path. Include every one-based primary line, repeating a line for multiple
findings. Order and display filters have no effect. Other findings do not
fail the case. An unexpected interruption fails it even if the rule has no
finding expectation.

An empty `lines` array requires nonblank text, a completed check with no
findings and [evidence of a target](cli.md#rule-coverage-for-one-run).
A disabled, skipped or empty rule cannot pass.
A document worker must report a positive `targets_examined` for the file.
A file-set worker must [name the examined member](#how-workers-count-targets)
during a completed comparison with a positive count. Apply the member's
effective configuration even when the host only reads the file for the
comparison. The host cannot verify the worker's claims independently.

For Unslop and glossary decision rules, `lines: []` requires at least one
[selected sentence](accounting.md#planning) for that rule on the case path.
Sum counts across prose blocks. A cached answer counts because the rule
still evaluates the sentence. Requiring a new request would charge twice
for the same evidence. A failed request still leaves the check incomplete.
When selection is empty, report how many sentences the filter excluded
and how many suppressions removed. Ordinary `check` can finish cleanly
when a document mentions none of the vendors in a filter.

Each expectation shall use exactly one of `lines` or the following assertions.

- `{"rule":"omnicaliber/unslop-decision-model","filtered":true}` requires
  a completed rule with no findings, at least one sentence excluded by
  `candidate_contains` and none selected. An empty document, suppression
  alone or missing selection evidence cannot prove the filter worked.
- `{"rule":"omnicaliber/required-sections","out_of_scope":true}` requires a
  known rule with no entry after defaults, base settings and matching overrides
  take effect. Reject unknown names even when the rule has no findings.
  An enabled rule remains in scope if it skips the format, has no targets,
  completes cleanly or stops. An explicit exemption also fails this assertion.
- `{"rule":"omnicaliber/no-em-dash","disabled":true}` requires a known rule
  with an effective `enabled: false` at the fixture path. A missing entry,
  suppression, format mismatch or lack of targets proves no exemption.
- `{"rule":"omnicaliber/no-em-dash","findings":[{"line":1,"severity":"error"}]}`
  compares a nonempty multiset of primary lines paired with emitted levels
  (`info`, `warning` or `error`). Repeat a pair for each occurrence. A change
  in level fails even if the primary line stays the same. Show both lists.

### When the finding points to a peer

Suppose only `config.ts` runs and `OLD` occurs on line 2 of `.env.example`.
The outer path names the check. Give the occurrence its own path in
`findings` even if both files have a line 2.

```json
{
  "path": "config.ts",
  "rule": "omnicaliber/name-sets",
  "findings": [{ "path": ".env.example", "line": 2, "severity": "error" }]
}
```

Compare every occurrence under that check. Any peer finding fails
`lines`, including `lines: []`. If both files run and the example file
owns the finding, assert `lines: [2]` on `.env.example`. Coverage and
baseline matching still belong to the [reporting check](#report-differences).
Reading a peer gives it no coverage.

Follow [Semgrep](https://docs.semgrep.dev/writing-rules/testing-rules)
in tying a line to its source file. Inline annotations would change the
test input. Like [GitHub code scanning](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support),
use the primary location. A related location could point to the other
side of the comparison. Apply [CheckList](https://aclanthology.org/2020.acl-main.442/)'s
controlled changes by moving only the primary path while holding the
line and level fixed. That research tests language models and gives no
rule for assigning baseline ownership.

### Test a clean comparison

Use `{"rule":"links/check","clean_comparison":true}` once without a path
to check a file-set rule across the entire run. Require a completed
comparison, a positive target count and no findings anywhere for the
rule, including suppressed or withheld findings. Reject a stop for that
rule. An interruption leaves the assertion unassessed.

Suppose a worker checks one link in `a.html` and skips `b.html`. A total
of one can establish that the comparison ran. To assert `lines: []` on
`a.html`, the worker must also name it in `examined_files`. Fail the same
assertion on `b.html`. A collected fact proves only that the worker had
something to check. If the comparison reports a problem in `b.html`,
the clean assertion on a covered `a.html` can still pass.

[Azure Pipelines](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/vstest-v3)
can enforce a minimum number of tests. Use that threshold for the whole
comparison. For a member, follow [coverage.py](https://coverage.readthedocs.io/en/latest/contexts.html)
in recording what ran in a specific context. A total loses that association.
[Schuler and Zeller](https://www.st.cs.uni-saarland.de/publications/details/schuler-icst-2011/)
distinguish executed statements from those that influence a test verdict.
That distinction motivates rejecting collection alone. Their experiments
do not show that a worker named every file correctly or tested every link.

### Why test the filter separately?

- [pytest](https://docs.pytest.org/en/stable/reference/exit-codes.html)
  distinguishes zero collected tests from a pass. We make that distinction
  inside each case. The suite ran, so missing coverage fails an assertion.
- [Azure Pipelines VSTest](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/vstest-v3?view=azure-pipelines)
  can require a minimum number of executed tests. We require one target
  per clean assertion. A suite total could hide a typo in one filter.
- [CheckList](https://aclanthology.org/2020.acl-main.442/) separates language
  capabilities and test types. We separate sentence selection from model
  judgment because either can produce zero findings. These sources do
  not establish whether one sentence represents the project's vocabulary
  or whether a fresh model response would agree with a cached one.

### Focus a policy case

Use `--case` to pick a case by name. Within that case, `rules` limits
execution and `expect` checks results. Omit `rules` to test interactions
across the project. Run `omnicaliber test suite.json --verbose` to see
which rules completed and which the host skipped.

Suppose a worker requires `other/*.md` and the project checks em dashes.
Even with a match on disk, the full policy cannot find that member in
this isolated input. The focused case needs just one file.

```json
{
  "name": "dash",
  "check": ["a.md"],
  "rules": ["omnicaliber/no-em-dash"],
  "files": [{ "path": "a.md", "text": "Here — there." }],
  "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [1] }]
}
```

For a policy that compares setting names, select
`["omnicaliber/name-sets"]` and supply both `README.md` and `config.ts`.
Add `"omnicaliber/no-em-dash"` to the list to check prose in the same run.
Even if only the comparison has an expectation, an unexpected failure
in the prose check fails the case.

- Require a nonempty array of distinct, nonblank, exact rule IDs.
  Every `expect` and `stop` rule must appear in it. Check these constraints
  during listing too. Resolve identities against the registry and plugin
  manifests at execution. Unknown IDs are input errors.
- Apply selection before discovering file sets or requesting services.
  Keep the configured overrides, exclusions, parsers, linked inputs and
  providers needed by selected rules. Unrelated workers and models receive
  no requests. The full configuration must still compile.
- Selection cannot enable a rule. Allow `disabled` and `out_of_scope`
  assertions even if every selected rule skips the path. A complete file
  set outside the checked paths can skip the case. A missing required
  member still interrupts the comparison. Keep the same
  target evidence, interruption and finding checks as a full case.

#### Focus a name comparison

A case may set `"comparison": "routes"` with `"rules": ["omnicaliber/name-sets"]`.
Resolve the exact nonblank string against the optional `id` on each comparison.
Reject blank or duplicate IDs within one list at configuration time.
At execution, require exactly one declaration across base and override lists.
Every checked path must belong to that pair and use its enabled options.
Validate the full policy before narrowing the list for planning and execution.
Keep the pair's limits, required peers and primary finding locations.
Omit `comparison` to exercise all applicable pairs and omit both fields for
the full policy. A focused pass cannot establish [project coverage](#scope-and-evidence).

The [example](../../examples/name-sets/README.md#test-one-comparison) omits
a fixture for a second comparison on the same file. This addresses the
blog's hook tests, where adding a comparison made existing cases require
unrelated fixtures. Preserve evidence and uncertainty by making each
omission explicit. Adapt [dbt's named tests](https://docs.getdbt.com/reference/resource-properties/data-tests)
so moving a pair cannot redirect a case by index.
[Semgrep's rule annotations](https://semgrep.dev/docs/writing-rules/testing-rules)
identify the rule but both pairs have the same rule ID.
Keep integration cases because [interaction testing](https://www.nist.gov/publications/practical-combinatorial-testing)
can expose faults that isolated inputs miss. These sources don't measure
how many cases a project needs. Authors or their agents choose examples
and exceptions. The runner never infers them from missing files.

#### Why list rules separately?

[Ruff](https://docs.astral.sh/ruff/linter/#rule-selection) accepts individual
codes and prefixes. Use exact IDs so adding a rule cannot expand a small
test or incur a new model charge. Like
[AWS Config](https://docs.aws.amazon.com/config/latest/APIReference/API_StartConfigRulesEvaluation.html),
let authors request several named rules together. AWS evaluates the last
known resource state. That would hide a missing `config.ts` here, so
`files` remains the complete inventory for host reads.

[Kyverno](https://kyverno.io/docs/kyverno-cli/reference/kyverno_test/)
can filter test cases by rule, policy and resource. Keep case selection
on the command line but store the rule list with its fixtures. Otherwise
a teammate running the suite without a filter would need the missing
`other/*.md` file again. The guide describes filtering cases and makes
no promise about unrelated provider requests.

Deriving the list from expectations saves repeating the dash ID. It also
drops the prose check from the two-rule example when the author asserts
only the names. Keep the existing full runner as the default so a case
can catch an unexpected worker failure without asserting its findings.

[ESLint RuleTester](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester)
and the [plugin harness](#rule-testing-harness-for-plugin-authors) isolate
one rule. [Datadog Cloud SIEM](https://docs.datadoghq.com/security/cloud_siem/detect_and_monitor/custom_detection_rules/create_rule/)
also lets an author test a detection rule with sample logs. Keep the
plugin harness for messages and fixes. A second suite for
the dash would duplicate the README and lose the shared execution.
Follow [CheckList](https://aclanthology.org/2020.acl-main.442/) in testing
one capability with controlled examples, such as removing only the peer.
Its NLP studies do not compare selection interfaces. The product guides
also give no measurements of fixture effort or provider calls for these
cases. The [worker tests](../../omnicaliber-cli/tests/worker_run.rs) and
[model tests](../../omnicaliber-cli/tests/cli.rs) check those request
boundaries locally.

### Check which paths a rule covers

Run `omnicaliber test examples/adr-scope-suite.json`. The
[policy](../../examples/adr-scope.json) puts the section rule and its options
in the numbered record override. The [suite](../../examples/adr-scope-suite.json)
uses identical text for the index and a numbered record. Widen the pattern to
`adrs/*.md` and the index assertion shall fail even though it has a Decision
section. Remove the override and the numbered record shall fail. Testing only
the index would miss a deleted rule because the host still knows its name.

A scope assertion alone shall leave the full policy in effect. Report
independent failures alongside scope errors. An unexpected interruption
still fails the case. A separate configuration query would miss a broken
worker on the same fixture.

- [ESLint Config Inspector](https://eslint.org/blog/2024/04/eslint-config-inspector/)
  shows merged rules for a file path. We use the same view of selection.
  Checking one glob alone would miss another override that includes the index.
  The inspector guide describes interactive use. It gives no regression test
  for an absent entry.
- [GitHub's branch rules API](https://docs.github.com/en/rest/repos/rules#get-rules-for-a-branch)
  lists active rules for a proposed branch without requiring a push.
  It omits disabled rules. We also accept a path that does not exist, but
  merging absence and explicit disablement would let a disabled base entry
  pass the index test and conceal a change in policy.
- [Lonetti and Marchetti](https://arxiv.org/abs/1809.02712) distinguish an
  XACML rule's target match from its condition result. We test selection
  separately because zero findings fit both documents. Their coverage
  criteria concern access control. They do not establish how to merge
  file overrides or whether these two paths cover every intended filename.

### How rule authors choose inputs and cases

- [pytest fixtures](https://docs.pytest.org/en/stable/how-to/tmp_path.html)
  give each test a private directory. Keep isolation in memory so an author
  can test a checkout path without copying its neighbors. Adopt exact
  [node selection](https://docs.pytest.org/en/stable/how-to/usage.html)
  using the existing unique name. A substring could select both versions.
- [ESLint RuleTester](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester)
  pairs code with a filename and supports `only` in some test frameworks.
  Keep the logical filename. Put case selection on the command line so a committed
  debug edit cannot silently narrow the suite.
- [Semgrep](https://docs.semgrep.dev/writing-rules/testing-rules) places
  expectations in comments beside real source. Keep source files to spare
  blog authors a JSON escaping script. Keep assertions outside them because
  comments change line numbers and some formats forbid them.
- [OPA](https://www.openpolicyagent.org/docs/policy-testing) can load data
  files recursively and select tests by regular expression. Require explicit
  sources and exact names so a neighboring file cannot become a case.
  Selecting one case does not supply missing members of a comparison.
  In the Shield example, an author still decides which patterns are
  optional. Inventing filler files in the loader could hide a missing
  required input.

### Reuse in project policy tests

Add `reuse_workers` only for plugins that can handle independent requests.
For example, save this suite beside the [example policy](../../examples/plugins/policy.json).
The override for `clean.md` changes the phrase to `forbidden`.

```json
{
  "config": "policy.json",
  "reuse_workers": ["phrases"],
  "cases": [
    {
      "name": "default phrase",
      "path": "a.md",
      "text": "Café & tea",
      "expect": [{ "rule": "phrases/avoid", "lines": [1] }]
    },
    {
      "name": "override",
      "path": "clean.md",
      "text": "forbidden",
      "expect": [{ "rule": "phrases/avoid", "lines": [1] }]
    }
  ]
}
```

A plugin that remembers the first phrase would miss the second finding.
Leave it off the list. The [worker isolation rules](#worker-isolation-between-cases)
apply to every export, including adapters that the case never names.

### Time to rerun a policy case

On an Apple Silicon checkout of this repository based on `da5b4155`, the
unoptimized CLI took 116 ms for one selected case and 352 ms for ten with
worker reuse. Without reuse the ten took 981 ms. Each figure is the median
of five fresh invocations after one warmup on macOS. Each invocation followed
an edit to the last paragraph. Timing excludes writing the file and building
the CLI.

To repeat the workload, copy the rule-cycle sample into a temporary suite,
use ten differently named copies of the file case and point the project root
at this checkout with Git ignores enabled. Run the phrases worker with its
default interpreter. Log monotonic timestamps at module entry and around
each call through the last yielded finding. Count module entries as launches.

- Focused and full runs with reuse each launched one worker. The default
  full run launched ten. Time from CLI invocation to first rule entry was
  103 to 107 ms across the three medians, including host setup and Python
  startup. The phrase search and finding construction together took about
  0.15 ms for one case and 1.5 to 1.6 ms for ten.
- Each selected case still reads its fixture, prepares a run, parses input
  and exchanges worker messages. A policy that needs project references
  can also rebuild its inventory. The timers cannot apportion the remaining
  time among those steps and shutdown. These measurements concern local
  prose checks. [Saff and Ernst](https://homes.cs.washington.edu/~mernst/pubs/ct-user-study-issta2004-abstract.html)
  studied continuous feedback on student assignments. Their study motivates
  quick feedback but gives no latency threshold for policy authors or evidence
  for automatically choosing which cases to skip.

### Expected interruptions in either suite

Both suites accept a single `stop` object. A project case can also use a
nonempty array of these objects under `stop`. Each entry asserts one
interruption. The same rule can appear more than once.

For a malformed project `stop`, report the case name when available,
the JSON path and the decoder's reason. For example, an unsupported
`path` belongs in the diagnostic as `cases[0].stop.path` or
`cases[0].stop[1].path` for the second assertion. Decode the object or
array directly. Trying both shapes hides the unknown field behind a
generic mismatch. A valid stop on multiple checked paths fails a separate
check. Tell the author that `stop` requires one checked path.

We use [serde_path_to_error](https://docs.rs/serde_path_to_error/) to
keep the original error alongside the field path. Like
[AWS IAM Access Analyzer](https://docs.aws.amazon.com/access-analyzer/latest/APIReference/API_Location.html),
we pair a JSON path with a source location. The decoder supplies a line
and column, so we report a point instead of guessing a span.
[Becker and colleagues](https://doi.org/10.1145/3344429.3372508)
discuss how the same message can describe different errors. We name the
case as well as the field so authors can distinguish repeated assertions.
The review covers compiler diagnostics and does not test this format
with suite authors.

If a plugin case supplies an array, the loader shall report the error at
`cases[i].stop`, even for one entry. It shall explain that a plugin case
accepts one object and only project tests accept an array. Keep the case
name, rule and [suite load error details](#rule-testing-harness-for-plugin-authors).

Pair each expectation with a distinct interruption in any order. Require
a pairing that covers both lists. For example, when both name selectors
miss, use `comparisons[0].left` and `comparisons[0].right` as separate
reason fragments. Two left errors leave the right expectation unmet and
one left error unexpected. Report both differences.

A case can check findings alongside these assertions. For example,
this project enables `omnicaliber/no-em-dash` and the `team/check` worker.
The case requires a worker error and a finding from the prose rule.

```json
{
  "name": "missing title",
  "path": "a.md",
  "text": "Hello — world",
  "stop": { "rule": "team/check", "status": "failed", "reason_contains": "bad-header" },
  "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [1] }]
}
```

Match the qualified rule and scope before testing the cause.

- `failed` requires an execution failure on the fixture. `inconclusive`
  requires an evaluation with insufficient evidence. Where the report names
  a target, also require its exact `input` and `target`. Count a target and
  the rule failure that repeats it once. An unread declared input prevents
  a match.
- `incomplete` with both `set` and `member` requires one collection error in the named `set` and
  configuration-relative `member`. For example, add
  `"stop":{"rule":"project/one-action-version","status":"incomplete","set":"workflows","member":"workflows/b.yml","reason_contains":"has no version"}`
  to a plugin case. Check all members and errors before accepting the
  summary. Two malformed members can produce one summary. If one member
  returns several errors, give each its own entry with the same set and member
  in a project case.
- For `incomplete` without either field, match one error returned by
  the worker during comparison. Assert any collection gaps separately. For example,
  `"stop":{"rule":"project/routes","status":"incomplete","reason_contains":"unknown route mapping"}`
  fails if collection reports the same message. A malformed response also
  fails. Reject a lone `set` or `member` and reject `input` or `target`
  for either form of `incomplete`.

The worker error lists carry strings. Finding codes identify findings only.
Use a stable worker token such as `bad-header` in `reason_contains` where
available. Otherwise use a distinctive, nonblank, case-sensitive fragment
of the cause. Match within the reason alone. A shared fragment cannot
distinguish two causes. Test a different cause and a repaired input as
controls. For a document worker, match errors returned with the result.
A worker that fails to start or return a result cannot satisfy the assertion.
An unrelated failure, an extra error or a complete check shall
fail the case. Setup, configuration, fixture and harness errors cannot
satisfy `stop`.

When a stop assertion fails, show the expected rule, status, scope and
reason fragment. For each member error, give the actual rule, set, path
and reason, even when several members share a summary. Show each returned
comparison error with its rule, stage and reason. Label run completion
separately. A run can be partial both when the wrong file fails and when
the right file fails for a different reason.

Label a matched interruption as an expected stop. Keep its reason and any
withheld count even on success. A case can match its stop and still fail a
separate assertion.
Compare surviving findings for each rule whose stops all match, even if
another rule stops unexpectedly. When a stop differs, show the actual
cause once alongside the expected reason and scope.

If a project check stops unexpectedly, report the cause under `INCOMPLETE`
and exit 2. Mark assertions on unfinished rules `UNASSESSED` and show any
findings they returned. For example, if a case checks `specs/a.md` against
a missing `app.ts`, the runner cannot decide whether line 5 should appear.
A completed comparison with no findings fails that same expectation.
Check independent rules and configuration assertions in either case.

[pytest](https://docs.pytest.org/en/7.1.x/explanation/fixtures.html#fixture-errors)
distinguishes fixture errors from failed tests.
[Azure Pipelines](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/publish-test-results-v2)
maps skipped JUnit tests to Not Executed but counts errors as failures.
Keep the setup error visible and limit the skip to the dependent assertion.
Skipping the whole case would hide failures from rules that ran.
[Research on test dependence](https://homes.cs.washington.edu/~mernst/pubs/deptest-impact-tr150301-abstract.html)
examines how execution order affects results across tests. It gives no
measure of how well readers distinguish outcomes within one case.

The project case may omit `expect`
when it has a `stop`. It cannot require the stopped rule to be clean or
disabled or out of scope. In a plugin suite, `stop.rule` must match the case rule. Omit
`fixed` and supply a separate silent control. Empty or omitted `expect`
in the stopped case requires zero surviving findings. The underlying
`check` result and gate stay unchanged.

### Choices from comparable tools

- [ESLint](https://eslint.org/docs/latest/integrate/nodejs-api#-eslintlinttextcode-options)
  uses `filePath` to apply the file's configuration to supplied text. We
  follow that behavior and require the path. Without a path, a test could
  bypass the override it was meant to exercise.
- [OPA](https://www.openpolicyagent.org/docs/policy-testing) names tests and
  substitutes input with `with`. We keep the policy intact and substitute
  the document. We omit function mocks because replacing a worker could hide
  a broken interaction with the host.
- [Semgrep](https://semgrep.dev/docs/writing-rules/testing-rules) pairs
  `ruleid` and `ok` annotations with source lines. We keep the explicit
  positive and negative expectations. We put them outside the text because a
  comment before the opening delimiter can change how Markdown parses
  frontmatter. A clean assertion covers the whole fixture so an unexpected
  finding on another line still fails.

The following comparisons concern the assertions above. They describe
published behavior. We did not run the other tools against these fixtures.

- [Ajv](https://ajv.js.org/api.html#error-objects) points to the invalid
  value in the input. [AWS Step Functions](https://docs.aws.amazon.com/step-functions/latest/apireference/API_ValidateStateMachineDefinitionDiagnostic.html)
  can include a state name and field in a diagnostic. We use the field
  path to locate the edit and the case name to identify the test.
  Pointing to `stop[0]` would blame a valid object for the enclosing array.
- [Becker and colleagues](https://doi.org/10.1145/3344429.3372508)
  review guidance on suggesting corrections only when the fix is clear.
  We name the suite that accepts arrays. Telling authors to remove the
  brackets works for one object but leaves two objects without a valid
  container. The review does not measure how this hint affects suite authors.
- [Kyverno policy reports](https://main.kyverno.io/docs/guides/reports/)
  separate pass, skip, fail, warn and error. We keep intentional exclusion
  distinct from success. A generic skip would let a wrong format pass the
  transcript test, so `disabled` requires configuration evidence. Reports
  alone do not establish what Kyverno's test command can assert.
- [Rust compiler UI tests](https://rustc-dev-guide.rust-lang.org/tests/ui.html#diagnostic-kinds-error-levels)
  pair a line with a diagnostic level. We match each occurrence that way.
  An exit code would hide which finding changed. Requiring every unrelated
  diagnostic would couple the article case to other project rules.
- [pytest](https://docs.pytest.org/en/stable/how-to/skipping.html) marks an
  expected failure with `XFAIL` and can show its reason in the summary.
  We adopt the distinct label and always print the reason. In one project’s
  suite, fifteen passing cases said `fixture failed`. A reviewer looking for
  a broken case needs to see which assertion failed.
- [pytest exception checks](https://docs.pytest.org/en/latest/_modules/_pytest/raises.html)
  show the pattern and the text that failed to match. We show both values
  but keep the fragment literal so punctuation in a worker message needs
  no regular expression escapes.
- [Barik and colleagues](https://static.barik.net/barik/errviz/6150a087.pdf)
  studied how students explain compiler errors with visual annotations.
  We apply their idea of showing the evidence behind a decision by naming
  each member beside its reason. Suite logs must stand alone in a terminal,
  so we use paths in plain text. The study did not test this format.
- [Jest](https://jestjs.io/docs/api#testfailingname-fn-timeout) passes a
  `test.failing` test when it throws. We reject that broad match. A missing
  executable could otherwise satisfy a test for a malformed header.
  Like Jest, we fail the case if the expected interruption disappears.
- [Terraform tests](https://developer.hashicorp.com/terraform/language/tests#expecting-failures)
  name the object whose custom condition should fail and reject unrelated
  failures. We require each cause and its scope. A failed condition alone
  cannot distinguish an incomplete comparison from an execution failure,
  so `stop` also names the status. Terraform distinguishes failures during
  planning and application. We follow that distinction for collection and
  comparison. The member fields identify the stage without a separate
  switch that could contradict them.
- [pytest RaisesGroup](https://docs.pytest.org/en/stable/reference/reference.html#pytest.RaisesGroup)
  requires all expected exceptions and rejects extras. We follow that rule.
  Its greedy matching can fail when expectations overlap. A shared fragment
  such as `selected 0 names` could take the only match for `left`.
  We reuse the finding matcher to move that match to the right error.
  This applies the maximum matching model of
  [Hopcroft and Karp](https://doi.org/10.1137/0202019).
  Their paper addresses graph algorithms. It gives no evidence that
  batching searches would help on policy cases.
- [HashiCorp Sentinel](https://developer.hashicorp.com/sentinel/docs/writing/testing),
  a commercial policy framework, lets a test check individual rule values
  alongside the main decision. We pair a failure with independent evidence,
  such as the dash above. A false predicate can be a completed decision,
  so it cannot prove that evaluation stopped. A map keyed by rule would
  lose repeated assertions for one rule. An array preserves each one.
  We also separate the member
  error from run completion. A Boolean result alone cannot
  identify which file caused a comparison to stop. Sentinel's guide
  does not establish whether a test can match an interruption by stage.
- [Bruns and Godefroid](https://patricegodefroid.github.io/public_psfiles/cav99.pdf)
  distinguish unknown results from definite answers in partial models.
  We keep a proven version mismatch when another version is unknown.
  Counting the unknown as a violation would invent a second finding.
  Their model does not establish which findings a worker can justify.
- [pytest](https://docs.pytest.org/en/stable/how-to/skipping.html#raises-parameter)
  can restrict an expected failure to an exception type. We likewise
  check the source of the error before matching text. Worker errors are
  strings, so we use the operation that returned them. Matching text
  alone could accept a startup error.
- [Lonetti and Marchetti](https://arxiv.org/abs/1809.02712) trace XACML
  policy coverage separately from outcomes. We require evidence of a
  checked target for clean project cases and vary the path to test rule
  selection. A coverage monitor would measure more than a fixture needs.
  The study concerns access control and does not validate this syntax.

[CLI integration tests](../../omnicaliber-cli/tests/worker_run.rs) exercise
the title override alongside a worker and check the evidence for silence.

## Rule-testing harness for plugin authors

Plugin authors shall have a host-side harness that drives a worker's `check`
through the real adapter and compares findings against declared cases
([ADR 0012](../decisions/0012-rule-testing-harness.md)). The harness shall be a
language-agnostic driver over the `check` process seam, usable against any rule
language, and shall not bind to any one SDK's test runner.

A suite has a `config` path and a nonempty array of `cases`
([ADR 0069](../decisions/0069-rule-test-cases.md)). Each case names one
qualified `rule` to run. The loader shall require a silent case for **each**
distinct rule. Validate every suite before selecting a
[case by name](cli.md#plugin-author-commands). Only selected cases load their fixtures
and run. They use the same finding and stop assertions as the full suite.
An empty or omitted `expect` asserts silence only without
an [expected interruption](#expected-interruptions-in-either-suite).
List every surviving finding by `finding` (the case's rule) and
[primary location](#comparing-findings).
Each finding may require an exact `severity` and a
[code or message](#finding-codes-and-message-assertions).
The loader shall reject unknown fields with their name,
file, line and column. If the suite has a root-level `rule`, the error shall
tell the author to move `rule` into each case and keep `config` at the root.
For an invalid expectation, the loader shall report the suite path, rule,
case name, zero-based JSON path (such as `cases[1].expect[0]`) and reason.
The case index identifies the case when its name is missing or blank.
A load error gives `omnicaliber plugin test-suite` exit status 2. If a finding
differs from the expectation, the command shall show both the expected and
actual findings and exit with status 1.

Each case shall supply exactly one of `fixture`, `text` or `files`. The suite's
directory resolves both `config` and `fixture`. Inline `text` requires a `path`
or `format`. A `fixture` accepts `format` only alongside `path`.

A case may set `path`, a file name relative to the configuration's directory. The
harness shall check the content of `text` or `fixture` as if it were that file:

- Path overrides and the path signals of [conceptual types](#conceptual-types) shall
  apply as they do in a run that names the file.
- A worker shall receive `path` and the configuration's directory as `root`, so the
  rule can read the project's real neighboring files.
- The path's extension shall select the format, unless the case also sets `format`,
  which then works like `--format`.
- `fixed` shall use the same path for every pass.
- The content shall stay in memory. The file needn't exist, and the harness shall
  neither read nor write it. A rule that opens its own path, instead of requiring
  `source`, can find no file there or different content.
- Loading shall reject an absolute path, one that contains `..`, and one that names
  no file.

A case shall fail when its rule is off or skipped for its document, even when the
case expects no findings, because the rule never ran. A file-set rule that is off for the
case's path [still runs](#cases-use-the-same-run-as-the-command-line).

For a [file-set rule](#rules-over-file-sets), choose how to supply the members.

- To check against a checkout, name one member by `path` or `fixture`. Its
  content replaces that member. The rule reads the others from disk.
- To isolate discovery, supply a nonempty `files` array. Each entry has a
  distinct configuration-relative `path` subject to the checks above and
  exactly one of `text` or `fixture`. Apply the path checks from `omnicaliber test`
  to each fixture. Read its UTF-8 contents relative to the suite, even when
  the configuration lives elsewhere. A missing or unreadable file fails
  that case with the logical path and fixture name. Only logical paths
  participate in set matching. Apply the
  configured patterns, exclusions, member limit and path ordering. Ignore
  disk files and Git ignore files. A symlink on disk cannot merge two
  inline paths. An unmatched required pattern still fails.
  Each expectation shall name its primary `path` from this array, even for
  one file. Only spans in the primary evidence count toward the substring.
  Related locations cannot satisfy it. Other cases shall omit the expectation's `path`.

A `files` case shall reject a case-level `path`, `format` or `fixed` and fail
if the rule doesn't compare files. The host writes nothing. A worker opening
a path itself sees the real filesystem. Omit a file to model absence.

A source member such as `content/extras/.htaccess` needs no document
format. If no format applies and the path belongs to none of the selected
sets, the harness shall name the path and suggest correcting the fixture
path or the set pattern. Keep any separate error for a required pattern
that matched nothing. If all patterns are optional and no member matches,
name the supplied paths and fail the case because the rule cannot run.
An unmatched optional pattern alone is no error. If discovery stopped early,
report that uncertainty.
Never suggest `--format` in a `files` case. The command has no such flag.

- [ESLint](https://eslint.org/docs/latest/use/configure/ignore#ignored-file-warnings)
  names an explicitly requested file that it ignored. We also name the
  file so authors can locate the offending entry in a multi-file case.
  We reject a warning or a flag to silence it because a case could pass without
  checking its fixture.
- [JetBrains Qodana](https://www.jetbrains.com/help/qodana/configuration-reference.html)
  lets authors adjust inspection scope by path. We follow that approach
  by pointing to the rule's set pattern. We suggest correcting the fixture
  path first because widening a set can affect real project runs.
  We reject a suite-only scope override because it would test a different
  set from the one the project uses.
- [Denny et al.](https://doi.org/10.1145/3411764.3445696) identified length
  and jargon as factors in how novices read programming errors. We keep
  the advice short and omit the list of format options, which cannot
  change set membership. We keep the separate required-pattern error
  because it tells the author which input the rule still needs.

These sources do not compare repair times for plugin fixtures. The
[CLI regression test](../../omnicaliber-cli/tests/file_sets.rs) checks
the advice and exit status. It cannot tell us which repair authors prefer.

We follow the fresh inputs of [pytest function fixtures](https://docs.pytest.org/en/stable/how-to/fixtures.html#fixture-scopes)
and the path map in [Jest's manual file mock](https://jestjs.io/docs/manual-mocks#examples).
Jest's example loads that map in `beforeEach`. We reject executable setup
hooks in the suite. A declarative source lets the host validate file names
before starting any worker and keeps the same case usable across languages.
The [action cases](../../examples/file-sets/rules.cases.json) reuse one TypeScript
file with different Python tuples.

Both modes compare findings in every member, including files with unknown
extensions. An unexpected incomplete comparison fails the case.

### How other tools group files and rules

The linked revisions show why the suite shares configuration while each
case selects one rule. Most of the lint helpers below take one source at a
time. A comparison needs several sources in one invocation, and a separate
expectation table keeps annotations out of formats such as JSON.

| Tool                                                                                                                                                                                         | Files, findings and rules                                                                                                                                                                                                                              | Decision                                                                                                                        |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------- |
| Go [txtar](https://github.com/golang/tools/blob/v0.38.0/txtar/archive.go#L17) and [analysistest](https://github.com/golang/tools/blob/v0.38.0/go/analysis/analysistest/analysistest.go#L336) | An archive separates named texts with markers. [WriteFiles](https://github.com/golang/tools/blob/v0.38.0/go/analysis/analysistest/analysistest.go#L36) writes a map to a temporary tree. Run checks one analyzer against want comments in each source. | Keep named texts and one analyzer per run. JSON needs no reserved marker, and writing a tree would change the root workers see. |
| [TypeScript compiler](https://github.com/microsoft/TypeScript/blob/v5.9.3/src/harness/harnessIO.ts#L1310)                                                                                    | Filename directives split a test into virtual files. The [error baseline](https://github.com/microsoft/TypeScript/blob/v5.9.3/src/harness/harnessIO.ts#L540) groups compiler diagnostics by file across checks.                                        | Keep virtual files and file identity. A baseline across checks would couple one rule's cases to unrelated changes.              |
| [typescript-eslint RuleTester](https://github.com/typescript-eslint/typescript-eslint/blob/v8.45.0/packages/rule-tester/src/RuleTester.ts)                                                   | Each run names a rule and groups valid and invalid cases. Each case checks one code string with an optional filename, so locations refer to that string.                                                                                               | Keep per-rule silence and isolation. A single filename can't locate a finding in another file.                                  |
| RuboCop [expect_offense](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/rspec/expect_offense.rb)                                               | Carets mark ranges in one snippet for [one cop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/rspec/cop_helper.rb#L104).                                                                                | Check the precise source file and isolate the rule. Carets would alter the inputs to data parsers.                              |
| [Semgrep tests](https://github.com/semgrep/semgrep/blob/v1.100.0/cli/src/semgrep/test.py)                                                                                                    | The runner reads test files from disk and indexes annotated lines by file and rule ID. Several IDs can share a line.                                                                                                                                   | Keep file and rule identity. One rule per case lets a silent example exclude unrelated findings.                                |
| [OPA](https://github.com/open-policy-agent/opa/blob/v1.0.0/docs/content/policy-testing.md)                                                                                                   | A module groups test rules. Each can replace input with structured data and assert a policy result. Any filenames and finding locations belong to that data.                                                                                           | Share setup and replace input per test. Require paths in the harness so every worker language checks the same location.         |

### Single-file inputs

Without `path`, inline `text` is checked as a temporary file outside the
configuration's directory, where only base rules apply. A `fixture` is checked at
its own location.

Comparable tools informed `path` (reviewed 2026-12-13):

| Tool                                                                                                                                                                         | Behavior                                                                                                  | Here                                                                                                                                                          |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint](https://github.com/eslint/eslint/blob/main/lib/rule-tester/rule-tester.js) and [typescript-eslint](https://typescript-eslint.io/packages/rule-tester/) `RuleTester` | A case's `filename` is a "fake filename" for code in memory.                                              | Followed. A test needs no files in real project directories.                                                                                                  |
| The same testers                                                                                                                                                             | An absolute `filename` is accepted: the base path becomes the filesystem root.                            | Rejected. Overrides match paths below the configuration's directory, so a path elsewhere tests only the base rules, and an absolute one works on one machine. |
| [Stylelint `testRule`](https://github.com/stylelint/jest-preset-stylelint/blob/main/index.d.ts)                                                                              | `codeFilename` can be set for a case or for the whole schema.                                             | The case option is followed. A suite-wide default is left out, because a directory rule needs a different path in each case.                                  |
| [RuboCop `expect_offense`](https://github.com/rubocop/rubocop/blob/master/lib/rubocop/rspec/cop_helper.rb)                                                                   | A `file` name labels source in memory. Given an open file instead, the helper writes the source to it.    | The name is followed. Writing is rejected, because `path` can name a real project file.                                                                       |
| [textlint-tester](https://github.com/textlint/textlint/blob/master/packages/textlint-tester/src/test-util.ts)                                                                | `inputPath` is both the content and the path; inline `text` takes only an extension, `ext`.               | Rejected. Content and path are separate here, so a broken example can stay in a test directory.                                                               |
| [Semgrep `--test`](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/test.py)                                                                                  | A rule's `paths` filters are ignored, because a test file is named after its rule and may not match them. | Rejected. A case states the path that it stands for, so filters can apply, and a mistake in them shows up.                                                    |

### Comparing findings

Match the stable rule id, primary location and any requested code or message.
Each expectation shall specify exactly one of these locations:

- A nonempty `substring` must occur in the original source excerpts of the
  primary spans. In a checkout comparison it can match any member.
- `"whole_file": true` requires a finding about the file itself. For `text` or
  `fixture`, the primary file must be the one the case supplies, even if the
  rule reads other files on disk. For `files`, the expectation's `path`
  identifies the primary member. A span covering the entire source, an empty
  span and a related file all fail this assertion.

For `substring` and unexpected findings, the harness shall join the primary
excerpts in order. For a worker's prose match, insert one space wherever
the [prose view](prose.md#matches-and-source-evidence) added a separator
between fragments. For example, `// a later` followed by `// phase` matches
`a later phase`. Indentation, comment prefixes and the choice of LF or CRLF
don't affect the match.
`check` shall keep the separate excerpts and their original locations in
text and JSON. The space has no source span.

[CommonMark](https://spec.commonmark.org/0.31.2/#soft-line-breaks) allows a
space or a line ending for a soft break. We use a space so the same expectation
works for wrapped and unwrapped prose. Like
[ESLint's `getText`](https://eslint.org/docs/latest/extend/custom-rules#accessing-the-source-code),
we quote each source range exactly so authors can locate it. We reject a
single range across the match because it would include the second comment
prefix. Adding a space at every gap would split `lat**er**` in Markdown.
Even a newline can fall inside an HTML tag that formats part of a word.

The loader shall reject both assertions together, neither, `whole_file: false`
and an empty substring. Every excerpt contains the empty string, so it would
hide a change from a file finding to a span. The error shall name both choices.

For a [schema violation](#standalone-schema-validation) in a record, match
text unique to the affected object when a required field is missing. For
example, use `{"finding": "omnicaliber/json-schema", "substring": "id: missing"}`
if that record alone contains `id: missing`. A neighboring record's ID shall
fail. An unexpected key or an empty array can match its own spelling, such as
`typo` or `[]`. Identical excerpts alone cannot distinguish records.

The [Python suite](../../examples/plugins/python-owner.cases.json) checks an
empty mapping with `{"finding": "python-owner/check", "whole_file": true}`.
Run it from the repository root with
`target/debug/omnicaliber plugin test-suite examples/plugins/python-owner.cases.json`.
For a duplicate handle in an inline set, use
`{"finding": "people/duplicate", "path": "people/b.json", "whole_file": true, "code": "duplicate-handle"}`.

The harness shall group findings by path in the shared
finding order and require an exact
multiset match: every expectation matches a distinct finding and no finding is
left over. An unexpected adapter or check failure shall fail the case with the
recorded failure detail rather than silently reporting no findings.

The harness shall be reusable from the library (`execution::harness`) and
surfaced as `omnicaliber plugin test-suite SUITE...`, exiting non-zero when any
case fails. It tests a rule in isolation. A case with a `path` also exercises path
overrides, but the suite does not certify which rules a whole run selects,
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

### Worker isolation between cases

Both `test` and `plugin test-suite` shall load the configuration and pinned manifests once
per suite. Every case and separate fix check gets a fresh plan, inputs,
source buffers, file sets, options selected for its paths and result.
Changing a file on disk that a rule opens directly can still affect the rule.

By default each case starts its own workers. A suite author may set
`"reuse_workers": ["phrases"]` beside `config`, as in the
[phrase suite](../../examples/plugins/phrases.cases.json). Each entry must
name a process plugin in that configuration. An unknown ID, browser module or component
is a setup error (exit 2). Listing a plugin promises that **all** its
exports answer each request independently. A cache keyed only by path
breaks that promise when two cases supply different text for the same path.
The host cannot clear a worker's globals. Leave stateful plugins off the list.

Only idle processes for listed plugins may serve the next case. The
[worker protocol](#worker-plugins) still checks implementation revisions
and response identity, numbers requests across cases and limits each
answer. A process without a verified revision cannot return to the pool.
The host shall discard the pool after a failed assertion, cancellation or
incomplete evaluation, even when a `stop` assertion passes. The case keeps
its own findings and evaluation errors. Fix checks start fresh. The suite
closes remaining processes before returning, including between suite
files in one command. [ADR 0078](../decisions/0078-suite-workers.md)
records the rule suite decision. [ADR 0080](../decisions/0080-policy-workers.md)
extends it to project suites. Rerun the suite after editing configuration
or manifests. Each fixture gets its own plan under
[ADR 0084](../decisions/0084-focused-policy-tests.md). Cases share the suite
budget. A failed setup for one case shall retire workers before the next case.

#### Comparison and rationale

- [Bazel persistent workers](https://bazel.build/remote/persistent) separate
  workers by startup parameters. We use a pinned plugin and its implementation
  revision for that purpose. We reject sandboxing as proof of isolation.
  Bazel documents that internal caches can leak across requests even when
  the sandbox hides earlier files.
- [Wallaby](https://wallabyjs.com/docs/integration/node-test/) lets authors
  restart Node processes when tests leave callbacks or connections behind.
  We keep that escape hatch but reverse its default. A suite can exercise
  adapters from other authors whose cleanup the rule author hasn't audited.
- [Lam et al., iDFlakies](https://mir.cs.illinois.edu/winglam/publications/2019/LamETAL19iDFlakies.pdf)
  varied test order to detect dependencies in Java projects. We run fixtures
  forward and backward in [harness tests](../../tests/harness.rs). Random
  order in the CLI would make failures harder to reproduce. Passing both
  orders cannot prove a third-party worker is stateless.

The same tradeoffs apply to a full policy. A shared plan could keep the
first path's overrides. A process per rule would still let an adapter
retain text. We keep the per-plugin choice and rebuild the plan instead.
The [policy tests](../../omnicaliber-cli/tests/worker_run.rs) compare
findings, errors and exit codes with isolated execution. They count starts
and check shutdown, including after a matched interruption. None of the
sources above establishes how much time a project saves or whether its
workers handle changing options safely.

### Finding codes and message assertions

A suite may require a [worker finding code](#worker-finding-codes) with
`code` and exact text with `message` ([ADR 0071](../decisions/0071-worker-finding-codes.md)).
Both comparisons are case-sensitive. Every supplied field must match the
same finding. An absent code fails a code assertion. Omit a field to ignore
it. The loader rejects null assertions and codes outside the protocol syntax.

For example, this `expect` array requires two warnings on the same name.
Changing either warning's wording leaves the test intact.

```json
[
  {"finding": "skills/name", "substring": "admin", "code": "reserved"},
  {"finding": "skills/name", "substring": "admin", "code": "mismatch"}
]
```

For a validator that returns only deterministic text, use an expectation
such as `{"finding":"project/validate","whole_file":true,"message":"Duplicate handle"}`.
Even a punctuation change will fail the case. For translated, model-generated
or otherwise variable text, omit `message`. Use a code from the structured
result when available. Without one, a test can check location and count but
can't distinguish two errors at that location.

#### Comparison of diagnostic selectors

- [Visual Studio code analysis](https://learn.microsoft.com/en-us/visualstudio/code-quality/in-source-suppression-overview)
  has a rule ID and, for some legacy rules, a message ID that can identify a
  symbol. We keep the rule as the scope. A symbol would identify the same
  skill name for both warnings. Microsoft's example concerns suppression,
  so it gives no evidence about test matching.
- [ESLint](https://eslint.org/docs/latest/extend/custom-rules#messageids)
  lets rules name messages and [test by ID](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester).
  We adopt local IDs and allow literal text for validators without IDs.
  We skip a shared template catalog because workers already render messages
  in their own languages. A broad text pattern could accept either warning.
- The [Checker Framework research](https://homes.cs.washington.edu/~mernst/pubs/pluggable-checkers-issta2008.pdf)
  describes pluggable Java checkers. Its [manual](https://checkerframework.org/manual/manual.html)
  documents how the project's tests use `-Anomsgtext` to survive English
  wording changes. We keep that independence but send the key alongside
  the explanation so the same worker response serves tests and readers.

### How other tools distinguish file findings from spans

[Visual Studio](https://learn.microsoft.com/visualstudio/msbuild/msbuild-diagnostic-format-for-tasks)
accepts a filename with optional line and column information. We keep that
distinction. A test has to say when the file itself matters, since omitted
coordinates could also mean the author doesn't care where the finding lands.
[IntelliJ IDEA's highlighting tests](https://plugins.jetbrains.com/docs/intellij/testing-highlighting.html)
mark the expected range with tags. They pinpoint repeated text, but inserting
tags into a JSON fixture would require a separate parsing step.

[Clang's verifier](https://clang.llvm.org/docs/InternalsManual.html#verifying-diagnostics)
can match any line in a named file with `*`. We keep the file check and omit
the wildcard. It would let a diagnostic move to a line undetected.

In research on diagnostic matching,
[NIST's fifth Static Analysis Tool Exposition](https://www.nist.gov/itl/csd/secure-systems-and-applications/static-analysis-tool-exposition-sate-v)
distinguishes equivalent warnings from warnings that share only part of a
path. We keep that distinction by excluding related locations. Grading
similarity helps compare different analyzers, but a test of one rule needs
a definite pass or fail. We searched for compiler error localization and
static analysis benchmarks that match warnings by file and line. The
Haskell study
evaluates how accurately a compiler locates an error. Neither study specifies
how a test author should assert a whole-file finding.

### Cases use the same run as the command line

A case shall use the [plan and run](cli.md#one-owner-for-a-run) that the command line
uses ([ADR 0065](../decisions/0065-one-run-in-core.md)), so its rule can read project
references and linked files. It can also look up GitHub issues. The harness connects no decision
model, so a case for a rule that needs one shall fail. An invalid
[project inputs](references.md#cli-project-inputs) file shall fail every case, as it fails the
command line, even for a rule that reads no references.

For built-in checks that need no project files or fixes, `plugin test-suite`
validates the project inputs once per suite run. It shares only success
or failure. This avoids walking an unrelated checkout for each schema case.
Cases that read references, use workers or file sets, or check fixes still
build their own inventories with their fixture contents.

When an override turns a [file-set rule](#rules-over-file-sets) off for the case's path, the
rule shall still run, as it does on the command line. The override shall remove only the
findings in that file, and the case shall compare the findings in the other files.

Other tools compare as follows. The links are to the revisions that we read.

| Tool          | What we follow                                                                                                                                                                                                                                           | What we reject, and why                                                      |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| ESLint        | [`RuleTester`](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/rule-tester/rule-tester.js#L927) checks a case with the `Linter` class that the command line also uses.                                                | Nothing                                                                      |
| RuboCop       | Its [test helper](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/rspec/cop_helper.rb#L104) checks a case with the `Team` class that the command line also uses.                                            | Leaving out the runner above that class. Only a whole run can compare files. |
| golangci-lint | It runs the linters first, and then [removes issues by path](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/runner.go#L98-L102). An exclusion hides findings in its files and doesn't stop the linter. | Nothing                                                                      |

## Content splitting and parallel files

File workers shall parse whole inputs before rules select eligible content.
`Occurrence` locality permits independent judgments only with the dependency
context described above. It does not permit parsing arbitrary byte ranges as
standalone documents. Current local checks remain serial within a file.

Sentence judgments for `omnicaliber/unslop-decision-model` already use a bounded async queue after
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
nesting beyond 128 levels shall fail. Malformed YAML and unsupported values
shall give a line and byte column. JSON retains serde_json's numeric and
nesting limits. JSON5 and TOML input are not supported.

Each violation shall include its instance pointer and a half-open UTF-8 byte
span in the original source. Value spans include JSON quotes and collection
delimiters. YAML scalars retain their source spelling. A YAML flow collection
includes its delimiters, even for `[]` or `{}`. A block collection extends
through its last child. An alias and its descendants use the alias occurrence.

A missing required field shall highlight the containing object. Array
constraints such as `minItems` shall highlight the array. When
`additionalProperties` or `unevaluatedProperties` rejects one property, the
span shall cover its key. For duplicate JSON keys, use the last occurrence
because its value is the one the validator checks. If one error names several
keys or the parser cannot locate the key, use the object. Keep the validator's
instance pointer and message in either case.

We follow the [VS Code JSON language service](https://github.com/microsoft/vscode-json-languageservice/blob/main/src/parser/jsonParser.ts)
in highlighting the key for an unexpected property and the object for a
missing one. Only the former has a name in the source. VS Code reports each
unexpected key separately. We keep grouped errors together because splitting
one validator message would repeat it and change the finding count.

Like [Ajv](https://ajv.js.org/api.html#error-objects), we distinguish the
instance pointer from the property name in the error. We reject a pointer
alone as evidence. It can identify the object but cannot tell a suite which
key the author wrote or how they escaped it.

Escaped property names, array indices, Unicode, CRLF, and YAML aliases shall
retain source coordinates.
Unknown pointers fall back to the nearest located ancestor. Findings shall be
sorted by source offset. Standalone YAML files accept
[suppression comments](finding-management.md#directives-in-code-yaml-and-toml).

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
It compares sentences across the document. Within each prose block, including
each table cell, it splits at `.`, `!`, and `?`, retaining only terminated segments with at least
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

## Ordering checks

An ordered trace assigns a proposition, optional subject and source span to
each observation. Precedence requires a strictly earlier cause for the same
subject. Response requires a strictly later answer. An event cannot answer
itself. A bounded precedence check measures the nearest preceding cause.
A bounded response accepts any following answer within the inclusive bound.
A missing or incompatible measurement that could change the decision leaves
it inconclusive. On an incomplete trace an absent cause or response is
inconclusive. An observed definition after the first use still proves a
precedence violation.

Absence forbids every occurrence. Existence requires at least one occurrence
in scope. Bounded existence counts per subject. Sliding windows count across
subjects and include both endpoints. Window coordinates must be nondecreasing.
Missing, incompatible or decreasing coordinates produce inconclusive entries
without displacing measured evidence. A measured excess remains definite.

`Report::is_clean` requires both result lists to be empty.
[Ordering examples](../../tests/ordering.rs) cover complete and partial traces.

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
known list in `omnicaliber.json5`. The rule is available in the browser. The
playground enables it by default with a known list of common acronyms, such as
`PDF` and `JSON`. Its two acronym examples replace that list to show reported
and clean cases. Tests are in [acronym tests](../../tests/acronym_expansion.rs).

## Line limit

The opt-in `omnicaliber/max-lines` rule reports a text file with more lines than its
required `max` option. Agent instructions and skills are the main use, because an agent
loads the whole file into its context.
[Path-scoped overrides](#path-scoped-overrides) give each kind of file its own limit:

```json
{
  "rules": {},
  "overrides": [
    { "files": ["AGENTS.md"], "rules": { "omnicaliber/max-lines": { "options": { "max": 200 } } } },
    { "files": ["skills/*/SKILL.md"], "rules": { "omnicaliber/max-lines": { "options": { "max": 500 } } } }
  ]
}
```

### Files with a line count

The rule shall check every format whose file is text: Markdown, MDX, plain text, HTML,
JSON, JSONL, YAML, TOML, CSV, email, SVG, source code, and
[custom formats](#custom-formats). It reads the file as written through the
[source-text view](cli.md#format-views), so code counts as well as comments, and a JSON
file counts as one file instead of one field at a time.

PDF, DOCX, images, audio, and website captures shall
[skip the rule](#rules-that-cant-check-a-file). Text extracted from them has no line
numbers in the file. Directory and glob arguments leave out
[`.txt` files](cli.md#plain-text), so name those files to check them. The
[browser playground](bindings.md#browser-playground) runs the rule on every text format
that it loads.

A file that doesn't parse shall still get its line count beside the parse error. A file
that isn't UTF-8 shall fail.

### Counting and reporting

The rule shall count every line of the source, including frontmatter, blank lines,
comments, and code. LF, CRLF, and a lone CR each end a line, as they do in reported
positions. A final line ending shall not add a line. An unterminated last line shall
count. An empty file has no lines.

A file at its limit passes. A longer one shall receive one finding at the first line
past the limit, with the file's line count and the limit in the message. When that line
is blank, the finding shall extend through the next line that has text. It has no fix.
The default severity is `warning`, so set `error` for the limit to fail a run.

A suppression applies at that line, as it does for any other finding. An
`omnicaliber-disable omnicaliber/max-lines` comment near the top of the file therefore
exempts the file, unless the limit falls above the comment, for example in the
frontmatter. This also works in a code comment, with or without `<!-- -->` around the
directive, and on a `#` line of YAML or TOML that isn't inside a value. JSON,
CSV, and plain text have no comments, so exempt those files with an override that
disables the rule or raises `max`.
[Directives and source-text rules](finding-management.md#directives-and-source-text-rules)
says which unused comments are reported.

A [baseline](finding-management.md) matches on the text of the finding and not on the
line count. An edit that puts different text there makes the finding new again, but
lines added below it don't. To stop a long file from growing, give its path a `max`
at its current length instead of accepting the finding.

### Line limits in comparable tools

We compared these tools on 2026-12-13. We ran ESLint 10.17.0 with `@eslint/json` 2.1.2
and `@eslint/markdown` 9.0.0, and read the documentation or source of the others.

| Question                                      | What we follow                                                                                                                                                                                                                                                                              | What we don't follow, and why                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Which files have a limit?                     | [Checkstyle `FileLength`](https://checkstyle.org/checks/sizes/filelength.html) checks all files by default, from their text and not from a Java syntax tree.                                                                                                                                | [ESLint `max-lines`](https://eslint.org/docs/latest/rules/max-lines) accepts a configuration for JSON and Markdown files but reports nothing in them, because it waits for a JavaScript syntax tree. That looks like a pass. We check the file, or report that we skipped it. [Pylint](https://pylint.readthedocs.io/en/stable/user_guide/messages/convention/too-many-lines.html) and [SwiftLint](https://realm.github.io/SwiftLint/file_length.html) read one language. |
| What if the file doesn't parse?               | Checkstyle's check needs no parser.                                                                                                                                                                                                                                                         | ESLint reports only the parse error and no line count. The count doesn't depend on syntax, so we report both.                                                                                                                                                                                                                                                                                                                                                             |
| Which lines count?                            | ESLint, Checkstyle, Pylint, and SwiftLint count blank lines and comments by default. ESLint doesn't count the empty line after a final newline.                                                                                                                                             | ESLint's `skipBlankLines` and `skipComments` and SwiftLint's `ignore_comment_only_lines`. An agent loads those lines too.                                                                                                                                                                                                                                                                                                                                                 |
| Is there a default limit?                     | ESLint's option name, `max`.                                                                                                                                                                                                                                                                | The defaults: 300 lines in ESLint, 400 in SwiftLint, 1000 in Pylint, and 2000 in Checkstyle. A suitable limit depends on the kind of file, so `max` is required. SwiftLint also has a second limit for errors. We have one limit and a severity, as our other rules do.                                                                                                                                                                                                   |
| Where is the finding?                         | ESLint starts at the first line past the limit.                                                                                                                                                                                                                                             | ESLint's finding continues to the end of the file, which would highlight most of a long file. Checkstyle reports line 1, Pylint reports line 1 or its disabling comment, and SwiftLint reports the last line. None of those shows where the limit falls.                                                                                                                                                                                                                  |
| How is one file exempted?                     | ESLint and Pylint accept a comment in the file. Checkstyle's [`SuppressionFilter`](https://checkstyle.org/filters/suppressionfilter.html) and [editorconfig-checker](https://github.com/editorconfig-checker/editorconfig-checker) also match paths, which works in files without comments. | Pylint's comment works anywhere in the file. Ours must come before the reported line, as for our other rules.                                                                                                                                                                                                                                                                                                                                                             |
| Does the rule contain limits for agent files? | The [Agent Skills specification](https://agentskills.io/specification) recommends keeping `SKILL.md` under 500 lines. `max` is the most lines that pass, so `max: 499` follows that wording exactly.                                                                                        | [agnix](https://agent-sh.github.io/agnix/docs/rules) has one rule for skills over 500 lines and another for instruction files over 200. We let projects set limits by path.                                                                                                                                                                                                                                                                                               |

[markdownlint](https://github.com/DavidAnson/markdownlint/blob/main/doc/Rules.md)
limits the length of each line with MD013. We found no rule there for a file's line count.

[The rule](../../rules-standard/src/max_lines.rs),
[the stage that runs it](../../src/execution/source_text.rs), and their
[tests](../../tests/max_lines.rs) define and verify this behavior.

## Reasons for suppressions

The default rule `omnicaliber/suppression-reason` reports a suppression directive that
doesn't say why. See [Requiring a reason](finding-management.md#requiring-a-reason) for
its contract and the comparison with other tools.

## Email validation rules

The eleven rules in [Email snapshots](email.md#core-rules) shall be registered
for configuration, path overrides, selection and listing. Each accepts only
`enabled`; limits, schema and language options shall fail even for disabled
rules. These policies are opt-in and require the email runner. Shared synchronous
prose rules may run alongside them. The [email profile](../../examples/email.json)
shows the complete selection.

## PDF policies

The four [PDF rules](pdf.md) shall be opt-in, document-local checks available
through configuration, overrides, and `rule list`. Their only setting shall
be `enabled`. Shared prose runners shall reject them.

## Worker plugins

The [Cookiecutter templates](../../docs-site/src/content/docs/how-to/plugin-template.md)
for command workers shall generate a Python, TypeScript or Rust worker, its
manifest, a configuration and a rule test suite. The Rust WebAssembly template
shall supply a component, its interface definition and a script that packages
the local build with its digest for `plugin test-component`. Both test paths
shall check that the rule ignores inline code and reports both markers in prose
after a non-ASCII character.

A [sandboxed CLI component](cli.md#sandboxed-cli-plugins) shall declare
`omnicaliber:plugin/worker@1.0.0` and protocol 2. The host shall check the
compiled interface before sending content. It shall send one selected
`prose-rule` export per check and omit the source, real path and project
root. The `adapt` entry point handles `mapped-prose@1` and `image-ocr@1`.
Core shall check response identity, mappings and suggested edits as it does
for command workers. A component can request only
[local cache callbacks](#local-worker-cache) and cannot apply edits.

Each call shall start in a fresh store with no directories, network or
environment. The host shall reject requests above 256 MiB of linear memory,
100 million fuel units or five seconds. It shall limit replies to 4 MiB and
4096 findings, fragments or words. Component calls run one at a time.

The host and plugin workers shall communicate through the
[Plugin Communication Protocol](../../UBIQUITOUS_LANGUAGE.md#extension-vocabulary).
Plugins and their rules shall be declared in the same configuration format as
built-in rules. [`omnicaliber check FILE...`](cli.md#worker-rules-in-the-main-command)
runs both kinds in one run, and [other hosts](#hosts-that-dont-run-workers) run
only the built-in ones. See
[ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md), including its
[comparison with other tools](../decisions/0058-worker-plugins-in-the-main-run.md#comparable-tools).

```json
{
  "plugins": [
    {"manifest": "tools/phrases.json", "version": "1.0.0"},
    {"manifest": "tools/notes.json", "version": "1.0.0", "timeout_seconds": 60}
  ],
  "formats": {"notes": {"id": "notes/text", "options": {}}},
  "rules": {
    "omnicaliber/no-em-dash": {},
    "phrases/avoid": {"severity": "warning", "options": {"phrase": "synergy"}}
  },
  "overrides": [
    {"files": ["legal/**"], "rules": {"phrases/avoid": {"enabled": false}}}
  ]
}
```

### Conventions from other tools

| Choice                                                                                      | Follows                                                                                                                        | Rejected, and why                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Plugins are child processes, declared in the main configuration and run by the main command | [TFLint](https://github.com/terraform-linters/tflint/blob/master/docs/user-guide/plugins.md)                                   | [golangci-lint](https://golangci-lint.run/docs/plugins/module-plugins/)'s custom binary, because rule authors would need a Rust toolchain. In-process JavaScript, as in ESLint and Oxlint, because workers use several languages. |
| Plugin rules share `rules` with built-in ones, and have the same severities and overrides   | [ESLint](https://eslint.org/docs/latest/use/configure/plugins) and [Oxlint](https://oxc.rs/docs/guide/usage/linter/js-plugins) | TFLint's separate `rule` blocks, because we have one rule format. [Biome](https://biomejs.dev/linter/plugins/)'s file limits on the plugin entry, because users need them for each rule.                                          |
| A pinned plugin enables no rules                                                            | ESLint and Oxlint examples, which list each rule                                                                               | [Vale](https://docs.vale.sh/topics/styles)'s `BasedOnStyles`, which enables a whole style. Our plugins can hold unrelated rules, and some spend a model budget.                                                                   |
| Exact versions for local manifests                                                          | Our own choice, from [ADR 0008](../decisions/0008-worker-plugins.md)                                                           | TFLint's practice of omitting `version` for local plugins, because a new version should be an explicit change.                                                                                                                    |

### Worker threat model

A malicious plugin could read credentials from the environment, send private
prose to a server or overwrite project files. A command worker runs with the
user's permissions. Run one only if you trust its code. For third-party code,
the [component sandbox](../decisions/0010-sandboxed-plugin-tier.md) limits
what the plugin can read and where it can send data. The host controls which
inputs it supplies and enforces resource limits independently of the plugin's
claims. A dependency declaration never grants access.

A cost estimate runs project code under the same trust policy as a check
([ADR 0085](../decisions/0085-worker-trust-in-plans.md)). A command worker
can use credentials in its environment, open network connections or write
files even during `--plan`. The budget covers only model requests through
the host. Inspect unfamiliar projects with `describe` before running workers.
Use [sandbox-only mode](cli.md#sandboxed-cli-plugins) to reject command
plugins. The sandbox denies direct network and filesystem access to guest
code. The host can still read files and pass approved inputs to the guest.

A component sees the content the host sends it. It can repeat that content
in a finding. Reports and cached views inherit the sensitivity of their
sources. Apply the [derived data threat model](prose.md#threat-model-for-derived-data)
when storing or sharing them. Isolation
can't guarantee accurate findings or an honest account of how the plugin
reached them.

For analysis, we trust authors to describe what affects their rules. Omitting
a dependency can hide a change, leave a stale warning or make a finding look
resolved. Declaring the exact time when only the year matters can trigger
needless work and extra charges. We accept those accuracy and cost risks.

A command worker can misstate or omit the cost of calls it makes directly.
We accept that risk. Treat any amount it reports as an estimate the host
can't verify. To bound direct charges, give the worker a dedicated key
with a provider-enforced hard spending cap and keep other credentials
out of its reach. A command worker can use any other key it can read.

For [host-managed decisions](#host-managed-decisions), the worker requests
a judgment through a callback. The runner makes the model call and
[accounts for each attempt](accounting.md#semantic-worker-calls), including
retries. Missing usage stays unknown. The runner's budget uses estimates
and covers only the calls it makes. A callback doesn't prevent a command
worker from also making direct calls.

A grant of [local storage](#local-worker-cache) lets a component pass data
between checks, even between different rules from the same plugin. Give
each trust context a private directory outside untrusted checkouts. Never
mount it in an untrusted job. A component can repeat a cached value in a
finding, so keep inputs with different audiences in separate scopes. The
host limits only the storage it manages. A command worker can still read
and write anything the operating system allows the user to access.

### Local worker cache

A native host grants storage to document rules with
`Host::with_worker_cache` or the [CLI flags](cli.md#worker-storage).
A protocol 2 `check` with a `checks` array advertises the grant with
`cache_enabled: true`. The grant is optional. A rule can compute
normally without it. Declaring [dependencies](#declaring-worker-dependencies)
grants nothing.

For example, a custom rule can send this callback before its final answer.

```json
{
  "operation": "cache@1",
  "id": "read",
  "action": "get",
  "source": "public/catalog/releases",
  "revision": "published-numeric-v1",
  "ttl_seconds": 300
}
```

A Python `DocumentRule` can call
`document.cache("get", "public/catalog/releases", "published-numeric-v1", ttl_seconds=300)`.
It gets the result dictionary directly. On a miss, compute the value and
call the same method with `"put"` and `value=json.dumps(versions)`.

A command worker reads the reply on its input channel. A component returns
the callback from `check`. The host invokes a fresh instance with the same
projected request and the latest reply in `cache_reply`. No filesystem,
network, environment or credentials cross that boundary. Use a distinct
callback ID for each step, for example `read` then `write`. IDs contain
1 to 128 UTF-8 bytes. A component can make four callbacks per check to
bound repeated execution. Each invocation still has its fuel, memory and
time limits. A process uses the existing limit of 1,024 callbacks per answer.

- On a hit the reply looks like
  `{"id":"read","result":{"status":"hit","age_seconds":12,"value":"[1,2]"}}`.
  The host measures age in whole seconds since storage. It requires age
  below both the original and reader lifetimes. A clock before the write,
  a zero lifetime or reaching either limit gives `expired`. Reads never
  renew an entry. A missing key gives `miss`.
- To write, change the ID, set `action` to `put` and add a string `value`.
  Store only complete observations. Record the source and selection
  revision as nonempty strings. Include any visibility or option changes
  within the host grant that can change the answer. Omit credentials.
  A successful write returns `stored`.
- Use `invalidate` with the same fields as a read to remove every revision
  of that source in this scope. Expect `invalidated`. For an explicit
  refresh, bypass reuse even if invalidation fails.
- Treat `disabled`, `invalid`, `unavailable`, `oversized` and `full` as
  storage failures. Report the status without the key or payload. Keep
  valid findings after a failed write. If the rule needs evidence and
  cannot obtain it, report an execution failure alongside local findings.

The host partitions by plugin ID, version, component digest when present,
canonical project root and host trust label. With a separate
[worktree grant](cli.md#worker-storage), the host uses the project's
canonical path relative to the checkout. Reject project roots outside it.
The repository and worktree label select the store. Command workers and
sandboxed components use the same callbacks. Change the worker version
or selection revision when command behavior changes across branches.
The host charges all scopes and
versions of a plugin ID in the store together. The plugin cannot choose the
partition. The [store](../../src/plugins/cache.rs) serializes access under
one file lock, including admission and atomic replacement. Release that
lock before waiting for another worker or fetching evidence.

`CacheLimits` defaults to 64 KiB per encoded row, enough for thousands of
short tags, and 512 KiB per plugin, enough for eight maximum rows. The
8 MiB store reserves half for replacement, leaving room for eight such
plugins at their limits. Hosts can set all three byte limits. Count actual
encoded bytes including keys, escaping, metadata and line endings. The
store lock and up to 4,096 claim files are empty. Filesystem allocation
rounding and directory metadata are outside the byte limit. A crash leaves at most one
staging file. There are no growing indexes or journals.

Writes reclaim expired rows and replace the matching key. Reject further
growth at either limit. Never evict another plugin's live data. If the
committed file exceeds a newly lowered limit, return `full` until the
operator clears the store with all writers stopped.

#### Concurrent worker lookups

Two papers can cite the same DOI. Have each worker call `get` for the
publication metadata, fetch on a miss and use its next callback to
`put` the complete metadata. Each worker still checks its own citation.

The storage grant also enables coordination for commands and components.
On a miss or expiry with a positive reader lifetime, hash the plugin,
host partition, source and revision into a [lock slot](../../src/cache_directory.rs)
under `claims`. After acquiring it, read again with the full identity and
both lifetimes. Return a hit immediately. Otherwise hold the slot through
the next write or invalidation attempt. Release it before another read
or when the exchange ends. A worker can hold only one slot. Interleaving
other lookups can therefore cost a duplicate fetch.

Limit contention to one wait per command exchange or component check.
Allow up to a quarter of the worker timeout, capped at one second, so a
stalled producer cannot charge that delay on every callback. The worker
deadline still applies. A slot collision can delay an unrelated reader
but cannot authorize a hit. Keep the directory private to trusted peers.
The locks provide no protection against a process that can edit the store.

On a claim error or timeout, return the original miss or expiry. Duplicate
fetches and ordinary writes remain possible. A failed store read still
returns a storage error. If a producer exits without publishing, the next
reader must obtain its own evidence. Never treat a released lock as proof
that a lookup succeeded.

#### Comparisons and sharing

Follow [Go's module cache](https://go.dev/src/cmd/go/internal/modfetch/fetch.go)
by checking again under the lock. Use the bounded slots from
[ADR 0077](../decisions/0077-worktree-cache.md) because a worker can
supply arbitrarily many distinct keys. A file per key would let empty
files accumulate even after the rows expire.

Adopt the bounded wait from [NGINX](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_cache_lock_timeout).
NGINX skips caching the response after a timeout. We still accept a validated
write under normal quotas because the first worker may have failed.
Reject direct result sharing as in [Go singleflight](https://pkg.go.dev/golang.org/x/sync/singleflight).
Workers run in separate processes and a waiting reader may require fresher
evidence. Rechecking the store preserves that choice without a daemon.

[Bazel](https://bazel.build/remote/caching) separates action results from
content. We follow its use of explicit input identity, but skip a blob
store for small values. A release list changes without a file edit, so a
content hash alone cannot authorize reuse.

[Build Systems à la Carte](https://simon.peytonjones.org/assets/pdfs/build-systems-original.pdf)
explains early cutoff when a recomputed value stays the same. We follow
that distinction in run-diff. A new maintenance tag changes the evidence.
If the rule compares only the highest version and that stays unchanged,
declare the same comparison value. Age and refresh status belong in
diagnostics. Recheck freshness before making that comparison.

[Nx Cloud](https://nx.dev/docs/kb/access-tokens) recommends giving
read-write tokens only to trusted environments. We separate local use
from publication because even read access could disclose private inputs.
There is no worker import or export. Keep the
[decision snapshot](decisions.md#portable-decision-snapshots) separate.
A worker can store arbitrary text and the host cannot infer its audience.
Trusted linked worktrees can use one host-managed store. Do not copy
stores between machines or runners.

[URL retrieval](url-reachability.md#retrieval-cache) can reuse transport
failures. [Issue state](todo-conditions.md#cache) can revalidate a stale
answer with an entity tag. Those services own the requests and know what
their responses mean. Here the rule must validate completeness and decide
whether a source supports conditional requests. A hit alone never proves
that a check succeeded.

### Declaring worker dependencies

A document rule can tell [run-diff](finding-management.md#verifying-a-worker-fix)
what affects its answers. Return `dependencies` on every `check` result,
including clean checks. Command workers and components use the same field.
A worker that supplies the prose must make its own declaration on the
`adapt` or `extract-comments@1` result.

Use `{"dependencies": {"values": {}}}` when the document and the inputs
already in the evaluation identity suffice. In Python call
`document.declare_dependencies({})` once during the check. Omit the field
if the dependency scope is unknown. A target count cannot replace it.

Otherwise give each additional dependency a stable, nonempty name and
a string representing the value used during this check. Include indirect
inputs such as helper libraries and state retained between requests.
Use `null` when a value is unknown. The host trusts this account under
the [worker threat model](#worker-threat-model).

```json
{
  "findings": [],
  "dependencies": {
    "values": {
      "file:allow": "absent",
      "env:MODE": "unset",
      "clock:year:UTC": "2026",
      "exceptions:revision": "r17"
    }
  }
}
```

Choose the precision the rule needs. A copyright check may depend on
the UTC year. An expiry check might depend on whether a deadline passed.
Distinguish a missing file from a failed lookup and an unset variable
from an empty one. Values appear in reports. Never include credentials.
Use an opaque revision or mark the value unknown.

The host records both declarations under the primary input's `evaluation`
for each rule. The rule's evaluation identity includes the prose adapter's
implementation and options. Watch mode still reruns checks. Named-input
and file-set workers don't support this declaration.

#### External state and cache lifetime

For example, a worker that compares a note with the latest published CLI
can declare `{"published-cli": "0.12.0"}` as its dependency values. That
records which version the worker used. The declaration neither fetches
the release list nor sets a time to live (TTL). The worker must decide
when to refresh the list. If a newly announced tag is missing, even a
recent response can be stale. Report an incomplete check and declare
the value unknown if the worker cannot verify it.

Different sources have different freshness policies. The
[URL retrieval cache](url-reachability.md#retrieval-cache) applies the
calling rule's TTL. The [issue cache](todo-conditions.md#cache) can
revalidate a stale observation with an ETag. Neither cache exports those
observations in [decision snapshots](decisions.md#portable-decision-snapshots).
A restored snapshot cannot establish that a worker's external inputs
are still current.

### How workers count targets

A rule may return `targets_examined` in its `check`, `check-inputs@1` or
`compare` result. Count each distinct subject the rule actually evaluated
once per call, even if several findings describe it. Omit the count if
unknown. Zero means the rule examined no targets.

- A document or prose rule counts the file once for a file-wide predicate,
  or each element it tests, such as a heading or a prose span.
- A fixed or planned input rule counts each evaluated fact, record or
  combination of facts. A test of the entire collection counts once, even
  for an empty collection.
- A file-set rule counts each subject of comparison, such as a dependency
  across files. Discovery, planning and collection supply inputs and
  contribute no counts. In `compare`, return `examined_files` as an array
  of member paths from the request. Include a file only if the rule
  evaluated a target there. One subject can span several files. Count it
  once and list each file. Treat repeated paths as one. Reject unknown
  paths, malformed arrays and nonempty lists without a positive count.
  Preserve valid findings on error. The run's file-set record uses the
  displayed paths and omits an empty list.

For example, after checking one link in a Python comparison, call
`sets.report_targets(1, files=[member])` with the `CollectedFile` that
contains it. Omit `files` for a judgment that applies only to the group.
Calling `report_targets` during collection is an error.

In Python, call `report_targets(count)` once on the document, input
invocation or collected sets. Each export gets its own count.
After checking response identity, the host shall accept only integers
from 0 through 4294967295. A null, boolean, fraction or out-of-range
value shall fail that rule while preserving valid findings and sibling
results. A valid count may accompany evaluation errors. Each of these
results may include an `errors` array of messages. Each message shall
make the rule incomplete without discarding any valid findings or count.

The host can check the number's representation and associate it with the
request and export. It cannot verify the worker's selection or detect a
fabricated count. A rule can report a missing section even when it found
zero headings. Finding counts therefore cannot validate target counts.

#### What counts as coverage?

For built-ins and plugins, make each coverage claim at the scope the
host can verify. Identify the expected work independently of the results.
Match evidence to the same rule, configuration and unit of work. Keep
an unstarted check distinct from a failed attempt and from a successful
check that found no targets. A total cannot establish which units ran.

- For [name comparisons](#scope-and-evidence), the host knows each pair
  and records selector results or failures against that pair.
- For [file sets](#completeness), the host knows the requested sets, their
  members and whether collection and comparison succeeded. A completed
  comparison with ten reported targets gives no count for a particular
  member. No requested member means the comparison never started.
- A document worker can count the links it checked. Without an independent
  list of expected links and results for each, the host cannot certify
  that the worker checked every link.

The [CLI coverage requirements](cli.md#require-rule-coverage) can require
a completed invocation per document and a minimum reported count across
the run independently. If every page needs a link, enforce that condition
in the worker. Ten links on one page can satisfy a run-wide minimum while
another page has none.

Keep the CLI comparison gate specific to name comparisons. Extending it
to arbitrary worker checks would require a way to declare expected targets
before selection and associate each result or failure with its target.
A worker that never runs cannot supply its own missing expectations.

#### Why keep a count per call?

[SonarQube Server's generic import format](https://docs.sonarsource.com/sonarqube-server/analyzing-source-code/importing-external-issues/generic-issue-import-format)
requires rules and issues. We follow its use of rule identity for attribution.
The documented fields give no execution count for a rule with no issues.
We reject inferring execution from that list. The format leaves independent
verification of external checks unspecified.

[axe-core's API](https://github.com/dequelabs/axe-core/blob/develop/doc/API.md)
distinguishes inapplicable and incomplete rules and can limit node detail.
In the [aggregator source](https://github.com/dequelabs/axe-core/blob/develop/lib/core/utils/aggregate-result.js),
errors go to the uncertain group before the applicability test. That code
groups supplied results without checking the selection independently.
We adapt the distinction by keeping failures alongside zero counts.
One integer costs constant space per call. Listing nodes would let reviewers
inspect individual targets but would grow with the selection and still
leave omissions hard to detect.

[Beer and colleagues](https://research.ibm.com/publications/efficient-detection-of-vacuity-in-temporal-model-checking)
show how an unsatisfiable precondition can make a temporal property hold
trivially. We apply that caution to selectors. A rule requiring titles on
every link can succeed on a page without links. Their witness construction
relies on a formal model. We cannot apply it to arbitrary worker code or
treat a positive count as proof that a particular link passed. See
[rule coverage](cli.md#rule-coverage-for-one-run).

### Plugins and their inputs

- `plugins` shall list manifests with exact version pins. Manifest paths shall
  resolve against the configuration's directory. Loading shall not execute
  plugin code, install dependencies, discover packages, or enable a rule.
- `timeout_seconds` on an entry shall bound each answer from that plugin,
  including pipe transfer. It shall accept 1 through 86,400 and default to 30. When
  one request names several rules, each rule's answer gets the whole limit.
- `formats` shall map a lowercase file extension to an adapter export and its
  options. An extension that the format registry lists, such as `.md`, `.json`, or
  `.pdf`, shall fail to load, with two exceptions. An entry for a source-code
  extension shall replace its bundled comment grammar, and one for `.toml` shall
  replace the bundled declaration reader. Extensions that the registry doesn't
  list are available.
- `adapters` shall map a capability, either `omnicaliber/code-dependencies@1` or
  `omnicaliber/code-diagnostics@1`, to an adapter export and its options. An
  export that doesn't provide the capability shall fail to load.
- `sources`, `relationship_declarations`, and `source_memory_mib` shall supply
  [auxiliary inputs](#separate-local-sources). Source paths shall resolve against
  the configuration's directory.
- `reporter` shall select a reporter export and its options.
- Path overrides shall not change any of these keys.

Manifests shall declare identity, exact release version, protocol compatibility,
exports, capabilities, and option schemas. Rules that the configuration doesn't
list shall remain disabled across upgrades.

A command worker may list `implementation_files` on each rule in the manifest.
Each entry shall name a regular file relative to the manifest directory.
Include the rule module, all helpers it calls directly or indirectly, and any
data files that define its behavior. For example, two rules that import
`units.py` shall both list it. Keep the launcher in `command`.
See [evaluation identity](finding-management.md#evaluation-identity) for
how the host treats missing declarations and shared files.

### Worker rule entries

Keep the default trigger if it already tells the writer what to avoid.
Add guidance when it supplies a missing instruction, a configured limit
or a concrete way to prevent a finding.

A worker author may supply a single-line `guidance` string in the manifest
rule alongside `options_schema`. Built-ins use `RuleDefinition::GUIDANCE`.
Write a short instruction such as `Use at most {number:max} lines.`
The host substitutes only top-level numbers (`{number:key}`) and booleans
(`{bool:key}`) from the effective options. It reads the manifest without
starting a worker. Missing values, wrong types, unsupported slots and
malformed braces make the instruction unavailable. Use plain text. The host
rejects square and angle brackets to prevent embedded links, images and HTML.
Keep examples and commands
out of the instruction. Use the detailed settings for lists and objects.

Worker manifests have no trigger fallback. Both an absent instruction and
a template that fails with the effective options fail the
[writing guidance check](cli.md#check-writing-guidance-in-ci) for a selected
worker rule. A built-in rule can pass on its documented trigger alone.

A worker rule shall use the common rule entry:

| Field                  | Worker rules                                                               |
| ---------------------- | -------------------------------------------------------------------------- |
| `enabled`              | As for built-in rules.                                                     |
| `severity`             | As for built-in rules. The default is `error`.                             |
| `options`              | Validated against the manifest's schema.                                   |
| `requires`             | The [conceptual type](#conceptual-types) that the file must have.          |
| `projections`          | Worker rules only. Maps a configurable input to its complete selector map. |
| `confidence_threshold` | Rejected. Worker findings carry no confidence.                             |
| `derivations`          | Rejected. Worker rules read native views or named inputs.                  |

Base entries, ordered overrides, and `--rule` shall resolve as they do for
[built-in rules](#path-scoped-overrides). A supplied `projections` object shall
replace the earlier one, and an omitted one shall inherit it.

Validation shall cover every manifest, worker rule entry, and override before
the host reads an input or starts a process, including disabled rules and
overrides that match no file. Duplicate keys in `rules`, `formats`, `adapters`,
`sources`, and `projections` shall fail. Invalid versions, duplicate identities,
unknown rules, and unsupported capabilities shall fail preflight.

The authoring schema shall accept worker rule IDs and leave their `options` open,
because only the manifest describes them. It shall still reject unknown IDs in
the `omnicaliber` scope.

### Custom formats

A `formats` entry shall register a format whose native views come from its
adapter ([ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md#custom-formats)).
The adapter shall provide `prose`. If it also provides
`omnicaliber/code-comments@1`, built-in rules shall read the comments instead of
one prose view, as they do for [source code](#code-comment-extraction).

- Built-in prose rules shall run on the mapped-prose view with the applicability
  and evidence checks of other formats.
- Findings shall cite the original file. The view shall add no entry to a
  finding's `derivations`, and its findings shall carry no fix.
- A rule's evaluation identity shall include the adapter's export, options,
  version, command, and the digests of files that the command names by path.
- An adapter failure, an invalid mapping, or a program that changes while it runs
  shall fail each rule that reads the file, and the message shall name the
  `formats` entry. Other files shall still report.
- The adapter shall start only for a rule that reads its view.
- Directory and glob inputs shall include the configured extensions, and
  `--format` shall accept them, for example for stdin.
- A host that doesn't run programs named by configuration shall start no adapter
  and shall fail each such rule by name. The editor server and the bindings never
  run one. MCP needs [a trusted folder](mcp.md#executables-named-by-configuration).

Evidence: [routing](../../src/execution/views.rs),
[adapter host](../../src/plugins/formats.rs), and
[contract tests](../../omnicaliber-cli/tests/formats.rs).

#### Optional Astro prose

The [Astro plugin](../../javascript/plugins/astro/README.md) shall supply
mapped prose when the project registers `astro/prose` for `.astro`. It
shall parse components without executing project code. By default it
checks literal template text, including nested elements in expressions,
and excludes scripts, styles, code samples and HTML subtrees with a static
`hidden` attribute. Match that attribute without regard to ASCII case.
A component prop of the same name does not establish visibility.
The adapter shall map decoded entities to their original UTF-8 ranges.

Projects can include JavaScript and TypeScript comments as prose, select
literal attributes by name and select frontmatter strings with
`binding[*].property`. A selector applies to files declaring that
top-level variable. Destructuring a selected binding shall fail the view.
Each item in a selected array must have an unambiguous
string literal for the property. Invalid selections and compiler errors
shall fail the view. See the [worker tests](../../javascript/plugins/astro/index.test.mjs).

### Where worker rules apply

Hosts shall skip and report a worker rule that can't check a file, as they do for
[built-in rules](#rules-that-cant-check-a-file). This includes a rule that
requires a live page when the input is a file. Worker prose rules shall also read
the prose of a [custom format](#custom-formats).

A worker rule that can check the file shall fail by name when its program is
blocked, its adapter or extractor is missing or fails, or the host doesn't run
workers. None of these is a skip, because the check was due and didn't run. A
`sources` or `adapters` entry that can't supply a declared input shall fail the
run before any check starts, because no input file can correct it.

A worker rule's `requires` shall work [as it does for built-in
rules](#conceptual-types). The host shall classify the file before it starts the
worker.

The host shall report a [mistake in a suppression
directive](finding-management.md#mistakes-in-directives) in source code when only
worker rules run on the file, as it does when a built-in rule runs. It shall
start a configured comment adapter for this if no rule already did.

### Hosts that don't run workers

`suggest` shall fail when a selected rule is a worker rule. The bindings'
`check_file` shall report each enabled worker rule as failed and shall still run
the built-in ones.

### Protocol and capabilities

The host shall advertise the range of protocol versions it speaks and negotiate
against it when loading. A manifest declaring a protocol outside that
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

The host shall construct every request operation and their capability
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

Workers may await asynchronous work before responding.
Named-input rules may declare the host-managed decision service below.
See the [authoring guide](../../examples/plugins/README.md),
[loader](../../src/plugins/mod.rs), [runner](../../src/execution/plugins.rs), and
[contract tests](../../omnicaliber-cli/tests/plugins.rs).

### Source workers

A command manifest may list local export names in `fetchers`. Each name
shall be unique across exports. Browser modules and sandboxed components
cannot export fetchers. Loading a policy or replaying saved files shall
never request a fetch. The caller selects a qualified export explicitly.

The Python and JavaScript Worker SDKs accept a `Fetcher` alongside rule
exports. Its `fetch` callback reads one URL. Its optional `enumerate`
callback lists a collection at one URL. JavaScript callbacks may return
a promise. Both SDKs expose `Fetched` and `FetchedArtifact` for single
resources and `Enumerated` and `ListedResource` for collections.
A worker may supply `evidence` on every entry from one list response.
The runner then checks each resource without calling `fetch`.
The SDKs pass results through to the host, including coverage
errors. They reject unsupported operations before invoking a callback.
If a callback raises an exception, the SDK reports the failed operation
without exposing service details in the reply.

The host shall send a protocol 2 `fetch` request with the local export,
empty options and one HTTP or HTTPS URL of at most 8192 bytes. Reject
credentials, queries and fragments. Apply the configured worker timeout,
[message encoding](#message-encodings) and 8 MiB request and reply limits.

The result shall include a stable resource `id`, its coverage `scope`,
an array of `artifacts` and an array of coverage `errors`. The ID, scope
and each error shall contain nonblank text without control characters,
up to 1024 bytes each. Allow up to 100 items per array and require at
least one artifact or error. Each artifact has a unique `name` of 1 to 64
lowercase ASCII letters, digits, underscores or hyphens, a `format` of
`md`, `txt`, `json` or `html` and a string `content`. An empty string
represents observed empty content. Report unavailable content as an error.

#### Optional collection discovery

A command manifest can list distinct local names from `fetchers` in
`enumerators`. Only those fetchers accept an explicit `enumerate` request.
Use the same URL, empty options, transport and timeout constraints as
`fetch`. The worker owns pagination and filtering within one reply.

Return an object with `scope`, `items` and `errors`. Use the fetch limits
for scope and errors. Report every discovery gap, including truncation.
An empty array of items with no errors means the collection was empty.
The host keeps up to 100 entries and reports overflow as incomplete.

Each entry supplies a stable `id`, a resource `url` under the same URL
rules and a `revision` for duplicate detection. Use the ID constraints
for revisions. An optional `evidence` object must be a valid fetch result
with the same ID. Omit it for [deferred retrieval](websites.md#repository-collections).
The host reports invalid entries alongside valid siblings. Errors within
inline evidence describe capture gaps independently of discovery.

## Worker processes

A worker shall answer requests until the host closes its standard input. The
manifest selects the [encoding](#message-encodings) of the messages. [ADR 0062](../decisions/0062-worker-protocol-2.md)
compares this with Bazel, Oxlint, Nushell, RuboCop, and others, and says what we
reject from each.

- The host shall start a plugin's process when it first needs one, and shall reuse
  it for that plugin's rules, adapters, extractors, and reporters. One process
  shall handle one request at a time.
- A request shall wait up to 50 ms for a busy process before the host starts
  another. Quick rules therefore share a process, and slow ones run in parallel,
  up to the [file limit](cli.md#file-concurrency).
- Processes shall end with the run, except for
  [workers shared by cases](#worker-isolation-between-cases).
  A watch cycle, an MCP call, and an editor check
  are each a run. The host shall close standard input, wait up to 500 ms, and then
  kill the process.
- The host shall replace a process when the plugin's files have changed since it
  started, and after it writes fixes.
- Each request shall carry a number that is new for its process. Each response
  shall repeat the number, the rule's export, and the plugin's protocol, ID, and
  version. The host shall reject a response that differs.
- Only responses and [decision requests](#host-managed-decisions) shall go to
  standard output. Any other output shall fail the rule that's running. The host
  shall keep the last 64 KiB of standard error for each request and quote it when
  the request fails, after the label `worker's standard error:`. A request can carry
  several rules and standard error doesn't say which one wrote to it, so the
  text can come from a rule other than the one that failed.
  [Text output](cli.md#unsafe-text-in-comparable-tools) indents and escapes
  it, and compares this with Cargo, Bazel, and Oxlint.
- An answer shall be at most 256 MiB, or 8 MiB for an answer that carries
  [facts](#named-fact-inputs).

When a process crashes, runs out of time, or sends an invalid response, the host
shall stop it. The rule that it was answering shall fail by name on that file.
Rules that had answered shall keep their findings, and a new process shall check
the rules that were left. If a process that had served an earlier request ends or
sends an invalid first response to this one, the host shall ask a new process once
before it reports a failure. The cause may be the earlier request, such as a log
line that arrived late. The host shall not ask again after the rule has made a
[decision request](#host-managed-decisions), because the decision may have cost
money. A program that can't start, or a cancelled run, shall fail every rule that
was left.

A worker may keep state between requests, such as a parsed configuration. A rule
shall give the same findings whatever its process checked before. The host can't
detect a rule that doesn't.

Evidence: [process pool](../../src/plugins/pool.rs),
[calls and retries](../../src/plugins/calls.rs),
[message transport](../../src/adapter_process/session.rs), and
[contract tests](../../omnicaliber-cli/tests/worker_protocol.rs).

### Message encodings

A manifest's optional `encoding` shall select how the host and the plugin's
processes exchange messages, in both directions.
[ADR 0063](../decisions/0063-messagepack-for-workers.md) compares the choices of
Bazel, Nushell, SWC, Neovim, and others, and says what we reject from each.

| `encoding`          | One message                                                                          |
| ------------------- | ------------------------------------------------------------------------------------ |
| `json`, the default | One line of JSON.                                                                    |
| `msgpack`           | The length of the message as four big-endian bytes, then the message in MessagePack. |

- The [protocol schema](../../schemas/worker-protocol/README.md) shall describe both.
  A rule shall get the same request from either.
- The host shall accept only the values that JSON has. Binary data, extension types,
  numbers that aren't finite, keys that aren't strings, repeated keys, and bytes
  after the message shall fail as an invalid response.
- The limits on requests and answers shall apply to the encoded message. The limit on
  [facts](#named-fact-inputs) shall also apply to their size as JSON.
- In JSON, the host shall escape U+2028 and U+2029, because some line readers, such as
  `readline` in Node, end a line at them.
- When the output isn't in the manifest's encoding, or stops inside a message, the
  failure shall quote its start.
- An unknown encoding shall fail to load, and so shall `encoding` on a manifest that
  has a `browser_module`.

The default is JSON because a worker can then be one file with no packages. Use
MessagePack for rules that read large documents, and for Python rules that read many
facts. Node parses facts faster from JSON.

Evidence: [encodings](../../src/adapter_process/encoding.rs) and
[contract tests](../../omnicaliber-cli/tests/worker_protocol.rs).

### Document rules

A rule that requires any of `prose`, `source`, `front_matter`, and `data` shall be a document rule. The host
shall send one `check` request for the document rules of a plugin that require the
same inputs, with the document once and each rule's export and options. A worker
shall send one response for each rule, in order, as it finishes.

| Field          | Content                                                                                                                 |
| -------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `root`         | The absolute directory of the configuration.                                                                            |
| `path`         | The file's path relative to `root`, with `/` separators. Absolute for a file outside `root`. Absent for standard input. |
| `prose`        | The decoded prose and its word count, for rules that require `prose`.                                                   |
| `source`       | The exact text, for rules that require `source`.                                                                        |
| `data`         | The decoded YAML or JSON file and its locations, for rules that require `data`.                                         |
| `front_matter` | The decoded frontmatter and its locations, for rules that require `front_matter`.                                       |
| `snapshot`     | The digest and length of the source bytes.                                                                              |

- A document rule may add `comment_spans` to `requires` alongside `source`.
  The host shall reuse [comment extraction](#code-comment-extraction) and send
  `comment_spans` with `supported`, `spans`, and `errors`. Without a comment
  extractor the host shall set `supported` to false and send empty arrays.
  A supported file with no comments shall have `supported` set to true.
- Each entry shall carry the whole comment's half-open UTF-8 byte `span`,
  including delimiters, in source order. Adjacent standalone line comments
  can share one span. The host shall copy the extractor's `documentation`,
  optional `context` range and `context_complete` flag. Context may cover a
  nearby statement or enclosing function. It doesn't establish ownership.
- A partial parse shall preserve usable ranges and errors. The host shall
  report the errors alongside findings even when the worker omits them.
  Invalid adapter output shall fail the check.
- The host shall not resolve symbolic links in `path`, because the name that the
  user gave is what a naming rule checks. A path that isn't valid UTF-8 shall fail
  the rule.
- An editor buffer that was never saved has a `path` in the workspace, such as
  `Untitled-1`, although no file is there.
- `path` shall be part of the rule's evaluation identity. A worker may look at
  other files next to it. It shall read the document itself from `source`, because
  the host can check text that isn't on disk.
- Markdown, HTML, other formats with prose, and configured adapters shall supply
  `prose`. Markdown and MDX workers get the same [selected fields and body](markdown.md#prose-in-frontmatter)
  as built-in prose rules. Any text file shall supply `source`, including source code, JSON, and
  YAML. Adapters shall echo the original snapshot and provide validated source
  fragments through `ProseBuilder`. Adapter interpretation remains trusted. Valid
  coordinates don't prove that the adapter read the format correctly.
- A file that isn't text, such as a PDF, shall be skipped for a rule that requires
  `source`. A file that isn't Markdown or MDX shall be skipped for a rule that
  requires `front_matter`.

Each finding shall name its location:

| Location                                             | Evidence                                                                                          |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `{"kind": "prose", "span": {"start": 0, "end": 4}}`  | The source of that prose, including entities and fragments split across markup.                   |
| `{"kind": "source", "span": {"start": 0, "end": 4}}` | Those source bytes, for a rule that requires `source`, `front_matter`, or `data`.                 |
| `{"kind": "file"}`                                   | The empty span at the start of the file, for a problem that no text shows, such as an empty file. |

- Offsets shall be UTF-8 bytes. The host shall check them against the snapshot
  that it sent. A span shall be nonempty and fall on character boundaries. An
  invalid one shall fail [only its own finding](#invalid-worker-findings).
- A location shall use an input that the rule requires. A rule that requires only
  `prose` may still report the file.
- A finding with no location shall be invalid, so a rule that loses a span by
  mistake can't report the whole file.
- Text output shall show a whole-file finding at line 1, column 1, with no excerpt.
- A baseline shall identify a whole-file finding by its rule, file, and message,
  because no text shows it. An edit elsewhere in the file shall keep it accepted. A
  changed message shall make it a new finding.
- [Inline suppressions](finding-management.md#inline-suppressions) shall hide a
  whole-file finding only where a directive can cover the start of the file. That
  is line 1 in Markdown, MDX, and HTML, if no frontmatter comes first. In source
  code and data files, use a path override or a baseline.
- A fix may accompany any location, as specified in
  [Applying fixes](#applying-fixes-adr-0019). It shall edit prose for a prose
  finding and source for the others.

#### Markdown tree input

A Python rule looking for a name in prose needs to know that a continuation
line still belongs to a quotation. A heading list loses that relationship.
A full token stream would also send punctuation the rule can read in the
source. Keep [typed facts](#structural-worker-capabilities) for questions
with known answers, such as a heading's rank or a declaration's value.
For questions about nesting, expose the [Markdown snapshot](markdown.md)
through a small tree.

- A protocol 2 document rule or individual set may require
  `["source", "markdown_tree@1"]`. The host shall reject an unknown version,
  a duplicate, a missing `source` or a combination with `data` at load time.
  Only YAML and JSON files can supply `data`. Only matching `check` and
  `collect` requests shall carry `markdown_tree`. Compare sees collected facts.
- The array shall contain every body node in preorder. Index zero is the
  `document` root covering the source, including any frontmatter. Only the
  root omits `parent`. Each other node names its direct parent's earlier
  zero-based index. Indexes belong to the enclosing request's `snapshot`.
  A heading alone has `level` (1 through 6). To track sections, keep a stack
  of root-level headings, popping levels greater than or equal to each new
  level before pushing it. A heading inside a quote leaves that stack alone.
- Each `span` is a half-open UTF-8 byte range. Slice the original source for
  spelling. Container spans can include syntax and gaps. An empty table
  cell can have zero width. Report a nonempty source range for a finding.
  The [worker example](../../examples/plugins/README.md#skip-quoted-markdown)
  follows ancestors through list items, table cells and code.
- The host shall use the native Markdown grammar with YAML frontmatter.
  CommonMark accepts an unclosed fence through EOF. The usual file filters
  for other inputs apply first. For eligible checks, invalid frontmatter,
  unavailable structure (including MDX) or an incomplete tree shall fail
  the requesting check or mark the member incomplete. Never substitute an
  empty tree. Independent checks retain their findings.
- Parse and build this projection on first demand. Reuse success or failure
  across plugins and input groups in one document evaluation, and across
  jobs in one member read. These scopes are separate. Native checks and
  prose can parse independently. Each plugin and input group pays for one
  copy, encoding, transfer and decode. Each collect call pays separately.

##### Where does a Markdown link point?

For each `link` or `image`, send the parser's decoded `destination` (even
`""`) and `link_kind` (`inline`, `reference`, `collapsed`, `shortcut`,
`autolink` or `email`). Keep percent escapes. The node's `span` covers the
whole use. For full, collapsed and shortcut references, also send
`definition_span` for the whole effective definition, including any title.
Slice the source for raw spelling. Neither range isolates the URL token.
Each use has its own location, even when several share the first matching
definition. Missing labels yield ordinary Markdown, with no invented
destination. Code samples and raw HTML tags supply no links.

Follow [pulldown-cmark's label lookup](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/struct.RefDefs.html)
so that case folding and duplicate handling agree with native checks.
[mdast](https://github.com/syntax-tree/mdast#linkreference) represents
references separately from definitions. Keep the two locations but do the
join in the host. A worker can then distinguish a stale use from a mistake
in a shared definition. The blog trial
missed a link between escaped backticks with a regex. Keeping one grammar
also avoids deciding twice which syntax wins. [Ford's parsing research](https://bford.info/pub/lang/peg/)
shows how ordered choice affects recognition in parsing expression grammars.
It makes no claim about this Markdown implementation.

[Buneman, Khanna and Tan](https://www.pure.ed.ac.uk/ws/files/16509989/Why_and_Where_A_Characterization_of_Data_Provenance.pdf)
distinguish where a value came from and what influenced a query result.
We apply that distinction to the brief's evidence requirement.
The definition locates the value. The whole source snapshot determines reuse,
since an earlier definition can change the answer. The paper prescribes
no Markdown cache key.

Keep [configured reference matches](references.md#matches-for-file-set-workers)
separate. They depend on project policy and only serve sets.
[Mintlify](https://www.mintlify.com/library/how-to-keep-documentation-up-to-date-with-regular-reviews)
documents internal and external link checks, without specifying parser spans.
Leave existence checks to [file references](references.md#file-references).
Building the tree never opens a target or fetches a URL.

The repository uses this distinction in its index checks. The requirements
index counts links inside the first top-level table. The decision index
accepts links throughout the document. Both collectors use the same
destinations and remove fragments. Skip code examples and links inside
image descriptions. Count a link that wraps an image.
The comparison reports which records it checked against a complete index.

Keep `llms.txt` as text by default. A caller can select Markdown for a
dedicated run with `--format markdown`. A per-set override would need to
decide which parser supplies other inputs for the same file. Leave that
choice outside the tree contract.

##### Why use a common tree shape and separate vocabularies?

[Unified's unist](https://github.com/syntax-tree/unist) defines ordered
children and optional positions. [Remark's mdast](https://github.com/syntax-tree/mdast)
adds Markdown kinds such as block quotes. Follow that split, requiring source
spans and flattening children into parent indexes so deep nesting costs no
extra JSON depth. [Pandoc filters](https://pandoc.org/lua-filters.html)
can visit blocks across document formats. Their block interface gives no
general guarantee of original byte ranges. Keeping our existing grammar
also avoids disagreements about tables and frontmatter.

[Tree-sitter](https://tree-sitter.github.io/tree-sitter/using-parsers/2-basic-parsing.html)
offers common traversal, named children and grammar-specific fields.
A concrete tree helps with punctuation and arbitrary expression patterns.
Publishing its kinds would tie workers to a grammar, and our TypeScript
extractor uses Oxc. Keep parser details private. Like
[typescript-eslint](https://typescript-eslint.io/developers/custom-rules/),
distinguish syntax visitors from type services. Neither this tree nor
declarations resolve TypeScript types.

For example, given `const other = ["ignore"]` followed by
`const tags: string[] = ["first", f("ignore"), "last"]`, a Python trial
with the [TypeScript grammar](https://github.com/tree-sitter/tree-sitter-typescript)
selected only the two direct strings with this query.

```scheme
(variable_declarator name: (identifier) @name
  value: (array (string) @entry)
  (#eq? @name "tags"))
```

A Python worker obtained the same two locations from
[declarations](#declaration-facts). Select the unique module binding
`tags`, check that its first part is an array, then select parts whose
`parent` equals that root's ID and whose value has kind `string`.
Cite each part's evidence. This selects literals in the initializer.
Spreads, calls and later writes prevent inferring the runtime contents.
The query can also match local declarations. Defer general TypeScript
syntax access until a rule needs that wider scope.

[SonarQube Server](https://docs.sonarsource.com/sonarqube-server/extension-guide/adding-coding-rules)
limits Java extensions to its language plugin's public API. Adopt that
boundary through versioned inputs across worker languages.
[Demand-driven collection attributes](https://portal.research.lu.se/en/publications/demand-driven-evaluation-of-collection-attributes/)
combine contributions from distant syntax nodes on demand. Here the
manifest requests a whole projection up front to avoid a process round trip
per traversal. Neither source establishes the cost of sending a tree over
our protocol.

##### What does a request cost?

On a shared Apple Silicon Mac, an unoptimized CLI and a Python worker
checked a 9,908-byte file. Repeat `> wrapped\nGraham\n\n- hello world\n\n`
300 times after `# Team\n\n`. Keep one source-only rule enabled and add
rules that read the tree in the same plugin. The worker timed JSON decoding
and SDK access separately and returned no findings. These are medians of
five fresh CLI runs per configuration after one warmup, including all
request lines and their newlines.

| Tree rules | Tree parses | JSON bytes | Decode (ms) | SDK access (ms) | CLI median and range (ms) |
| ---------- | ----------- | ---------- | ----------- | --------------- | ------------------------- |
| 0          | 0           | 11,728     | 0.06        | 0.004           | 218 (172 to 258)          |
| 1          | 1           | 177,091    | 3.49        | 2.34            | 216 (182 to 267)          |
| 4          | 1           | 177,190    | 2.12        | 1.96            | 188 (167 to 200)          |

The cache test counts calls to the tree parser separately from any parsing
for native checks. The CLI time includes startup, projection, serialization
and transport. The overlapping ranges give no reliable speed ranking.
Opt in because the first tree adds 2,403 nodes to encode and decode.
Three more exports add only 99 bytes. Different plugins, encodings and
documents can change that balance.

#### Frontmatter input

`front_matter` shall carry the YAML that the host decodes for
[`omnicaliber/front-matter-schema`](#front-matter-schema-validation), so that a
worker needs no YAML parser and can't disagree with the host about a file.

```json
{
  "fields": {"name": "review", "tags": ["git"]},
  "locations": [
    {"pointer": "/name", "key": {"start": 4, "end": 8}, "value": {"start": 10, "end": 16}},
    {"pointer": "/tags", "key": {"start": 17, "end": 21}},
    {"pointer": "/tags/0", "value": {"start": 24, "end": 27}}
  ]
}
```

- `fields` shall be `null` for a document without frontmatter, and an empty object
  for frontmatter that has no fields. Numbers, booleans, and null shall keep their
  types. YAML dates are strings. JavaScript rounds integers over 2^53, as it does for
  any JSON.
- `locations` shall list every field and list item in source order, each before the
  ones inside it. Each shall have a JSON Pointer into `fields`. Order in the source
  shall come from this list, because the keys of a JSON object have no order.
- `key` and `value` shall be nonempty source spans that a finding can report. A list
  item has no `key`. A list, a mapping, and an empty value have no `value`. A value's
  span covers its quotes, tag, and anchor, and the trailing blank lines of a block
  scalar. It doesn't map each decoded character to the source.
- The value of an alias to a scalar shall be the alias. Fields inside an aliased list
  or mapping shall have the locations of the anchor's text, so they can come before
  the alias in the file.
- A rule that requires only `front_matter` may report any source span, because the
  host checks each span against the file.
- These shall fail each rule that requires `front_matter`, in either
  [encoding](#message-encodings): malformed YAML, an unclosed block, a block that
  isn't a mapping, a repeated key, a key that isn't a string, an unsupported tag,
  infinity, NaN, an integer over 64 bits, and nesting or aliases over the parser's
  limits. Malformed frontmatter also fails rules that need `prose`. Rules that
  need only `source` shall still run.
- A file that starts with `---` as a thematic break shall fail those rules too,
  because the host can't tell it from frontmatter that is broken. A rule that checks
  the `---` lines themselves should require `source`.
- Decoded values omit YAML comments, so a rule about them shall require `source`.

We compared these tools on 2026-12-13:

| Tool                                                                                                                              | What a rule gets                                                                 | What we do                                                            |
| --------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| [markdownlint](https://github.com/DavidAnson/markdownlint/blob/main/doc/CustomRules.md)                                           | `frontMatterLines`, the text of each line. Each rule parses it.                  | Send decoded values. `source` has the text.                           |
| [Vale](https://docs.vale.sh/formats/front-matter)                                                                                 | A scope for each field that holds a string. Lists and nested mappings have none. | Address fields by name too, but include every type and nested values. |
| [eslint-plugin-unicorn](https://github.com/sindresorhus/eslint-plugin-unicorn/blob/main/docs/rules/require-frontmatter-fields.md) | Its rule for required fields ignores malformed YAML.                             | Fail the rule, because the check didn't run.                          |

Document rules can't receive every view that a built-in rule uses. PDF structure,
image pixels, website captures, and the parsed structure of HTML and email have no
worker input. Rules over structured records, code comments, declarations, and
mapped text use [named inputs](#named-fact-inputs).

Evidence: [requests](../../src/plugins/adapters.rs),
[locations](../../src/execution/plugins.rs), and
[contract tests](../../omnicaliber-cli/tests/worker_protocol.rs).

#### Parsed data input

A document rule or a set may require `data` to read one YAML or JSON file.
The host shall parse the captured text in the file's format. It shall report
a skip for other formats, including JSONL, CSV, and TOML. For a named set member
it shall report the reason and mark the set incomplete. Otherwise a rule could
conclude that a flag is missing from a registry it never read.

- `data.value` shall hold the decoded root, including a list, scalar, or null.
  Empty YAML gives null. The host shall reject multiple YAML documents, repeated
  YAML keys, and values it cannot encode, as for frontmatter. For repeated JSON
  keys the last entry wins, including its locations.
- `data.locations` shall use the [frontmatter](#frontmatter-input) location
  type and source order. The first pointer shall be `""` for the root. Mapping
  keys and written scalar values shall have separate source spans. In standalone
  YAML, fields reached through an alias point to the alias occurrence.
- Python and JavaScript shall expose separate properties because frontmatter
  must be a mapping and may be absent. Each read of `data` returns a fresh copy.
  Both inputs share the helpers for keys and values. A value without a span
  uses the nearest containing key or, if none exists, the whole file. A key
  helper shall fail for a root or list item. Only edits and character ranges
  need `source` too.
- Malformed data shall fail each rule that requires it. Other rules in the
  plugin shall still run. A failed collection leaves its set incomplete.

The host shall reject a JSON integer literal outside the signed or unsigned
64-bit range for `data` instead of sending a rounded value. JavaScript numbers
can still lose precision above 2^53.

A long key above a list repeats in every item's pointer. To bound that expansion,
the host shall charge 64 bytes plus the UTF-8 length of each pointer as it walks
JSON locations or decodes YAML for a worker. Exceeding 32 MiB per document shall
fail the check. The count includes the root and any JSON entries later replaced
by a duplicate key.

Locations can cost more than the text. In a compact JSON array of 30,000
objects like `{"id":0,"name":"example"}`, with IDs from 0 to 29,999, the value
took 888,891 bytes and the locations took 6,505,568 bytes in JSON. The host
sends them only on request and shares one document request among rules with
the same inputs in a plugin.

The comparisons in internal/739
led to these choices.

| Tool                                                                                                                                   | What we followed and why                                                                          | What we rejected and why                                                                                    |
| -------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| [ESLint JSON](https://github.com/eslint/json/blob/9fad41217b01bddda11b10f5b76667e69646813b/README.md)                                  | Let the host choose the parser and keep positions so rules agree on the file and can point to it. | Sending a syntax tree would require a tree walker in each SDK.                                              |
| [Spectral](https://github.com/stoplightio/spectral/blob/764380aac5b4662a2afa59cef186e1ce4a49b422/docs/guides/5-custom-functions.md)    | Give the rule decoded values and paths so it can inspect the whole file and report one field.     | A selector in configuration would split the policy between configuration and code.                          |
| [Checkov](https://github.com/bridgecrewio/checkov/blob/cff67cf32c09a4d481a096b2b8e0d3ac8ef04f50/checkov/common/parsers/yaml/loader.py) | Use ordinary mappings and lists so rules can iterate over them directly.                          | Injected line numbers would appear as user keys. Returning null on a parse error would hide a failed check. |
| [Conftest](https://github.com/open-policy-agent/conftest/blob/5a48b1068694cfda32941e810f59e5ba9896efe3/docs/options.md)                | Keep each file's path with its contents so a rule can compare files.                              | A combined result would lose the file and line that need a change.                                          |

### Rules over file sets

[ADR 0064](../decisions/0064-worker-rules-over-file-sets.md) gives the reasons and
[compares other tools](../decisions/0064-worker-rules-over-file-sets.md#comparable-tools-and-research).

A file-set rule is a [worker rule](#worker-plugins) that names one or more sets of files.
It collects facts from each file, then compares them once. A file in a set is a member.

The [browser tool rules](../../examples/file-sets/README.md#share-a-dependency-collector)
share one extraction through a semantic view. The project checks
direct TypeScript and Playwright declarations in the JavaScript, Obsidian
and playground manifests. It requires stable numeric `x.y.z` pins and
compares each family separately, grouping `@playwright/test` with `playwright`.
A non-pin makes alignment incomplete. Two different known pins remain
reportable with both locations even when another entry fails.

#### Native text references

Under [ADR 0086](../decisions/0086-native-reference-views.md), a native rule
can request a versioned text capability through `RuleDefinition::reference`.
The [glossary rule](decisions.md#ubiquitous-language) uses this contract.
A future style checker could specify its own capability and consume a style
manual through the same binding. The host handles files and evidence so the
evaluator need only interpret guidance and report against its own document.

Choose one form in the consumer option.

- `{"source":"manual"}` reads the full UTF-8 file named in top-level
  `sources`. Paths resolve from the configuration directory.
- Add `"section":"Terms"` to select one exact decoded Markdown heading outside
  containers. Include the original body and nested sections up to the next
  heading of equal or higher rank. Omit the selected heading. Missing and
  duplicate matches fail. These two forms need no worker.
- `{"view":"catalog"}` delegates project conventions to a
  [semantic view](#semantic-views). Its provider shall expose the required
  capability with schema `{"type":"string"}`. Bind the `reference` role to
  one required literal file with no exclusions. It requires only `source`.
  This limit avoids implicit ordering across files. Each fact needs a valid
  source location in that snapshot. Sort by start and end byte, keeping
  emission order for ties. Join strings with a blank line, retaining repeats.

Collect once per capability and selection per run, sharing failures too.
Equivalent view names and file-set consumers share the provider response for
the same binding, role, path and snapshot. Each name keeps its own evidence.
Sentence selection uses the configured reference, so equal text under two
different names cannot satisfy both match requirements.
Planning uses the same providers and sandbox settings. Missing, unreadable or
invalid input, blank text, no facts, invalid evidence, unknown dependencies
and partial collection shall fail the dependent check. Never judge a partial
glossary. Keep independent results. The host records reads and retains the
selection, file snapshot, provider information and byte ranges in local
`reference_views` report details. Only the assembled text enters the model
request as reference material. Providers control that text and can include
sensitive content. Review the selected material before using a remote model.

The run identity includes evidence, assembled text, provider implementation,
declared helpers and dependency revisions. Recollect on the next
run so edits and changes in interpretation take effect. The decision cache can
reuse an identical request after a change outside the selected section. This
saves model calls at the cost of repeating collection.

#### Semantic views

A semantic view gives a project concept a name that independent workers can
request. [ADR 0083](../decisions/0083-semantic-views.md) explains the
boundary. For example, `npm/dependencies@1` describes declarations.
A constraint in a manifest cannot establish which release a lockfile
resolves. That claim would need separate evidence.

1. Declare a JSON Schema for one occurrence under the manifest's
   `view_schemas`. Key it by capability, such as `api/operation@1`.
   Use namespace/name@positive-major without leading zeros. Each
   manifest owns its declarations, including consumer-only plugins.
2. In a collect-only export under `rules`, set `provides` to that key.
   Each provider set declares the document inputs for one role in
   `requires`. Providers cannot consume views or run as configured rules.
   Each consumer set names the same key in `view` instead of `requires`.
   Only ordinary sets need a collector in the consumer.
3. Bind a project name in `semantic_views` to one qualified `provider`,
   an `options` object and a nonempty `roles` map of file inventories.
   Bind any subset of the provider's roles. A consumer selects a binding
   by name and a role by set name. For example,
   `"sets": {"python": {"view": "api"}}` reads `semantic_views.api.roles.python`.
   Keep comparison options on each rule. See the
   [manifest](../../examples/file-sets/inventory.json) and
   [configuration](../../examples/file-sets/roles.json).

Before dispatch the host shall reject missing bindings, duplicate names,
unknown exports, invalid schemas or options, undeclared roles and
mismatches in capability or schema. Compare schema JSON values exactly.
Object key order is immaterial. This avoids guessing whether different
schemas mean the same thing. Change the major when meaning changes.
Multiple plugins may advertise a capability. Only an explicit selection
resolves it.

In protocol 2 the host sends `collect` to the provider with its options
and role. Every fact needs a location and a value of the form
`{"snapshot": <request snapshot>, "occurrence": <schema value>}`.
Python `FileSetRule(collect=...)` and TypeScript
`fileSetRule({options, collect})` wrap the value. The host shall verify
the snapshot, location and schema separately for each fact. It sends
just the occurrence as the fact value to `compare`, retaining its location
for primary or related evidence. Use `FileSetRule(compare=...)` or
`fileSetRule({options, compare})` to consume it.

In TypeScript the third argument to either step is a function.
Call `declareDependencies({})` once for no external inputs, or pass a map
of names to revisions. Use `null` for an unknown revision. Python exposes
`declare_dependencies` on the member and the collected sets. Omitting a
declaration leaves repair verification uncertain.

Share one result, including failures, per captured member, path, role and
equivalent binding within a run. Equivalent bindings select the same
provider, options and inventory for that role in the same project.
Ignore inventories for other roles. Overlapping roles collect separately.
The pinned manifest fixes provider inputs and schema. Providers must return the same
answer for those inputs and declare external dependencies. The host
cannot prove a worker recognized every occurrence. Include provider code
and declared helpers in revision checks and consumer identities.

On every check, including watch cycles and checks after edits, rediscover
members, capture inputs and run each comparison. A file-set consumer may
reuse a [complete collection](prose.md#persistent-view-reuse) for one
member. For example, the [route provider](../../examples/file-sets/inventory.py)
calls `member.declare_dependencies({})` because it reads only the supplied
source, role and options. List imported helpers in `implementation_files`.
If a new client mentions a route, the host can reuse the server declarations
while both consumers compare the current sets. A malformed route forces
another collection of that member on the next check.

If the provider also reads a registry, declare its revision instead.
Protocol 2 supplies revisions with the answer and has no separate probe.
The host cannot verify yesterday's registry revision before collection.
It shall collect again for any named dependency, even one with a known
revision, and for an omitted declaration. Native text references still
collect on every run under [ADR 0086](../decisions/0086-native-reference-views.md).

Report invalid records alongside valid siblings. A dynamic route or a
provider exception makes its set incomplete. For example, compare
`method` and `path` across the `definition` and `reference` roles.
An unknown definition might satisfy a reference, so require complete
definitions before reporting an undefined operation. A known definition
still supports a finding that needs no absence claim.

Inspect `file_sets[].sets` in JSON output for membership, completeness
and errors. Each successful collection includes `collection.semantic_view`
with provider ID, version, capability, binding digest, reuse flag and
original byte spans in occurrence order. The member carries the snapshot.
The collection carries dependency declarations. Consumer policy stays
separate even when two consumers share every occurrence.

##### Which designs we follow

- [Go analysis](https://pkg.go.dev/golang.org/x/tools/go/analysis)
  declares prerequisites and exposes their results through `ResultOf`.
  Follow explicit dependencies so the host knows what to run. Reject
  Go-specific result types because Python and TypeScript exchange JSON.
- [CodeQL](https://codeql.github.com/docs/codeql-overview/codeql-glossary/)
  separates extraction from queries over a common schema. Follow that
  division so another check costs one comparison. Skip a persistent
  database because a worker can read files outside the captured inputs.
- [Roslyn](https://learn.microsoft.com/en-us/dotnet/csharp/roslyn-sdk/work-with-syntax)
  gives analyzers immutable syntax snapshots. Follow snapshot ownership
  for locations. Reject a recovered tree as proof of complete coverage.
  A syntactically valid expression can still compute a route at runtime.

##### Schema ownership, roles and inspection

These comparisons use published documentation and research. We ran the
[OmniCaliber fixtures](../../omnicaliber-cli/tests/file_sets.rs).
We did not run the other systems or measure authoring time.

[JSON Schema](https://json-schema.org/understanding-json-schema/structuring)
uses local references to share definitions. A pointer into one provider
would tie consumers to its export name and leave consumer-only plugins
without a local target. Use a shared declaration section keyed by the
versioned capability instead. This also lets two providers share a schema.
[Confluent Schema Registry](https://docs.confluent.io/platform/current/schema-registry/fundamentals/schema-evolution.html)
checks compatibility against schema history under configurable policies.
We have only the pinned manifests. Require exact agreement because an
optional field may still change a comparison.

[Apache Beam](https://beam.apache.org/documentation/transforms/python/aggregation/cogroupbykey/)
names input collections for a join. Use set names for this purpose.
Inferring a role from an extension fails when a Markdown file contains
both definitions and examples. A separate binding per role also repeats
the provider and options.

[Beam tests](https://beam.apache.org/documentation/pipelines/test-your-pipeline/)
can assert transform output directly. Follow that practice by testing
[preview JSON](cli.md) against expected values and spans. A provider-only
suite case could embed fixtures, but the suite currently checks rule
outcomes. Preview lets authors see unexpected values before writing
assertions and uses the project's actual file discovery.

[Google Cloud Dataflow sampling](https://docs.cloud.google.com/dataflow/docs/guides/data-sampling)
exposes intermediate values but can drop samples. A sample cannot
distinguish an empty role from a missed member.
[Akidau et al.](https://www.vldb.org/pvldb/vol8/p1792-Akidau.pdf)
explain why unbounded data can defeat claims of completeness. Our input
is finite. Report coverage against the configured inventory and retain
partial results. Neither a successful preview nor the paper establishes
that a collector recognized every record.

##### Code snippets as occurrences

The [snippet example](../../examples/snippets/README.md) uses
`code/snippets@1` as an ordinary semantic view. Its manifest defines
`language` and `source`. The project selects the region, determines its
language and supplies parser input. The consumer chooses the parser and
policy. The host checks evidence against the enclosing file. A comparison
can cite the collected region. Parser offsets refer to the extracted text
unless the provider maps them back to the original.

- Follow [ESLint processors](https://eslint.org/docs/latest/extend/custom-processors)
  in separating extraction from analysis. Keep snippets as facts because
  routing them as files would require new rules for configuration and
  suppression. An ordinary consumer can call a parser directly.
- Follow [actionlint](https://github.com/rhysd/actionlint) in selecting a
  script by workflow structure. Leave shell conventions and placeholder
  handling with the provider. A replacement that makes code parse can
  change the answer. Report incomplete coverage when an unresolved value
  could supply a missing name.
- Keep the project’s inventory and meaning of a hook in the rule. A
  literal list followed by a loop establishes a source pattern. Proving
  that a runner executes every hook requires additional evidence.

See the comparison and adoption criteria.

#### Compare routes and structured lists

Use [Python or TypeScript file-set rules](../../examples/file-sets/README.md#check-routes-and-ci-hooks)
when a route needs parsing, normalization or a shared view. Use
[name comparisons](#structured-names-and-route-inventories) for direct
keys, string lists and regular captures across a directory.
The paired Python trial found no speed
advantage over a standalone script. These choices preserve the host's
evidence and exception handling for projects that already use it.

- **Selection.** Follow [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901)
  for locations. Select the YAML list under `jobs.docs.hooks` and direct
  JSON keys under `scripts` in code. A whole-file pattern accepts a name
  from the wrong job. The [cases](../../examples/file-sets/consistency.cases.json)
  distinguish empty containers from absent or mistyped sections without
  adding a query language.
- **Membership.** Use the [required pattern](#finding-the-members)
  equivalent of Bazel's `allow_empty=False` for the specs. Compare the
  union once. Pairwise equality would demand every route in every spec.
  A file with no route lines contributes an empty set. No matching files
  means the required inventory failed.
- **Identity.** Adapt the [OpenAPI Path Item](https://spec.openapis.org/oas/v3.1.0.html#path-item-object)
  grouping by path and operation. Compare exact method and path pairs.
  In the [mixed worker example](../../examples/file-sets/README.md#share-route-evidence-across-languages),
  use a [semantic view](#semantic-views) for `api/operation@1`. Python
  can check duplicate registrations and TypeScript can check coverage
  from one server extraction. Share failures too. Two known occurrences
  prove a duplicate even when the provider can't resolve a third.
  Keep the hook list collector local because only one rule needs it.
  A PUT at a GET path proves neither direction. Cite a same-path occurrence
  as context when available. The rule can't infer a replacement.
- **Changes.** Apply the [SonarQube independence test and Ekstazi selection rationale](#staged-members)
  at comparison scope. Recollect the current members on either side.
  Past reads miss additions. After removal, pass the stable server path
  because the destination alone may skip the rule. The
  [dependency report](cli.md#inspect-dependencies-of-a-check) explains
  coverage but cannot validate reuse across runs.
- **Incomplete evidence.** Adapt the [certain answers criterion](#why-a-separate-rule)
  to each direction. Require only the opposite set to prove absence.
  A broken spec can hide a documented operation. It can't make a known
  stale operation exist on a completely read server. Apply exceptions
  to the primary occurrence and retain the member.
- **Discovery.** Follow the impact study
  for changes in meaning. Ask an agent which specs belong and whether an
  exception still makes sense. Even perfect detection leaves a reviewer
  needing the exact inventory, locations and failures that determined a
  gate. Use the declared sets for replay. The built-in rule uses the bounded
  [linked source reader](../decisions/0052-linked-source-stage.md)
  for each comparison.

#### Declaring a set

The manifest shall name each set and the input that the rule reads from its members:

```json
{
  "rules": {
    "flag-has-entry": {
      "sets": {
        "usages": {"requires": ["source"]},
        "registry": {"requires": ["data"]}
      },
      "options_schema": {"type": "object", "additionalProperties": false}
    }
  }
}
```

The configuration shall say which files are in each set:

```json
{
  "rules": {
    "project/flag-has-entry": {
      "sets": {
        "usages": {"files": ["src/**/*.ts"], "exclude": ["src/**/*.test.ts"]},
        "registry": {"files": ["config/flags.json"]}
      }
    }
  }
}
```

- `requires` shall accept the inputs of a [document rule](#document-rules): `prose`,
  `source`, `front_matter`, and `data`. Sets may also require
  [`references`](references.md#matches-for-file-set-workers) or
  [`declarations`](#declaration-facts). Each name may appear once.
- A rule entry shall give a view binding or supply `files`, `optional_files` or both for every set in the manifest and no others. A missing
  or unknown set shall fail loading, including for a disabled rule.
- An export with `sets` shall not also have a top-level `requires` or `inputs`.
- A rule entry shall reject `projections` and `requires` for a file-set rule, and the
  manifest shall not request host-managed decisions.
- An override may set only `severity`, `allow_inline_suppression` and `enabled: false`. It shall apply to findings in
  the files that it matches. Those files shall stay in the set. When the run reports
  [overrides that match no file](#overrides-that-match-no-file), a member of a selected rule
  that the override configures shall count as one of the run's files.
- The rule's [locality](#rule-locality-and-incremental-execution) shall be `Project`.

#### Evidence for file-set comparisons

Save one comparison record per rule. Keep the requested arguments separate
from the expanded members. The host records set definitions, membership,
collection views, effective policy, snapshots, reference lookup digests,
adapter use and the evaluation identity. Keep errors and counts of suppressed
or withheld results. A missing collection or comparison cannot prove absence.

Each `collect` and `compare` response can supply `dependencies` with a
`values` map. Declare adapter dependencies separately. An empty map asserts
that the stage has no extra shared inputs. Report an unknown
revision as null. Follow the [worker threat model](#worker-threat-model).
The host trusts the declaration, including any use of retained state.
Use opaque revisions and never include secrets. Omitting a declaration
keeps findings reportable and prevents confirmation of a fix.

A whole-set judgment covers every member. For independent checks,
return `subjects` on every comparison, including clean ones, and a matching
`subject` on each finding. All subjects still depend on every set,
collection, adapter and shared `compare.dependencies` value. The list in
`requires_complete` only controls when the host can publish a finding.

A worker can declare additional inputs in `compare.subject_dependencies`.
Use stable keys that identify the check across edits. Include every
checked subject, even when its extra inputs are empty. Each entry
attests that the shared evidence and the listed values cover everything
that could affect that subject, including failed lookups. If the worker
cannot separate the inputs, keep them in the shared declaration.

For example, a worker collects the menu and featured URLs from
`pelicanconf.py` with `member.declare_dependencies({})`. During comparison
it checks the menu against collected pages and looks up the featured
file on disk. The Python worker reports both checks even when both pass.

```python
sets.declare_dependencies({})
sets.report_subjects(
    ["menu", "artifact"],
    dependencies={"menu": {}, "artifact": {"exists": revision}},
)
```

Use `"present"` or `"missing"` for a known result and `None` for an unknown
one. Report a failed check separately. The protocol encodes the artifact
entry as `{"values": {"exists": "present"}}`. Give a broken menu link
`subject="menu"`. See [verifying a file-set fix](finding-management.md#verifying-a-file-set-fix).

#### Staged members

A hook receives regular files and links. Select each reached rule once per
invocation, even when sets overlap. Project exclusions affect ordinary
checks. A set can still require `uv.lock` unless its own exclusions remove
it. Preserve the link name for membership. Broken and escaping members
make a set incomplete. A worker can compare UTF-8 source from a Dockerfile,
workflow and lockfile without a data parser. A request for unavailable
parsed data fails the member.

Follow [SonarQube's independence test](https://docs.sonarsource.com/sonarqube-server/2025.1/analyzing-source-code/incremental-analysis/introduction)
when skipping unchanged files. A workflow that supplies the expected
Moto version still matters when only the lockfile changes. Keep the
finding on the workflow if the worker named it as the primary location.
A filter that shows only changed lines would hide the conflict.

Borrow the choice of a whole dependent test from
[Ekstazi](https://users.ece.utexas.edu/~gligoric/papers/GligoricETAL15Ekstazi.pdf).
Here the unit is a rule. Use current membership to select it because
past reads cannot include a newly added Dockerfile. The study measured
Java regression tests and gives no estimate of hook startup cost.

#### Finding the members

The host shall expand the patterns from the configuration's directory, using the glob
syntax of [overrides](#path-scoped-overrides). The result shall not depend on the
command's arguments, on `--no-ignore`, or on `--force-exclude`.

- Hidden files and directories shall match. Version-control directories shall not.
- `.gitignore` files shall apply, from the root of the Git work tree that holds the
  configuration, or from the configuration's directory when there is none. `.ignore` files,
  `.git/info/exclude`, and global ignore files shall not.
- The configuration's top-level `exclude` shall not apply. A set's own `exclude` shall.
- A path without glob characters shall be a member even when an ignore file matches it.
- The host shall not walk through a symlink to a directory. One that a pattern's path could
  pass through shall make the set [incomplete](#completeness), unless `.gitignore` or the
  set's `exclude` covers it.
- A symlink to a file shall be a member under its own path, unless the file that it leads
  to is also a member. A broken link, or one that leaves the configuration's directory,
  shall be a failed member.
- A pattern in `files` that matches no member shall fail the rule in every run that
  selects it, whatever the inputs are. The error shall name the rule, the set, and the pattern.
- Each set shall declare at least one pattern across both arrays. An omitted
  array defaults to empty. An `optional_files` pattern may match zero files.
  Only that absence is optional. Apply the same syntax, exclusions, discovery
  errors and member checks to both lists. Report required patterns first,
  followed by optional ones, in the existing pattern list. A newly matched
  member can trigger the rule. An empty set can participate when another
  set triggers it.

[ADR 0082](../decisions/0082-optional-file-patterns.md) adapts
[Bazel's `allow_empty`](https://bazel.build/reference/be/functions#glob)
to individual patterns. We reject a run-wide switch like
[ESLint's unmatched glob option](https://eslint.org/docs/latest/use/command-line-interface#--no-error-on-unmatched-pattern)
for worker inputs. A fixture can omit local settings while a typo in a
required workflow glob still fails. Neither source specifies how to handle
an unreadable member in a worker comparison. We withhold conclusions that
depend on it.

#### When the rule runs

| Inputs of the run                                                 | Result                                                                                             |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| At least one is a member, or a directory or glob that reaches one | The rule runs once, over every member of all its sets.                                             |
| None is a member                                                  | The rule is skipped, and the run reports it with the [other skips](#rules-that-cant-check-a-file). |
| None is a member, and the caller named the rule                   | The run fails.                                                                                     |

The host shall compare the command's arguments with the list of members, before it filters
its inputs by ignore files, `exclude`, or extension. A directory reaches the members below
it, and a glob reaches those that it matches. A symlink to a member counts as that member.
Standard input is never a member.

An argument shall also select the rule when its path matches a set's pattern below a
directory that the host didn't list. A directory or glob does so when the pattern can reach
below it, or below the directory before the glob's first special character. The rule is then [incomplete](#completeness). Otherwise,
the host shall judge completeness only when the rule runs.

Even when the run checked no file, `--verbose` shall report the skip without naming a file.

These cases change the [command line's input rules](cli.md#inputs-and-output):

- `--force-exclude` can leave no files to check. If an argument is a member, the file-set
  rule shall still run.
- A directory or glob that reaches a member shall not fail for having no file to lint.
- A named member with an unknown extension shall not fail. Only file-set rules shall read it.
  The command line, MCP, `describe`, and rule tests shall all apply this exception.

The host shall report every finding, including those in files that the run didn't name. A
file that only a file-set rule reports on shall have an artifact in the report that lists
only that rule. Its path shall be relative to the current directory, or to the workspace for
MCP, and absolute when it's outside. The top-level `exclude` shall not hide a finding.

#### Collecting

The host shall send one `collect` request for each member and set, with the fields of a
document request. The response shall have a `facts` array and may have an `errors` array.

Only a set that requires `references` shall receive the `references` object with
`origin` and `matches`. It may return source locations even when it omits `source`.
The host shall send the full text only if requested. Compare receives only the
facts the worker returns and the usual member and set status.

A set that requires `declarations` shall receive the
`omnicaliber/declarations@1` projection in `collect.declarations`. Like
`references`, this is a set input. The short name selects a fixed capability
for the member. The rule needs no named source or second trigger. Only sets
that request it receive the projection. If none request it, collection shall
skip declaration extraction.

A worker can return a fact location with `kind: "declaration"`, the projection's
`identity` and the evidence ID in `fact`. The host shall resolve the ID in
that member's projection to the original UTF-8 byte range. It shall reject
an unrequested projection, a stale identity or an unknown ID. A worker
needs no `source` for this location. Extraction errors shall fail the member
even if the worker ignores them. The host shall send recovered declarations
to the worker and retain valid facts. A missing provider shall fail collection.

The host shall share the extraction and its errors across sets collecting the same
member in one run. It shall collect again on each run, including watch cycles and
after fixes. A member digest alone can't establish freshness. A change to the
origin, type definitions, project inventory or symlinks can change the result
without changing a command.

- A fact shall have a JSON `value`. Besides a declaration location, it may use the `prose` or
  `source` location of a [document rule's finding](#document-rules), with the same checks. A
  set that requires both inputs has two texts, so a bare span wouldn't say which one it means.
- A fact with an invalid location shall be dropped and shall fail the member.
- An entry in `errors` shall fail the member and keep its facts. A rule shall return one when
  it can't parse a member. The host can't tell an unparsed file from one without facts.
- A member whose format can't supply the required input shall be a failed member. This
  departs from document rules, which skip such a file.
- The host may collect from several members at once. The order shall not affect the
  compare request.

#### Comparing

The host shall send one `compare` request when every collect request has finished. It shall
have the rule's options and, for each set, `complete` and a `files` array in path order.
Each file shall have its `path`, its `status`, the reason if it failed, and the values of its
facts. The host shall keep their locations. A member with no facts shall still be listed. The
host shall send the request even when no member has facts, but not when every collect
request failed.

The response shall have a `findings` array and may have an `errors` array. An entry in
`errors` shall leave the rule incomplete and keep its valid findings. Each finding shall have:

| Field               | Meaning                                                                                       |
| ------------------- | --------------------------------------------------------------------------------------------- |
| `message`           | The text of the finding.                                                                      |
| `primary`           | One fact, or one whole file. Required.                                                        |
| `related`           | Other facts or files that explain it. Optional.                                               |
| `requires_complete` | The sets that must be complete for the finding to hold. The default is every set of the rule. |

- A fact shall be named by its set, path, and index. A fact without a location shall locate its
  whole file. A reference to a fact or file that isn't in the request shall fail
  [only its finding](#invalid-worker-findings).
- A finding that names an unknown set in `requires_complete` shall be invalid.
- Two findings with the same primary location, code and message shall be reported once. A withheld
  one shall not hide one that holds.
- A finding with a `fix` shall be invalid.

#### Completeness

A set shall be complete only when the host listed every directory that the patterns can
reach, read every member, and got valid facts from each.

- A failed member, an unreadable directory, a directory symlink that the host didn't walk, or
  a `.gitignore` file that can't be read shall make its set incomplete.
- When any set is incomplete, the rule shall be incomplete and the run shall exit 2. The
  failure shall name the set and the first failed file, and count the others.
- The host shall withhold a finding when a set in its `requires_complete` is incomplete. The
  failure shall say how many findings it withheld. Other findings shall be reported.
- A failed `compare` request shall fail the rule, and no finding shall be reported.

#### Limits on file sets

- One rule shall have at most 10,000 members.
- The `references` object shall fit 8 MiB as compact JSON in either transport.
  The host shall count matches as it builds the object, including every candidate
  of each ambiguous match. If it exceeds the limit, collection shall fail for that
  member without sending a partial list.
- One collect response and the compare request shall each fit 8 MiB. Over a limit, the rule
  shall fail. The host shall never drop members or facts to fit.
- The plugin's `timeout_seconds` shall bound each collect answer and the compare answer.
- Members being collected shall count toward `source_memory_mib`. The host may release a
  member's text after it collects the facts. It shall then read the file again before it
  quotes it, and fail the rule if the digest has changed. It shall keep the text of a member
  whose fixed content isn't on disk.

#### Suppressions and baselines

The file that holds the primary location owns the finding.

- An inline directive shall hide a finding only in its owner. The host shall read directives
  in the formats, and the two comment forms, that it accepts for a
  [source-text rule](finding-management.md#directives-and-source-text-rules). A set can hold
  YAML and code, so neither form alone is enough. Each directive shall cover its
  [usual lines](finding-management.md#inline-suppressions). JSON has no comments, so use an
  override or a baseline.
- `omnicaliber/unused-suppression` shall judge a directive that names a file-set rule only in
  the formats where it judges source-text rules, and only when the rule was complete and the
  run checked that file. When the rule was incomplete, bare directives in its members shall
  stay unjudged too.
- A baseline shall match on the rule and the primary location. A whole-file finding shall
  also match on its message, as [document rules](#document-rules) do. Related evidence and the
  list of members shall not count.
- `--baseline` and `--write-baseline` already need every file to be inside the current
  directory. They shall fail before any check when a selected file-set rule has a member
  outside it, and the message shall say to run from the configuration's directory.
- The rule's [evaluation identity](finding-management.md#evaluation-identity) shall include
  its sets' patterns.

#### Reporting file sets

The run report shall have a record for each file-set rule that ran or failed. It shall have
the patterns of each set, whether the set was complete, and each member's path with its
digest or error. JSON output shall have these records in `file_sets`, and shall omit the
field when there is none. The record shall count toward the run's completion and gate. Related
evidence shall appear as `relatedLocations` in SARIF.

#### Missing Python worker methods

A rule can call `sets.declare_dependencies({})` with an older Python worker that
lacks the method. The CLI shall recognize the Python SDK's exact `AttributeError`
for a missing `CollectedSets.declare_dependencies` or `CollectedSets.report_subjects`
during comparison, or `Member.declare_dependencies`, `Member.declarations`
or `Member.declaration_fact` during collection. A missing property can
prevent collection just as a missing method can. Other
attribute errors, including misspelled methods, shall get no version advice.

Once per report, stderr shall name the missing methods and suggest checking the
script's `omnicaliber-worker` pin against the CLI version and refreshing the
[script lock with uv](https://docs.astral.sh/uv/guides/scripts/).
The hint shall preserve each rule's error, incomplete status, exit code 2 and
independent findings. The CLI knows its own version. Neither the script's pin
nor the plugin manifest version tells it which SDK Python loaded. The CLI
shall leave the script and lock untouched.

The Python SDK shall attach its distribution version to a file set
attribute error when the loaded module has a readable `VERSION` file beside it. Show
the reported version beside each recognized API in the hint. Say
`Worker version unknown` when the worker supplies no usable version, as
with older SDKs and source imports. Treat this as worker testimony.
A missing method can also result from changes to the class at runtime.

[pytest](https://docs.pytest.org/en/latest/reference/reference.html#confval-required_plugins)
can require plugin versions before running tests.
[Databricks Connect](https://docs.databricks.com/aws/en/release-notes/dbconnect/)
specifies a minimum cluster runtime for the client. We follow the practice of
identifying the packages to check, but reject a startup version check.
[ADR 0073](../decisions/0073-python-worker-version.md) recommends matching releases
without defining a compatibility range. A rule that uses only older methods
can still run. [Watchman](https://doi.org/10.1145/3377811.3380426) monitors
conflicts between Python dependency constraints. Those constraints can all
hold while a rule calls a missing method. The exception identifies the missing
method but cannot establish why it was absent.

#### File sets in each host

- The [MCP server](mcp.md#the-same-rules-as-the-command-line) shall run the same rules as the
  command line on the same paths, and shall return findings in files that the call didn't
  name.
- [Watch mode](cli.md#watch-mode) shall expand the patterns again in each cycle. It shall
  observe every member and the directories that hold one. Its timed refresh finds files in
  other directories, and applies edits to `.gitignore`.
- The [language server](lsp.md#rules-that-need-a-service) shall leave these rules out and
  name them in its one warning.
- `--fix`, `--fix-dry-run`, and the MCP `fix` tool shall run these rules once, after the last
  pass. A member that the run fixed shall be collected from its fixed text, also when the run
  doesn't write it to disk.
- `describe` shall show the patterns without starting a worker. A cost estimate
  shall collect and compare the same sets as a check and report failures.
- The bindings' `check_file` and `suggest` shall treat them as they treat
  [other worker rules](#hosts-that-dont-run-workers).

#### File-set acceptance cases

The first example is `one-action-version`. It reports each `uses:` line whose version isn't
the most common one for its action, and breaks a tie by the first path.

- Two workflows use different versions of an action. A run on either file, on the directory,
  and on both files in either order gives the same one finding.
- One worker process and several give the same report.
- A third workflow isn't valid UTF-8. That finding is withheld, because the third file could
  change which version is the most common. The failure counts it, and the run exits 2.
- A rule with two sets reports a flag that has no registry entry. When another source file
  fails, the finding is still reported and the run exits 2. When the registry fails, the
  finding is withheld.
- A member is a PDF, a workflow that the rule can't parse, or below a symlinked directory.
  The rule is incomplete.
- A baseline accepts one whole-file finding. A second one in the same file, with another
  message, is new.
- The pattern matches no file. The run exits 2, whatever its inputs are.
- No member has a fact. The compare step still runs.
- A run on a file outside the set exits 0 and reports the skip with `--verbose`. With `--rule`, it exits 2.
- A new workflow in a watched directory changes the next cycle's result.
- A directive above the reported line hides the finding, also when the run named only the
  other file.
- Adding an unrelated workflow keeps a baselined finding accepted.
- The MCP server and the command line give the same findings.

#### File sets in comparable tools

The ADR has every comparison. These decide the parts that users notice:

| Behavior                              | Follows                                                                                                                                    | Rejected, and why                                                                                                             |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| One changed file checks the whole set | [RuboCop](https://github.com/rubocop/rubocop/pull/15481)'s project index                                                                   | [Semgrep](https://docs.semgrep.dev/deployment/customize-ci-jobs.md), which leaves cross-file rules out of pull request scans. |
| An unmatched pattern fails            | [Bazel](https://github.com/bazelbuild/bazel/issues/8195) `glob()`                                                                          | [Gradle](https://docs.gradle.org/current/userguide/incremental_build.html)'s `NO-SOURCE`, which succeeds.                     |
| The finding names its file            | [manypkg](https://github.com/Thinkmill/manypkg/blob/327e4ac7673134f4d49b8414679849daa2e2eaef/packages/cli/src/checks/EXTERNAL_MISMATCH.ts) | [Pylint](https://github.com/pylint-dev/pylint/issues/2368)'s fallback to the last file checked.                               |
| `exclude` doesn't remove members      | [Knip](https://knip.dev/guides/configuring-project-files), which still reads the files that it ignores.                                    | Hiding the findings in those files, as Knip does, because the set named them.                                                 |
| No input belongs to the set           | [Regal](#rules-that-cant-check-a-file) for quiet default output                                                                            | Dropping the skip from verbose output would hide why the rule never ran.                                                      |

Evidence: [member discovery](../../src/plugins/file_sets.rs),
[requests](../../src/plugins/set_calls.rs), [the stage](../../src/execution/file_sets.rs),
[tests](../../omnicaliber-cli/tests/file_sets.rs), and an
[example](../../examples/file-sets/README.md).

### Worker finding codes

Document, file-set and named-input rules may return a `code` on each finding.
The [protocol](../../schemas/worker-protocol/README.md#finding-codes) defines its syntax.
The host shall reject an invalid code on that finding alone and carry a valid
one into the diagnostic's `finding_code`. The usual ordering and baseline
checks include it. Whole-file baselines still depend on the message.

### Invalid worker findings

The host shall check each finding in a worker's response separately, for
[document](#document-rules) and [structural](#structural-worker-capabilities) rules alike. A finding that doesn't
match the protocol schema, or whose span or fact references are invalid, shall
become a failure that gives its zero-based index in `findings`, the first 100
characters of its message if it has one, and the reason. The report shall keep the
other findings. The rule shall be incomplete for that file, so the run exits 2 and `--fix` leaves the file
unchanged. A response that fails its own schema or identity checks shall contribute
no findings.

Evidence: [per-finding checks](../../src/plugins/adapters.rs) (`check_each`),
[prose test](../../omnicaliber-cli/tests/worker_run.rs)
(`an_invalid_worker_finding_keeps_its_valid_siblings`), and
[structural test](../../tests/worker_facts.rs)
(`malformed_findings_preserve_valid_siblings_but_identity_failure_invalidates_all`).

### Mixed built-in and worker selection

A configuration may enable built-in and worker rules together. Root `structured`
settings shall configure built-in structured selection. The `omnicaliber` and
`builtin` plugin identities shall be reserved. Model-backed built-ins shall share
the host model service with semantic worker checks.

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
[`omnicaliber/code-comments@1`](#code-comment-extraction), and source adapters may
provide [`omnicaliber/declarations@1`](#declaration-facts), alone with `prose` or
with both.

`omnicaliber/headings@1` shall expose the complete native heading sequence for Markdown,
MDX and HTML. Each item shall carry its snapshot-local ID, scope, positive rank,
[parsed text and top-level flag](#required-sections), and
original UTF-8 envelope. Array order and outline semantics shall follow
[omnicaliber/heading-increment](#heading-increment). Package-part evidence is unsupported.

`omnicaliber/email-addresses@1` shall expose the [email address facts](#email-addresses)
of Markdown, MDX, and HTML, in document order. Each item shall carry its
snapshot-local ID, address, `form`, `context`, `valid` flag, and original UTF-8
envelope. When the host can't read an address, `complete` shall be false, and
`outcomes` shall name the line and column of each place. The host shall also report
each one as a failure of the rule. The host shall not report blocks that may be
prose. Their addresses have the `code` label.

`omnicaliber/structured-fields@1` shall expose named scalar projections from a single
JSON/YAML root record. Each input's required `fields` map shall associate nonempty
identities with JSONPath expressions. Manifest and configured selectors shall compile during loading,
including disabled exports. Each selector shall yield one scalar or explicit
`missing`; multiple matches and collections shall fail extraction. Explicit null
shall remain `null`. Strings, booleans, and exact decimal spellings shall remain
distinct types. Numeric extraction shall validate the native
[decimal contract](structured.md#code-written-record-checks), with no rounded
fallback. Present fields shall carry original spans, escaped JSON Pointers, and
precision; missing fields shall have no invented evidence. Field-array order
shall have no semantic meaning. CSV, JSONL, and record-population selection are
unsupported by this capability.

The host shall send `check-inputs@1` to structural exports with protocol, request
number, export, options, and an `inputs` map of typed fact payloads. Each payload shall name its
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
`omnicaliber/email-addresses@1`,
`omnicaliber/structured-fields@1`, `omnicaliber/structured-records@1`, `omnicaliber/code-comments@1`, and
`omnicaliber/declarations@1`. The `omnicaliber/` namespace belongs to the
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

#### Selector projections

Fixed exports may list scalar input names in `configurable_inputs`. Names shall
be unique and refer to declared scalar inputs. Manifest `fields` provide defaults
and define the required aliases. A rule entry's `projections` maps input names to
complete replacement selector maps. Overrides shall preserve the
exact alias set and may change only allowlisted inputs. Unknown inputs, changed
aliases, invalid selectors, and overrides on prose or planning exports shall fail
loading, including for disabled rules.

Path overrides may supply `projections` in a rule entry. Unmentioned inputs use
manifest defaults. `options` remain separate. The resolved selectors and aliases shall
participate in projection identity and extraction cache keys. Inspect output shall
include the effective projections without reading sources or running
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
and all fact-evaluation requests and responses shall each fit 8 MiB.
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

Each callback shall use the plugin's timeout and cancellation signal. Timeout,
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

`omnicaliber describe` shall show declared configuration without resolving
dynamic dependencies. A cost estimate shall run input planning and validate
the resulting projections even when the check needs model answers. Planning shall not iterate, inspect facts and request more,
fetch external artifacts, or schedule provider dependencies. These extensions
need separate budgets, termination, snapshot consistency, dependency accounting,
and completeness contracts before implementation.

Evidence: [planning and resolution](../../src/plugins/planning.rs),
[wire validation](../../src/adapter_process/json.rs),
[contract tests](../../tests/worker_facts.rs), and
[domain workers](../../examples/plugins/planning.py).

#### Code analysis over captured sources

A JSON code inventory shall map portable relative file paths to named
`sources` and may declare terminal dependency boundaries. It shall contain
1–1024 files. The `adapters` entry for `omnicaliber/code-dependencies@1` or
`omnicaliber/code-diagnostics@1` shall select the adapter and its options. These capabilities shall use the same source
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

`sources` shall map at most 1024 named roles to local paths, resolved relative
to the configuration's directory. Role names shall be valid identities of at most 64 bytes;
`primary` is reserved for the current selected artifact. A fixed or planned input's
`source` defaults to `primary`. Unknown roles and unsupported source capabilities
shall fail before extraction. Projections change selectors only.

The host shall capture reference files before invoking workers. Each primary
artifact shall be captured when its bounded evaluation slot starts. Captured text
shall be shared by reference and shall remain stable through evaluation even if
its original path changes. This does not promise an atomic snapshot across files.
Business freshness and identity checks remain explicit rule predicates. Adapter
selection shall use the declared locator, including its extension; resolving
symlinks for capture identity shall not change the selected parser.

Independent primary artifacts shall run concurrently up to the host's
[file limit](cli.md#file-concurrency), with sequential rule callbacks inside
each artifact and reports in caller input order. Completing an artifact shall
release its primary source buffer and projection cache. The cumulative size of
project inputs shall not be subject to the active-buffer limit.

`source_memory_mib` shall default to 256 and accept positive values that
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
- Heading facts use the native Markdown, MDX and HTML eligibility rules and UTF-8 source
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
offsets. A worker emits edits in the coordinates of the finding's
[location](#document-rules). An edit of source, for a source or whole-file finding,
shall fall on character boundaries. For an edit of prose, the
host shall remap each to a byte-exact source range and shall drop the fix,
keeping the finding, when an edit has no such target. A zero-width (insertion)
edit maps to a source point through an adjacent literal fragment and is dropped
when the point lies inside a decoded entity or escape, which has no interior byte
mapping. A non-literal fragment maps only when the edit covers it whole; an edit
landing part-way into one is dropped rather than widened to the fragment's whole
source envelope. A fix is atomic: its own edits shall not overlap.

`omnicaliber check --fix` shall apply the safe tier and rewrite changed files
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
`rules-standard` crate owns its definition, options, identity, and evaluation.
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

Evidence: [policy validation](../../rules-standard/src/preferred_terms.rs),
[evaluation](../../rules-standard/src/preferred_terms.rs),
[adapter opt-in](../../src/artifacts/text.rs),
[behavior tests](../../tests/preferred_terms.rs), and
[example policy](../../examples/preferred-terms.json).

## Required sections

A specification can have valid frontmatter and just a title.
[The project example](../../examples/required-sections.json) uses
[path-scoped overrides](#path-scoped-overrides) to require Behavior and Out of
scope in specs, Context, Decision and Consequences in ADRs, and Findings in
audits. Each declaration sets its own files, severity, names and level. If paths
overlap, the last matching options replace the earlier list.

The opt-in rule `omnicaliber/required-sections` requires a nonempty list of
literal `names` and one `level` from 1 through 6. Trim and collapse runs of
Unicode whitespace to one space in both names and heading text. Reject blank
or duplicate normalized names. Match case exactly so a project can enforce
the spelling in its template. An exact match at the requested level wins
even if other headings look similar. An empty outline lacks every name.
Extraction failures must fail evaluation.

Report each missing name and expected level separately. To locate a possible
correction, compare the Unicode lowercase forms of the name and each top-level
heading at any level. If exactly one heading matches, use its original source
span and show both levels and both spellings. For example, when a template
requires H2 `Decision`, point to `### Decision` or `## decision` if only one
appears. If both appear, or if neither does, report at the start of the file.
Apply suppressions at the reported location.

[markdownlint MD001](https://github.com/DavidAnson/markdownlint/blob/main/lib/md001.mjs)
reports expected and actual levels on the heading line. Use that comparison,
but take the expected level from the template. An H3 after an H2 can still
violate the template. [Microsoft's Accessibility Checker](https://support.microsoft.com/en-us/accessibility/office-accessibility/improve-accessibility-with-the-accessibility-checker)
takes authors to the affected item. Follow that practice only when the
outline identifies one candidate. Neither tool tells us which of two
similar headings the author meant.
Barik and colleagues
found that developers preferred well-structured explanations when compiler
messages offered no fix. Give the author the requirement and the observed
heading together. The study did not test Markdown or whether authors would
want a heading rewritten automatically.

[The ADR policy](../../examples/docs/adr-sections/omnicaliber.json) puts
names and level on a disabled base rule. Each override must validate against
that base alone. The numbered records enable the rule and the later exception
disables it for moved stubs. Putting the options only on the numbered records
would also work because the exception only turns the rule off.

For baseline matching, give each missing heading a `finding_code` of
`h<level>-<hex>`. Encode the normalized name's UTF-8 bytes in lowercase
hexadecimal so the code preserves case and fits the finding code alphabet.
For example, H2 `A` has code `h2-41`. Keep the level in the code because an H3
cannot satisfy an H2 requirement. The usual rule configuration and evidence
checks still apply. Moving an unchanged, unique heading can preserve acceptance.
Changing the heading or switching to file-level evidence requires fresh review.
An empty body adds the prefix `empty-` to that heading's code. Rule
semantics version 5 excludes empty list markers from body content.
A new finding on an unchanged list can reflect this rule change. Keep
comparisons with earlier versions unassessed.
Accepting `Behavior` leaves `Out of scope` open even when
both findings point to 1:1. Under [ADR 0040](../decisions/0040-revision-correspondence-and-acceptance.md),
competing findings with the same check and evidence remain ambiguous even
when their messages differ.

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions)
group violations by file and rule. Keep that scope, but a count alone can
hide a replacement requirement.
[SonarQube Server 10.8](https://docs.sonarsource.com/sonarqube-server/10.8/user-guide/issues/solution-overview)
uses a hash of the first reported line. Several missing sections can share that
line, so use the configured requirement as the distinguishing evidence.
[Spacco, Hovemeyer and Pugh](https://static.aminer.org/pdf/PDF/000/508/970/tracking_defect_warnings_across_versions.pdf)
describe warning signatures and occurrence numbers in FindBugs. Use a stable
signature, but skip occurrence numbers because adding a heading can move
another finding into its slot. None of these sources evaluates missing
Markdown headings at a shared location.

Both the rule and workers use the same snapshot facts. Each heading has
`text` and a boolean `top_level`. Only top-level headings at the requested
level count.

- Markdown and MDX concatenate decoded text and inline code in source order.
  Link labels and image descriptions contribute text. Formatting delimiters,
  link targets, raw tags and MDX expressions contribute nothing. Line breaks
  count as spaces. Both ATX and Setext headings count. Only direct children
  of the document qualify, so lists, quotes and MDX components can contain
  examples without satisfying the rule. The worker honors frontmatter like
  the CLI.
- Static HTML uses decoded descendant text nodes, skipping template content.
  Tags and attributes add no text or spaces. Every eligible heading counts as
  top-level because HTML wrappers do not start new outlines.

[The Python worker](../../examples/plugins/facts.py) checks the two H2 names
with a set lookup. It cites the first heading for context. An empty outline
leaves no fact to cite, so it returns an error. A document worker can issue a
file finding but needs its own parser to identify headings. The built-in can
report every omission even in an empty file and shares the host parser.

[markdownlint MD043](https://github.com/DavidAnson/markdownlint/blob/main/doc/md043.md)
checks an ordered pattern, ignores case by default and uses wildcards for
intervening headings. Its [implementation](https://github.com/DavidAnson/markdownlint/blob/main/lib/md043.mjs)
reports the first mismatch or the first missing heading at EOF. We report
all omissions together so authors can complete a draft in one pass. Extra
headings need no optional list because any order and any additions are valid.
By default an empty heading satisfies the template.

For Markdown and MDX, set `require_body` to `true` to check every occurrence
of a required heading. Report each empty section at its heading, even when
another occurrence has content. Stop at the next top-level heading of equal
or higher rank or at EOF. Count [subsection content](markdown.md#section-bodies)
but skip the subsection titles. An adapter without body evidence shall fail
evaluation. A heading list alone cannot establish emptiness.

Spec Studio had three empty sections in a draft. Rejecting duplicates as
[markdownlint MD024](https://github.com/DavidAnson/markdownlint/blob/main/doc/md024.md)
can do would miss all three. We defer uniqueness and ordering because a
template can allow repeated decisions in any sequence. We also defer checks
on the parent heading. Requiring a specific parent would reject drafts that
group decisions by topic. A literal `TODO` counts. Projects can ban placeholders
separately and reviewers decide whether the text answers the question.

[Confluence templates](https://support.atlassian.com/confluence-cloud/docs/create-a-global-template/)
guide authors with editor placeholders. The documentation gives no evidence
of enforcement after editing, so we check the saved outline.
[Arora's research](https://orbilu.uni.lu/handle/10993/28922) checks natural
language requirements against templates. We adopt explicit template checks
but need no language model or grammatical analysis for literal headings.
Neither source evaluates Markdown heading matching or diagnostic quality.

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
lists and block quotes. MDX adds headings inside components. Code and raw HTML do not supply headings. Recognized frontmatter is excluded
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

## Email addresses

Markdown, MDX, and HTML shall share one set of email address facts. Each fact is
one occurrence, with its own original span. It shall give:

- The decoded address, without `mailto:` or its query.
- How the document spells it: an `autolink` such as `<help@acme.com>`, a `mailto`
  link, or plain `text`.
- Whether it is in `prose` or in `code`.
- Whether its syntax is valid. Nothing checks that the mailbox or domain exists.

The [Markdown](markdown.md#email-addresses) and [HTML](html.md#email-addresses)
specs say what each format reads and leaves out. Other formats have no email
address facts, so a rule that needs them doesn't apply to those files.

A `mailto:` link shall give one fact for each recipient in its path and in its
`to`, `cc`, and `bcc` fields. A recipient that isn't a valid address shall stay in
the facts, marked invalid. A link with no recipient, such as
`mailto:?subject=Hello`, gives none. A destination without `mailto:` is never an
address, so a link to `a@example.md` is a file reference. When a link's label
repeats the address that the link points to, the two count once.

Plain text shall match an ASCII name, an `@`, and a domain with at least two
labels. These don't count:

- Part of a longer name, such as `@user@example.social`, `josé.garcia@example.com`, or
  `foo&bar@example.com`.
- Part of a URL, including text that follows it without a space. An unmatched
  closing bracket or CJK punctuation ends the URL.
- A Git remote, such as `git@github.com:owner/repository`.
- A version, such as `package@1.2.3`.
- A spelled-out address, such as `name [at] example.com`.

A file name such as `icon@2x.png` and a login such as `ssh deploy@host.example.com`
have the same form as an address, so they do count.

When an adapter can't read an address, the rule shall fail at that position and the
run shall be incomplete. Findings elsewhere in the file shall still be reported. An
indented block or an MDX expression that
[may be prose](prose.md#text-that-isnt-read) is different, because its addresses are in the facts with the `code` label. The run
shall report it as unread when it holds an address.

### Email address policy

`omnicaliber/email-address-policy` is off by default. Its options are two lists and
a switch:

| `allowlist` | `denylist` | What the rule reports                                                   |
| ----------- | ---------- | ----------------------------------------------------------------------- |
| Set         | Not set    | Every address that no `allowlist` entry matches                         |
| Not set     | Set        | Every address that a `denylist` entry matches                           |
| Set         | Set        | Both of the above. An address that matches both lists shall be reported |
| Not set     | Not set    | Nothing. This is a configuration error                                  |

An entry has one of three forms, and letter case doesn't matter:

- `acme.com` matches addresses at that domain, but not at its subdomains.
- `*.acme.com` matches addresses at every subdomain, but not at `acme.com`.
- `help@acme.com` matches that address.

An empty list and an entry in any other form shall be configuration errors. So shall
an `allowlist` entry that a `denylist` entry covers completely, such as
`help@acme.com` with `acme.com` denied, because it could never take effect.

An invalid address matches no entry. An `allowlist` therefore reports it, and a
`denylist` doesn't. The rule shall skip addresses in code unless `include_code` is
true, because code often holds sample data. Suppressions apply at the start of the
address's evidence. The rule offers no fix.

### Email addresses in other tools

Checked on 2026-12-13 by reading each tool's source or documentation. None of the
tools was run.

| Tool                                                                                                                                                                  | What it does                                                                                                               | What we do differently, and why                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| [lychee 0.24.2](https://github.com/lycheeverse/lychee/blob/lychee-v0.24.2/lychee-lib/src/extract/markdown.rs#L127-L202)                                               | It finds addresses in links and text, and skips code unless `--include-verbatim` is set. It ignores `cc` and `bcc`.        | We read `cc` and `bcc`, because a policy should cover every recipient.                                                                        |
| [GitHub Flavored Markdown](https://github.github.com/gfm/#extended-email-autolink)                                                                                    | A bare address becomes a link. The name and domain may hold letters, digits, `.`, `-`, and `_`, and the name may hold `+`. | We also accept `%` and `'` in a name. We reject `_` in a domain, and a last label that isn't letters or `xn--`, so that versions don't match. |
| [`linkify` 0.12.0](https://github.com/robinst/linkify/blob/0.12.0/src/email.rs)                                                                                       | It accepts characters outside ASCII in bare addresses.                                                                     | We don't, because text in a script without spaces would join the address. A `mailto:` link may hold them.                                     |
| [Presidio 2.2.366](https://github.com/microsoft/presidio/blob/2.2.366/presidio-analyzer/presidio_analyzer/predefined_recognizers/generic/email_recognizer.py#L23-L53) | It requires a public suffix that it recognizes.                                                                            | We have no suffix list to keep current. An unknown suffix still matches.                                                                      |
| [Microsoft 365](https://learn.microsoft.com/en-us/defender-office-365/tenant-allow-block-list-about)                                                                  | The block list wins. `*.contoso.com` doesn't include `contoso.com`.                                                        | Nothing. Our lists follow it.                                                                                                                 |
| [Chrome URL lists](https://www.chromium.org/administrators/url-blocklist-filter-format/)                                                                              | The most specific entry wins, and `example.com` includes its subdomains.                                                   | One list always wins, so a reader can predict the result without ranking entries.                                                             |
| [Microsoft Entra B2B](https://learn.microsoft.com/en-us/entra/external-id/allow-deny-list)                                                                            | It accepts one list or the other, but not both.                                                                            | We accept both, so a project can allow a domain and deny one retired address there.                                                           |

Implementation: [facts](../../src/artifacts/email_addresses.rs),
[Markdown extraction](../../src/artifacts/markdown/email_addresses.rs),
[HTML extraction](../../src/artifacts/html.rs), and
[policy](../../rules-standard/src/evaluation/email_address_policy.rs).
Acceptance tests: [facts and policy](../../tests/email_addresses.rs) and
[worker facts](../../tests/worker_facts.rs)
(`email_addresses_reach_workers_with_labels_evidence_and_gaps`).

### Whole text as a named input

A fixed or planned input can request `omnicaliber/source-text@1` without
selectors for any [source-text format](cli.md#format-views), including code
and configured text formats. The host supplies the captured UTF-8 string
as `text`, with the usual source role, path, snapshot and input identity.
The fact `document` covers the full byte range. An unreadable source or
a source over the input limits fails the check. Never truncate it.
A rule that needs content must handle a blank file explicitly.

The [tutorial rule](../../scripts/project_checks/tutorial_outcome.py) sends
that string as the decision state. It includes frontmatter, link destinations,
commands and fenced output in order. It neither follows links nor adds the
path to the question. A command alone gives no success criterion. A warning
shown only in a fence can supply one. The host can reuse the same answer for
identical text and questions across paths while citing each file separately.

[ESLint](https://eslint.org/docs/latest/extend/custom-rules#accessing-the-source-code)
exposes source alongside syntax. [unified](https://github.com/unifiedjs/unified#transformer)
passes a file alongside the tree. We separate source from parsed views too.
Naming the input lets a rule combine it with headings or another source and
use the [existing callback](#host-managed-decisions). A callback on document
rules would duplicate that service across two execution paths. Extending
mapped prose would blur the difference between original syntax and extracted
segments, where omissions can prevent an absence judgment.

[PR-Agent](https://github.com/The-PR-Agent/pr-agent/blob/main/pr_agent/algo/pr_processing.py)
fits review context to a token budget and centralizes
[provider settings](https://github.com/The-PR-Agent/pr-agent/blob/main/pr_agent/algo/ai_handlers/litellm_ai_handler.py).
We keep credentials and spending limits in the host. Dropping a fence to
fit a budget could create a false finding.
[Copilot code review](https://docs.github.com/en/copilot/concepts/agents/code-review)
can gather repository context. We require explicit inputs so a linked page
cannot silently supply the missing explanation.
[Liu et al.](https://aclanthology.org/2024.tacl-1.9/) found that models
can miss information in the middle of long inputs. Their retrieval tasks
and our offline tests do not establish accuracy on tutorials.

[Aider](https://aider.chat/docs/usage/images-urls.html) accepts images with
vision models. A screenshot requires [pixel evidence](images.md#visual-quality-review).
A transcript loses layout, and a text span cannot identify an image rectangle.
The text input excludes raster images and binary documents. For SVG it supplies
the markup. A visual callback would need a separate reference to captured
pixels so the host could check model support, meter the image and attribute
the result to the original rectangle.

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
response as one line.

The host shall attribute each request to the selected qualified rule and all
captured named inputs, including source role, path, digest, and byte length.
Workers shall not supply billing identity, provider credentials, or model
selection. Built-ins shall carry qualified rule and primary snapshot attribution.
Both kinds of check shall use one shared provider, account, cache, cooldown, and
concurrency limit. Service setup shall reject clients with an attached verifier
before execution; separately configured verifier clients are unsupported. Admission and uncertainty follow the
[accounting contract](accounting.md#semantic-worker-calls).

The deadline for an answer shall include provider queueing, retries, and pipe I/O.
Timeout and cancellation shall stop waiting and terminate the worker and
[the processes that it started](images.md#process-deadlines). Under the
`omnicaliber` command on Unix, a worker can't read from the terminal, so it shall
not prompt for input.
A failed callback shall make the check incomplete even if the worker ignores its
error reply. Valid findings in a final result shall survive callback failures.
An invalid envelope, process failure, or missing final response shall fail that
check; independent checks shall retain their results. Early exits and protocol
failures shall retain [captured stderr](#worker-processes) in the failure
diagnostic. Workers shall report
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

`documentation` and `omnicaliber/documentation-decision-model` accept a `documentation` policy object.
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

## Code comment extraction

The engine shall extract `omnicaliber/code-comments@1` from Rust (`.rs`),
JavaScript (`.js`, `.jsx`, `.mjs`, `.cjs`), TypeScript (`.ts`, `.mts`, `.cts`),
TSX (`.tsx`), and Python (`.py`, `.pyi`) files with grammars linked into the shared
`omnicaliber-syntax` crate. The CLI, the language server, MCP, the bindings' `check_file`, the
library's `plugins::Host`, and the browser engine use it. These extensions need
no `formats` entry. A `formats` entry for one of them shall select its adapter
instead, so workers can replace or add languages.

The shared extractor shall use Oxc for both comments and declarations in
TypeScript and TSX. Files ending in `.d.ts`, `.d.mts`, or `.d.cts` use
TypeScript declaration syntax (`typescript-definition`). A declaration file
can omit the initializer in `const limit: number`. An ordinary `.ts` file
cannot. An explicit format still takes precedence.

In declaration files, comment checks shall ignore Oxc diagnostic TS1038
when parsing finishes. For example, a `declare class` inside a `declare module`
has a redundant modifier, but Oxc retains the class and its comments.
TypeScript reports this error unless `skipLibCheck` is on. OmniCaliber
doesn't read that setting. Declaration extraction still reports TS1038.

A native comment check shall retain each available parser span and report
the path, one-based line and byte column. String-only comment and declaration
facts shall include the position and byte range in the error text. A parse
error leaves the check incomplete even when the parser recovers useful
comments or declarations.

Core shall read these files through one native view that holds the comment bodies.
Strings and code shall produce no findings. Directory and glob inputs shall
[include source code](cli.md#file-selection-in-comparable-linters). `--format` shall accept a
language name, such as `python`, for stdin.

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
shall be local to the comment body. [Suppressions](finding-management.md#directives-in-code-yaml-and-toml)
shall use the original file's lines. Fixes shall be removed.
The reference-aware library runner shall accept `CommentReferences`, containing
an explicit inventory, code-file target, and optional documentation resolver.
Ordinary comments shall use source-relative file and symbolic reference resolution.
Documentation file links shall require renderer-aware resolution and shall never
be treated as source-relative paths by default. Unavailable resolution shall
remain incomplete. A supplied documentation resolver shall verify coverage for
bodies containing possible links, including unresolved shortcut syntax. Without a
resolver, shortcut syntax such as `[Name]` shall fail only in a file read as Rust,
including with `--format rust`, at the line and column of the first bracket in the
comment. In JSDoc, brackets are types and optional parameters, such as
`{string[]}` and `[name=value]`. Rustdoc symbol destinations containing `::` shall be offered to this resolver rather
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

Each rule definition declares `supports_comment_bodies`. The comment runner shall
reject a selection containing a rule without it before extraction, as other full
runners do for [unsupported selections](#built-in-applicability). A host that
covers many files shall [skip such a rule](#rules-that-cant-check-a-file) for a
code file instead. The rule
catalog shall expose the flag so hosts that build per-file selections, such as
the browser playground, can leave those rules out of code-file runs and show
why. Alternatives considered:

- Inferring support from the catalog's `analysis` field. It doesn't match:
  `omnicaliber/acronym-expansion` and `omnicaliber/fact-check` are prose rules
  that can't run on comment bodies, and `omnicaliber/url-reachability` is a
  Markdown-structure rule that can.
- Keeping a list of supported rules in each host. It would drift from the rule
  definitions, which own their applicability under
  [ADR 0047](../decisions/0047-self-contained-rule-definitions.md).
- Skipping unsupported rules on code files and reporting them as not
  applicable, so the rest of the run still completes. Code files would be the
  only input whose runner accepts an unsupported selection, and a skipped rule
  would either make every run over mixed inputs incomplete or need a separate
  not-applicable result state in `RunReport`.

First-party extraction groups adjacent standalone line comments of the same
documentation kind and delimiter, strips comment delimiters (`//`, `#`, `/* */`)
and block-comment stars, and
selects bounded nearby syntax: the following declaration or enclosing function,
up to 8,000 bytes. Syntax association does not establish semantic ownership.
Strings containing comment-like text shall not produce comments. Context
truncation, parse errors, unsupported languages, and missing context shall remain
explicit; parse errors shall keep the comments the parser recovered. The project
Rustdoc adapter shall associate documentation comments with their items through
the same grammar, skipping attributes, and inner documentation with its module
or file.
The example semantic policies shall treat uncertain or insufficient evidence as
incomplete evaluation. The project calibration shall report labeled outcomes separately from broader
accuracy claims. Semantic checks shall remain informational and outside the required gate for now.
Refinement shall use project findings and reviewer feedback, adding regression
examples as issues arise, without a fixed dataset or benchmark prerequisite.

Evidence: [extractor](../../syntax/src/comments.rs),
[Rustdoc association](../../syntax/src/rustdoc.rs),
[comment plugin guide](../../plugins/code-comments/README.md),
[host validation](../../src/plugins/comments.rs),
[comment runner](../../src/execution/comments.rs), and
[integration tests](../../tests/code_comments.rs).

## Member names

The opt-in preview rule `omnicaliber/member-names` adapts
[Microsoft's member naming guidance](https://learn.microsoft.com/en-us/dotnet/standard/design-guidelines/names-of-type-members).
An action such as `save_report` tells a caller what will happen. A setting
such as `case_sensitive` tells a reader what `true` means, even when two
rules choose [different defaults](#letter-case-in-name-comparisons).

Run the check against the generated options to see the keys users write,
including renamed and nested fields.

```sh
omnicaliber check --config lint-member-names.json --rule omnicaliber/member-names --budget plugins/code-comments/budget.json schemas/rule-options.schema.json
```

- In `.schema.json` files and JSON documents declaring a JSON Schema dialect,
  check `properties` entries whose explicit type includes `boolean`.
  Visit local definitions, nested properties, array items, dependent schemas
  and composition branches. Include schemas for additional and unevaluated
  items and properties. Skip examples, defaults and reference targets outside the file.
  Report a negative name such as `case_insensitive` on its quoted key.
- In Rust, check explicit `pub` fields of named-field structs and `pub`
  inherent methods with a self parameter, including explicit receiver types
  such as `self: Box<Self>`. Check `bool` fields for affirmative
  names. Other fields describe data, with plural names for collections.
  Methods name actions, allowing accessors, predicates and conversions.
  Highlight the identifier. Visibility is syntactic. The rule does not
  resolve re-exports, type aliases or macros. Review event conventions,
  property and getter collisions, and casing separately.

Send the name and type or method signature to the decision provider.
For methods include the first paragraph of attached outer Rustdoc comments
when available. Skip ordinary comments, examples in later paragraphs and
method bodies. A change to the summary changes the cache key.

Ask two questions in one request. Does the method perform an action?
Is its name a noun or adjective phrase? For example, `node(&mut self, node)`
adds a node and should be called `add_node`. A method that returns a mutable
reference can still be an accessor. The receiver alone cannot settle this.

The Boolean question calls out the negating prefix in `insensitive`.
It distinguishes `case_insensitive` from `case_sensitive` and from
`include_code`, where the first letters do not negate anything.
For schema keys include the description and Boolean default when available.
Ask whether reading the option as false forces a double negative.
For example, `disable_logging: false` enables logging. A default of
`false` alone says nothing about the polarity of a name. Skip suppressed names
before requesting a decision. The host can reuse identical questions and
inputs through the [decision cache](decisions.md#persistent-decision-cache).
The sample budget caps a run at $0.10.

For `negative-boolean`, scores through 0.2 pass and scores of 0.85 or
higher produce a finding. The corresponding limits for `field-name`
are 0.1 and 0.85. Report `method-action` when the action score reaches
0.75 and the noun or adjective score reaches 0.55. Use the lower score
as confidence for ranking. A score of 0.25 or less on either question
clears the method. Intermediate scores produce an `inconclusive` outcome at the name.
A failed request produces a failure. Both leave the check incomplete and
retain findings for other names. These thresholds are provisional. Review each rename by
hand because reversing a flag also changes its callers and default.

See the [source runner tests](../../tests/member_names.rs).

## Declaration facts

`omnicaliber/declarations@1` reports the named declarations in one file, each
with a typed literal value or the reason it has none. Rules use it to compare
values across files, including files in different languages. First-party
providers run in the engine, so the worker host and the browser engine read the
same declarations:

- Code, through the same linked grammars as comments. The extractor reads Rust
  `const` and `static` items at any depth. It reads JavaScript, TypeScript, and
  TSX `const`, `let`, and `var` bindings to an identifier, and Python assignments
  to one name, only at module scope. Destructuring and function-local bindings
  aren't declarations. In a chained assignment such as `A = B = 1`, the first
  name is declared but not evaluable. JavaScript and TypeScript variables
  retain their initializers and report [collection writes](#javascript-and-typescript-collection-writes).
  Python reports assignments and augmented assignments to a name or
  its items in source order. Each possible write yields a declaration.
  See [Python augmented assignments](#python-augmented-assignments).
- Configuration keys in JSON, YAML, and TOML. Every mapping key is a `key`
  declaration named by its dotted key path, such as `upload.max_bytes`. A
  backslash escapes a `.` or `\` inside one key. Array items have no key path.
  Tables and mappings are declared but not evaluable. A YAML mapping with a
  non-string key, such as `404:`, makes the whole file an error.

A `formats` entry for a source-code extension or `.toml` selects its adapter
instead. The adapter shall declare `omnicaliber/declarations@1` and receive
`extract-declarations@1` requests with original UTF-8 source, options, and
snapshot identity. Other extensions have no provider. Preflight shall reject a
rule that requests declarations for them and name the missing capability.

Each declaration shall carry its name, kind (`constant`, `static`, `variable`, or
`key`), the original spans of the statement, name, and value, its value, and the
literal text of the comments directly above it. Values compare by meaning:

- Each language's escape rules decode its strings, so `'a'` and `"a"` are
  equal. Rust byte and C strings, Python byte and formatted strings,
  and template literals with substitutions are unsupported. Python parentheses
  group one string. For adjacent literals such as `("v" "1")`, decode each
  piece separately and join the results. One unsupported piece makes the
  whole string unknown.
- Numbers are exact decimals in canonical form: an optional `-`, no leading
  zeros, no exponent, and no trailing fractional zeros. The extractor resolves
  digit separators, radix prefixes, type suffixes, and exponents, so `10_000_000`,
  `10000000u64`, `1e7`, and `10000000.0` are equal. A number never equals a
  string. NaN, infinity, complex numbers, and exponents beyond ±1,024 are not
  evaluable. A finite spelling that overflows a 64-bit float, such as `1e309`,
  keeps its exact value.
- Booleans and null (`null`, `None`, YAML and JSON null) keep their type.
- Expressions, references to other names, collections, and dates are
  `not-evaluable` with a reason. Unary minus or plus on a number and type assertions
  that do not change the runtime value are evaluated.

Leading comments are the comment lines directly above a declaration, with no
blank line between, skipping Rust attributes. A comment after code on the same
line doesn't lead. In YAML and TOML these are `#` lines; scanning never
enters a multi-line string or YAML block scalar. JSON has no comments.

The host shall validate adapter results before rules see them: matching snapshot,
source order, name and value spans inside the statement, literal comment text
before the statement, a known value kind, and canonical numbers. Parse errors
shall keep recovered declarations and mark the fact incomplete; a file that does
not parse at all yields an error. Rule inputs receive each declaration's name,
kind, and value with opaque evidence IDs for the statement, value, and leading
comments, the comment text, extraction errors, and completeness. The Python and
TypeScript worker SDKs expose the same data through `declarations(name)`.

Evidence: [code extraction](../../syntax/src/declarations.rs),
[literal decoding](../../syntax/src/literals.rs),
[configuration keys](../../src/artifacts/declarations.rs),
[host validation](../../src/plugins/declarations.rs), and
[integration tests](../../tests/worker_facts.rs).

### Python augmented assignments

A menu check that sees only the first line here can miss a broken link.

```python
MENUITEMS = (("P", "/pages/p.html"),)
MENUITEMS += (("Gone", "/pages/gone.html"),)
```

The native provider shall emit a second `variable` for `MENUITEMS`. Its
value is `not-evaluable` with reason `augmented assignment`. The value span
covers the right operand. The update leaves `parts` empty. Its `operator`
is `+=` and its separate `operand` tree contains the tuple, pair and strings.
A worker can cite the URL even when it cannot establish the final menu.
The same rule applies to other augmented operators and computed operands.
Parentheses around a name leave the target unchanged. A comma in `(name,)`
means unpacking. Unpacking and attribute writes remain outside this scope.

A module can also change a setting inside a branch or through an item.

```python
if enabled:
    MENUITEMS += more
FEATURED_ARTIFACT["url"] += ".bad"
```

For ordinary and augmented assignments inside module-level control flow
(branches, loops, exception handlers, context managers and match cases),
report a possible write with reason `conditional assignment`. Do not
evaluate the condition, even when it looks constant. Skip function and
class bodies. For an item assignment, use the root name and reason
`subscript assignment` even inside a branch. Follow nested subscripts
and parentheses to a name. Both writes keep the result unknown and `parts` empty. Preserve the right
operand when present, including an unknown leaf for a call. Use `=` for
ordinary writes and the original operator for augmented assignments.

This follows the distinction between a name and a
[Python subscript target](https://docs.python.org/3/library/ast.html#ast.Subscript).
Reporting the assigned string as the whole dictionary would mislead
workers.

For a standalone Python method call on a name or its subscript, report
the root name with reason `possible mutating call` for these methods of
[built-in collections](https://docs.python.org/3/library/stdtypes.html).

- Lists use `append`, `extend`, `insert`, `remove`, `pop`, `clear`, `reverse` and `sort`.
- Dictionaries also use `update`, `setdefault` and `popitem`.
- Sets add `add`, `discard`, `difference_update`, `intersection_update` and
  `symmetric_difference_update`.

Use the same scope as assignments. Keep the statement and name spans.
Leave the operator, operand, value span and parts empty. A custom method
can share a name without changing anything. We accept that uncertainty
because ignoring `MENU.append(link)` leaves a stale menu. Calls embedded
in other expressions remain outside this check. See [collection aliases](#collection-aliases) for writes through another name.

The projection stays complete when extraction succeeds. Workers that need
the whole menu must inspect every occurrence and report the check incomplete
when they cannot read an update. They can still report broken links proved
by other evidence. Marking the file incomplete would also block checks of
unrelated settings.

We follow [Python's AST](https://docs.python.org/3/library/ast.html#ast.AugAssign)
in treating an update as a separate statement. Omitting it makes the two-line
example indistinguishable from the first line alone. Exposing the operand
as a new initializer would lose the old menu. Even concatenation assumes
a particular type. [Python](https://docs.python.org/3/reference/simple_stmts.html#augmented-assignment-statements)
allows an operator to change the previous object in place.

[Semgrep Community Edition](https://docs.semgrep.dev/writing-rules/data-flow/constant-propagation)
propagates scalar constants within a file. Its commercial AppSec Platform
also follows them across functions and files. Neither scope establishes
the contents of a Python collection. [Monat, Ouadjaout and Miné](https://drops.dagstuhl.de/entities/document/10.4230/LIPIcs.ECOOP.2020.17)
model Python types by abstract interpretation in Mopsa. Neither the
Semgrep documentation nor the study establishes the final URLs in these
examples. Reporting possible writes lets a worker stop without inferring
types or deciding which branch executes. We keep the
single-file scope and leave runtime types and mutation analysis out of the
provider because the worker only needs to know that the menu changed.
Neither source reports results for this menu check.

### JavaScript and TypeScript collection writes

A `const` binding can still point to a changing object. In this example
the initializer alone would let a list containing only `home` pass.

```ts
const RULES = { home: true };
if (enabled) RULES.extra = true;
```

In JavaScript, TypeScript and TSX, keep the initializer and emit a separate
variable declaration for each possible write in source order. Use the
update expression's span and the root identifier's name and span. Follow
nested properties and indexes through parentheses and TypeScript assertions.

- Report property and index assignments, compound assignments, increments,
  decrements and `delete` with reason `property update`. For a property
  or index target in a `for…in` or `for…of` loop, use the loop span
  because there is no separate assignment expression.
- Report calls to `copyWithin`, `fill`, `pop`, `push`, `reverse`, `shift`,
  `sort`, `splice`, `unshift`, `add`, `clear`, `delete` and `set` with
  reason `possible mutating call`. A custom method may share a name.

Leave the result unknown and the value span, parts, operator and operand
empty. A property value tells us too little to rebuild the collection.
Include conditional expressions, branches and loops without predicting
which path runs. Skip functions and classes. Respect lexical shadowing. Use simple rebinding
to track [collection aliases](#collection-aliases). Destructuring targets and
dynamic method names remain outside this check.

As with [Python updates](#python-augmented-assignments), keep the projection
complete. A consumer that needs final contents must check every occurrence.
For example, `name-sets` reports an ambiguous declaration for `RULES`.
It cannot rely on the original keys because a write can remove one.
Comparisons of other registries can still report missing names.

[ESLint's property check](https://eslint.org/docs/latest/rules/no-param-reassign#props)
distinguishes modifying a parameter's properties from reassigning the
parameter. We use that distinction for module bindings because even a
fixed binding can have stale keys. [Semgrep](https://docs.semgrep.dev/writing-rules/data-flow/constant-propagation)
treats a method call with an unused result as a possible mutation. We
use method names instead. A discarded `includes` result gives no evidence
of a write, and `const size = MENU.push(item)` still changes the array.

We follow Semgrep Community Edition's single-file scope for constant
propagation. The commercial AppSec Platform can follow constants across
functions and files. [TAJS](https://www.brics.dk/TAJS/) infers JavaScript
types through abstract interpretation. Neither cross-file analysis nor
type inference is necessary to identify a direct write in one snapshot.
These sources give no accuracy measurements for detecting stale registries
or for this choice of methods.

### Collection aliases

The reader reports evidence of specific writes in module code.
Tracking arbitrary changes to a collection is outside its scope.
Successful extraction cannot certify the contents of a collection after setup.

A menu worker that reads only `MENUITEMS` must see the possible write in
this Python example, even though the call names `menu`.

```python
MENUITEMS = [("Home", "/")]
menu = MENUITEMS
menu.append(("Gone", "/gone.html"))
```

In Python, JavaScript, TypeScript and TSX, follow simple assignments from
one name to another in module code, including chains of separate assignments.
Keep the initializer and the direct write. For each original module binding
that can still refer to the same object, emit the write under that name too.
Keep the write's reason, operand evidence and source span. The `name_span`
points to the receiver (`menu` here), so a diagnostic can underline the
actual write. A worker can report an unreadable menu and still flag broken
links in the initializer. A registry comparison must likewise treat the
keys as ambiguous after `alias = RULES` and `alias["extra"] = True`.

Rebinding either name to a fresh collection breaks the link. A read adds
no write. Treat a copy such as `MENUITEMS.copy()` or `[...MENU]` as a
separate object. Resolve block bindings before following assignments so
a local `menu` cannot change the outer binding by accident. Analyze each
arm of an `if` from the incoming bindings and keep possible origins from
either arm. Otherwise a conditional reassignment could hide a later write.

Allow entry at each Python `match` arm or JavaScript and TypeScript
`switch` case. Include fallthrough unless a direct `break` separates
the cases. Keep the no-match path unless there is a `default` or an
unguarded `case _`. For a `for` loop, allow zero iterations and analyze the
body before the increment.

This single pass can combine incompatible paths after a join. It misses
effects that require another loop iteration and can follow unreachable
code after an early exit.
It does not model exceptions, correlations between tests, aliases stored
in properties, shared children of shallow copies or calls that return
their argument.

A single declaration cannot establish that a collection stays unchanged.
For example, start with `RULES = {"home": True}` in Python. Either of
these additions can leave `name-sets` comparing only `home` even though
the dictionary also contains `extra` at runtime.

```python
alias, other = RULES, {}
alias["extra"] = True
```

```python
def update():
    RULES["extra"] = True


update()
```

The reader misses the link between `alias` and `RULES` in tuple unpacking.
The reader only links individual names. Even a swap such as
`a, b = b, a` needs both original bindings before either name changes.
Treating it as two successive assignments would make both names refer
to the same object.

JavaScript, TypeScript and TSX have the same limit for destructuring
such as `const [alias] = [RULES]`. A `const` binding fixes which object
the name refers to. Its properties can still change.

In all four languages, skip function bodies even for a direct call in
the same file. A function can write to a module collection, receive it
as an argument or call another function that changes it. Matching names alone would count
writes in functions that never run or that shadow the module binding.
Following a call chain requires resolving callees and tracking which
objects reach them. A single source file can lack the definitions of
imported functions, so the reader limits its claims to module statements.

Neither example produces an extraction error. A worker that checks only
`RULES` can see just the initializer and pass. Marking every function call
as a possible write would also make unrelated calls invalidate the check.

#### Which writes to follow

Python, JavaScript, TypeScript and TSX share the limits on following
aliases. Each reader decides which writes it recognizes. For example,
Python skips an embedded call such as `result = MENU.append(item)`.
The other three readers report the write in `const size = MENU.push(item)`.

For linked values in MDX, apply the JavaScript rules to module blocks.
Inline expressions contribute comments only. The Rust reader extracts
`const` and `static` items without following collection aliases.

- **Simple assignments.** Follow [CodeQL's local data flow](https://codeql.github.com/docs/codeql-language-guides/analyzing-data-flow-in-javascript-and-typescript/#local-data-flow)
  through assignments. Keep possible origins across branches because a
  write on either path can invalidate a registry.
- **Unpacking and destructuring.** [CodeQL's Python library](https://codeql.github.com/codeql-standard-libraries/python/semmle/python/dataflow/new/internal/IterableUnpacking.qll/module.IterableUnpacking.html)
  tracks tuple positions and approximates some starred targets.
  A fixed pair could be handled locally. We stop at individual names
  because even fixed pairs need simultaneous bindings, and a general
  iterable can hide which object reaches each target.
- **Calls.** Stay within module code, as [Semgrep Community Edition's taint analysis](https://docs.semgrep.dev/writing-rules/data-flow/taint-mode/advanced)
  stays within one procedure. [Semgrep Pro](https://semgrep.dev/products/pro-engine/)
  can follow calls. [PyCG](https://arxiv.org/abs/2103.00587) uses assignments
  to resolve possible Python callees. We skip call graphs because knowing
  the callee still leaves the reader to determine which objects it changes.
  [CodeQL for Python](https://codeql.github.com/docs/codeql-language-guides/analyzing-data-flow-in-python/)
  reports higher time and memory costs and lower precision for global flow.
- **Shared objects.** Semgrep's taint engine tracks variables individually.
  We go further and follow simple aliases because the worker may read only the original
  name. Stop at a property write. Following later reads of the stored value
  would require tracking objects in memory.
  [Mopsa's Python analysis](https://rmonat.fr/data/pubs/2020/ecoop20.pdf#page=18)
  models `append` by updating a summary of the list contents at its address.
  We report the possible write because a worker can flag uncertainty
  without reconstructing the list.
- **Type information.** [Pyright](https://github.com/microsoft/pyright/blob/main/docs/type-concepts-advanced.md#aliased-conditional-expression)
  restricts aliases for conditional type narrowing.
  [Jensen, Møller and Thiemann](https://www.cs.au.dk/~amoeller/papers/tajs/)
  infer types for JavaScript objects. We do not infer stability from types.
  A list of links can gain a broken link and keep the same type.

These sources give no measurements of runtime or accuracy for the menu
and registry examples.

### Literal parts in TypeScript and Python

A sensitive-action rule compares labels and descriptions in order. It needs
the array name, each element's position, the decoded fields and the original
element to underline. A named option needs two locations. The diagnostic
belongs on the name in the array even when the object lives elsewhere.

The native providers attach `parts` to TypeScript and TSX arrays and objects
and to Python lists, tuples and dictionaries. Both readers also expose
name references and [sets](#which-references-and-sets-can-sync-compare). Python lists and tuples use
the array representation. Dictionaries use object parts with decoded
string keys. Unpacking produces a `spread` child. The [Oxc reader](../../syntax/src/typescript.rs)
uses the same parse and scalar decoder as sync. The scalar `value` of a
collection remains non-evaluable. Adapters need no new operation.

- Parts appear in preorder. The first part has no parent. Each later part
  names its parent by evidence ID. Direct children retain source order and
  duplicate keys. An empty array has an `array` root and no children. A
  missing declaration has no root.
- Each part has evidence in the captured UTF-8 source. An `object` child
  property carries its decoded static `key`. Its `key_id` covers the original
  token including quotes and escapes. Its `id` still points at the value.
  Use `part.key_evidence` in Python or `part.keyEvidence` in TypeScript.
  Both fields are absent or null for computed keys.
  Comments and trailing commas add no elements. Type assertions such as
  `as const` leave the contents visible.
- A `leaf` carries a typed value or a `not-evaluable` reason. A bare or dotted name
  also carries `reference`, such as `FeatureFlags.X` or `Flag.Name.X`.
  Calls, indexing and optional chains do not qualify. TypeScript names and references decode identifier
  escapes and retain their original spans. An array `spread`, including a
  starred Python list or tuple element, has unknown length.
  Holes, methods and containers
  beyond 32 levels remain unknown leaves. The limit bounds traversal stack
  use. Workers shall keep known siblings and report uncertainty when they need
  an unknown value. File completeness describes parsing. A valid spread can
  leave a comparison incomplete even in a fully parsed file. Parse failures
  retain diagnostics and any recovered declarations. Neither the host nor
  the example runs project code or asks a model to supply unknown values.

Python exposes `part.children` as an immutable tuple of direct children
for both `parts` and `operand`. We adapt [ESLint visitor keys](https://eslint.org/docs/latest/extend/custom-parsers#parseforeslint-return-object)
to one ordered child sequence. A dictionary would lose duplicate properties.
We follow ESTree's [array spread](https://github.com/estree/estree/blob/master/es2015.md#expressions)
and [object spread](https://github.com/estree/estree/blob/master/es2018.md#expressions)
and use `spread` for Python unpacking too. A spread has evidence but no
resolved contents. Expanding it could invent keys or positions.

[ESLint reports](https://eslint.org/docs/latest/extend/custom-rules#reporting-problems)
can point at a node or specify a location. We follow node selection
and reject worker-supplied offsets for declaration facts. The host can
verify the selected token against the captured source. For `"ads-hide": true`,
a rule can now underline `"ads-hide"` even if another key also has value `true`.

For `{ [AutomationReasons.OS_IDLE]: { weight: 0.5 } }`, the child object
retains its `weight` leaf. It has no static `key`. Its `computed_key_text`
records the original expression inside the brackets, `computed_key_id`
locates that expression, and `computed_key_reference` holds the decoded
name. Omit the reference for a call. Python dictionary keys other than
literal strings follow the same rule. None supplies a known property name.

We adapt [Tree-sitter's named fields and byte ranges](https://tree-sitter.github.io/tree-sitter/using-parsers/2-basic-parsing.html)
to give workers separate locations for the key and value across both
parsers. A single range for the property would force the automation rule
to parse TypeScript again. A path describes what the author wrote.
It cannot establish the value of an enum member.

The [Python worker](../../examples/plugins/sensitive_actions.py) checks one
array against a fixed Python tuple. Like the original parity check, it accepts
multiline fields, escapes, comments, a named object and a named label.
It follows only unique module constants one step. It reports changed fields
and extra options at the element, and a short or empty array at the root.
An extra element at a known position gives a finding even if its value is unknown.
The original rejects an empty array during extraction. Here the worker can
prove the array is empty. Missing fields and unsupported elements leave
the check incomplete. After a spread, an unexpected label still proves
drift, but its index no longer proves a mismatch. Other unknown elements
occupy one position. A dynamic object property can override earlier fields.
Explicit fields after it remain known. The [worker tests](../../tests/worker_facts.rs)
exercise both results together. The example needs no TypeScript parser or
file access. The [file-set example](../../examples/file-sets/README.md#compare-an-array-and-a-tuple)
reads both declarations. Checking either member or both shall compare the
pair once, including in pre-commit. A mismatch points to the TypeScript
element and quotes the Python element even if only Python changed. The
worker keeps the root for length differences. Missing declarations and
unknown elements make the comparison incomplete. A spread ends positional
comparison. A mismatch before it still holds. After a TypeScript spread,
a label absent from the complete Python tuple still proves a difference.

We follow [Go analysis](https://pkg.go.dev/golang.org/x/tools/go/analysis)
in letting the driver share declared facts. Go follows imports. Here the
manifest names sets because neither language needs to import the other.
[IntelliJ IDEA](https://www.jetbrains.com/help/idea/project-analysis.html)
uses project analysis for inspections. Its platform's
[stub trees](https://plugins.jetbrains.com/docs/intellij/stub-indexes.html)
store selected declaration data and can fall back to a full syntax tree.
We omit parser nodes to avoid tying workers to a grammar. A fallback
could read a different revision. As in
[M³](https://ir.cwi.nl/pub/23160/23160B.pdf), facts link back to physical
locations. Workers return IDs for locations. Every requesting set still
receives all declarations for the member. These sources give no comparable
measurements of request sizes or recovery rates for malformed input.

#### Why project declarations?

[JetBrains PSI](https://plugins.jetbrains.com/docs/intellij/psi-elements.html)
lets inspections navigate language-specific trees. We keep the ability to
point at one occurrence. Shipping the tree would also support rules about
control flow, but every worker would need to understand parser nodes and
track changes to their shapes. [typescript-eslint](https://typescript-eslint.io/packages/typescript-estree/)
offers ranges and options for invalid syntax. We keep ranges in the host
and always surface parse failures so a missing option cannot pass silently.

We follow the [M³ research model](https://ir.cwi.nl/pub/23160/23160B.pdf)
in linking extracted facts to source locations. We omit its wider program
model because this check needs only initializer syntax. The payload grows
with the projected parts, including unrelated module constants, and excludes
function bodies and trivia. A small file with many literal entries can still
produce a large request. These sources give no comparable worker payload
measurements or guarantees about Oxc recovery.

## Compare sets of names

Use the opt-in preview rule `omnicaliber/name-sets` when the same names
appear in different forms. A rule registry and its README should agree in
both directions. A quickstart may show fewer options than the reference.
Two implementations may register the same names in different orders.

Try the [shared playground examples](../../examples/name-sets/README.md)
or save this as `omnicaliber.json` in the checkout root.

```json
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "comparisons": [
          {
            "left": {"file": "rules.ts", "select": {"keys": "RULES"}},
            "relation": "equal",
            "right": {
              "file": "README.md",
              "select": {"section": "Supported rules", "pattern": "`([^`]+)`"}
            }
          },
          {
            "left": {
              "file": "quick.md",
              "select": {"section": "Options", "pattern": "(--[a-z-]+)"},
              "allow_extra": [
                {"name": "--demo", "reason": "Only the quickstart runs the sample."}
              ]
            },
            "relation": "subset",
            "right": {
              "file": "reference.md",
              "select": {"pattern": "(--[a-z-]+)"}
            }
          },
          {
            "left": {"file": "rules.ts", "select": {"keys": "RULES"}},
            "relation": "equal",
            "right": {"file": "rules.py", "select": {"keys": "INDEX"}}
          }
        ]
      }
    }
  }
}
```

Run this at the root of a fresh repository with that configuration. The first check
passes. The second reports the obsolete README entry and the registry key
missing from the README.

```sh
echo "const RULES = {'ads-hide': true, 'tracking-pixel': true};" > rules.ts
echo "INDEX = {'tracking-pixel': 1, 'ads-hide': 2}" > rules.py
printf '%s\n' '## Options' '--demo --quiet' > quick.md
echo 'Options include --quiet and --verbose.' > reference.md
printf '%s\n' '## Supported rules' '- `ads-hide`' '- `tracking-pixel`' > README.md
omnicaliber check README.md quick.md reference.md rules.ts rules.py
printf '%s\n' '## Supported rules' '- `ads-hide`' '- `popup-block`' > README.md
omnicaliber check README.md
```

### Exact text inputs

A `pattern` without a section can read an exact checkout path as UTF-8
when the path has no built-in format or names plain text. This includes
`.env.example`, `INVENTORY` and `names.txt`. Use the same
[checkout limits](../decisions/0052-linked-source-stage.md) as for source
files. Reject absolute paths, empty components, backslashes, colons and
`.` or `..` components. A missing file, an unreadable file or invalid UTF-8
leaves the comparison incomplete. A regex checks only the captured text.
It cannot validate dotenv syntax. Use `require_match` to reject an empty
selection. See the [environment sample](../../examples/name-sets/README.md#compare-environment-keys).

Keep the usual source reader for recognized source paths. Require a
supported format for wildcards, headings, declarations and structured
selectors. Naming a sample grants no access to its siblings. Checking a discovered
TypeScript member can read the sample without adding it to discovery.

When neither side has a known format, a directory check can miss the
whole comparison. For example, `.nvmrc` can pin Node 24 while
`.tool-versions` pins Node 25. Start the comparison when the same directory
walk finds both exact text paths after ignores, exclusions and baseline
filters. Only a member where the comparison applies can start it.
If a shared path would also start another such pair outside the walk,
check the other member instead. Report a discovery error when neither
member can safely start the comparison.

If either side sets `require_match`, both files must exist in that walk.
Report each missing file with its comparison index and side and exit 2.
Apply ignore rules even to deleted paths. Skip this requirement when
either path lies outside the directory or the walk filters it out.
A separate override inventory never expands the check.

Like [GNU Make](https://www.gnu.org/software/make/manual/html_node/Error-Messages.html),
identify the missing prerequisite and its dependent. A skipped required
[GitHub check](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks)
can block a merge after path filtering. Keep that decision explicit for
staged checks with `--error-on unstarted-comparison`. The
[research on vacuous satisfaction](https://www.cs.toronto.edu/~chechik/pubs/acl11.pdf)
motivates checking for missing evidence but gives no rule for inferring
the scope of a directory walk.

Keep globs, staged lists and explicit format overrides outside this
exception. A format override could send a private file to other rules.

[ESLint](https://eslint.org/docs/latest/use/configure/configuration-files)
lets configuration select extensionless files by pattern. Follow its
explicit selection, but require exact names here because a pattern can
also match credentials. Like [IntelliJ IDEA inspection scopes](https://www.jetbrains.com/help/idea/configuring-scopes-and-file-colors.html),
respect the user's choice of files. Scanning the checkout for missing
members would turn a staged check into a project check. Neither guide
specifies when two files should trigger one comparison.

For an explicitly checked file, a named [CLI format](cli.md#unknown-extensions)
or a [custom format](#custom-formats) takes precedence over the fallback.
The pattern sees the original text. A format adapter can supply other
views for its own rules. Neither setting assigns a syntax to unknown
linked peers. When only the exact path supplies a reader, run only the
rules that declared that input. The same boundary applies to project
locks in a version pin group.

[Git attributes](https://git-scm.com/docs/gitattributes) assign properties
to matching paths. Keep that path scope, but decline wildcard text
inference because a broad match could read local secrets.
[IntelliJ IDEA](https://www.jetbrains.com/help/idea/creating-and-registering-file-types.html)
associates file name patterns with language services. Keep shared
associations in `formats`. A regex already specifies how to read one
inventory, so requiring another format declaration would duplicate that
choice. [Magika](https://research.google/pubs/magika-deep-learning-meets-content-type-detection/)
studies content classification from bytes. A prediction cannot establish
which files the author meant to compare. None of these sources evaluates
the risk of missing a key in a paired inventory or establishes how to
handle an unreadable peer. Withhold absence claims because that peer
could contain the missing key.

### Scope and evidence

Require at least one comparison. Each side names a path or [file group](#structured-names-and-route-inventories)
from the checkout root. Follow [ADR 0052](../decisions/0052-linked-source-stage.md)
for supported files, byte limits and suppressions. Checking any member
evaluates the configured relation in full. Unrelated files trigger no
comparison. A missing or unreadable peer makes the check incomplete.

Count each unrelated file as `empty` in [rule coverage](cli.md#rule-coverage-for-one-run)
and saved runs. A [clean policy case](#project-policy-tests) on that path
fails because it exercised no comparison. If the check also includes a
member, report its findings and count that file once as `completed` on
success. Two selectors that both return empty sets still establish equality.

For example, comparing environment keys with a TypeScript object leaves
a commented `tsconfig.json` and a YAML deployment file with `!Ref` tags
empty. Both `strict` and `configured` selection shall give the same result
with or without `--rule-coverage`. A selector that needs malformed records
shall still fail, as shall a schema check on either file.

We follow [Semgrep's rule-specific path filters](https://docs.semgrep.dev/writing-rules/rule-syntax#paths).
A [SonarQube Cloud project exclusion](https://docs.sonarsource.com/sonarqube-cloud/managing-your-projects/project-analysis/setting-analysis-scope/excluding-files-based-on-patterns)
would remove the file from other checks too. We keep it in coverage so
authors can see which paths exercised a comparison.
[Horwitz, Reps and Sagiv](https://research.cs.wisc.edu/wpis/papers/fse95a.pdf)
propagate demand from a dataflow query. We apply that idea to parsing
because validating every record can fail an unrelated comparison.
The paper studies dataflow, and neither product guide specifies how to
count malformed files outside a comparison.

Set `require_match: true` beside `file` on either side to require at least
one distinct name before applying `allow_extra`. For example, an empty
left side satisfies `subset` by default. Requiring the left side catches
a stale capture pattern even if the right side has many names. Count
repeated names once for membership and retain each occurrence for findings.
Identify each side by comparison ID when present and by index otherwise.
A focused case therefore keeps the same failure message after a reorder.
IDs distinguish declarations in coverage. Ignore them when deciding which
checked member reports an occurrence across equivalent overrides.
Keep evaluating the other comparisons and [report the counts](cli.md#what-a-selector-matched).

[pytest](https://docs.pytest.org/en/stable/reference/exit-codes.html)
distinguishes collecting no tests from passing them. Keep that distinction
in coverage. Failing an ordinary check on every unrelated file would
break checks of directories that contain other files.
[Azure Pipelines VSTest](https://learn.microsoft.com/en-us/azure/devops/pipelines/tasks/reference/vstest-v2)
can enforce a minimum number of tests across a task. Require a target for
each clean assertion because one case could otherwise hide another's gap.

[Beer et al.](https://research.ibm.com/publications/efficient-detection-of-vacuity-in-temporal-model-checking)
describe how an implication can hold when its premise never applies.
Here the path tells us directly whether a comparison applies. None of
these sources defines coverage for paired selectors. Requiring a captured
name by default would reject valid comparisons of empty sets.

For [full comparison coverage](cli.md#what-a-selector-matched), every
declared pair must run. Identical normalized comparisons at the same
index share evidence across overrides. Different selectors at that index
need separate evidence. Exclusions, ignore files, disabled or replaced
options and `--rule` can prevent execution but never remove a declaration.
One enabled member can still start the whole comparison. The gate does
not override discovery or enable rules.

Keep optional pairs in a separate configuration or run a focused check
without the gate. An optional empty list still requires a successful
extraction. A failed extraction leaves the count unknown. A required
selector returning zero has a known count and fails. Both exit 2. A
completed disagreement follows normal finding policy (exit 1 by default).
Exit 0 establishes coverage of the loaded declarations and no blocking
findings. It cannot detect a declaration removed from the configuration,
a missing former glob member when others remain, or a selector that still
captures some unintended names.

#### Audit configured paths

Run `omnicaliber check --error-on missing-comparison-file docs` to catch a
rename even when the registry lives outside `docs`. If `docs/names.md`
moves to `docs/renamed.md`, report the configured path, rule, comparison
index and side. Include the override index for replacement options.
Keep findings from selected files and exit 2. The same gate works on a
single file. Without the flag, keep the scope above.

Expand file groups and check every member if the rule is enabled with those options on any
member after overrides. For an unmatched group, test the configured pattern
as a path for applicability. Check overrides against all names before
reporting an oversized group. A failed listing leaves applicability
unknown and fails the audit. Resolve each path from the checkout root,
including ignored files. Require a regular file inside the checkout
and match each directory entry exactly. A case-only rename can leave the
old path readable while discovery passes a different spelling to the rule.
Report lookup and directory listing failures. The audit reads no file content. It adds
no inputs and cannot establish that selectors still work or that a file
at the old path still serves its original purpose.

Follow [TypeScript's explicit file list](https://www.typescriptlang.org/tsconfig/files.html)
by failing on missing entries. Make the audit optional because a focused
check can run in a partial checkout. [IntelliJ IDEA](https://www.jetbrains.com/help/idea/rename-refactorings.html)
can update references during a rename. A gate sees the result after the edit
and lacks that intent. Leave the choice of replacement to the author.

[Git](https://git-scm.com/docs/git-diff)
can infer a rename from similarity between deleted and added files.
[Steidl, Hummel and Juergens](https://teamscale.com/hubfs/Publications/2014-incremental-origin-analysis-of-source-code-files.pdf)
use shared code and similar names to reconstruct file history. Neither
approach establishes which document a comparison should use after a split.
The study concerns file history. We found no evidence that these tools
can recover the intended selector from a renamed document. Check the
declared paths without requiring history or guessing a replacement.

#### Report differences

Report each unmatched occurrence once at its original path and span.
Honor suppressions there. If only `specs/a.md` runs and `app.ts` declares
an undocumented `GET /b`, the primary fragment points to `/b` in `app.ts`.
Cite the opposite selector as related evidence and name the missing side
in the message. Project tests compare the [occurrence path and line](#when-the-finding-points-to-a-peer).

Keep the finding under the checked path for coverage and baseline matching.
Include the peer path and occurrence context in the baseline fingerprint.
Reading a dependency does not establish that its other checks ran. When
both paths run the comparison, each reports its own occurrences.

Follow [rustc's primary spans](https://rustc-dev-guide.rust-lang.org/diagnostics.html)
and put the occurrence first. [GitHub code scanning](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support)
uses the first SARIF location. A related location or a path in the message
alone would send reviewers to the start of a spec that lacks the route.
[Barik's eye-tracking study](https://static.barik.net/barik/thesis/barik-thesis.pdf#page=100)
examines how developers read compiler diagnostics in an editor. It does
not establish which side of a comparison they intend to edit. Keep both
locations so they can document the route or remove it.

Reject a comparison at configuration time if either path lacks a supported
source reader. JSON can appear on either side. For example, if `r.json`
contains `["alpha","beta"]` and `r.md` contains `alpha`, use `(alpha|beta)`
on both sides with `equal`. Both `omnicaliber check r.json` and
`omnicaliber check r.md r.json` report `beta` in `r.json` and exit 1.
A directive inside a JSON string has no effect.

- `pattern` uses one or more Rust regex capture groups. Scan non-overlapping matches
  in raw source, including comments and examples. An optional `section`
  selects the body of a unique top-level Markdown heading by decoded text
  with whitespace folded. Include subsections and stop before the next
  heading of equal or higher rank. A missing or ambiguous heading or a
  match with a missing or empty capture makes extraction incomplete.
- `keys` selects the direct static keys of one named object literal, such as
  a TypeScript registry or Python dictionary. Ignore nested keys and values.
  Missing or ambiguous declarations, nonliteral initializers, parse errors
  and unresolved keys such as spreads make extraction incomplete. Keep
  known occurrences. A resolved empty object or a selected body with no
  matches gives a complete empty set. The [limits on tracking writes](#collection-aliases)
  apply even when extraction succeeds.
- `subset` requires each left name on the right. `superset` requires each
  right name on the left. `equal` requires both. By default, compare decoded keys and
  captured text exactly. Neither mode trims or normalizes Unicode.
  Order and repetition don't affect membership. Report
  each unmatched occurrence at its key or capture when its file runs the
  comparison. Otherwise cite it from the missing side as described above.
  Identify the opposite file and selector. A side's `allow_extra` exempts
  matching names from reporting there. They still count as members. Accept a string, an array for a tuple or an object
  with `name` and a nonblank `reason`. Preserve each entry in order under its
  side in `rule explain omnicaliber/name-sets --for FILE`. Only the name
  affects membership.

[Snyk ignore](https://docs.snyk.io/developer-tools/snyk-cli/commands/ignore)
can record a reason and an expiry for an exception. Keep the reason with
each name because one comment above a list can leave some names unexplained.
Omit expiry because a comparison should give the same result tomorrow if
its inputs and policy stay the same.

### Letter case in name comparisons

Each comparison defaults to `"case_sensitive": true`. Set it to `false`
to compare A through Z as a through z in every component on both sides.
`GET` and `get` then count as one distinct name per side in coverage.
`PUT` remains distinct, as do `Ä` and `ä`. Use the same keys for
`allow_extra` so an exemption covers the same spellings as a match.
Keep each original occurrence and span for diagnostics. Otherwise a
reader searching for the reported spelling could miss the source.

Use the same option name as `omnicaliber/preferred-terms`. That rule
defaults to case-insensitive Unicode matching for prose.
[Checkstyle](https://checkstyle.org/checks/imports/importorder.html)
also uses a positive flag and defaults to exact case for import sorting.
[Elasticsearch](https://www.elastic.co/docs/reference/query-languages/query-dsl/query-dsl-term-query)
offers `case_insensitive: true` for term queries. That reads well as an
opt-in, but switching polarity between rules invites configuration errors.

Follow [Power Query's explicit comparer](https://learn.microsoft.com/en-us/powerquery-m/comparer-ordinalignorecase)
in letting authors choose equality locally. A policy can compare
framework methods loosely while checking option names exactly.
Leave file paths and selectors alone. A regex flag such as `(?i)`
changes which strings the pattern captures but preserves their spelling.

Use the ASCII range of [SQLite NOCASE](https://www.sqlite.org/datatype3.html#collation)
because it covers these method names without merging non-ASCII letters.
Compare the entire string even across embedded null characters where SQLite stops.
[Manning, Raghavan and Schütze](https://nlp.stanford.edu/IR-book/pdf/irbookprint.pdf#page=53)
describe how folding can erase meaningful distinctions in retrieval.
That's a reason to keep exact matching as the default. These sources
don't measure false matches in code and documentation.

For the mixed-case routes that Spec Studio checks,
use `"case_sensitive": [false, true]` with method first and path second.
Require one Boolean per component in capture order on both sides.
A structured name has one component. Reject any other length.
Apply each flag to that component in every key, including exceptions and
coverage counts. Keep the tuple intact. Swapping the methods on
`/Projects` and `/projects` preserves both columns but changes both routes.

Adapt [PostgreSQL expression indexes](https://www.postgresql.org/docs/current/indexes-expressional.html)
by folding only the selected fields. A complete vector makes a new
capture require an explicit decision. Arbitrary expressions would also
need a failure model and a way to preserve source spans.
[HTTP method tokens](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.1)
are case-sensitive on the wire. A general method rewrite would lose that
distinction.

### Structured names and route inventories

The [hook and route examples](../../examples/name-sets/README.md#compare-hooks-and-routes)
use the same relations as registries. A workflow with `title: beta` and
`hooks: [alpha]` lacks a required `beta` hook. Searching the raw file
loses that distinction.

Select one container with [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901)
in JSON or YAML. The empty pointer selects the root. Use `items_at` for
direct string elements and `keys_at` for direct object keys. Cite the
original scalar or key after comparing decoded text. An empty container
succeeds. Reject malformed pointers in configuration. A missing path,
wrong type, duplicate mapping key anywhere in the document or parse
failure makes the member incomplete. Retain valid strings beside a
non-string item. Treat repeated list items like other duplicate names.

[jq](https://jqlang.org/manual/) can extract keys and map or filter
values. The [structured input selectors](structured.md) use JSONPath
to visit several records. Here a wildcard across jobs could let the
wrong job supply a hook. One pointer gives a single container to check
and cite. Keep joins and predicates in code so authors can use their
language's parser and tests.

Use [Rust regex captures](https://docs.rs/regex/latest/regex/struct.Regex.html#method.captures_iter)
from one match in group order. Cite the span from the earliest capture
through the last. Both selectors must produce the same number of strings.
Write a tuple exception as an array of that width, for example
`"allow_extra": [["GET", "/health"]]`. Follow
[Codd's relational model](https://cs.uwaterloo.ca/~david/cs848s14/codd-relational.pdf)
by comparing entire tuples. Independent method and path sets would accept
a swap between `GET /projects` and `PUT /users`. Concatenation could
confuse component boundaries. Use a plugin for typed numeric fields or framework-specific route templates.
Publish a [semantic view](#semantic-views) when other checks reuse the parsing.
Prefer a built-in consumer when its contract fits, as with a
[glossary reference](#native-text-references). The name comparison has no
binding for operation facts. Use a file-set worker to compare those views.

[42Crunch](https://docs.42crunch.com/latest/content/concepts/api_firewall.htm)
checks undocumented methods against a contract.
[Datadog](https://docs.datadoghq.com/security/application_security/api_posture/api_inventory/)
also flags documented endpoints without observed traffic. Check both
directions against declarations here. A quiet endpoint can still exist.
These product descriptions and the relational model give no accuracy
estimate for source patterns. A line outside the regex contributes
nothing, even if a developer intended it to declare a route. Use the
[operation view](#compare-routes-and-structured-lists) to diagnose malformed
declarations or share parsing across checks. That requires a worker
runtime and an SDK version to maintain.

Use one star before a literal dot suffix in the last component, such as
`specs/*.md`. Allow zero or more literal `[0-9]` tokens immediately before
that star. Each consumes one ASCII digit. The star matches any remaining
stem, so `adr/[0-9]*.md` includes `2-plan.md` and excludes `index.md`.
Like [GitHub Actions filters](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#filter-pattern-cheat-sheet)
and override globs, a range consumes one character. Overrides start at
the configuration directory and accept other classes and recursive paths.
Keep checkout-relative groups to one literal directory so adding a
subtree cannot expand a read. Reject other classes and parent traversal.

Take the union of non-hidden direct matches, including
ignored files. Apply the [comparison file limits](#comparison-file-limits)
and require a match as in
[Bazel glob](https://bazel.build/reference/be/functions#glob) with
`allow_empty=False`. A new spec joins without another copy of the server
selector. Pairwise equality would require all routes in every spec.
Browser runs use loaded files and isolated cases use only fixture files.
Count distinct names across the union for `require_match`.

List members anew when checking any member. After deleting the last spec,
check the server or audit configured paths. A failed listing, unmatched
pattern or unreadable member leaves the side incomplete. Withhold only
claims of absence from that side. A known stale route in a good spec
still fails against a complete server. When several members run, the
first checked path in lexical order whose limit covers the groups and
distinct peers in the comparison cites occurrences outside the run.
Each checked member reports its own occurrences.

### Comparison file limits

Set `rules["omnicaliber/name-sets"].options.max_files` to an integer
from 1 through 64. Reject other values. The default is 32. In the
[48-workflow example](../../examples/name-sets/README.md#compare-a-registry-with-48-workflows),
set it to 64 beside `comparisons`. Apply the effective options for the
checked path after overrides.

- Count every distinct path in each group, including the checked file.
  The path audit checks this limit after resolving applicability. It
  lists names without opening peers, so it cannot certify the read budget.
- Count distinct peer paths across both sides of every comparison triggered
  by the checked file. Charge each path once, even on a failed read or
  when groups overlap. Use the checked text directly. Checking the registry
  needs 48 peers. Checking one workflow needs 47 others and the registry.
  Two disjoint groups of 40 need 79 peers and exceed the host ceiling.
- Start both counts afresh for each checked file. Other linked rules
  still share 32 peers under [ADR 0088](../decisions/0088-comparison-reads.md).
  Even a path in both budgets counts against each. At most 96 distinct
  peers can enter a mixed check. Keep checkout containment, the native
  4 MiB limit per disk peer and the browser's 256 KiB per loaded file.

On overflow, fail the check with the path or pattern and effective limit.
Explain how to raise `max_files` or narrow the comparison at the ceiling.
Never compare a truncated group as complete. Keep independent findings
and withhold absence claims from the incomplete side.

#### Why these limits

Follow [ESLint import/no-cycle](https://github.com/import-js/eslint-plugin-import/blob/main/docs/rules/no-cycle.md#maxdepth)
in putting the cost control on the rule. Depth would leave a single
wide directory unbounded. A separate allowance for every pair would
let a checkout multiply reads by repeating the same checked path with
different peers. Raising the shared limit would also let comments
request more files. The host enforces 64 even for untrusted project
configuration. A project can still request that maximum for every
checked file. Use process memory and time limits for untrusted runs.
Neither count bounds directory entries visited or total work across a run.

[GitLab CI/CD](https://docs.gitlab.com/ci/yaml/#rulesexists) assumes a
pattern matches after exhausting its check budget. That can schedule
extra work. [GitHub Enterprise Server path filters](https://docs.github.com/en/enterprise-server@3.19/actions/reference/workflows-and-actions/workflow-syntax#git-diff-comparisons)
can miss a change beyond the first 300 files in a diff. Reject both
fallbacks here. A guessed match or a skipped file could hide a stale job.

Follow the correctness test in
Build Systems à la Carte
by requiring enough dependencies to reproduce a complete result.
Keep per-file evaluation despite the extra work so that each checked
file retains its own suppressions. These sources establish no safe
group size for this workload.

On an arm64 Mac, an unoptimized CLI build produced these median wall
times in milliseconds. Each cell used five fresh processes after one
warmup, including startup. Each YAML file defined one unique job under
`jobs`. A TypeScript object listed all job keys. Run `omnicaliber check --no-env-file flows/00.yml` or select `flows` for the directory.

| Workflows | One workflow | Directory |
| --------: | -----------: | --------: |
|        32 |           47 |        61 |
|        48 |           55 |        84 |
|        64 |           60 |       171 |

A directory scan repeats selection for each workflow, so doubling the
group quadruples workflow selections. Keep 32 as the starting point to
limit that cost for accidental matches. Allow twice that many to fit
48 workflows with room for growth. This small sample measures neither
peak memory nor large inputs. It cannot identify an optimal cutoff.

### Why either file triggers the comparison

Like [Bazel's reverse dependency query](https://bazel.build/query/language#rdeps),
start with the selected input and find the checks that depend on it.
Stop at the configured pair. Following transitive dependencies would
check unrelated comparisons that happen to share a file.

[SonarQube Server pull request analysis](https://docs.sonarsource.com/sonarqube-server/discovering/code-analysis/pull-request-analysis)
limits reports to issues on new code. That filter would hide a deletion
when the surviving name sits on an unchanged line. Keep that line as
evidence even when the selected file has no names left.

Build Systems à la Carte
defines minimality in terms of executing a task at most once per build
and only when needed. Apply that principle to reporting each occurrence.
Keep per-file evaluation so each file can apply its own suppressions and
baseline. These sources don't measure the cost of extracting both sets
twice or compare diagnostic locations for deleted names.

### Why a separate rule

[Sync](#synced-values) starts from a comment attached to a declaration
or block. Adding a reverse check would require editing the README too.
Use independent selectors so either file can supply evidence without
annotations. For Agent Browser Shield, this replaces the membership check
between `RULE_DEFAULTS` keys and a skill's rule list. Patterns can also
compare lists of site rule types or DOM marker names. Checking which
rules default to off or whether each rule belongs to the right group
still needs values or grouping logic.

Like [ripgrep](https://github.com/BurntSushi/ripgrep), search text with a
regular expression regardless of comment syntax. Keep the file type check
for structural selectors, as in [IntelliJ IDEA structural search](https://www.jetbrains.com/help/idea/structural-search-and-replace-dialogs.html).
A heading needs a Markdown parser. A capture in JSON needs only the source
text. Follow [ESLint's JSON plugin](https://github.com/eslint/json) in
distinguishing JSON from JSON with comments so registry data can't disable
a check.

[Miller's Lightweight Structure in Text](https://www.cs.cmu.edu/~rcm/papers/thesis/)
uses text regions that patterns or parsers can identify. Use those regions
to locate each difference. Each match or key already identifies the
name, so selectors omit Miller's general algebra for combining regions.
These sources describe search and selection. They don't measure how often
a regex picks up unrelated names in a JSON registry.

Follow the [dbt relationships test](https://github.com/dbt-labs/dbt-adapters/blob/main/dbt-adapters/src/dbt/include/global_project/macros/generic_test_sql/relationships.sql)
in checking each occurrence against another column's membership. Use two
directions for equality. dbt filters null inputs. Skipping a failed capture
here could hide a broken selector, so report it as incomplete.

[Google Cloud SQL assertions](https://docs.cloud.google.com/knowledge-catalog/docs/auto-data-quality-overview)
let authors choose tables, project values and filter exceptions in SQL.
Any returned row fails the assertion. Keep the offending occurrence, but
limit exceptions to named extras so reviewers can read them without tracing
a query. This gives up conditional exceptions based on other fields.

Adapt the certain answers criterion in
[Fagin and colleagues, Data Exchange](https://www.cs.cornell.edu/~mshong/DDG_Fall05/DataExchange.pdf)
to [file-set completeness](#completeness). Report a difference only if
it holds for every completion of the unknown names. With
`{extra: true, ...more}`, a complete README can lack `extra`. A README
entry might occur in `more`, so withhold that reverse finding and report
the incomplete check. This preserves actionable differences even when the
full comparison can't pass.

## Synced values

`omnicaliber/sync` keeps a constant in agreement with a declaration in another
file, often in another language, and keeps blocks of lines changing together
with their counterparts
([ADR 0052](../decisions/0052-linked-source-stage.md),
[ADR 0053](../decisions/0053-co-change-against-a-merge-base.md)). It's opt-in and
offers no fixes. A comment directly above a declaration links it:

```rust
// server/src/limits.rs
// omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES
pub const MAX_UPLOAD_BYTES: u64 = 10_000_000;
```

A target is a path, optionally followed by `#name`. A path starting with `/`
resolves from the checkout root; any other path resolves from the commenting
file. Without `#name`, the target name is the declaration's own name. The name is
a declaration in the target file, read through the
[declaration facts](#declaration-facts). Configuration keys use their dotted key
path, such as `#upload.max_bytes`.

The directive is a comment line that starts with `omnicaliber-sync:` and names
one target. Ordinary prose such as "keep in sync with the README" never matches.
In YAML and TOML the directive is a `#` line above the key. JSON has no comments,
so a JSON key can be a target but can't carry a directive.

### Sequences and nested entries

`// omnicaliber-sync: settings.py#ADMIN_CHANNELS` above
`const ADMIN = ["a", "b"] as const` accepts the Python tuple `("a", "b")`
or list `["a", "b"]`. Compare flat sequences of scalar literals by position,
type and length. Empty sequences agree. A hole, spread, nested container
or unknown element makes the whole comparison `not-literal`.

For query parameters whose order can vary, write
`// omnicaliber-sync: unordered settings.py#PARAMS`. Both sides must
be sequences. Compare each typed value's count. Reordering passes, but
losing a repeated entry fails. This follows [DeepDiff's repetition reporting](https://zepworks.com/deepdiff/current/ignore_order.html).
Its default when ignoring order can hide a duplicate. Keeping this choice
on the link lets an ordered list in the same file keep its checks.

Lead a mismatch with the difference. Name both declarations as `path#name`,
starting from the same directive even when the check follows an incoming link.
Neither file determines which one to edit. Show both complete sequences in
source order after the summary.

- With `unordered`, compare `["utm_source", "gclid", "ref"]` in `params.ts`
  with `["ref", "utm_source"]` in `settings.py`. The message starts with
  `` "gclid" appears in `params.ts#PARAMS` and is missing from `settings.py#PARAMS` ``.
  For repeated values, give both counts, including zero. Show up to four
  differing values and say how many more the summary omits.
- With ordered lists, give the first differing zero-based index and the
  value on each side. For `["a", "b"]` and `["b", "a"]`, report index 0,
  `"a"` and `"b"`, and say the same values occur in a different order.
  For `["a"]` and `["a", null]`, say the first list ends at index 1 and the
  second has `null` there.

We follow [pytest's sequence comparison](https://github.com/pytest-dev/pytest/blob/8.4.2/src/_pytest/assertion/util.py#L350-L395)
because the first differing index tells the reader where to look. We mark
the end of a shorter list at that index so readers can distinguish it from
a literal `null`. For unordered lists we adapt
[unittest's assertCountEqual](https://github.com/python/cpython/blob/main/Lib/unittest/case.py#L1140-L1175).
Counts expose duplicate changes, and file names replace "first" and "second"
so the message stands alone. We reject
[pytest's set difference](https://github.com/pytest-dev/pytest/blob/8.4.2/src/_pytest/assertion/util.py#L440-L465)
for lists because it would hide a change from two copies to one.

[Beyond Compare's sorted text conversion](https://www.scootersoftware.com/kb/externalconversion)
opens the sorted copy in the comparison pane. Showing that order here
would make the message disagree with the source excerpt.

[Van Deursen, Klint and Tip](https://www.sciencedirect.com/science/article/pii/S0747717106800040)
trace rewritten terms back to the input for error reports. We keep that
connection by retaining the original sequences.
We found no user study comparing display orders for this diagnostic.

Use `#MOCK_CONTROL_ROOM.url` or `#REST_FRAMEWORK.DEFAULT_VERSION` to
select a static entry. To select a local entry too, write
`// omnicaliber-sync: .version -> settings.py#REST_FRAMEWORK.DEFAULT_VERSION`
above the object. Put `unordered` first when comparing two such sequences.
The default target name remains the local declaration name.
Separate keys with dots. As for configuration keys, write `\.` for a literal
dot and `\\` for a backslash. Other escapes are malformed. Paths cannot
contain whitespace. Array indexing and whole-object equality are unsupported.

Each selected key must occur exactly once at its level. Report
`ambiguous-name` for duplicates instead of choosing the last occurrence.
A missing key gives `missing-name` only in a known mapping. Computed keys,
spreads, methods and dictionary unpacking can obscure the selected value,
so they give `not-literal`. A known sibling's unknown value doesn't matter.
Both forward and incoming checks cite the selected expressions on drift.
An unsupported local selection skips the target read. Parse errors leave
the comparison incomplete.

#### Which references and sets can sync compare?

Given `const TOKEN = "invite"` earlier in the same TypeScript or TSX file,
sync can compare `[TOKEN]` with `["invite"]`. Follow one bare name to a
module `const` with a scalar literal, including in a selected property or
as the entire initializer. Keep the use site as evidence. Reject forward
references, chains, imports, mutable bindings and collection aliases.
A second binding or direct assignment anywhere in the syntax tree blocks
resolution, even if a nested scope could explain it. At 64 nested expressions, the binding scan defers deeper module
expressions until the stack unwinds and skips deeper function and class
expressions. It still reports module writes. Skip constant resolution and
constructor recognition throughout the file at this limit because skipped
expressions could hide a binding.
Python assignments
can change, so Python references remain unknown. A conditional write or
item update still cannot supply a value.

A TypeScript initializer `new Set([408, 425, 429])` requires one array
argument and no binding or direct assignment to `Set` in the file. A
Python set display such as `{429, 408, 425}` needs no constructor lookup.
When either side is a set, ignore order and count each distinct typed
literal once on the set side. Keep all array occurrences. Thus `[1, 1]`
differs from `new Set([1, 1])`. Keep the original order and duplicates
in diagnostics and label sets, as in `set [1, 1]`. Use the same exact decimal and type distinctions as
elsewhere, even for `True` and `1`. The check compares initializers.
It cannot infer later collection mutations or changes to globals via
aliases. A spread, `frozenset(...)`, or an imported status code gives
`not-literal`. Sync never executes project code.

[Semgrep Community Edition](https://docs.semgrep.dev/writing-rules/data-flow/constant-propagation)
tracks scalar constants within a file. We narrow that scope to one
step for the login parameter. We reject the commercial AppSec Platform's
cross-function and cross-file propagation because a directive already
names the two snapshots. Following imports would introduce untracked
dependencies. Semgrep documents an immutability assumption for calls.
We avoid it by refusing collection aliases.
[Wegman and Zadeck](https://research.ibm.com/publications/constant-propagation-with-conditional-branches)
require a constant to hold across all executions. We adopt their caution
about uncertainty but make a smaller claim about syntax. Neither source
validates cross-language duplicate semantics or measures how often the
scope restriction rejects a useful link. The [CLI cases](../../omnicaliber-cli/tests/sync.rs)
cover both files together and edits to the target alone.

#### What stays outside sync?

- Checked multiplication could cover `16 * 1024`. We leave arithmetic
  unknown until each operand and intermediate result has a precision
  bound. A safe integer subset could reject fractions, overflow and
  magnitudes above 2⁵³ − 1. Exact decimal arithmetic alone would mask
  TypeScript rounding.
- Compare decoded strings for pattern text. Regex literals and
  `re.compile(...)` remain unknown because delimiters, flags and shadowed
  constructors need separate handling. Matching text cannot establish
  equivalent behavior across engines.
- Keep `.DEFAULT_VERSION ->` above the dictionary. A directive inside
  the dictionary is unattached. Supporting one would require defining
  which entry owns a comment between keys and how duplicates affect it.
- Names extracted from a document section lack a declaration and a
  common rule for section boundaries or repeated headings. A file-set
  worker can define those choices and retain individual locations.

### Incoming value directives

For a CLI check of `b.json`, an unchanged `a.py` can carry
`# omnicaliber-sync: /b.json#B` above `A = 1`. Match the file before
looking up `B`, so removing the key still triggers the check. Resolve
one edge, as in a bounded [Bazel reverse query](https://bazel.build/query/language#rdeps).
Checking every link in the referrer would report unrelated failures.
Use its severity, suppressions, baseline identity and primary location.
Never fix a file selected only by this search. Selecting both files runs
the ordinary forward check once. Block checks stay directional.

Record discovery completeness separately from `value_checks` on the
referring artifact. Each entry gives the directive span, target, name,
outcome and snapshot when read. A nonliteral local value skips that read.
A successful `partial_values` evaluation cannot establish absence for other
directives. A missing input fails the run. Only a confirmed missing target
supports a missing-file finding. See [CLI discovery](cli.md#search-for-referring-files).

### Blocks and labels

Begin and end comments mark lines that must change together with a target file
or a labeled region. They cover cases with no single literal to compare:

```python
# server/events.py
# omnicaliber-sync-begin: /docs/events.md#event-list
EVENTS = ["created", "deleted", "archived"]
# omnicaliber-sync-end
```

```markdown
<!-- docs/events.md -->
<!-- omnicaliber-label: event-list -->

- `created`
- `deleted`
<!-- omnicaliber-label-end -->
```

The block is the lines strictly between its begin and end comments. A label
region is the lines strictly between `omnicaliber-label: name` and
`omnicaliber-label-end`. Without `#name`, a block's target is the whole file.
Blocks don't nest, and neither do labels. A block's `#name` names a label, never
a declaration.

The rule reads directives and labels in files with a first-party provider:
Rust, JavaScript, TypeScript, TSX, Python, JSON, YAML, TOML, Markdown, and MDX.
Markdown directives and labels are HTML comments, and Markdown has no
declarations, so it holds only blocks and labels. MDX directives and labels are
`{/* */}` comments, or JavaScript comments in an import or export block. Its
declarations are the constants that it exports. MDX can't start an export block
with a JavaScript comment, so a directive for the first export goes in a
`{/* */}` comment on the line above. Other files are outside the
rule's scope, and the report doesn't list the rule as selected for them. The
value check compares typed values, so `10_000_000`, `1e7`, and `10000000.0` are
equal, `'a'` equals `"a"`, and `1000` differs from `"1000"`.

### Outcomes

Each directive has one outcome:

| Outcome                                                                                                                                                         | Result                                                            |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| Both values are equal, or a block's target exists                                                                                                               | Pass                                                              |
| The values differ                                                                                                                                               | `value-mismatch` finding citing both values                       |
| A value directive isn't directly above a declaration                                                                                                            | `unattached` finding                                              |
| The directive is malformed, names no target, names several, or names a directory                                                                                | `malformed` finding                                               |
| A begin, end, label, or label-end comment has no partner                                                                                                        | `malformed` finding                                               |
| The path leaves the checkout                                                                                                                                    | `outside-root` finding                                            |
| The target file doesn't exist                                                                                                                                   | `missing-file` finding                                            |
| The complete target declares no such name, or has no such label                                                                                                 | `missing-name` finding                                            |
| The target declares the name, or labels the region, more than once                                                                                              | `ambiguous-name` finding                                          |
| Either selection contains unsupported syntax                                                                                                                    | `not-literal` finding, because the directive can never compare it |
| A block changed since the base while its target didn't                                                                                                          | `not-updated` finding                                             |
| Either file in a value comparison has parse errors                                                                                                              | Execution failure                                                 |
| The checked file, its target, or either one at the base is malformed MDX, or a file deleted since the base was malformed MDX and a block may have moved from it | Execution failure                                                 |
| No first-party provider reads the target's extension                                                                                                            | Execution failure naming the extension                            |
| A value directive's target is Markdown, which has no declarations                                                                                               | Execution failure naming the extension                            |
| The target can't be read as UTF-8, is larger than 4 MiB, or the file links more than 32 others                                                                  | Execution failure                                                 |
| The base can't be resolved, or a block can't be paired with the base                                                                                            | Execution failure: co-change incomplete                           |

Findings are errors by default. Each finding's primary span is the directive
comment, so an `omnicaliber-disable-next-line omnicaliber/sync` comment on the
line above suppresses one directive. Suppressions are read from the file's own
comments, in its own syntax. A value mismatch also cites the local value and the
target declaration, with the target's content digest. The report lists every
linked file that the rule read under the rule's inputs, with source `linked` and
its snapshot.

When the commenting declaration's own value isn't literal, the rule reports
`not-literal` and doesn't read the target. In Markdown and MDX,
`omnicaliber/unused-suppression`
[reports a stale directive](finding-management.md#directives-and-linked-source-rules)
that names this rule, except on a block, where a finding depends on the base. A finding's baseline identity includes the target's digest, and the linked files
are part of the artifact's inputs. Any edit to a target therefore un-accepts
baselined findings that cite it, and other rules in the checked file lose
exact-address baseline matching for that run. With a base, the base commit and
the base files read are inputs too, so a different base has the same effect.

A link is checked only from the file that holds the directive. Annotate both
sides to report a mismatch in both files. When one generator can own both files,
generating them is better than linking them.

### Co-change

With a base revision (`omnicaliber check --base <ref>`, see
[co-change base](cli.md#co-change-base)), the rule reports a block whose lines
changed since the base while its target region didn't. The host supplies each
file's contents at the base; the rule compares regions, never patch text.

- A block pairs with the block at the base that links the same resolved target,
  in source order. Respelling a directive's path, or editing only the directive
  lines, changes nothing between the begin and end lines, so it doesn't fire.
- A block or a label that didn't exist at the base is new, and a new pair
  doesn't fire. A block that now links a different target is new too.
- The checked file and its target are followed through renames that Git
  detects. A file that is new at the base while a file deleted since then held
  the same block, or the same label, is an ambiguous move: co-change is
  incomplete for that block.
- Blocks that link one target pair by content first, so an unchanged block
  stays unchanged when another block is added or removed beside it. The rest
  pair in source order. A block left over when every base block has paired is
  new. When the remaining counts still differ, those blocks can't be paired
  and co-change is incomplete for them.
- An ambiguous move stays incomplete until the base includes the move. Commit
  the rename with little editing so Git detects it, and compare against a base
  after that commit, or run without `--base` for that change.
- A directive is one comment. Region lines start on the line after the opening
  comment's first line, so a directive comment spanning several lines puts its
  remaining lines in the region.
- A deleted or renamed target that the directive still names is a
  `missing-file` finding on every run.
- Line endings are normalized before comparing; any other edit counts as a
  change.

Without a base, co-change doesn't run. The report records the deliberate
omission under the rule's inputs as `base` with
`{"co_change": "not-run", "reason": "no base revision"}`, so a local run stays
clean and is distinguishable from a completed check. Existence checks still
run. A base that can't be resolved records `"co_change": "incomplete"` and an
execution failure. A resolved base records `"co_change": "run"` with the commit,
and each base file read under `base:<path>` with its path at the base and its
snapshot. A file absent at the base is recorded as `base:<path>` with
`{"base": "absent"}`, and the files deleted since the base as `base:deleted`,
because both decide whether a block is new or may have moved.

### Model consistency

The opt-in rule `omnicaliber/sync-consistency` asks a decision model whether a
block and its target region agree, such as an enum and the documentation that
lists its values. It judges the current regions, so it needs no base revision.
It's a separate rule because rule metadata is static. A provider-backed option
on `omnicaliber/sync` would make the deterministic rule need a provider
everywhere, including the language server, which runs only deterministic rules.

- The rule finds targets as `omnicaliber/sync` does. A block whose target can't
  be found isn't judged, and the check is incomplete for it; the existence
  finding belongs to `omnicaliber/sync`.
- Each request sends the block's lines and the target region's lines, each at
  most 8 KiB, through the host decision service with the run budget and the
  decision cache. The cache key covers both regions, so editing text outside
  them reuses the judgment. A larger region leaves the check incomplete. The
  questions tell the model to treat region text as untrusted evidence.
- The model answers a violation question and a sufficiency question. With
  sufficiency of at least 0.90, a violation of at least 0.90 is an
  `inconsistent` finding that cites both regions, with the violation score as
  its confidence, and a violation of at most 0.10 passes. As with the
  `consistent-with-code` comment rule, a violation in between or sufficiency
  below 0.90 leaves the check incomplete for that block. The report marks it
  `inconclusive`, locates the block, and gives both scores.
- A model failure, a request the budget skips, a missing provider, or an
  unpaired or malformed block comment leaves the check incomplete.

[Labeled cases](../../examples/sync-consistency/README.md) calibrate the
thresholds. The browser playground runs the rule with the page's AI provider.

Evidence: [rule](../../rules-engineering/src/evaluation/sync_consistency.rs) and
[mock-server tests](../../omnicaliber-cli/tests/sync.rs).

### Stage

[`lint_file`](cli.md#format-views) runs the rule in a source stage before the file's
views and combines both results into one artifact report. The host reads targets only inside the
checkout, up to 32 distinct targets per checked file outside the
[comparison allowance](#comparison-file-limits), and reads them afresh
on each run. The [browser playground](bindings.md#browser-playground) runs the
same stage and resolves targets among its loaded files. Rules in the stage that
await a host service, such as the decision provider or
[issue lookups](todo-conditions.md#issue-rule), receive the run's services and
a cancellation. The CLI passes its run's cancellation, so a superseded watch
cycle stops pending lookups; the playground's `lintAsync` runs to completion
and relies on the service's request timeout. The language server runs only deterministic rules, so it never
selects them. The [TODO condition rules](todo-conditions.md) run in this stage
too.

Evidence: [rule](../../rules-engineering/src/evaluation/sync.rs),
[source stage](../../src/execution/linked_source.rs),
[target reader](../../src/execution/run/linked_files.rs),
[browser reader](../../bindings/browser/src/linked.rs),
[CLI tests](../../omnicaliber-cli/tests/sync.rs), and
[browser tests](../../bindings/browser/tests/sync.rs).

## Managed inventory inputs

A named `omnicaliber/relationships@1` input selects a JSON inventory through
`graph.scope` and `graph.kinds`. The host requires an exact scope match and
registered kinds. `relationship_declarations` authorizes producer namespaces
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
plain `.txt` sources. The configuration's `extractors` block configures the `docx-text`,
`pdf-text`, and `audio-transcript` derivations with the same entries `check`
uses ([extractor configuration](cli.md#extractor-configuration)). `pdf-text`
defaults to Poppler on `PATH`; `docx-text` (Xberg) and `audio-transcript` (the
transcription command contract) have no default. A bare command name is looked
up on `PATH`, and a path resolves against the configuration's directory. Each extractor's
`timeout_seconds` bounds its subprocess; the plugin's `timeout_seconds` bounds
workers, not extraction. A format whose text derivation has no
extractor fails preflight; a missing or failed executable fails the dependent
check. Rule `derivations` settings are rejected, because plugin rules read
mapped prose rather than routes.

Each input carries original and representation digests, extraction settings,
executable digest, provider identity, segments, coverage, and target outcomes.
The host checks that the executable did not change during extraction. Workers
may return an optional absolute representation `span` within a referenced segment.
Ranges cannot cross segment boundaries or split UTF-8 characters.
In Python, pass `prose_range=(start, end)` to `Invocation.finding` to narrow
the first mapped segment. Use Python character offsets within that segment
and exclude the end. The SDK converts them to absolute UTF-8 byte offsets.
An invalid range or a first fact of another kind fails evaluation. Result conversion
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

Each rule's [evaluation identity](finding-management.md#evaluation-identity)
covers only what that rule depends on. Ordinary checks and fix-mode checks use the
same identities, and unrelated rules or artifacts in a batch don't change them. An
implementation change detected during an artifact evaluation fails the rules that
depend on it and keeps the gate in error. Source snapshots and evidence positions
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

[Watch mode](cli.md#watch-mode) runs all selected work again when an observed file
changes. It observes declared sources, manifests, worker programs and scripts,
extractor programs, the files that built-in rules read through links and project
inputs, and the files that their symlinks resolve to. A change that
arrives while a cycle runs discards that cycle's report, even when its checks have
finished. Superseded work is cancelled and drained, including subprocess and
temporary-input cleanup, and Ctrl-C follows the same path.

The host can't track a trusted worker's indirect imports, network calls, clocks,
and other undeclared effects, so a session with worker rules also refreshes after
an idle interval. Reports mark external dependencies as untracked and verdict
reuse as disabled. Each report states its observed-input scope. Atomic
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

The opt-in native rule `omnicaliber/fact-check-with-approved-sources` shall check Markdown
and plain text files through the linked-source stage. The
[example policy](../../examples/approved-source/policy.json) names the
authoritative documents and their shared scope. Run it with
[`check` and a budget](cli.md#approved-source-document-verification).

- `scope` shall be nonblank. It applies to both the target and each reference.
- `references` shall name distinct checkout-relative paths. Outside a Git
  checkout the run directory serves as the root. Use slash separators.
  The final component may be `*.md`, `*.markdown` or `*.txt` to select
  non-hidden entries in one directory, in lexical order. Each pattern must
  match. Reject absolute paths, traversal, references outside the checkout,
  repeated files and aliases of the checked document. The linked-source
  limit of 32 distinct files applies across rules except for
  [name comparisons](#comparison-file-limits). The target may contain
  up to 256 KiB. Each disk reference may contain up to 4 MiB and the total
  reference text up to 8 MiB. A missing or unreadable reference shall fail
  the review before any model call for that target.
- `claim_contains` shall select sentences containing any listed string,
  ignoring case. An empty list selects all candidates. `max_claims` limits
  selection to the first matching sentences (1 to 128, default 16).
  Markdown directives for the rule shall apply before model selection and
  count toward suppression usage. A selection with no candidates shall fail
  unless directives suppressed all matching candidates.
- `salience_context` may describe the audience and project priorities.
  `salience_floor` shall accept values in `[0, 1]` and default to zero.
  Only candidates that meet the floor and pass suitability reach retrieval.
  Neither setting changes the scope of approved evidence.
- The rule shall use the [native review engine](decisions.md#approved-document-retrieval).
  A contradiction or a reference coherence warning shall produce a finding
  on the claim with related source ranges. Both default to error severity.
  The regular severity and baseline policies shall apply. Evaluation and
  localization failures shall remain errors alongside independent findings.
  Missing support, irrelevance and uncertain classifications shall produce
  no contradiction finding.
- The JSON artifact shall retain `document_reviews` with the corpus, claim
  spans, omissions, outcome scores and evidence selection trace. Evidence ranges
  describe what the judge read. They can include a whole document. The
  report can expose sensitive text even when the rule finds no problems.
  The next run shall capture the current files and directory membership.

The source repository's `document-review` recipe shall plan the native rule
without calling a provider. File overrides shall prioritize configuration and
rule selection in the README and failure handling and spending decisions in
the CLI reference. Each shall set a positive salience floor.
The live review instructions
shall require a separate `document-review-live` invocation with one shared budget.
The [native review contract](decisions.md#approved-document-retrieval) defines
claim selection, local retrieval, Jev judgments, coverage, and failure behavior.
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

`Host::browser_plan` and `plugin browser-plan` shall resolve a configuration for one
capture HTML path without executing plugin code or reading the page. The plan
shall identify selected browser modules, native analyses and resolved options,
and file-worker selections. The ordinary file runner shall reject live-page
requirements rather than run them against serialized HTML. Browser modules are
trusted local code loaded only when selected by the browser host.

A module shall export `createProvider({rules})`, receiving qualified selections
and their effective options. The instance may implement `prepare({page})` before
saved observations. It shall implement `analyze({page, renderedHtml, elements, save})` afterward and `finish({manifest})` after capture. `save` shall retain
namespaced artifacts with byte lengths and SHA-256 hashes. `finish` shall return
`{report, details}` with RunReport v4 and optional provider-specific provenance.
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
and the core rules `omnicaliber/suppression-reason` and
`omnicaliber/unused-suppression`. Package names, suite membership, categories,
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
object. For enabled rules, treat omitted `options` as `{}` and validate the
result. For disabled rules, validate options only when supplied.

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

A rules map shall add to the [default rules](#rule-selection-and-defaults).
Selection shall restrict the enabled rules and shall not enable others. Duplicate
selections shall run once. Duplicate registrations remain errors.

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

Worker rule entries shall use the same envelope and override semantics. Their
options remain governed by the [worker contract](#worker-rule-entries).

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

### Services that rules need

Driving issue: internal/705.

Each definition shall declare every host service its rule uses, as one set in its
metadata. A rule that needs no service declares an empty set. The set can depend
on the rule's effective options: `omnicaliber/fact-check` needs web search only
when its `verifier` is `parallel`.

| Service           | What it supplies                                                           |
| ----------------- | -------------------------------------------------------------------------- |
| `decision-model`  | Judgments from a model, which can cost money and need a credential         |
| `web-search`      | Answers that cite web sources, from the model's attached verifier          |
| `url-retrieval`   | HTTP requests for URLs that the checked file names                         |
| `issue-states`    | The states of GitHub issues and pull requests                              |
| `project-files`   | The project inventory that references resolve against                      |
| `document-review` | Budgeted evidence discovery and conflict localization for linked documents |

- A host shall state which services it offers and compare that set with the rule's.
  It shall not infer one need from another. A rule that needs any service shall
  have an asynchronous execution stage.
- A rule that needs `document-review` shall use the linked-source stage and declare `decision-model`.
- A rule that needs `web-search` shall also declare `decision-model`, because the
  verifier is attached to the model's client. Registration shall reject it
  otherwise.
- Core shall pass a rule only the services that it declared. A rule that uses
  another one finds it missing, even when the host offers it. A `fact-check` rule
  with the `jev` verifier therefore never sends claims to a web verifier that
  another rule in the run needs.
- When a host leaves out a rule because it lacks a service, the message shall name
  the service. [`--plan`](accounting.md#planning), the
  [language server](lsp.md#rules-that-need-a-service), and the browser's record
  checks do this. `--fix` passes leave the rules out without a message, because the
  check of the fixed text runs them.
- A worker rule's manifest declares services by versioned name.
  `omnicaliber/decisions@1` is `decision-model`. Any other name shall be rejected
  when the plugin loads.
- The generated rule catalogs, `describe`, and the MCP tools shall list each rule's
  services.

The set doesn't cover files that a [linked-source rule](#stage) reads, which come
with its input. Browser support is declared separately, because it also depends on
which analyses the browser can run.

These comparisons were checked against each tool's source on 2026-12-14:

| Tool                                                                                                                                                                           | We follow                                                                                                                                                                                                                     | We differ, and why                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/linter/config.go#L36)                                         | Each linter declares what it needs loaded as a set of flags. The runner [combines the sets](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/package.go#L259) and loads once. | Asking for type information also [marks the linter slow](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/linter/config.go#L76). We keep cost and need apart: a URL check is slow but costs no money.                                                                                                                              |
| [Ruff](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/registry.rs#L270)                                                | One declared value per rule decides which passes run, and the compiler requires every rule to have one.                                                                                                                       | Ruff lists every rule in one central match, with one source each. Our definitions [own their metadata](../decisions/0047-self-contained-rule-definitions.md), and a rule can need several services.                                                                                                                                                                                |
| [typescript-eslint](https://github.com/typescript-eslint/typescript-eslint/blob/d97e372439b0998590dbc06e499e5f44deeb3a04/packages/utils/src/eslint-utils/getParserServices.ts) | A rule that needs type information fails with a message that says what is missing.                                                                                                                                            | A rule states the need in `requiresTypeChecking` and again in the call that gets the services. A test [searches each rule's source text](https://github.com/typescript-eslint/typescript-eslint/blob/d97e372439b0998590dbc06e499e5f44deeb3a04/packages/eslint-plugin/tests/docs.test.mts#L604) to keep the two in step. We pass only declared services, so no such test is needed. |

Evidence: [service set](../../src/rule_services.rs),
[grants](../../src/execution.rs),
[isolation tests](../../src/execution/capability_tests.rs), and
[each rule's services](../../omnicaliber-cli/tests/applicability.rs).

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
- A test rule suite registers a distinct occurrence policy without core edits.
  Existing em-dash consumers retain agreement on their shared policy.
- One failing evaluator preserves sibling findings and its own independently
  produced findings, while leaving affected coverage incomplete. Partial analysis
  cannot justify an absence claim or an omnicaliber/unused-suppression judgment.
- Native, mixed-worker and SDK results identify first-party rules identically.
  No first-party constructor, config example, error, suppression or stored
  acceptance fixture depends on bare names or `builtin/` aliases.
