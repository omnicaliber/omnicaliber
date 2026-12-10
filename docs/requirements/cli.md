---
visibility: public
---

# Rust command-line interface

## Model suggestions

`suggest FILE... --generation-config FILE --budget FILE` shall expose the
[review-only suggestion contract](finding-management.md#cli-generation-and-comparison-with-other-tools).
Text shall be the default output, with `--output-format json` for structured
results. Model generation shall occur only through this explicit command.

## Baseline review

`baseline-diff OLD NEW --output-format text|json` shall expose the read-only
[stored baseline review contract](finding-management.md#reviewing-stored-baselines).
Text shall be the default. This subcommand shall compare named JSON files
independently of input discovery and lint configuration.

## Inputs and output

- The CLI shall accept one or more literal file paths, or `-` for stdin once.
  Repeated stdin inputs shall fail. Text formats shall preserve original line
  endings and reject invalid UTF-8. Image inputs shall accept binary bytes.
- Input detection and discovery shall use the shared core
  [format registry](../../src/formats.rs). Extension aliases shall be
  ASCII-case-insensitive, including `.jsonld` for JSON. Explicit `--format`
  shall override detection; unknown extensions on literal inputs shall retain
  the Markdown fallback. Recognition shall not grant capabilities that a runner
  or configured extractor cannot supply.
- `--` shall allow filenames beginning with a hyphen.
- Before checking, the CLI shall expand each input argument into concrete files,
  a discovery step kept separate from checking (the ripgrep lesson in
  [Comparison and rationale](#comparison-and-rationale); see the
  input-discovery survey). An
  argument naming an existing directory is walked as if it were `<dir>/**`; an
  argument containing a glob metacharacter (`*`, `?`, `[`, `{`) that does not
  itself name an existing file is a glob; any other argument is a literal path.
  An existing path wins over glob interpretation, so a file whose name contains a
  metacharacter stays reachable by naming it. `-` stays stdin and is never
  expanded.
  - **Glob syntax** shall be the same `globset` matcher as path-scoped
    [overrides](rules.md#path-scoped-overrides): literal `/` separators, `**`
    required for descendant matching, case-sensitive, with a leading `/`,
    backslashes, and `.`/`..` components rejected. Globs and directories resolve
    relative to the current directory.
  - **Discovery shall respect ignore files by default.** Walking shall honor
    `.gitignore`, `.ignore`, `.git/info/exclude`, global gitignore, and ignore
    files in parent directories, even outside a Git repository. `--no-ignore`
    shall disable all of these; it shall not change any other default.
  - Discovery shall skip hidden files and directories (a dotfile name, including
    `.git`) and shall not follow symbolic links, independently of `--no-ignore`.
    This reconciles with the reference-inventory walker, which also skips `.git`
    and refuses to follow symlinks; discovery skips what that walker rejects
    because selection is best-effort where inventory completeness is not.
  - Discovery shall keep only files whose extension the engine can lint
    (Markdown, JSON, JSONL, CSV, YAML, HTML, SVG, EML, PDF, DOCX, PNG, JPEG). An
    explicit `--format` shall disable this filter and apply that format to every
    discovered file.
  - **A literal path shall always be checked**, bypassing ignore-file and
    extension filtering, so naming a file explicitly overrides discovery, the
    same rule ripgrep and Ruff use for paths passed directly. Filtering applies
    only to files reached by directory or glob traversal.
  - A glob that matches no file, or a directory that contains no lintable file,
    shall fail, so an unmatched pattern is a usage error rather than a silent
    empty run.
- The CLI shall report files in argument order and skip repeated file keys.
  Each directory or glob expansion shall be ordered deterministically and
  deduplicated. An input read error shall still allow remaining files to be
  checked.
- `--config PATH` shall select an explicit JSON or JSON5 configuration. Files
  whose extension is `.json5` use JSON5; other names use strict JSON. Otherwise
  the CLI shall discover `omnicaliber.json` or `omnicaliber.json5` in the
  current directory. If both exist, it shall fail and require `--config`.
  If neither exists, it shall use the default rules. Invalid or unreadable
  configuration, including a missing explicit file, shall fail.
- Repeated `--rule ID` options and comma-separated IDs shall select rules as
  specified in [configuration](rules.md). `--list-rules` shall list the
  built-in IDs and exit successfully without requiring input files.
  `--explain <RULE>` shall print that rule's documentation (its identifier, the
  facts line of default severity, required analysis, and remote-model
  requirement, then the trigger, rationale, and fix from the
  [rule-documentation contract](rules.md#rule-documentation)) and exit
  successfully without requiring input files. An unknown rule ID shall fail with
  exit status 2. `--explain` and `--list-rules` conflict.
- Text-format diagnostics shall include path, resolved severity, rule ID,
  message, one-based line and byte column, and exact half-open source spans. A
  finding carrying a model confidence shall append a space and then
  `(confidence X.XX)`.
  Aggregate findings shall include every supporting source fragment. Image
  diagnostics shall use the pixel evidence described in
  [Raster images and OCR](images.md).
- Findings carry a severity resolved from configuration; see
  [Finding severity and confidence](rules.md#finding-severity-and-confidence).
  Only `error`-severity findings fail the run. Findings below their rule's
  confidence threshold shall be omitted unless `--show-low-confidence` is passed,
  and shall never affect the exit code.
- Document, OCR, whole-image, and embedded-image reporting shall consume the
  [shared finding finalization](finding-management.md#finding-finalization).
  Renderers shall consume resolved decisions without computing policy gates.
  Output conversion failures shall exit 2 and retain valid sibling findings.
- `--min-severity <info|warning|error>` shall hide any finding whose resolved
  severity is below the given level, defaulting to `info` so every reportable
  finding is shown. `--quiet` shall be sugar for `--min-severity error`; the two
  options conflict. Both are a view over the already-reported findings, like
  `--show-low-confidence`: they shall change neither which rules run nor the exit
  code. A gating finding is always `error` severity and so is never hidden, so no
  display filter can change the gate. The view filter and the confidence filter
  compose; a finding is shown only when it clears both. These options follow the
  output verbosity survey:
  a single min-severity threshold is the one view filter, kept off the exit code,
  and numeric `-v`/`-vv` verbosity is out of scope.

| Outcome                                        | Exit code |
| ---------------------------------------------- | --------- |
| No findings, or only warning/info findings     | 0         |
| At least one reported `error`-severity finding | 1         |
| Input, configuration, or rule/provider failure | 2         |

Errors shall take precedence over findings. Completed findings shall remain
reportable when another check fails. A display filter (`--min-severity`,
`--quiet`, or `--show-low-confidence`) shall change only standard-output
diagnostics, never the exit code or baseline contents. Baseline generation has
the success semantics in [finding management](finding-management.md).

## Machine-readable output

Every JSON finding shall include a `producer` object with a `runner` field:
`builtin`, `native`, `worker`, `sdk`, or `browser`. Mixed runs shall attribute
individual findings because one artifact can contain results from several
runners. Worker producers shall also include `name` and `version` from the
validated manifest selected by the host. Attribution describes the check
execution path; an extractor that supplies input is not the finding's producer.

SARIF shall retain compiled-in rules in `run.tool.driver.rules`. Worker rules
shall appear in `run.tool.extensions`, grouped by worker name and version.
Each worker result shall reference its extension and rule through
`result.rule.toolComponent` and `result.rule.index`; it shall omit the
driver-relative `ruleIndex`. Every result shall carry `properties.runner`.
Producer metadata shall not change rule IDs, baseline matching, finding order,
or fingerprints. Worker versions describe the implementation used for the run.

Text output shall remain unchanged by default. `--verbose` shall show producer
attribution for visible findings, including worker names and versions in mixed
runs. Quiet and severity filters shall also apply to these annotations.

Evidence: [producer types](../../src/execution/run_results.rs),
[JSON and SARIF reporters](../../omnicaliber-cli/src/output_format.rs), and
[mixed-run capture tests](../../tests/unified_runs.rs).

`--output-format <text|json|sarif>` shall select how findings are serialized to
standard output, defaulting to `text`. It is a view, like the display filters: it
shall change neither which rules run, the baseline, nor the exit status, so the
exit-code table above holds under every format. (It is distinct from `--format`,
which selects the *input* format.) The rationale and comparables are in the
machine-readable output survey
and [ADR 0032](../decisions/0032-machine-readable-output.md).

- `text` streams the human diagnostic layout per file, as described above.
- `json` and `sarif` are one document for the whole run: the CLI shall buffer
  reports and emit a single document after every file is checked. A clean run
  shall retain its artifact records with empty finding arrays. Per-file `error` diagnostics
  continue to go to standard error.
- `json` shall emit the shared version-2 `RunReport`: top-level `version`,
  `artifacts`, `completion`, `gate`, and `planned` fields, with optional adapter
  details. Each artifact shall retain its path, selected and completed checks,
  snapshot, findings, and failures. Findings shall retain their qualified rule
  IDs, severity, confidence, acceptance state, producer, and evidence fragments.
  Display filters shall project findings without changing completion or gate.
  The former flat version-1 native finding document is replaced by this shared
  contract; no alternate serializer shall remain.
- `sarif` shall emit a SARIF 2.1.0 log with one run. Severity shall map to
  `result.level` (`error`/`warning`/`note`); a reported finding shall be
  `kind: "fail"`. Rules shall be deduplicated into `tool.driver.rules[]` and
  referenced by `ruleIndex` through the same formatter for native and plugin runs.
  Built-in descriptors shall include `shortDescription.text` from the catalog
  trigger and `help.text` containing the trigger, rationale, and remedy used by
  `--explain`. Shared runs shall resolve only the `omnicaliber/` owner against the
  catalog; custom and unknown rule IDs shall retain an ID-only descriptor.
  Accepted findings shall not contribute shared-run descriptors.
  `helpUri` shall link only to a published rule-specific documentation page,
  using that page's canonical URL. No such pages are published yet, so reporters
  shall omit `helpUri`; they shall not synthesize URLs from rule IDs.
  A finding's `artifactLocation.uri` shall mirror the
  input path argument, so callers shall pass repo-relative paths for GitHub
  code-scanning upload. A source finding's `region` shall carry exact byte offsets
  and the one-based `startLine`; it shall omit the column, because a finding's
  column is a UTF-8 byte column while SARIF columns are character-based. The
  baseline fingerprint shall be carried in `partialFingerprints` so GitHub alert
  tracking matches baseline matching. A model confidence shall populate
  `result.rank` (0–100) and a `properties.confidence` bag. Findings shall appear
  in a deterministic order: artifact path, then source offset, rule, check ID,
  and message. Baseline and SARIF fingerprints shall use the same captured
  evidence digest.
- `json` and `sarif` shall be rejected with exit code 2 in watch mode, which
  streams per-cycle text.

## GitHub publishing adapter

[`github/action.yml`](../../github/action.yml) shall accept a built-in SARIF
report and its original lint exit code (0, 1, or 2). It shall publish through
reviewdog v0.21.3, defaulting to `github-pr-review` with the `added` diff filter.
The `github-annotations` option shall emit runner annotations directly, without
a diff filter, publishing executable, or API token. Command properties and
messages shall escape runner delimiters; info severity shall map to `notice`.
The adapter shall leave the input report unchanged and URI-escape its literal
repository-relative paths before passing them to reviewdog. Unsupported
paths, malformed documents, missing reports, and publishing failures shall fail
with status 2. A valid empty report shall not attempt publishing. In PR review
mode, filenames containing percent signs, commas, or line breaks shall use
native annotations without diff filtering; the summary shall count this routing.
This prevents reviewdog's permission-error fallback from misplacing annotations.

The adapter shall write every finding to `GITHUB_STEP_SUMMARY` when available,
including findings outside the diff and findings without a line. Summaries shall
be bounded below GitHub's size limit, with an explicit omitted-finding count
when the report is too large. The input report shall retain all findings.
The summary shall name the original lint status and explain the PR comment
filter. A failed lint run
shall be described as incomplete even if its report contains no findings.
It shall publish completed findings before returning the original lint status.
Reviewdog's own finding-based exit policy shall be disabled so filtering cannot
turn a lint failure into success. The calling workflow owns analysis, checkout
selection, and artifact retention; see [usage](../../github/README.md).

Implementation: [`github/report.py`](../../github/report.py). Acceptance tests:
[`test_github_adapter.py`](../../python/tests/test_github_adapter.py).
The comparison survey records the choice
to reuse SARIF and reviewdog's GitHub client.

## Describe the effective ruleset

`omnicaliber describe [FILE...]` shall report the effective ruleset for the
given files or globs: for each resolved path, the rules that would run against
it with configuration resolved to effective values. It shall resolve through the
same path the built-in runner uses (`select` for the rules and the severity and
confidence policy for enforcement), reading no artifacts, requesting no
credentials, calling no model, and spending no budget
([ADR 0024](../decisions/0024-describe-effective-ruleset.md)). This surface is
for agents: reading it before writing content keeps agent guidance from drifting
from what is enforced.

- With no path it shall report the repository default set (base rules, no path
  overrides). Given paths shall be expanded like check inputs (directories and
  globs traversed with ignore handling, literal paths passed through), so a
  literal path that does not yet exist shall still be described, serving the
  read-the-rules-before-writing case. Because it inspects paths rather than
  content, `-` (stdin) shall be rejected with exit status 2. `--rule ID` shall
  restrict the reported rules; `--no-ignore` shall apply to discovery as it does
  for a check.
- Each rule entry shall report the effective severity after overrides, a
  `blocks` flag (true exactly when that severity is `error`), the required
  analysis, whether the rule needs a remote model, any effective confidence
  threshold (including a rule's declared default), the resolved parameters a rule
  carries (frequency maximum, HTML character limit, JSON Schema, glossary and its
  threshold), and the rule's trigger, rationale, and fix from the
  [rule-documentation contract](rules.md#rule-documentation).
- `--output-format <json|text|markdown>` shall select the serialization,
  defaulting to `json`. `json` shall emit a document carrying a top-level integer
  `version` (currently `1`) and a `files` array; the `version` is a public
  contract bumped by any breaking field change. `text` shall emit a
  human-readable listing grouped by path. `markdown` shall emit a fragment
  suitable to paste into an agent-guidance file.
- An unknown or disabled `--rule` selection shall fail with exit status 2, as it
  does for a check.

## Structured data validation

The CLI shall detect `.csv`, `.json`, `.jsonl`, `.ndjson`, `.yaml`, and `.yml`
extensions without regard to case. `--format csv`, `--format json`, `--format jsonl`, and
`--format yaml` shall override detection, including for stdin. Structured inputs
accept schema and selected-field prose rules as defined by
[structured records](structured.md). Incompatible rules and reference checks
shall fail with exit code 2. Malformed inputs shall also exit with code 2.
Violations shall produce source-located findings and exit with code 1.
Prose rules require explicit field selectors for structured inputs.

## Front-matter validation

Selecting `omnicaliber/front-matter-schema` in an input's effective configuration enables
YAML front-matter parsing for that input.
Metadata is excluded from the Markdown body and other prose rules in that run.
Malformed metadata is an input error with exit code 2; other files still run.
Schema violations are findings with exit code 1. Without this selected rule,
parsing retains the existing plain CommonMark behavior.

## Reference checks

`--references FILE.json` shall add the [reference checks](references.md) using
explicit local project roots. Its inventory traversal is separate from the
literal file arguments that select documents to lint.

## Credentials

Only a rule selected for at least one input after path overrides shall trigger
credential loading. An unmatched override enabling `omnicaliber/unslop-jev` shall not load
credentials.
The CLI shall read `OPENROUTER_API_KEY` from the process environment before the
dotenv values, including when the shell value is empty.

The default dotenv file shall be `.env` in the current directory. An absent
default file is allowed. `--env-file PATH` shall replace that path;
`--no-env-file` shall disable dotenv loading. These options conflict.
An explicit missing file or malformed dotenv syntax shall fail when credentials
are loaded. Loading shall not change the process environment or search parent
or home directories.

## Repository self-check

`scripts/lint-self.sh` shall invoke the Rust CLI from the repository root with
`omnicaliber.json` and `lint-baseline.json`. It shall select tracked and
untracked project inputs, respecting Git ignores for untracked files and
skipping deleted files. Filenames containing spaces shall remain single
arguments. Its input inventory shall include:

- Markdown, excluding `vendor/`, `examples/`, `tests/`, `python/tests/`, and
  `javascript/tests/`.
- `schemas/**/*.json`, selecting titles and descriptions for prose checks.
- `.github/workflows/*.yml`, `.github/workflows/*.yaml`, and
  `.pre-commit-config.yaml`, selecting names for prose checks.
- `examples/ubiquitous-language-cases.jsonl`, selecting each record's `text`.

The repository configuration shall enable local `omnicaliber/no-em-dash` checks on those
fields. The JSONL dataset shall also require unique nonempty string `name` IDs
and schema validation of nonempty `name`/`text` strings and a boolean `violation`,
with no extra properties. Intentional terminology violations shall not trigger
semantic checks. Structured demonstration fixtures with intentional violations
shall remain excluded.

The prose URL check shall omit this repository and its GitHub Pages URLs.
Repository links require private access. The Pages workflow checks the deployed
playground and documentation after publishing. Local browser tests check the
configured base paths before deployment. Prose checks cannot establish that
a pending deployment is available.

The default invocation shall check against the baseline; `--write-baseline`
shall regenerate it with the same file selection. Other arguments and an empty
file selection shall fail. The check shall run on pre-push and in the applicable
CI gate for every pull request and push to `main`, without model calls or API keys.
Documentation-only PRs use the documentation job; other changes use the Rust job.

## Evidence

[CLI implementation](../../omnicaliber-cli/src/main.rs) and [CLI tests](../../omnicaliber-cli/tests/cli.rs).
Python and JavaScript have separate [binding interfaces](bindings.md).

## Rust composition and reporting

`execution::lint_document` shall compose the configured prose rules with an
optional `ReferenceCheck` using a caller-supplied resolver and occurrences from
the same document snapshot. Findings shall survive reference failures and remain
in the single canonical finding order every entry point shares: source offset,
then rule ID, then detector and message as deterministic tie-breaks so findings
that share an offset stay stable under the concurrent runner. Each entry point
shall use the shared ordering in execution before rendering captured diagnostics.

`reporting::write_diagnostic` shall render captured diagnostics to a
caller-supplied writer using captured source evidence. Invalid evidence spans
and writer failures shall return errors. Reporting shall not select rules,
filter findings, or decide the quality gate. The CLI shall surface output errors
with exit status 2.

[Extension contract tests](../../tests/extensions.rs) cover custom resolver
composition, compatibility imports, source evidence, and writer failures.

## Configuration-surface discipline

The configuration surface shall keep one obvious control per concern. Rule
selection, finding suppression, and baseline handling are distinct concerns, and
each shall have a single mechanism rather than several overlapping flags or keys. A
new flag or configuration key that overlaps an existing control has to clear a bar:
it must do something the existing control cannot, and the two must declare their
relationship with `conflicts_with` or `requires` so no run is ambiguous about which
applies. Sugar for an existing control, such as `--quiet` for `--min-severity error`, shall be defined in terms of that control and conflict with it so the two
cannot diverge.

What to avoid: splitting one concern across several capability-named flags that a
later version is forced to consolidate (Checkov folded `--no-guide`,
`--skip-suppressions`, and `--skip-policy-download` into a single `--skip-download`);
adding an option because one user asked, with no bar for the next request (the
accretion Prettier resists by default); and a surface so entangled that no single
control can be removed without a breaking change (pre-flat-config ESLint, which its
maintainers found hard to unwind). When another tool or an existing mechanism is the
obvious owner of a concern, prefer ceding it to adding a second overlapping control.
The CLI already follows this: `--min-severity` is the one display filter with
`--quiet` as enforced sugar, and flag relationships are declared in the parser.

The configuration-surface discipline survey
records the comparisons behind this principle and a review checklist to apply when a
new control is proposed.

## Configuration precedents

JSON5 supplies a defined grammar for comments and trailing commas. The CLI uses
`json5` for that format and `serde_json` for strict JSON; it does not strip
comments or implement either grammar itself. JSONC also supports comments, but
trailing-comma handling varies by implementation. Explicit `.json5` selection
keeps the format identifiable to editors and preserves strict `.json` behavior.
[JSON5 specification](https://spec.json5.org/),
[VS Code JSONC documentation](https://code.visualstudio.com/docs/languages/json#_json-with-comments).

Pattern overrides affect configuration only. Literal input arguments retain the
existing input-discovery contract. Rule selection for every input happens before
reading documents or initializing the provider; a selection error fails the run
before findings are emitted. See the [rule contract](rules.md#path-scoped-overrides)
for resolution and source comparisons.

## Input formats

Files ending in `.html` or `.htm`, case-insensitively, shall select the HTML
adapter. Other paths and stdin shall retain Markdown behavior. `--format html`
or `--format markdown` shall override detection for all supplied inputs,
including stdin. One invocation may mix Markdown and HTML files.

Per-file rule overrides shall resolve before capability checks. Selecting a
rule unsupported by HTML, or combining HTML with reference checks, shall fail
with exit code 2 before provider credential loading or input checking. Selecting
only supported rules with `--rule` shall allow a shared configuration to be used.
HTML source and mapping errors shall not prevent checking remaining files.

Supported HTML rules and extraction behavior are specified in [HTML snapshots](html.md).
Reporting, baseline generation, and baseline matching shall use original HTML
source evidence with the existing exit-code and atomic-write semantics.

## SVG inputs

`.svg` detection and `--format svg` shall use the [SVG adapter](svg.md).
Selected model rules shall load credentials only when their configured provider
requires them. Local System One shall require no credentials; image decisions
shall fail with an unsupported-input error.
SVG text, markup, and visual findings shall use the existing diagnostic and
baseline formats; unsupported format/rule combinations shall fail explicitly.

## Website capture inputs

`--format website` shall load captured image-occurrence JSON and verify its
neighboring manifest and PNG artifacts without fetching URLs. `omnicaliber/image-alt-jev`
shall use ordinary rule configuration, `--rule`, discovery, model settings,
accounting, and native text/JSON/SARIF reporting. `--explain` and `describe` shall
expose its requirements. Captured website input supplies the image-alt analysis;
standalone HTML and raster inputs do not. Missing pixels and inconclusive model
judgments shall remain errors beside valid findings. Baselines and fixes are
unsupported for this adapter. See the [website contract](websites.md#semantic-image-alt-correspondence).

## Raster image inputs

PNG and JPEG input detection, local OCR, supported prose rules, and pixel
diagnostics follow [Raster images and OCR](images.md). Use `--format image` for
binary stdin and `--ocr-language` to select the OCR language.
`--ocr-command EXECUTABLE` shall replace Tesseract with an external JSON adapter
as specified in the image contract.

## File concurrency

`--jobs N` shall bound file workers, accepting integers from 1 through 256.
The default shall use available CPU parallelism capped at eight workers and at
the number of distinct input keys. `--jobs 1` shall process files serially.
Each worker shall read, extract, parse, and check one complete input. Blocking
file reads, OCR subprocesses, and local checks shall run outside the async
runtime thread that drives network requests.

Rule selection and capability validation shall finish before file work starts.
Workers shall share the provider client, its request limit, and its cooldown.
Increasing file concurrency shall not multiply the provider request limit.
Completed output shall retain argument order, including errors. At most `N`
files shall be active or waiting to report. A slow earlier file may delay
scheduling later inputs to keep this bound.
A fatal output error shall exit with status 2 without waiting for other file
workers blocked on stdin or external OCR.

Baseline filtering and generation shall preserve serial results. Failed files
shall not prevent remaining checks, and a failed run shall not replace a
baseline. Worker concurrency shall not change literal path selection, stdin
handling, or reference inventory semantics. Source snapshots and parsed trees
shall be released after each worker formats its diagnostics. Buffered diagnostic
bytes and baseline entries can still grow with the number of findings.

The concurrency review records comparisons,
content-splitting boundaries, and filesystem tradeoffs.

### Comparison and rationale

These comparisons were reviewed on 2026-12-01. The linked sources describe
other tools; the requirements above define this CLI's behavior.

| Comparable implementation                                                                                  | Where we match                                                                                                                                                                                             | Where we differ and why                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ---------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint multithread linting](https://eslint.org/blog/2025/08/multithread-linting/)                         | Complete files are worker jobs, with an explicit concurrency setting capped by file count.                                                                                                                 | ESLint defaults to concurrency off; its automatic mode uses half the available CPUs for sufficiently large projects. We enable file workers by default, capped at eight CPUs and the input count, and provide `--jobs 1`. Eight is an initial resource limit, not a measured optimum.                                                                                                                                                                                                 |
| [Ruff check implementation](https://github.com/astral-sh/ruff/blob/main/crates/ruff/src/commands/check.rs) | Resolve inputs and configuration before parallel file checks; combine diagnostics deterministically.                                                                                                       | Ruff uses Rayon and sorts combined diagnostics. We use Tokio blocking workers and preserve argument order with bounded buffering. A slow early file can delay later scheduling, which bounds the backlog of completed results. Ruff also persists caches; we cache remote decisions but not complete CLI file results.                                                                                                                                                                |
| [ripgrep traversal and filtering](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md)              | Keep file selection separate from checking; recurse directories, respect `.gitignore`/`.ignore` by default, skip hidden paths, and do not follow symlinks. Discovery runs on ripgrep's own `ignore` crate. | ripgrep applies this filtering only to recursive traversal and searches a path named explicitly even if ignored; we take the same rule, so a literal input is always checked and only directory/glob discovery is filtered. We additionally keep only lintable extensions, and an unmatched glob is an error. Reference inventories still walk declared roots and reject symlinks outright; discovery skips them, since selection is best-effort where inventory completeness is not. |
| [Ruff `force-exclude`](https://docs.astral.sh/ruff/settings/#force-exclude)                                | Explicitly passed paths are analyzed even when an exclude rule would drop them.                                                                                                                            | Ruff defaults to analyzing paths passed directly and added `force-exclude` so pre-commit (which passes explicit paths) can re-apply excludes. We make the same explicit-path rule the default and have no ignore-file concept for literal inputs, so no `force-exclude` toggle is needed yet; if a pre-commit integration later needs it, that is a follow-up.                                                                                                                        |

Our additional remote workload requires a separate provider request limit.
File-worker count controls local work and OCR processes; the shared provider
semaphore controls requests across all files. The rule-level splitting contract
is in [content splitting and parallel files](rules.md#content-splitting-and-parallel-files).

## Cost accounting

Optional assumptions, no-network planning, shared admission budgets, and usage
reports follow the [accounting contract](accounting.md).

## Caching options

Remote execution shall enable the [decision cache](decisions.md#persistent-decision-cache)
by default. `--cache-dir DIR` shall select its directory, defaulting to
`.omnicaliber-cache` relative to the working directory. `--cache-ttl-seconds`
shall default to 1,209,600 and accept integers from one through 31,536,000.
`--cache-namespace` shall default to `default`; a changed value shall force misses.
`--no-cache` shall bypass cache initialization, reads, writes, and coalescing.

Subcommands accept the shared cache and dotenv flags after the command name.
The [MCP server](mcp.md#transport-and-invocation) resolves their relative paths
against its workspace root. The [language server](lsp.md#invocation) accepts
these flags but performs only local checks, without credentials or persistent
caching.

URL reachability uses the same directory and SQLite database, with a separate
`url_fetches_v1` table. The CLI owns one retrieval service per invocation and
shares it across files and watch generations; client-construction failures
exit with code 2. `--no-cache` also bypasses URL caching. URL observations
use the [rule's TTL](url-reachability.md#retrieval-cache); the CLI TTL and namespace
options above apply only to model decisions.

Local-only runs and `--plan` shall not open or create a decision cache. Remote
runs shall still require credentials even when every decision is cached.
Explicit cache options shall not cause local rules to require a provider.
A blank namespace shall fail when opening a cache. Invalid TTL arguments shall
fail argument parsing. Users may select a new namespace after a model update,
or bypass caching for independent repeated evaluations.

## Watch mode

`--watch` shall re-run the per-file pipeline whenever a watched input changes and
keep running until interrupted with Ctrl-C, exiting with status 0. Each cycle
shall re-read, re-parse, and re-check the current files, so a cycle's findings
equal a fresh one-shot run of those files. Findings shall be rebuilt against the
current snapshot every cycle, even when a reused judgment comes from the cache.
Cycle findings shall print to standard output and a one-line status to standard
error; input and configuration failures shall be reported without ending the
session so a mistake corrected on disk recovers on the next cycle.

Watch is only a trigger and saves no remote cost by itself. The saving comes from
holding the [decision cache](decisions.md#persistent-decision-cache) warm
in-process across cycles: an edit that leaves a sentence's submitted text
unchanged reuses its judgment with no remote call. The persisted-cache TTL,
namespace, and model-alias rules still hold, and a provider failure remains an
error rather than a cached clean result. A superseding change or Ctrl-C shall
cancel the in-flight cycle through a per-cycle cancellation signal threaded into
both the extraction and decision paths, following the
[cancellation contract](../decisions/0011-resident-core-cancellation.md). Each
cycle's checks shall run off the watcher's thread so the watcher observes the
supersession mid-extraction rather than after it.

Cancellable work shall abort: a subprocess-backed extraction (Tesseract or an
`--ocr-command`) shall be killed rather than run to its deadline, so no paid
extraction is billed for a superseded cycle, and an in-flight remote decision
request shall be abandoned rather than paying for an answer against stale input.
Extraction with no cancellation point, in-process PDF parsing, shall run to
completion, but its result shall be discarded with the superseded cycle; from
the session's view the cycle was cancelled. Any charge already incurred shall be
retained for budgeting, not erased. Ctrl-C during a subprocess-backed extraction
shall end the session promptly rather than waiting out `--ocr-timeout-seconds`;
in-process PDF parsing has no cancellation point and is drained first.

`--watch-debounce-ms` shall coalesce a burst of filesystem events, defaulting to
250 and accepting integers from 0 through 60,000. `--watch-poll` shall poll for
changes instead of using native events, for filesystems without reliable native
events such as Docker bind mounts and network drives. Both options require
`--watch`.

The watcher shall observe exactly the named input paths plus the active
configuration file, through their containing directories and without recursing
into parent trees, so it neither misses an editor's write-temp-then-rename save
nor exhausts the operating system's file-watch handles on a large tree. The
configuration is re-read every cycle and a change to it re-runs the pipeline, so
a stale rule set, model, or provider is never served.

`--watch` shall reject stdin and conflict with `--plan`, `--budget`,
`--accounting-report`, `--git-baseline`, and `--write-baseline`. A read-only
`--baseline` and `--references` remain supported and are re-read each cycle.

[Watch loop](../../omnicaliber-cli/src/watch.rs) and [CLI tests](../../omnicaliber-cli/tests/cli.rs) cover this
behavior.

## Live website inputs

The separate [website capture host](websites.md) accepts an HTTP(S) URL, saves
browser evidence, and can invoke this CLI on the resulting HTML and images.
The Rust CLI itself continues to accept local files and stdin. Website capture
options and exit semantics belong to the host contract.

## OCR deadlines

`--ocr-timeout-seconds` shall bound each OCR invocation, including pipe I/O,
with a default of 60 seconds and a range of 1 through 86400 whole seconds.
Timeouts shall produce exit status 2 while retaining independent completed
findings. See the [image lifecycle contract](images.md#process-deadlines) and
[CLI deadline test](../../omnicaliber-cli/tests/adapter_deadlines.rs).

## Email input

The CLI shall detect `.eml` case-insensitively and accept `--format email` for
files or stdin. Email rules shall be explicitly configured and use the same
selection, overrides, baseline and exit-status contracts as other text formats.
Unsupported rules and MIME parsing failures shall produce input errors.
See [Email snapshots](email.md) for decoding and evidence limits.

## PDF inputs

The CLI shall detect `.pdf` case-insensitively and accept `--format pdf`,
including binary stdin, following the [PDF contract](pdf.md). PDF input shall
support PDF publishing rules, extracted native prose, and image visual review
over embedded images or rendered pages, and reject references and baselines. Process and parse
failures shall use the existing error exit status. Only selected PDF analyses
shall run. Completed independent findings shall be reported even if another
selected analysis fails; any such failure shall produce exit status 2 and name
the affected rules. A title-only selection shall not interpret page content.

## Original evidence reporting

Text and binary adapters shall validate primary, related, and frequency evidence
before reporting. Unsupported or missing original mappings shall produce errors.
Text output shall append serialized snapshot evidence to its readable excerpts.
PDF diagnostics shall report typed original observations rather than printable
source-byte excerpts. OCR output shall include serialized original identity and
word locations alongside its existing readable rectangles. See
[evidence provenance](evidence.md).

## Rule preflight

`--list-rules` and provider provisioning shall derive from the library's
[built-in contract](rules.md#built-in-applicability). Preflight shall validate
every file's effective selection and structured field selectors after path
overrides, before credentials, cache initialization, file reads, or OCR.
Unsupported selections shall fail with exit status 2, even when another selected
rule could run. Missing structured field selectors shall fail before requesting
credentials for remote prose checks.

[CLI preparation](../../omnicaliber-cli/src/main.rs) and
[contract tests](../../omnicaliber-cli/tests/applicability.rs) cover this ordering.

## Plugin workflow and whole-run reports

`omnicaliber plugins --config POLICY FILE...` shall run built-in deterministic
checks and worker checks through the explicit policy described in
[rules](rules.md#worker-plugin-policy). It shall use the shared Rust baseline
implementation and library run results. It shall not implicitly load another
configuration, provider credentials, or paid-call budgets. Mixed execution
supports built-in Markdown, HTML, JSON, JSON-LD, and YAML checks when their
required analysis is available. Unsupported capabilities shall fail preflight.

`--inspect` shall show resolved manifest versions, options, and applicability
without reading artifacts or executing workers. With no input paths it shall
include base rules, format selections, and ordered overrides. `--rule` shall restrict enabled
rules. `--plan` shall return selected coverage without reading input files or
executing adapters or rules; the configured reporter may still run. `--text`
shall select the built-in text reporter instead of the configured reporter.

`--baseline` and `--write-baseline` shall use the same format and matching policy
as the built-in CLI. They shall be mutually exclusive and incompatible with
planning, inspection, and author test mode. Input paths shall be normalized
relative to the invocation directory for baseline matching. Incomplete runs
shall retain reportable findings and shall not replace an existing baseline.
Generation shall return 0 only after writing a complete baseline. A baseline
output shall not overwrite an input. Fixes shall reuse captured final validation
results for baselines and reporting; a dry run shall not write a baseline.

`--output-format text|json|sarif` shall render captured results. JSON shall expose
the library report with `version: 2`, independently of worker protocol envelopes.
Accepted findings shall remain present with `accepted: true` in JSON. Text and
SARIF shall omit accepted findings. Both CLI runners, including watch mode, shall
share the same visibility flags. `--min-severity info|warning|error` shall default
to `info`. `--quiet` shall mean `--min-severity error` and conflict with an
explicit `--min-severity`. Invalid severity values shall fail argument parsing.
These flags shall filter only displayed findings after baseline handling and
gate computation, retaining error details and execution failures. Fix output
shall require text format. An explicit JSON/SARIF format shall override a
configured worker reporter.

Whole-run reports shall retain artifact paths and original snapshots, findings,
execution failures, selected and completed checks, completion state, and the
host's gate outcome. Named fact inputs shall retain source roles, paths, and
capture outcomes per rule, including clean checks. Text diagnostics shall use each
evidence fragment's original path. Policy `jobs` shall bound concurrent primary
artifacts (default four, range 1–16); report order shall follow input order. This
setting is separate from the built-in runner's `--jobs` flag. Policy
`source_memory_mib` shall bound shared and active source buffers independently
of worker transport limits, as specified in the worker-source contract. Unreadable files and planned inputs shall have no snapshot.
Text and worker reporters shall consume those captured results without rerunning
rules. Rule failures shall retain independent completed results. A reporter
failure or cancellation shall fall back to text and return status 2. Ctrl-C
shall remain active during reporting. Cancellation of checks shall still allow
a separate rendering attempt for completed results.

A successful process exit and complete response shall establish worker
completion. `timeout_ms` shall bound each worker call including pipe I/O.
Cancellation shall stop pending work and kill the direct in-flight worker,
retaining completed results. The CLI shall support Ctrl-C; library hosts shall
use a cancellation token. Descendant process containment is not guaranteed.

Complete runs with unmatched error-severity findings shall return 1; complete
runs with only accepted or advisory findings shall return 0. Runtime failures
shall return 2. Planned
runs shall return 0 with `not_evaluated`, never `clean`. Partial runs shall have
an `error` gate even if their findings are empty. Reporters shall not choose the
gate. Workers are trusted local code with inherited permissions and environment.
The process boundary is a reliability boundary, not a security boundary: it
contains crashes and bounds pipe I/O, but a worker keeps the ambient filesystem,
network, and environment access the operating system grants any child process.
Running an untrusted plugin requires the capability-sandboxed WebAssembly tier
in [ADR 0010](../decisions/0010-sandboxed-plugin-tier.md), which denies those by
default; this CLI subcommand loads the trusted tier only.

[CLI host](../../omnicaliber-cli/src/plugin_cli.rs), [report contract](../../src/execution/run_results.rs),
[text renderer](../../src/reporting.rs), and [tests](../../omnicaliber-cli/tests/plugins.rs)
define this workflow. [ADR 0037](../decisions/0037-shared-run-results-and-baselines.md)
records the shared result and baseline ownership. [ADR 0008](../decisions/0008-worker-plugins.md) and
[ADR 0015](../decisions/0015-protocol-version-negotiation.md) define protocol
versioning, negotiation, and migration requirements.

## DOCX embedded images

The CLI shall infer `.docx` case-insensitively and accept `--format docx`,
including binary stdin. Directory discovery shall include DOCX. DOCX shall
support only embedded-image visual review through the
[image extraction capability](images.md#embedded-images-in-pdf-and-docx).
References, baselines, and fixes shall be rejected before execution.

### Model calls in mixed runs

`plugins --budget FILE` shall use the existing host decision configuration and
credentials when selected checks need a model. One provider and account shall
serve all files and rules, including fix validation passes. Model selection shall
come from the ordinary workspace configuration. `--accounting-report FILE` shall
write the run's shared ledger, or `null` when no model was initialized.
Planning, inspection, and deterministic-only selections shall require no model
credentials or budget assumptions. Planning shall continue to report coverage
without executing worker code or estimating custom model spend.

## Derived node locations in shared reports

Text output shall label mapped-text offsets as derived and omit original-file
line/column prefixes for those findings. SARIF locations for derived evidence
shall retain artifact identity, provider node pointers as logical locations, and
full evidence properties. They shall not emit a physical byte or line region
from derived-text coordinates. Source-text findings retain their original ranges.

## Worker-policy watch sessions

`plugins --watch --config POLICY FILES...` performs conservative full reruns of
all selected checks. It uses the [relationship rerun contract](rules.md#relationship-execution-and-reruns)
for dependency observation, cancellation, and publication. Native text, JSON, and
SARIF rendering remain available; custom reporter workers are not invoked in watch
mode. Aggregate output consists of one complete report per published evaluation.

`--watch-refresh-seconds` selects the idle full-refresh interval, from 1 through
86,400 seconds, defaulting to 30. Refresh rebuilds inputs and provider settings
without reusing relationship verdicts or model decisions. It provides a bound on
idle staleness for provider changes that produce no filesystem event.

Watch conflicts with inspection, planning, rule tests, fixes, baseline operations,
and accounting-report file output. The session retains one model spending account
across cycles, including cancelled attempts. Changing budget assumptions requires
restarting the session; it cannot reset the account during a refresh. Model
configuration is reread per cycle, including hosted or local provider selection.
Local System One providers require no OpenRouter key. Process environment changes
require a restart. Execution and configuration failures are reported and the
session keeps watching; watcher registration failures terminate it with an error.

[Worker watch implementation](../../omnicaliber-cli/src/plugin_cli/watch.rs) and
[integration tests](../../omnicaliber-cli/tests/plugin_watch.rs) cover this surface.

## Someday

### Evaluate alternative allocators

Consider replacing the CLI executable's system allocator with jemalloc or
mimalloc if representative measurements show a worthwhile improvement in latency
or throughput without unacceptable memory or build costs. Keep allocator
selection with the executable so applications embedding `omnicaliber-core`
retain control of their process allocator.

The motivation is the December 2026 case study
[If you use Tokio, you should override the default allocator](https://dial9-rs.github.io/blog/allocator-contention-in-a-tokio-service/).
Its Linux service benefited from replacing glibc's allocator when allocation-heavy
values crossed thread boundaries. Those results do not establish a benefit for
OmniCaliber or for other system allocators. The current
[CLI](../../omnicaliber-cli/src/main.rs) and
[LSP](../../omnicaliber-cli/src/lsp.rs) use single-threaded Tokio runtimes, although
blocking extraction and storage work can still pass allocations between threads.
Allocator contention in OmniCaliber remains unmeasured.

Before proposing a default change:

- Profile large-document and batch runs, plus repeated checks in long-lived LSP
  or watch sessions. Look for allocation costs and cross-thread contention.
- Compare the system allocator, jemalloc, and mimalloc using the same inputs,
  concurrency, hardware, and build settings. Include startup time, elapsed time
  or throughput, repeated-request tail latency, and peak and retained memory.
- Measure Linux and macOS separately and record allocator versions, workload
  details, variability, and any unsupported targets. Check build time and binary
  size before selecting a dependency.
- Record the measured tradeoffs and a workload-specific adoption threshold before
  choosing a new default. Keep performance experiments separate from routine
  correctness CI, following the CI contract.

This is an investigation candidate; no allocator change or benchmark result is
part of the current contract.

## Canonical rule selection and description

Driving issue: internal/414.
This section follows the
[rule-definition contract](rules.md#self-contained-rule-definitions).

CLI rule selection, configuration, `--explain`, listings, effective descriptions,
JSON/SARIF rule descriptors, MCP rule discovery and LSP diagnostic codes shall
use `omnicaliber/<name>` for first-party rules. Explicit bare names and `builtin/`
IDs shall fail without fuzzy matching or aliases. Error messages shall identify
the rejected spelling and required scope without silently rewriting it.

Describe and execution shall share registry resolution, defaults, path overrides
and option compilation. Listings and effective descriptions shall distinguish
known unavailable rules from unknown IDs and include an actionable reason for
unavailability. Their metadata shall come from rule definitions. Listing shall
perform no artifact reads, worker startup, model calls or network requests.

The CLI shall preserve its existing default selected checks and gate policy
under the canonical names. This design does not add new flags. Examples,
command help and machine-output fixtures shall change with implementation;
existing serialized output versions shall be bumped where their documented
contracts require it, without retaining an old output path.

## Fix writeback

Native `--fix` and `plugins --fix` shall capture file identity, UTF-8 contents,
modification time, and permissions before evaluating fixes. Before writing, the
captured contents must match the fix engine's original source. The CLI shall
stage the complete replacement in the destination directory, copy permission bits,
and sync the staged file before checking the destination again. A changed
identity, contents, modification time, or permissions, or a missing destination,
shall prevent writeback and report a failure with instructions to rerun. A failure
for one file shall preserve independent results and allow other files to proceed.

Successful writeback replaces the destination by rename. Staging or replacement
failure shall leave the destination's contents intact and clean up the staged
file. Read-only files and final-component symlinks shall be rejected for writeback;
`--fix-dry-run` may still preview them. Parent-directory symlinks are followed.
Replacing a hard link changes only that directory entry. Permission bits are
preserved; ownership follows temporary-file creation, and ACLs and extended
attributes are not copied. Directory write permission is required.

The final check and rename are separate filesystem operations, **not an atomic
compare-and-swap**. Writers must remain quiescent from final validation through
rename, and parent directories must remain stable throughout capture and writeback.
A concurrent edit or path substitution in that interval can still be overwritten.
Changes that restore all checked state before validation are not detectable.
The CLI does not promise crash durability of the directory entry or protection
against hostile filesystem mutation. It never truncates the destination in place.

### Writeback rationale

The competitor comparison
supports separating in-memory conflict resolution from filesystem writeback:
rustfix is an in-memory edit library, while Cargo owns file writes and validation.
A compatible set of edits says nothing about whether a file changed after capture.
Both CLI paths therefore share one revision check and replacement operation.

Direct truncating writes are rejected because a write failure can destroy the
original. Content comparison alone is rejected because an identical-content
replacement can still be a different file. A staged rename protects against
partial destination writes, but it does not make the preceding identity and
content check atomic. The contract states that residual race instead of claiming
compare-and-swap or treating an advisory lock as protection from ordinary editors.
Final-component symlinks are rejected to avoid choosing implicitly between
replacing the link and modifying its target. Permission and metadata behavior is
explicit because replacing a directory entry differs from overwriting an inode.

Evidence: [shared writeback and interleaving tests](../../omnicaliber-cli/src/fix_writeback.rs),
[native fix path](../../omnicaliber-cli/src/main.rs),
[plugin fix path](../../omnicaliber-cli/src/plugin_cli.rs), and
[fix ordering contract](rules.md#applying-fixes-adr-0019).
