---
visibility: public
---

# Rust command-line interface

## Model suggestions

`suggest FILE... --generation-config FILE --budget FILE` shall expose the
[review-only suggestion contract](finding-management.md#cli-generation-and-comparison-with-other-tools).
Text shall be the default output, with `--output-format json` for structured
results. Suggestion generation shall require this explicit command.

## Approved-source document verification

`check` shall run [approved-source review](rules.md#direct-document-review)
when the selected rules enable it. The CLI shall require `--budget` with
prices for the configured decision model and `openai/gpt-4.1-mini` plus a
finite run limit. Use the default OpenRouter endpoint. A custom endpoint or
another provider shall fail before review. The CLI shall use the configured
decision timeout for conflict localization and reserve up to 2,048 output
tokens for that request. Evidence retrieval runs locally and makes no model
calls. The generation budget covers localization if references disagree.

```sh
omnicaliber check examples/approved-source/proposal.md \
  --config examples/approved-source/policy.json \
  --budget examples/verification-budget.json --plan
```

`--plan` shall return the ordinary [planning ledger](accounting.md#planning).
It estimates sentence selection only. Without that flag, review can send
content to OpenRouter and incur charges. The CLI shall apply the normal
finding policy and exit codes. Exit 0 alone does not establish support.

## Baseline review

`baseline-diff OLD NEW --output-format text|json` shall expose the read-only
[stored baseline review contract](finding-management.md#reviewing-stored-baselines).
Default text shall count files with identical stored evaluation differences
separately from files with changed acceptances. JSON shall preserve the
per-file records in `scope_changes`. This subcommand shall compare named JSON files
independently of input discovery and lint configuration.

For both `--baseline` and `--write-baseline`, the CLI shall allow images, PDFs,
DOCX files, audio and website captures when all selected rules skip them.
It shall also allow a file when only `omnicaliber/unused-suppression` completes
and the route needs no extraction. Extracted text cannot contain suppression
comments. The finalizer therefore counts as complete in `--rule-coverage` and
adds no baseline entry. A Markdown finding beside a PNG shall still
[match its baseline](finding-management.md#baseline-storage-and-matching).

For every input format, the CLI shall count a [file-set rule](rules.md#rules-over-file-sets)
as reading only its members. A workflow comparison still reads every workflow
in its set, even when the command names only one. If a heading rule skips a
PDF outside that set, both commands shall accept the workflow findings.
Set membership leaves the [usual parsing requirements](rules.md#rules-that-cant-check-a-file)
in place when no rule reports a skip.

Like [ESLint](https://eslint.org/docs/latest/use/configure/configuration-files),
we use file patterns to limit where a rule applies. We check the members
the planner found because repeating the pattern match could miss exclusions.
Treating every input as a member would let an unrelated file block the
baseline. ESLint's configuration guide covers per-file rules and gives no
evidence about baselines for comparisons across files.

If selection fails or any rule needs media evidence, the CLI shall exit with
status 2 and leave the existing baseline unchanged. This includes OCR, pixel
checks and routes that must enumerate embedded images or render PDF pages,
even when the finalizer is the only rule on those routes.

[Qodana](https://www.jetbrains.com/help/qodana/baseline.html) saves problems
for comparison. We likewise store findings and report completion separately.
Using completion to infer that a rule read the file would block the PNG example.
[ESLint](https://eslint.org/docs/latest/use/suppressions) groups violations by
file and rule. We keep that scope but reject counts alone because one finding
can replace another. [Li and Yang](https://jinqiuyang.github.io/papers/staticdiff-tse24.pdf)
use source locations and snippets to track warnings across code revisions.
We also require evidence, but avoid guessing which findings correspond when
an adapter changes the extracted text. None of these sources tests suppression
finalization on media or establishes that adapter output stays stable.

## Inputs and output

- The CLI shall accept one or more literal file paths, or `-` for stdin once.
  Repeated stdin inputs shall fail. Text formats shall preserve original line
  endings and reject invalid UTF-8. Image inputs shall accept binary bytes.

- Input detection and discovery shall use the shared core
  [format registry](../../src/formats.rs). Extension aliases shall be
  ASCII-case-insensitive, including `.jsonld` for JSON. A configuration's
  [`formats`](rules.md#custom-formats) can add extensions. Explicit `--format`
  shall override detection and accept a built-in name or a configured extension.
  Unless a rule declares an [exact text input](rules.md#exact-text-inputs),
  a named file with a missing or unknown extension shall fail
  ([unknown extensions](#unknown-extensions)). Recognition shall not grant capabilities that a runner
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
    parent `.ignore` files and global Git ignores. For walks starting in a Git
    worktree, apply `.gitignore` and `.git/info/exclude` up to and including
    the nearest repository root. A `.git` file or directory marks that root.
    Within a Git worktree, the walker also stops inheritance at a nested
    Jujutsu workspace (`.jj`) so each workspace controls its own exclusions.
    For walks starting outside Git, continue to honor parent `.gitignore`
    files. Apply patterns even to tracked files. `--no-ignore` shall disable
    all these filters without changing other defaults.
  - Discovery shall include hidden files and directories, such as `.github`. It
    shall skip version-control metadata (`.git`, `.hg`, `.jj`, `.sl`, and `.svn`)
    and shall not follow symbolic links, independently of `--no-ignore`. An input
    that names a version-control directory itself, such as `.git`, shall be walked.
    The reference-inventory walker also skips `.git` and doesn't walk through
    symlinks, but it [records them](references.md#symlinks).
  - **Check shall report skipped symlinks** once per link path in lexical order.
    Apply the glob, ignore files and `exclude` to the link name as a leaf.
    Include directory, external and broken links regardless of extension.
    A link may hide a tree, so its suffix tells us little. Ordinary files with
    unknown extensions stay outside the report. A file named explicitly still
    runs under its own path and doesn't count as skipped.
    - JSON and SARIF shall give each link's path and the reason for skipping it.
      `--verbose` shall list every skipped path on standard error.
    - Default text shall print one count on standard error, omitting links whose
      canonical target path matches a checked file without evaluation failures.
      Compare paths without reading target contents. Count unresolved links.
      Print nothing when the count is zero. This keeps a link from `CLAUDE.md`
      to a checked `AGENTS.md` quiet. Watch mode counts once, after the first
      completed cycle. Verbose and strict modes list links at startup.
    - `--error-on skipped-symlink` shall name every skip and exit 2 even when the
      target was checked. An override can apply only to the alias. Keep findings
      from other inputs, leave baselines intact and stop watch mode at startup.
      A skipped link alone shall not suppress unmatched override diagnostics.
      Help shall explain why the gate can stay clean and link to the
      [saved JSON examples](../../docs-site/src/content/docs/reference/command-line.md#read-a-json-report-in-ci).
      See [the comparison](#reporting-skipped-symlinks).
  - **Discovery shall skip paths that match the configuration's `exclude`**, an
    array of globs relative to the configuration directory. The glob syntax is
    the one above. A pattern that matches a directory shall exclude everything
    below it, so `vendor`, `vendor/`, and `vendor/**` all exclude that tree. A
    trailing `/` matches directories only. The walk shall not read an excluded
    directory. Negated patterns (`!`) shall fail, because the matcher would
    otherwise treat `!` as a literal character. An invalid pattern shall fail
    the run even when no input needs discovery. `--no-ignore`
    shall not disable `exclude`, and paths outside the configuration directory
    are never excluded. Paths match [as they do for
    overrides](rules.md#paths-through-symlinks). `check`, `describe`, and `suggest` share this behavior.
    MCP paths and editor buffers name one file each, so they are literal paths.
    [Exclusion format](#exclusion-format) compares this with other tools.
  - Discovery shall skip the files given to `--baseline` and `--write-baseline`,
    because they hold the run's own results. Their paths are compared after
    resolving symlinks. [Baseline files](#baseline-files-in-discovery) compares
    this with other tools.
  - Discovery normally keeps only files whose extension the engine can lint: every
    built-in [input format](#input-formats) except `.txt`, including source code
    and TOML, and the configured [`formats`](rules.md#custom-formats). `--format`
    shall set how the selected files are read and shall not select others, for the
    reason in [A named format and discovery](#a-named-format-and-discovery).
    A directory check also admits [pairs of exact text inputs](rules.md#exact-text-inputs)
    when neither path has a known format and no format override applies.
    `suggest` shall keep only Markdown and MDX.
  - A discovered file shall get the same rules and findings as when it is named.
    [File selection in comparable linters](#file-selection-in-comparable-linters)
    gives the reasons for these defaults.
  - **A literal path shall always be checked**, bypassing ignore-file, `exclude`,
    and extension filtering, so naming a file explicitly overrides discovery, the
    same rule ripgrep and Ruff use for paths passed directly. Filtering applies
    only to files reached by directory or glob traversal.
  - `--force-exclude` shall apply the configuration's `exclude` to literal paths
    too. It is for hooks and other callers that pass changed files by name. It
    shall change nothing else: stdin, ignore files, the extension filter, and the
    error for a directory or glob with no files to check stay the same. The CLI
    shall report on standard error how many named files it skipped. If that
    leaves no files, the run shall say so. A [file-set rule](rules.md#rules-over-file-sets)
    can still run if an argument reaches a member. Exit 2 if any requested rule
    lacks an eligible input or member, including at watch startup. With no
    requested rules and no file sets to check, succeed with an empty document
    for `json` and `sarif`, because a hook can't choose which files it is given.
    `--write-baseline` shall fail in that case and leave the existing file
    unchanged, because an empty baseline would erase its recorded findings. Only
    the check command has this flag; people choose the paths for `describe` and
    `suggest`. [Exclusion format](#exclusion-format) compares this with other
    tools, and the [pre-commit hook](#pre-commit-hook) passes it.
  - If a directory or glob walk fails, the CLI shall name each failed path,
    process the files it found and exit 2. This applies even when the walk
    couldn't reach any files. An excluded directory causes no traversal error.
    `check` and `describe` shall print the errors on standard error and omit
    unmatched override warnings because the missing files could match.
    `suggest` shall include the errors in its top-level `errors` array or text
    output. An incomplete walk shall prevent baseline generation and stop
    `--watch` at startup.
  - After a complete walk, a glob with no matches or a directory with no lintable files
    shall fail, so an unmatched pattern is a usage error rather than a silent
    empty run. The error shall say when `exclude` skipped some paths.
  - A run on the whole project shall also report
    [overrides that match no file](rules.md#overrides-that-match-no-file).
    `--error-on unmatched-override` shall make that report fail the run.
  - `--error-on missing-comparison-file` shall [audit configured name-sets paths](rules.md#audit-configured-paths)
    even on a focused check. Report each failure as a `discovery_error`,
    keep other findings and exit 2. Reject the flag with `--watch` because a
    missing path outside the selected inputs can change without a watch event.

- The CLI shall report individual files in argument order and skip repeated file keys.
  Each directory or glob expansion shall be ordered deterministically and
  deduplicated. An input read error shall still allow remaining files to be
  checked.

- `--config PATH` shall select an explicit JSON or JSON5 configuration. Files
  whose extension is `.json5` use JSON5; other names use strict JSON. Otherwise
  the CLI shall search for `omnicaliber.json` or `omnicaliber.json5`, as
  specified in [configuration search](#configuration-search). Invalid or
  unreadable configuration, including a missing explicit file, shall fail.

- Repeated `--rule ID` options and comma-separated IDs shall select rules as
  specified in [configuration](rules.md). `rule list` shall list the
  built-in IDs and exit successfully without requiring input files.

- On `check`, explicit `--selection` requires `--rule`. The default, `strict`,
  rejects a disabled or unconfigured selection on any path. Use `configured` for
  [per-path selection](rules.md#path-scoped-overrides). For example,
  `omnicaliber check --selection configured --rule omnicaliber/front-matter-schema .`
  checks articles even when the override omits `.claude/settings.json`.
  A literal list behaves the same way. Report skips with `--verbose`, JSON
  artifact `skipped` entries and SARIF as for format skips. Exit 0 on a clean
  check, 1 for blocking findings and 2 for a failed check or empty selection.
  Planning errors go to standard error before a report exists.

- `rule explain <RULE>` shall print that rule's documentation (its identifier, the
  facts line of default severity, required analysis, and needed
  [services](rules.md#services-that-rules-need), the suite, maturity, default selection,
  maintainer and attribution, then the trigger, rationale, fix, and any limitations from the
  [rule-documentation contract](rules.md#rule-documentation)) and exit
  successfully without requiring input files. An unknown rule ID shall fail with
  exit status 2. Both catalog commands reject lint inputs and options.
  Adding [`--for FILE...`](#inspecting-a-disabled-rule) to `rule explain`
  selects configuration inspection. Only that form accepts `--config`.

- Text-format diagnostics shall include path, resolved severity, rule ID,
  message, one-based line and byte column, and excerpt, as specified in
  [text layout](#original-evidence-reporting). A
  finding carrying a model confidence shall append a space and then
  `(confidence X.XX)`.
  Aggregate findings shall include every supporting source fragment. Image
  diagnostics shall use the pixel evidence described in
  [Raster images and OCR](images.md).

- For a failed decision request, `check` and [policy tests](#project-policy-tests)
  shall retain the affected rule and the [provider diagnostic](decisions.md#http-failure-diagnostics).
  Keep independent findings and mark the evaluation incomplete.
  For HTTP 400, suggest checking `decisions.model` against the provider catalog
  or local installation and checking request parameters. For Parallel, check
  the request against its API. For 401 or 403, check credentials and permissions
  or local endpoint access. For 429, wait or lower concurrency. For 5xx, check
  service status and retry later. For other statuses, consult the provider docs.
  These suggestions do not change automatic retries.

  Barik et al.
  found that difficulty reading compiler messages predicted task correctness
  in an IDE study. Keep the setting and next action together so readers can
  act without looking up a status code. The study did not test this wording
  or measure whether it helps CLI users resolve provider errors.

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
  finding is shown. `--quiet` shall set the same threshold as `--min-severity error`; the two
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
| Unmatched override, if the option forbids it   | 2         |

Errors shall take precedence over findings. Completed findings shall remain
reportable when another check fails. A display filter (`--min-severity`,
`--quiet`, or `--show-low-confidence`) shall never change the exit code or baseline
contents. The error threshold also suppresses URL progress. Baseline generation has
the success semantics in [finding management](finding-management.md).

### Choosing a preview for an agent

Use `--summary` when deciding whether to trust a collector, fund a run or
adopt the bundled decision policy. Each command writes one compact JSON
object to stdout. Omit the flag for the full report. Keep notices and
cost warnings on stderr, as the [CLI Guidelines](https://clig.dev/#the-basics)
recommend. A wrapper that drops stderr still gets the cap and completeness.
A wrapper that combines streams must separate them before parsing JSON.
A setup error can leave stdout empty. Inspect the exit code in both modes.

We follow Anthropic's tool guidance
on offering concise and detailed responses and
[Poehnelt's agent CLI guide](https://justin.poehnelt.com/posts/rewrite-your-cli-for-ai-agents/)
on machine-readable output. Keep full detail as the default because the
summary deliberately discards evidence needed to audit a run. That also
keeps source excerpts from decision bodies opt-in. Reject automatic
switching on terminal detection. A shell pipe and an agent tool can both
look like redirected output. NDJSON helps streaming consumers, but a reader
that stops early can miss a final failure. A single object carries the
coverage decision alongside the rows. Treat quoted text as untrusted data.

- **Collector.** `plugin preview-view` takes a key in `semantic_views` and a
  key in that binding's `roles`. Pair every span with its exact `source`,
  one-based line and one-based UTF-8 byte column from the collected bytes.
  Keep the provider's `value` separate. A whole-file fact has null spans.
  Follow the [SWE-agent viewer](https://arxiv.org/html/2405.15793v1)
  in locating evidence for the reader. Reject a surrounding line window
  because it can disclose unrelated text. Summary keeps every member,
  occurrence and error, replacing provider metadata and byte ranges with
  the provider ID, binding name, role and located spellings. Write one member
  at a time and borrow the source for overlapping spans. This limits memory
  use while preserving each occurrence in the output.
- **Cost.** `check --plan --summary` projects the [ledger](accounting.md#planning)
  to its base summary, missing prices, unpriced workers and conditional
  stages. With `--estimate-reuse-from`, keep the resolved commit, assumptions
  and projected savings. Null totals mean unknown. A priced subtotal can still exceed the
  cap. A concise sentence on stderr works for a person but can round away
  small amounts. [GitHub CLI](https://cli.github.com/manual/gh_help_formatting)
  supports field selection and jq. Use a named projection here so callers
  need neither the ledger schema nor shell-specific filter quoting. Omit
  `--summary` to audit individual requests, selectors and per-file reuse.
- **Decision records.** `pack try adr@1 --summary` lists each numbered path
  and every matching top-level level-two heading in the checked snapshot.
  Fold whitespace in section names just as the rule does.
  The filename supplies the record ID. Report missing names and failed
  reads separately. A missing heading can yield exit 1 on a complete run.
  If the checked bytes cannot be verified, keep sibling results and exit 2.
  Include the first 100 Unicode scalar values of the trimmed body up to the
  next peer or higher heading. Mark longer excerpts with `truncated`.
  Add `--full-excerpts` for the entire selected body.
  [Snyk's severity filter](https://docs.snyk.io/developer-tools/snyk-cli/scan-and-maintain-projects-using-the-cli/set-severity-thresholds-for-cli-tests)
  narrows reported problems. Filtering to problems here would hide successful
  selections, precisely the records a caller needs to verify.

No summary asks a model to interpret evidence. The caller judges intent.
There is no row limit. Redirect very large results to a file if the wrapper
clips output. Reruns read current inputs and can run trusted workers again.

#### One-call replay

On 2026-12-30 we compared default output at `f2a89ffd` with
`--summary` on the same synthetic inputs. The table counts all stdout
bytes including the final newline and tokens with tiktoken `o200k_base`.
The last column counts additional files needed to establish the answer.

| Task                        | Before bytes / tokens | Summary bytes / tokens | Files before / after |
| --------------------------- | --------------------: | ---------------------: | -------------------: |
| Route spelling and position |             481 / 173 |               276 / 74 |                1 / 0 |
| Requests and cap            |        25,867 / 7,906 |              384 / 110 |                0 / 0 |
| Decision selection          |         4,255 / 1,233 |              526 / 134 |                1 / 0 |

These excerpts show the fields that changed the decision.

- With the file-set example's `roles.json`, run
  `omnicaliber plugin preview-view api python --config roles.json --summary`
  on `server.py` containing `# café\n# endpoint put /users\n`.
  Before, `"spans":[{"end":29,"start":19}]` accompanied the value
  `{"method":"PUT","path":"/users"}`. Now the same value comes with
  `"spans":[{"column":12,"line":2,"source":"put /users"}]`.
  The spelling proves the provider changed case.
- Pipe 38 copies of `First sentence.`, each with a trailing space, and one final newline to
  `omnicaliber check --config examples/ubiquitous-language.json --budget examples/budget.json5 --plan --summary -`.
  Before, the ledger included `"entries": [...]` and
  `"estimated_requests": 38`. The summary keeps
  `"estimated_requests":38,"estimated_usd":0.04427303999999998`
  and `"budget_usd":0.1` with `"over_budget":false`.
  Both answered the question. Dropping the entries saved context.
- Run `omnicaliber pack try adr@1 --records decisions --section "Decision Outcome" --summary`
  on `0001-store.md` with a matching section and `0002-retry.md` with only Context.
  Before, the first record had `"findings": []` and the second reported a
  missing H2. Now the first shows
  `{"column":1,"excerpt":"Use SQLite.","line":3,"name":"Decision Outcome"}`
  and the second shows `{"missing":true,"name":"Decision Outcome"}`.
  For uncut text, run `omnicaliber pack try adr@1 --summary --full-excerpts --records decisions --section "Decision Outcome"`.
  A clipped response supplies the arguments in `full_excerpts_argv`.

Two fresh agent sessions each read one set of excerpts without tools.
We asked for the value, spelling and location, the base estimate against
the cap and each record's heading status, line and body. We checked
answers against the fixtures and ledger. Both made zero follow-up calls.
The first reader identified the two necessary reads above. The summary
reader answered all three without a script, offset conversion or ID lookup.
We supplied the relevant fields, so this checks sufficiency, not search
accuracy in long reports. One example per command cannot establish the
best excerpt length, a latency gain or a format ranking across models.
Token counts depend on the tokenizer and exclude wrapper overhead.

### Rule option schema errors

When a [rule option fails schema validation](rules.md#configuration-schema)
in a JSON or JSON5 file, the CLI shall print the file path, one-based line
and UTF-8 byte column, rule ID, option path (if any) and validator message.
Preserve the override index when present. The command shall exit with status 2.

For worker rules, use `invalid options` for errors on the whole options
object. For example, print `phrases/avoid: invalid options:` followed by
the validator message.
Underline that object for both extra and missing properties. For an error
inside the object, include the JSON Pointer, as in
`phrases/avoid: invalid options at /phrase:`, and mark the value there.

Show the source line and underline the value as written, including quotes
and escapes. Align the carets by display width. For a value that spans lines,
underline its part on the first line. Name a missing required property and
mark the object that needs it. If the whole options object is absent, mark
the rule entry. Keep the error without a position or excerpt when the source
is unavailable or ambiguous. Custom semantic checks keep their own messages.

#### How other tools locate errors

[Ajv's `errorsText`](https://github.com/ajv-validator/ajv/blob/master/lib/core.ts)
names the input (by default, `data`) even when the instance path is empty.
We use `options` because that is the key the author can find in the file.
Omit `at` when there is no path to print. Substituting `/` would point to
a property with an empty name under [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901#section-5).
Keep the empty pointer for source lookup so it selects the whole object.

The sources below guide what to highlight. None compares how readers
interpret different labels for the root object.

- **Commercial.** [Altova XMLSpy](https://www.altova.com/manual/xmlspy/spyprofessional/xsjson_validate.html)
  pairs a validation message with a mark on the source line. Keep both so
  the author can see what failed and where. Skip its suggested repairs.
  A schema can require a key without telling us what value the author meant.
- **Open source.** Follow [Microsoft's JSONC parser](https://github.com/microsoft/node-jsonc-parser#utilities)
  in looking up a node by property names and array indexes and reading its
  source range. That distinguishes identical strings in separate entries.
  Reject its fault-tolerant parsing for configuration. Recovering a partial
  tree could point to the wrong entry, and JSON5 allows unquoted keys.
- **Academic.** [Rahli, Wells and Kamareddine](https://vrahli.github.io/articles/type-error-slicing-2010-08-19-TR-0079-BW.pdf)
  isolate the source fragments that contribute to a type error. Follow their
  emphasis on showing what the author wrote, including the original spelling
  of escaped characters. Skip the search for multiple conflicting expressions.
  The validator already identifies one instance path, and a missing key has
  no source span of its own.

### Quiet checks

A heading rule can skip `data.json` while a schema rule checks it. The
CLI shall omit the heading skip by default. If neither rule applies and
the caller named `data.json`, the CLI shall warn that no content rule applies.

- Checks shall omit routine [rule skip messages](rules.md#rules-that-cant-check-a-file)
  and counts by default at every severity. Both `--quiet` and
  `--min-severity error` shall show only error findings and suppress URL progress.
- `--verbose` shall request all skip details even with `--quiet`. Plans keep
  their usual details. Neither changes the finding threshold. Explicit
  `--rule-coverage` reports and JSON and SARIF skip records shall remain intact.
- An ignored file falls outside selection. An inapplicable rule skips a
  selected file that other rules can still check. An incomplete evaluation
  means a check was due and couldn't finish. Quiet shall retain configuration
  errors, failures, unread text notices, discovery warnings and the error
  when an explicit `--rule` matches no input. Silence about routine skips
  gives no assurance that every rule checked every file.

#### Named files without a content check

For each literal file argument, including paths from file lists and hooks,
consider all artifacts with that input key. Emit one `no_applicable_rule`
[command warning](#command-outcome) for the path only if the report contains
at least one such artifact, every one is complete and none selected a rule
other than `unused-suppression` or `suppression-reason`. Point the caller to
override patterns and rules for the format.

A content rule counts even if it found no targets, ran on a file set that
includes the file or reused a cached decision. For example, a PNG can have
one artifact for suppression checks and another for visual review. If the
budget blocks the review, keep the incomplete result and budget diagnostic.
The rule still applies. Preserve each artifact and its accounting.

Text shall show the warning on standard error even with `--quiet`. Watch
shall repeat it only when the skip summary changes. Keep the gate, exit
code, findings and per-rule skips unchanged. Omit the warning for plans,
stdin, files found only by traversal and files removed by `--force-exclude`.
A file named alongside a glob still qualifies. Check each file separately
so a finding in Markdown cannot hide an unchecked image.

[ESLint processors](https://eslint.org/docs/latest/extend/custom-processors)
combine messages from separate blocks for the original file. We use that
file boundary for coverage because a single artifact can show only part of
the work. We keep the underlying reports separate so callers can see which
checks failed. Neither a successful request nor a finding is necessary to
show that a rule applied.

[ESLint](https://eslint.org/docs/latest/use/configure/ignore#ignored-file-warnings)
warns about a named ignored file and stays quiet during traversal. We use
that distinction because the caller singled out a path. We keep exclusions
separate because the CLI already reports how many named files it excluded.
[Snyk Test](https://docs.snyk.io/developer-tools/snyk-cli/commands/test)
exits 3 when it finds no supported project. We also distinguish missing
coverage from a clean scan, but a mixed hook can legitimately include files
outside every rule's scope. A warning preserves that workflow. Callers who
require a particular rule can use `--rule`.

[Johnson and colleagues](https://people.cs.gmu.edu/~johnsonb/docs/icse2013.pdf)
found that false positives and warning presentation hindered adoption
among developers they interviewed. That supports keeping coverage messages
separate from defects. The interviews did not compare
warning granularity or exit codes. Neither tool specifies how to report a
file with both a completed suppression check and a blocked content check.

#### Evidence for quiet output

The verbosity survey
compares execution details with findings. Like Semgrep and Biome, we use
`--verbose` for execution details. Like Ruff, we separate logging from
diagnostics. A skip has no severity. Requiring `--quiet` to hide it would
also hide useful warnings. An incorrect configuration can now pass unnoticed,
so check `--rule-coverage` after changing which files a rule should read.

- [Semgrep](https://docs.semgrep.dev/cli-reference) describes quiet output as
  findings only. We follow its omission of routine status messages. We keep
  failures because an empty list of findings can also mean a check failed.
- [Ruff](https://docs.astral.sh/ruff/configuration/#full-command-line-interface)
  keeps diagnostics in quiet mode and offers `--silent` to hide them too.
  We keep error diagnostics and omit the silent option because callers need
  the reason for a failing exit code.
- [ESLint](https://eslint.org/docs/latest/use/command-line-interface#--quiet)
  shows errors and usually skips warning rules. With `--max-warnings` it
  runs those rules too. We follow the display threshold and always run the
  selected rules. Skipping them would change baseline inputs, model work
  and coverage when a user changes only the output.
- [Stylelint](https://stylelint.io/user-guide/cli/#--quiet) registers only
  error-level problems. We show the same severity but retain warning findings
  through baseline matching so a quiet run can generate the same baseline.
  Its help doesn't establish which rules execute.
- [Snyk Test](https://docs.snyk.io/developer-tools/snyk-cli/commands/test#--fail-fast)
  normally continues across projects and reports no vulnerabilities for
  projects it couldn't scan. We likewise keep results from other inputs.
  We reject stopping at the first error as offered by `--fail-fast` because
  that would lose valid findings. This comparison concerns failures, not verbosity.
- Sadowski et al. describe how developers can find even correct reports
  unhelpful in [Tricorder](https://research.google.com/pubs/archive/43322.pdf).
  A repeated skip in a hook is a similar distraction. The study concerns
  review tools and does not measure CLI usage.

The issue probes
found that ESLint 10.16.0 and Ruff 0.17.7 exited 0 with both streams empty
for a clean file plus an explicitly excluded file under `--quiet`. Neither
probe tested applicability. The CLI manuals above don't establish what
happens to a rule that applies to only some selected files.

### URL check progress

For each check or watch cycle, the CLI waits five seconds after it first sees
pending URL checks. If any are still pending, it writes a line such as
`URL checks: 12 completed, 3 pending` to standard error and checks again every
five seconds. If a tick finds no pending work, the timer waits for new work
before starting another five-second delay. Completion stops the timer without
a final line. Counts start over each cycle.

Terminals and redirected streams get the same plain lines, including with JSON
and SARIF output. Progress contains only counts and fixed text. It never
includes URLs, paths or credentials. Both `--quiet` and `--min-severity error`
suppress progress. Progress cannot change findings, standard output or exit
status. See [progress counts](url-reachability.md#progress-counts) for the unit
of work and how the rule handles retries.

#### Comparison with transfer tools

[The AWS CLI](https://docs.aws.amazon.com/cli/latest/reference/s3/cp.html)
lets users set the interval between updates or silence them. We use the
existing quiet setting and a fixed interval to keep short runs silent and
limit long runs to twelve lines per minute without another option.
[curl](https://everything.curl.dev/cmdline/progressmeter.html) hides its meter when
response data would share the terminal. We keep progress visible in CI and
write complete lines to standard error so callers can parse standard output
independently. The [research comparison](url-reachability.md#comparison-with-other-tools-and-research)
explains why we omit a time estimate.

### File lists

For a single check, `--files-from FILE` shall replace all positional inputs.
`--files-from -` reads the list from stdin. The CLI shall read one UTF-8 path
per line (LF or CRLF), or split on NUL bytes with `--null`. The last separator
is optional. Spaces, quotes, leading hyphens and glob characters belong to
the name. Resolve relative paths from the working directory, even when the
list lives elsewhere.

An unreadable or empty list, an empty entry, invalid UTF-8, a NUL in line
mode, a directory or another special file shall fail with status 2. Reject
a bare `-` entry to keep stdin unambiguous. Use `./-` for the file named
`-`. A missing file shall produce a per-file error and status 2, preserving
findings for other files. A missing pattern like `*.md` must never start a
search. After merging repeated spellings, treat the paths as named files for
`--format`, `--force-exclude`, skip messages and file-set rules. An empty list signals
a broken invocation. A nonempty list filtered out by `--force-exclude`
follows the usual exclusion policy.

Use one input source so the caller can tell exactly which files it requested.
The publisher needs a single check of the files it copied. `describe` and
`suggest` keep their own input arguments. Watch mode would need a policy for
changes to the list and cannot reread a pipe. The pre-commit hook already
receives paths as arguments from pre-commit.

#### Repeated spellings in a file list

For each relative path in `--files-from`, the CLI shall keep the first
spelling and warn once when it sees a different spelling. Exact repeats
stay silent. Compare entries before exclusions, ignoring only leading `./`
prefixes that leave a relative path. Keep the first spelling for reports
and rule selection. Never resolve symlinks for this comparison.

```sh
printf 'limit.md\0./limit.md\0' | omnicaliber check --no-env-file --no-cache --files-from - --null
```

With a one-line `omnicaliber/max-lines` limit at error severity and two lines
in `limit.md`, this prints one finding for `limit.md` and exits 1. Text output warns on
standard error. The warning never changes the exit status. JSON and SARIF
carry the warning in the
[command notifications](#command-outcome) instead. Using `limit.md`
twice gives one finding and no warning.

#### File lists in other tools

| Tool                                                                                                                                                                       | Input and errors                                                                                                                                                                                                                                                                                | What we follow and why                                                                     | What we leave out and why                                                                     |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------- |
| [Git add 2.54](https://github.com/git/git/blob/v2.54.0/Documentation/git-add.adoc#L203-L215)                                                                               | `--pathspec-from-file=-` reads stdin. LF or CRLF by default, NUL with `--pathspec-file-nul`. An empty list succeeds without staging anything. An unmatched pathspec fails.                                                                                                                      | One source and a choice of separators make both hand-written lists and pipelines possible. | Quoting and pathspec expansion could change the set of files.                                 |
| [GNU tar 1.35](https://ftp.gnu.org/gnu/tar/tar-1.35.tar.xz) (`doc/tar.texi`, sections on creating archives and reading names)                                              | `--files-from` or `-T` accepts `-` for stdin. Lines by default, NUL with `--null`. Creation accepts an empty list and fails on a missing input by default.                                                                                                                                      | The option names work with familiar `find -print0` pipelines.                              | Options inside a list could turn a filename into a command to change the run.                 |
| [rsync 3.4.1](https://github.com/RsyncProject/rsync/blob/v3.4.1/rsync.1.md#L2370-L2436)                                                                                    | `--files-from=-` reads stdin. NL, CR or CRLF by default, NUL with `--from0`. An [empty list](https://github.com/RsyncProject/rsync/blob/v3.4.1/flist.c#L2240-L2266) selects nothing. [Missing sources](https://github.com/RsyncProject/rsync/blob/v3.4.1/rsync.1.md#L2007-L2014) normally fail. | Missing paths can signal a stale list.                                                     | A separate source root would give relative paths a different meaning from command-line paths. |
| [Cppcheck 2.18](https://github.com/danmar/cppcheck/blob/2.18.0/cli/cmdlineparser.cpp#L774-L781)                                                                            | `--file-list=-` reads stdin, one name per line. An empty list alone fails. [Resolution](https://github.com/danmar/cppcheck/blob/2.18.0/cli/cmdlineparser.cpp#L245-L261) can continue if only some paths are missing.                                                                            | Reject an empty list so a failed producer cannot yield a clean check.                      | Directory recursion could check files the publisher left out.                                 |
| [mypy 1.18.2](https://github.com/python/mypy/blob/v1.18.2/mypy/main.py#L482) with [Python 3.13.7 argparse](https://github.com/python/cpython/blob/v3.13.7/Lib/argparse.py) | `@file` expands one argument per line. `@-` opens a file named `-`. A missing argument file fails. An empty file adds no arguments, so [a target is still required](https://github.com/python/mypy/blob/v1.18.2/mypy/main.py#L1452) unless configured.                                          | Fail on an unreadable list because the caller requested specific inputs.                   | Recursive argument expansion would let names starting with `@` load more files.               |

#### How tools handle repeated paths

To reproduce the comparison on macOS, run these commands in an empty directory
with the tools on `PATH`. Each command names a file twice, adds a leading
`./` and names a symlink to the file.

```sh
printf 'debugger;\n' > a.js
ln -s a.js link.js
echo 'export default [{rules:{"no-debugger":"error"}}]' > eslint.config.mjs
echo '{}' > biome.json
rg -H debugger a.js a.js ./a.js link.js
eslint -f json a.js a.js ./a.js link.js
biome lint a.js a.js ./a.js link.js
```

- [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md) 16.0.0
  printed four matches. We follow its treatment of named symlinks because
  each name can select different overrides. We reject checking every argument
  because merging lists would inflate finding counts.
- [ESLint](https://github.com/eslint/eslint/blob/v10.17.0/lib/eslint/eslint-helpers.js)
  10.17.0 returned two absolute paths, `a.js` and `link.js`. We follow its
  handling of exact repeats and leading `./` to avoid duplicate findings.
  We keep the first spelling so callers can match reports to their lists.
  ESLint merged the spellings silently. We warn so callers can spot a
  mismatch between list producers.
- [Biome](https://github.com/biomejs/biome/blob/f634a7c65fa9f28ed701b72ba7e7b95dad245ea1/crates/biome_fs/src/fs/os.rs#L619-L680)
  2.6.11 checked one file. We also check `a.js` and `./a.js` once. We reject
  merging links by target because that could hide a finding that only one
  override produces.

### One type for a checked input

The command line, watch mode, the MCP server, and the language server shall turn
their arguments into [run inputs](../../src/execution/run_input.rs) once. The base
directory is the working directory for the command line and watch mode, and the
workspace root for the servers. Code that handles a run input shall neither read the
working directory nor look for `-`.

- **A file** has an absolute path, a name for messages, and a key for reports and
  baselines. Overrides and project rules use the absolute path. The name is the
  path as given. The key is the same, except that a run with a baseline uses the
  path relative to the working directory. A file that only a file-set rule reports
  wasn't given, so its name and key are relative to the base directory.
- **Standard input** has a name, `-`, and no path. It gets the base rules only,
  even when an override matches a file called `-`. `./-` names that file.

A failure to read the working directory shall fail the command.

Other tools compare as follows. The links are to the revisions that were read.

| Tool                                                                                                                                  | What we follow                                                                                          | Where we differ, and why                                                                                                              |
| ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| [Biome](https://github.com/biomejs/biome/blob/480011558bf1b87f3a16b6df2d4728026ca05d88/crates/biome_cli/src/runner/execution.rs#L191) | A named type, `Stdin`, which the runner creates before it processes any file.                           | Biome reads standard input only with `--stdin-file-path`. Ours needs no path, and reads as Markdown unless `--format` says otherwise. |
| [ESLint](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/eslint/eslint.js#L1158)                   | `lintText` takes the text and an optional path as separate arguments, so no path has a special meaning. | ESLint has `lintFiles` for files. With one input type, files and standard input take the same route through a run.                    |
| [RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/options.rb#L41-L50)            | It resolves standard input once, while it parses options.                                               | RuboCop keeps the text in its options, and later code checks for it there. Our input says what it is.                                 |
| [Ruff](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff/src/lib.rs#L98)                    | One function decides whether the command reads standard input.                                          | Ruff then runs a separate command, `check_stdin`. A second route can drift from the first.                                            |

All four tools let the caller name a path for standard input, so that path-based
configuration applies to it. We don't offer that option. Without one, guessing a
path could apply the wrong overrides.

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

Default text output shall omit producers. `--verbose` shall show producer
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
- Every format shall say why a run is incomplete. Standard error shall name each
  failure, each target outcome, and each input that a rule declared but the host
  couldn't capture. Rules that share a target, status, and reason shall share one
  line.
- `json` shall emit the shared version-4 `RunReport`: top-level `version`,
  `artifacts`, `completion`, `gate`, and `planned` fields, with optional adapter
  details. The CLI shall put `finding_artifacts` first. This array holds the
  zero-based indices of artifacts with visible findings in report order.
  For example, `jq '.artifacts[.finding_artifacts[]] | {path, findings}'`
  selects those records. An empty index says nothing about completion.
  Each artifact shall retain its path, selected and completed checks,
  snapshot, findings, and failures. An artifact shall list in `skipped` the
  `rule` and `reason` for each rule that [can't check it](rules.md#rules-that-cant-check-a-file),
  and shall omit the field when there is none. It shall do the same in `unread`,
  with a `span`, `line`, `column`, and `reason`, for
  [text that prose rules didn't read](prose.md#text-that-isnt-read). Findings shall retain their qualified rule
  IDs, severity, confidence, acceptance state, producer, and evidence fragments.
  Each failure's `extension` field shall name what failed: a qualified rule ID
  contributed by core, a plugin, a callback, or the browser binding, or a bare
  host stage (`input`,
  `output`, `selection`, `comments`, `suppressions`, `implementation`, `fix`, or `baseline`).
  Rule IDs always contain `/`, so the two never collide. A malformed selected
  rule ID shall be a `selection` failure and shall not appear among selected
  checks. Each failure's `status` shall be `failed`, or `inconclusive` when the
  evaluation finished without support for a pass or a finding, such as an unsure
  model. Both leave the rule incomplete. A failure shall include `location`
  (`span`, `line`, and `column`) when the rule reports one, and `detail` for
  the measurements behind an inconclusive status. It shall list in `related` any
  other evidence the rule cites. Text output shall start the
  line with `path:line:column` when a location is known and label the status
  `error` or `inconclusive`. A worker's target outcome and its corresponding
  rule failure shall agree on status. An invalid target in the same response
  shall produce a separate failure without changing the valid outcome.
  Display filters shall project findings without changing completion or gate.
  `command` shall hold the [command's outcome](#command-outcome).
  The former flat version-1 native finding document is replaced by this shared
  contract; no alternate serializer shall remain.
- `sarif` shall emit a SARIF 2.1.0 log with one run. Severity shall map to
  `result.level` (`error`/`warning`/`note`); a reported finding shall be
  `kind: "fail"`. Rules shall be deduplicated into `tool.driver.rules[]` and
  referenced by `ruleIndex` through the same formatter for native and plugin runs.
  Built-in descriptors shall include `shortDescription.text` from the catalog
  trigger and `help.text` containing the trigger, rationale, remedy, and any
  limitations used by
  `rule explain`. Shared runs shall resolve only the `omnicaliber/` owner against the
  catalog; custom and unknown rule IDs shall retain an ID-only descriptor.
  Accepted findings shall not contribute shared-run descriptors.
  `helpUri` shall link each first-party rule to its section of the
  [published rule reference](rules.md#links-to-rule-documentation).
  `help.markdown` shall hold the same documentation as `help.text`, escaped for
  Markdown, and end with that link. Custom and unknown rules shall omit both.
  A finding's `artifactLocation.uri` shall mirror the
  input path argument, so callers shall pass repo-relative paths for GitHub
  code-scanning upload. For whole-artifact evidence, omit `region` and retain the
  evidence in location properties. The empty source span at the start of a
  file is a whole-artifact marker. A source finding's `region` shall carry exact byte offsets
  and the one-based `startLine`; it shall omit the column, because a finding's
  column is a UTF-8 byte column while SARIF columns are character-based. The
  baseline fingerprint shall be carried in `partialFingerprints` so GitHub alert
  tracking matches baseline matching. A model confidence shall populate
  `result.rank` (0–100) and a `properties.confidence` bag. Findings shall appear
  in a deterministic order: artifact path, then source offset, rule, finding code,
  and message. Baseline and SARIF fingerprints shall use the same captured
  evidence digest.
  `invocations[0].toolExecutionNotifications` shall hold each failure and failed
  target outcome at level `error`, each inconclusive outcome at level `warning`,
  and each [skipped rule](rules.md#rules-that-cant-check-a-file) at level `note`.
  [Unread text](prose.md#text-that-isnt-read) shall also be a `note`, with its
  location. The [command's outcome](#command-outcome) shall add to this array, to
  `toolConfigurationNotifications`, and to `executionSuccessful`.
- In every format, `check` shall print one line to standard error for each piece
  of unread text, starting with `path:line:column`.
- In [watch mode](#watch-mode), `json` and `sarif` shall write one complete
  document for each reported cycle.

[ESLint's JSON examples](https://eslint.org/docs/latest/use/formatters/)
keep messages with their files. We add an index to that layout. On a large run the reader can go straight
to the findings without losing the clean files needed to check coverage.
The [CLI test](../../omnicaliber-cli/tests/cli.rs) puts a warning after
a hundred clean files and hides it with a severity filter. It checks
retrieval and filtering. We haven't measured how long review takes.

### Inspect dependencies of a check

`omnicaliber check --dependency-report FILE` shall write a separate report
after a single check, including clean and incomplete results. The destination
must be a new file, separate from inputs and other outputs. The CLI shall
create it after evaluation so it cannot satisfy a missing link. A `.json`
suffix selects JSON. Other names select text. The option conflicts with
`--watch` and `--plan`. Both filters require the report option.

- `--dependency-rule ID` matches the exact rule ID.
- `--dependency-target PATH` matches the path as printed in the run. A
  matching member selects the whole comparison, since another member can
  change its result.

The filters intersect. They shall leave execution, worker and model calls,
findings, acceptance and exit status unchanged. Failure to write the report
is a command error. The host shall use the plan and the recorded run without
reopening inputs or asking a worker to explain itself.

JSON contains an array sorted by `rule` and `target`. A comparison has a
null target. No matches produce an empty array. Each row gives the check's
`complete` flag and distinct `inputs` sorted by role, path, origin, usage,
state and optional input or set name. Completion describes the evaluation.
For workers, `worker_reads: "unknown"` applies even to a successful check.
A Python worker can call `is_file()` on an image without telling the host.

| Role                       | Origin and use                                                                                                                                                                              |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `document`, `worker_input` | The host records the checked document and named sources for evaluation.                                                                                                                     |
| `member`, `unlisted`       | The host records files for comparison and gaps in discovery. Membership alone doesn't add the member's bytes to the rule identity.                                                          |
| `command`                  | The host records paths from the plugin command during identity capture. Their contents count toward the baseline. A program found on `PATH` counts by name only and has no file entry here. |
| `implementation`           | A rule declaration or the fallback determines which helper files count toward the baseline by content.                                                                                      |
| `reference`                | For `omnicaliber/references-exist`, the host reports the local Markdown destination and the resolution or fragment result.                                                                  |
| `lookup`                   | The host records each project-relative path it checked for existence. The project name qualifies the path. Watch mode monitors these paths.                                                 |

For example, suppose `blog/internal-links` lists `links.py` and its sibling
lists `series.py`. Only the first helper contributes to the link rule's
identity. If the link rule omits its list, the fallback takes every helper
that any export still declares, even a disabled one. That includes
`series.py` and loses `links.py` if nobody else lists it. Restarting a worker
can affect both rules. See [rules in one worker](finding-management.md#rules-in-one-worker).

A site route can lead to two lookups, one for a page and another for its
directory index. A path outside the project can fail resolution without
any lookup. Changing a heading can break a fragment while the file still
exists. The report shall distinguish these results. An unresolved
lookup stays unknown. An unreadable input lacks a capture. A member can
have captured bytes and still be incomplete if collection failed. The report
covers these file roles only. It omits model settings, adapter internals,
arbitrary reads and the contents of the project inventory. It shall exclude
source text, messages, credentials, command arguments other than identified
files, and link queries and fragments.

#### How other tools explain dependencies

The open-source [Bazel action query](https://bazel.build/query/aquery)
lets a developer narrow the output to relevant actions and see their inputs.
We follow that grouping and offer text and JSON. We omit its command-line
display because a worker argument can contain a credential.

[Develocity Build Scans](https://docs.gradle.com/develocity/get-started/)
compare task inputs to explain unexpected cache reuse or misses. We follow
the commercial tool's focus on the inputs that affect reuse. We don't
require a second run or an uploaded scan. An author can spot an accidental
fallback on the first clean check.

Mokhov, Mitchell and Peyton Jones distinguish static dependencies from
those discovered during execution in
Build Systems à la Carte.
We keep declarations separate from host observations. We reject using this
report as a verifying trace for skipping work. A private worker read can
change the answer while every reported file stays the same.

### Rule coverage for one run

`--rule-coverage` shall summarize the final check on the requested inputs.
It shall conflict with planning, watch mode and rule queries. A changed-file
run says nothing about other files except where a file-set comparison reads
its declared members. Selection errors that stop the command before a run
still produce only the error.

Include each rule enabled on any input after defaults, explicit settings,
matching overrides and `--rule` selection, even if the host skips it.
Omit disabled rules and rules enabled only by overrides that match nothing,
except for [declared name comparisons](#what-a-selector-matched).
Keep [unmatched override diagnostics](rules.md#overrides-that-match-no-file)
separate. Include enabled file-set rules even when no requested member
triggers them.

JSON shall add a top-level `rule_coverage` object keyed by qualified rule ID.
Read it alongside `completion` and `command`. Each entry shall give a `status`,
distinct `reasons` for skips and empty selections, `advice` (empty when none is needed), and counts
`completed`, `empty`, `incomplete` and `skipped`. Count each artifact once
per rule. Count successful checks on zero eligible targets separately
under `empty`. For other output formats print the summary on standard error,
omitting zero counts. With `--verbose`, print skip details too. Keep all machine-readable skips, failures and findings.

Use the first applicable status for a rule on individual files.

- `incomplete` if any intended check failed or lacks a result, including
  unreadable inputs. Retain counts for other files.
- `unstarted` if no declared name comparison started, or `partial` if
  some started and others did not. Keep the empty path count in either case.
- `unknown` if a worker completed. The host counts completed requests per
  artifact but can't certify which targets the worker examined.
- `checked` if a built-in completed on a document, a selected record or
  string field, or a collection as a whole. A required-field rule checks
  the record even if the field is missing. A collection can itself be empty.
  A document check establishes no particular phrase, branch or model call.
- `empty` if the only completions had no selected records or fields,
  nonempty comment bodies, eligible extracted images after facet filtering,
  sentences for glossary or Unslop checks, or
  [name comparisons](rules.md#scope-and-evidence) for the checked path.
  A selector error still makes the rule incomplete.
- `skipped` if the host skipped every intended check.

For file sets, report `no_members` when no requested member triggered the
rule. Count one comparison as `compared` only with a complete record for
every set and no failures. Otherwise count one `incomplete` comparison.
Membership alone says nothing about which facts the worker used.

For [worker rules](rules.md#how-workers-count-targets), keep the status
above even when the worker reports a count. Each artifact's `worker_targets`
maps rule IDs to reported counts. A file-set record carries its comparison's
count in `worker_targets`. Omit absent claims. Save these records and the
`rule_coverage` summary with `--save-run` even without `--rule-coverage`.

When any check supplies a valid count, the summary row shall include
`worker_targets` with the sum (`examined`), number of claims (`reports`)
and number of explicit zeroes (`zero_reports`). Include claims from partial
checks. Show the same numbers in text alongside the number of completed
and incomplete checks. Exclude skips from that denominator.

For example, three completed checks reporting four, zero and no count
give four reported targets across two of three checks, with one zero.
The total for all three remains unknown. Counts cannot establish that
a finding disappeared because someone fixed it.

The summary shall never run a check or request a judgment. Suppression,
baselines and display filters shall have no effect on coverage. The summary alone
shall change neither gate nor exit code.

We adopt pytest's distinction between empty and successful work and adapt
Semgrep's scan totals to individual rules. We reject a new exit code or
default warning because a hook often supplies a single unrelated file.
An effective profile explains intent. Only execution evidence can distinguish
a clean check from an empty selection. See the
comparison and trials.

#### Require rule coverage

A tutorial check can skip every Markdown file because the worker needs
mapped prose. The frontmatter check still runs, so no file looks unchecked.
The CLI shall mention `--rule` in coverage advice for skipped rules and
file sets without members. Naming a rule already requires an eligible input.
It cannot catch a worker that completes on an empty inventory.

Apply these options to the final check, without changing rule selection.
Reject them with `--plan`, `--watch` or `--cache-access`. An access probe
checks no inputs. Repeat the last two coverage options for different rules.

- `--error-on ineligible-rule` shall report each rule skipped on every
  intended input and each file set with no requested member. Use the coverage
  rows above. Include the skip reasons and advice. A completed check with
  an empty selector had an eligible input. An incomplete check already fails.
  Run on `.` for a repository audit. A focused run audits only its selection.
  Use `--error-on unmatched-override` separately for patterns that match nothing.
- `--require-complete ID` shall require a document rule to record a
  `completed` result for every selected input, including paths where an
  override disables it. Fail on zero inputs, absent rules, skips, empty
  selections or incomplete checks. A worker can complete without reporting
  a count. A file-set comparison cannot attest to per-file completion
  ([ADR 0064](../decisions/0064-worker-rules-over-file-sets.md)).
- `--min-worker-targets ID=N` shall require a worker rule to report at
  least N targets in total. Require a positive integer. A missing count
  supplies no evidence. In the example above, four meets a minimum of four
  despite the missing count. Distinguish no reports from an explicit zero.
  A cached decision can satisfy both requirements without a provider call.

On failure, print the rule, reason and remedy on standard error and emit a
`rule_coverage` command error with the rule ID and requirement
(`eligible_input`, `complete` or `worker_targets`). Exit 2 and preserve
findings and evaluation errors. Keep the finding gate and coverage status
unchanged. Only `--rule-coverage` requests the full summary in the check report.

[pre-commit](https://pre-commit.com/#meta-hooks) separates its repository
audit from ordinary hook skips. We follow that split. Even a single default
summary on a root scan would flag optional formats such as audio in a
text-only project. [ESLint](https://eslint.org/docs/latest/use/command-line-interface#--no-warn-ignored)
lets hooks suppress ignored-file warnings under a warning limit. A file
warning misses the tutorial case on both staged files and a full scan.
[Snyk Test](https://docs.snyk.io/developer-tools/snyk-cli/commands/test)
uses exit 3 when no project qualifies. Here another rule can succeed in
either run, so use the existing command failure with a rule ID.

[ArchUnit](https://www.archunit.org/userguide/html/000_Index.html#_fail_rules_on_empty_should)
rejects empty class selections by default and allows per-rule exceptions.
We adapt its per-rule control. A hook can legitimately see no commands,
while the job that generates the command inventory can require one.
[Beer and colleagues](https://research.ibm.com/publications/efficient-detection-of-vacuity-in-temporal-model-checking)
show how a valid temporal formula can hide a condition that never arises.
This motivates asking for evidence that a check ran. Their work gives no
threshold for lint jobs, and none of these comparisons establishes that
a worker counted the intended targets.

#### What a selector matched

Run `omnicaliber check --rule-coverage a.md` to see which selectors ran.
JSON artifacts retain `target_selections` even without the flag. The coverage
row and the plan show totals under the same key. Each entry identifies the
rule, selector, configuration digest and `require_match` setting. Text uses
the first twelve characters of the digest to distinguish overrides. Omit counts
for selectors that failed or never ran. Keep successful counts when later
work fails.

- For [name comparisons](rules.md#scope-and-evidence), show the file or pattern and
  count distinct names across all members on each side. Count the pair
  once even when several files trigger it. The comparison can finish with zero names.
- For workflow pins, count matching action steps per pin across YAML
  inputs with the same options. A missing input fails its step even
  when the action count is positive.
- For [sentence filters](decisions.md#sentence-selection-across-files), show
  selected, excluded and suppressed sentences for each configuration and
  each enabled detector. Count the artifact as `empty` when no sentence
  qualified. A selected sentence with a negative judgment counts as checked.

In text, label path counts separately from comparison results. Group each
comparison by its index and configuration. Report whether it finished and
give each side its own line with the selector, source path or pattern and
distinct name count. If extraction fails, show the side with its count
unavailable. Zero would imply a successful extraction. A failure in one
comparison shall leave completed comparisons visible. Summarize paths
outside all comparison patterns with one count. When every path falls
outside the patterns, explain how to trigger a comparison. Give each
sentence selector its own line too.

Read name comparisons from the base configuration and every override
[before selecting inputs](rules.md#scope-and-evidence). Include a coverage
row even if no input selected the rule. Match each comparison's index and
configuration digest against both selection counts and extraction
failures. List each pair without either kind of evidence as `unstarted`
with both paths or patterns. JSON and saved coverage put these entries
in `unstarted_comparisons` with `index`, `configuration`, `left` and `right`.
Omit the field when empty. Label execution completion separately from
the count of unstarted comparisons in the text header. A staged check
may intentionally cover only one pair. Leave the exit status unchanged
unless the caller passes `--error-on unstarted-comparison`. Then report
each gap as a discovery error, retain findings and exit 2. Include both
paths and advice about exclusions and overrides in command notifications.
Also [audit paths](rules.md#audit-configured-paths) for every declaration,
even if disabled. The path audit alone cannot detect two existing files
that discovery skipped. Reject this
audit in watch mode, where each update may select only changed files.
A failed extraction counts as an attempt and already fails the check.

Run `omnicaliber check --error-on unstarted-comparison --rule-coverage .`
in CI independently of staged filenames. A deletion can leave the hook
with no batch. As [GitHub documents](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks),
path filters can leave a required workflow pending. Run the job on every
change and let the CLI identify the missing pair. We follow
[Codecov's failure option for absent reports](https://docs.codecov.com/docs/commit-status)
at the level of each comparison. Accepting one report for the whole run
would let a passing pair hide a disabled one.

Adapt [coverage.py's source inventory](https://coverage.readthedocs.io/en/latest/source.html)
for unexecuted files. Its [collector](https://github.com/nedbat/coveragepy/blob/92a2af54e6bc948a9c536bd9b12bab70fb055904/coverage/control.py)
can enumerate source files after measurement. Here even a deleted path
must remain visible, so use declarations instead of a filesystem walk.
Like [coverage.py](https://coverage.readthedocs.io/en/latest/config.html#report-fail-under),
let CI set a gate independently of reporting. Skip the small-change
exemption that [SonarQube Cloud](https://docs.sonarsource.com/sonarqube-cloud/managing-your-projects/project-analysis/changing-quality-gate)
offers for coverage. A single line can change the runtime. Research on
[vacuous satisfaction](https://www.cs.toronto.edu/~chechik/pubs/acl11.pdf)
explains why a property can hold when its trigger never occurs. It cannot
tell whether a developer intended to omit a particular file.

[JaCoCo](https://www.jacoco.org/jacoco/trunk/doc/counters.html) reports
missed branches even on a line that ran. Likewise, show which comparisons
a checked rule missed. A percentage would hide the two paths a user needs
to rerun the check. [Inozemtseva and Holmes](https://www.cs.ubc.ca/~rtholmes/papers/icse_2014_inozemtseva.pdf)
found that test coverage alone predicted fault detection poorly. Their
study supports using gaps to guide investigation. It did not measure
lint coverage or establish a threshold for failing partial checks.

Show a failed match requirement once per rule, configuration and selector
in text. Cite the side's path or pattern even when a peer triggered the
check. Identify a sentence minimum as a run-wide check. Keep every failure
on its original artifact in JSON. Show the failure's `stop.status` next to
the diagnostic so a policy author can assert `"failed"` even when the case
says `INCOMPLETE`.

[pytest](https://docs.pytest.org/en/stable/how-to/output.html) separates
its short test summary from individual failures. We follow that distinction
but keep both sides together because a count on one side only makes sense
alongside its peer. Listing every unrelated path would obscure those counts.
Like [Sentry](https://docs.sentry.io/concepts/data-management/event-grouping/),
we group repeated events by identity. A path alone would merge distinct
selectors, and a triggering file can differ from the source of the failure.

Barik and colleagues
studied how students explain compiler errors. We apply their idea of showing
the evidence behind an error by naming the source and giving the assertion
value directly. The run status alone cannot tell authors which stop to
assert. The study examined IDE annotations. None of these sources tests
this terminal layout or measures its effect on policy authors.

Use `require_match` where an empty selection would invalidate the check.
Like [structured selectors](structured.md), an unmet requirement makes the
check incomplete and exits 2. Keep independent findings. A difference alone
can exit 1. Without a requirement a successful empty selection can exit 0.

[ArchUnit](https://www.archunit.org/userguide/html/000_Index.html)
fails an empty class selection by default to catch stale package names.
Keep its per-rule choice but allow empty sets by default because two empty
registries can agree. [dbt](https://docs.getdbt.com/reference/global-configs/warnings)
can promote a no-nodes warning to an error. A single switch for every
selector would also reject optional lists. Put the requirement next to
the selector, as structured input already does. A structured record check
can finish cleanly on a matching record or report `empty` for a valid empty
list. A skip supplies neither result and a parse error remains incomplete.

A worker can report zero targets, omit its count or report a positive count
with no findings. All three leave completed worker coverage `unknown` because
the host cannot verify the claim. A failed request remains incomplete.
An unmatched override never selected a rule. Keep its separate
`--error-on unmatched-override` audit. Likewise,
`--error-on missing-comparison-file` checks paths even outside the requested
files. Neither audit can tell whether a pattern still matches. A failed
read during comparison supplies no count for the missing side.

### Reference findings in JSON

For `omnicaliber/references-exist`, `reference_type` shall name the
[configured type](references.md#reference-types-in-findings) that matched.
The reporter shall omit the field when no configured type applies, including
for ordinary Markdown links and images. The same fields appear under
`properties.finding` in SARIF.

For example, these selected fields from `artifacts[].findings[]` show why a
reference failed and where the pattern matched in a file starting with
`gone.md`.

```json
{
  "rule_id": "omnicaliber/references-exist",
  "reference_type": "repo-file",
  "finding_code": "missing",
  "fragments": [{ "excerpt": "gone.md", "span": { "start": 0, "end": 7 } }]
}
```

The [comparison with other tools](references.md#how-other-tools-record-the-source-of-a-match)
explains why the type travels with each finding. A consumer can group all
missing targets by `finding_code` and still tell which pattern matched each one.

### Command outcome

The `gate` describes only the checks, so a command can fail while its gate is
`clean`. A consumer that keeps the report and loses the exit status and standard
error shall still learn that the command failed, and why.

The JSON report from `check` shall carry a `command` object with two fields:

- `outcome` shall be `failed` when the gate is `error` or a notification has level
  `error`, and `succeeded` otherwise. Exit status 2 shall follow from `failed`.
  Blocking findings exit 1 and are a success, because the command did its work.
- `notifications` shall list each condition that belongs to the command instead of
  a file. Each shall have a `level` (`error` or `warning`), a `kind`, and a
  one-line `message`. The array shall be empty when there are none.

| `kind`                   | Level                                                        | Other fields                               | SARIF array                      |
| ------------------------ | ------------------------------------------------------------ | ------------------------------------------ | -------------------------------- |
| `unmatched_override`     | `error` with `--error-on unmatched-override`, else `warning` | `override`, `applies`, `pattern`, `reason` | `toolConfigurationNotifications` |
| `no_applicable_rule`     | `warning`                                                    | `path`                                     | `toolExecutionNotifications`     |
| `redundant_path`         | `warning`                                                    | `path`, `alternate`                        | `toolExecutionNotifications`     |
| `skipped_symlink`        | `error` with `--error-on skipped-symlink`, else `warning`    | `path`, `reason`                           | `toolExecutionNotifications`     |
| `rule_coverage`          | `error`                                                      | `rule`, `requirement`                      | `toolExecutionNotifications`     |
| `discovery_error`        | `error`                                                      | None                                       | `toolExecutionNotifications`     |
| `interrupted`            | `error`                                                      | None                                       | `toolExecutionNotifications`     |
| `baseline_not_generated` | `error`                                                      | None                                       | `toolExecutionNotifications`     |

For `redundant_path`, `path` is the first list entry for the path and
`alternate` is the first different spelling.

Each `discovery_error` message shall name the path and give the traversal or comparison path error.
If another argument matched no files, the report shall include a separate
`discovery_error` for that argument so neither error hides the other.
When a walk matches only skipped links, keep its empty-match error alongside
the link notifications.

Each [unmatched pattern](rules.md#overrides-that-match-no-file) shall have its own
notification. `override` is the position in `overrides`, counted from zero.
`applies` says whether the override still applies through another pattern.
`interrupted` is needed because every check can finish after Ctrl-C, which leaves
`completion` as `complete`.

In SARIF, the notification's `descriptor.id` shall be the `kind`, and `properties`
shall hold the other fields. `executionSuccessful` shall be true only when the run
is complete and the command didn't fail.

Some output has no `command`:

- SDK, browser, and MCP reports, because no command made them.
- [Watch mode](#watch-mode) documents, because a cycle has no exit status.
- `--plan`, which prints a cost estimate instead of a run report. Standard error
  still names each unmatched pattern.

A configured reporter shall receive `command`. If that reporter fails, `check`
falls back to text, so no JSON or SARIF document exists to show the failure. The
report also can't show a failure to write the baseline or accounting file, because
`check` writes those files after the report. A command that fails before it checks
any file writes no document. Standard error names all of these.

`command` is a new field, so the report stays at version 4. Only a renamed field or
a changed type raises the version ([ADR 0032](../decisions/0032-machine-readable-output.md)).

#### Reading a saved report

In CI, use the exit status. Exit 2 means the command failed, even with a
clean gate. In saved JSON from a single check, look for `failed` in
`command.outcome`. A dashboard shall keep findings from every artifact and
show command notifications alongside artifact failures.

In the [worked examples](../../docs-site/src/content/docs/reference/command-line.md#read-a-json-report-in-ci),
both commands with a missing path exit 2. With `--error-on skipped-symlink`,
the glob skips a broken link before evaluation. The one file selected passes,
so `completion` is `complete` and `gate` is `clean`. Naming the missing file
in `--files-from` makes it an input. Its failure leaves evaluation `partial`
and the gate reports `error`.

In Rust, `RunReport::command()` returns an optional `CommandReport`.
Use its `outcome()` and `notifications()` when present. A false
`command_failed()` covers both success and absence. A consumer that needs to
distinguish them must keep the option.

The Rust SDK builds reports in memory. The [Python and JavaScript SDKs](bindings.md)
decode native binding results. None parses CLI output. Adding a command
helper to those bindings would suggest they know how a process exited.
Their callers need the check gate, completion and any baseline error.
A type for a reader that accepts both CLI and SDK reports would need an
optional `command` with a required outcome and notification list when present.

[SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html)
section 3.14.11 allows a run to omit `invocations`. We allow the same
absence for library reports but require `command` in single-check CLI JSON.
Otherwise a saved report can hide the symlink failure.

- [Snyk test](https://docs.snyk.io/developer-tools/snyk-cli/commands/test)
  supports JSON and separates vulnerabilities (exit 1) from failure (exit 2).
  We follow that split. Its `--fail-fast` option stops at the first project
  error. We keep checking readable files so a missing path can't hide findings.
- From the repository root, `rg --json '^# ' AGENTS.md missing-851.md`
  with [ripgrep](https://github.com/BurntSushi/ripgrep) 16.0.0 prints matches
  for `AGENTS.md` and exits 2 when the second file is absent. We keep results
  on failure too, so a bad path can't hide findings. Ripgrep reports the
  missing file only on standard error. We include failures in JSON because
  a dashboard may have only the saved report.
- [ESLint](https://eslint.org/docs/latest/use/command-line-interface#exit-codes)
  uses exit 1 for blocking lint results and exit 2 for configuration or
  internal errors. We use that split so CI can tell a blocked change from
  a failed check. Its
  [JSON formatter](https://eslint.org/docs/latest/use/formatters/#json)
  returns an array of file results. We include a separate `command` object
  because a skipped link has no file result to hold the error.
- Beyer, Löwe and Wendler's BenchExec research
  concerns measured process runs. Its [result handling](https://github.com/sosy-lab/benchexec/blob/main/benchexec/model.py#L1153-L1224)
  gives a timeout priority over a tool verdict. We likewise give execution
  failures priority. A single benchmark status would lose the distinction
  between a failed scan and a clean gate. The paper and implementation cover
  launched tools and give no rule for an SDK report without a process.

#### Command outcomes in other tools

We ran these tools on 2026-12-13, except for the SARIF standard.

| Tool                                                                                                           | Behavior                                                                                                                                                                                                                                                           | What we follow                                                                                          | What we don't follow, and why                                                                                                                                                 |
| -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html), sections 3.20.9-3.20.22 | Puts conditions for the people who configure a tool in `toolConfigurationNotifications`, and runtime conditions in `toolExecutionNotifications`. An `error` in either array means that the run failed. `executionSuccessful` can be true with a nonzero exit code. | Both arrays, the meaning of `error`, and success for a run that only has findings                       | `exitCode`, which the standard recommends. `executionSuccessful` and the run's `gate` already separate the exit codes, and a later failed write would make all of them wrong. |
| Knip 6.56.0                                                                                                    | With `--reporter json`, prints no configuration hints in the report or on standard error. With `--treat-config-hints-as-errors` it then exits 1 and gives no reason.                                                                                               | Nothing                                                                                                 | The silence. It is the problem that this section prevents.                                                                                                                    |
| ESLint 10.17.0, with `@microsoft/eslint-formatter-sarif` 3.1.0                                                 | When `--max-warnings` fails the command, only standard error says so. The JSON is an array of files, and the SARIF has no `invocations`.                                                                                                                           | Exit 1 for successful linting with blocking findings                                                    | An array of files as the whole document, because it has no place for a fact about the command.                                                                                |
| Ruff 0.17.7                                                                                                    | Writes no `invocations` in SARIF, even for a file that it can't parse.                                                                                                                                                                                             | Nothing                                                                                                 | Leaving out `invocations`, for the same reason.                                                                                                                               |
| golangci-lint 2.5.0                                                                                            | When `warn-unused` is true, lists an unused exclusion in the JSON report's `Report.Warnings`, apart from `Issues`. Each entry has a tag and text. The SARIF report leaves it out.                                                                                  | A list beside the findings                                                                              | Text as the only detail, because a consumer would have to parse the pattern out of it. Leaving it out of SARIF.                                                               |
| PHPStan 2.4.0                                                                                                  | Reports an unmatched ignore pattern as an error in the configuration file, with the identifier `ignore.unmatched`. It exits 1.                                                                                                                                     | A stable identifier for the condition                                                                   | Reporting it as a finding. A baseline could then accept it, and `gate` would no longer describe only the checks.                                                              |
| Semgrep 1.188.0                                                                                                | Lists a rule that it can't parse in a top-level JSON `errors` array, with a level and a type, and as a SARIF notification. It exits 2, but SARIF still says `executionSuccessful: true`.                                                                           | One list for conditions that belong to the command, with a level and type, and the type as `descriptor` | `executionSuccessful: true` beside an `error`, which contradicts the standard. JSON without an outcome, because a consumer would have to know which levels fail the command.  |

[Report types](../../src/execution/run_results.rs),
[unmatched-override tests](../../omnicaliber-cli/tests/unmatched_overrides.rs), and
[interruption tests](../../omnicaliber-cli/tests/plugins.rs) cover this section.

## GitHub CLI installation

[`github/setup`](../../github/setup/action.yml) shall accept an exact numeric
`major.minor.patch` version independently of the action commit. It shall fetch
the matching public release at tag `v<version>` for Linux x86-64 or ARM64,
Apple silicon macOS or Windows x86-64. Unsupported runners, invalid versions
and unavailable assets shall fail without a fallback.

The [installer](../../github/setup/install.py) shall require one exact archive
entry in `SHA256SUMS` and verify its SHA-256 digest before extraction. It shall
write the executable under `RUNNER_TEMP` before appending its directory to
`GITHUB_PATH`. Setup requires no write permissions on the repository, reporting
action or cache. [Installer tests](../../github/setup/install_tests.py) cover
target selection and failure cases.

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

## Focused override checks

By default a focused check makes no claim about unused overrides.
With `--error-on unmatched-override` and overrides to check, walk the
configuration directory once for paths unless the inputs already cover it.
Use normal discovery filters and include explicit inputs and the members
of selected file-set rules, even those idle for this batch. Keep inventory
paths out of evaluation, fixing and coverage. With `--verbose`, print the
number of paths in the extra walk before combining them with inputs.
Even a single staged file can incur a full directory scan per batch.
A run that covers the configuration directory reuses its discovery.
Watch mode skips this check and rejects the option.

For example, with an override for `docs/guide.md` and a clean README,
`omnicaliber check --error-on unmatched-override README.md` shall exit 0
while the guide is discoverable and 2 after its removal. Only the README
is a lint or fix target.

Merge skipped symlinks from both walks,
count each path once and omit explicitly selected links. A required file
pattern with a verified empty match still fails its rule but leaves independent
override checks intact. A stale pattern can still require the
[search for skipped files](rules.md#overrides-that-match-no-file).

A traversal failure or incomplete member inventory suppresses stale
pattern claims. Keep findings from valid inputs. Exit 2 and report
`discovery_error`. With complete evidence, a stale pattern gives exit 2
and `unmatched_override`. Both use the usual [notifications](#command-outcome).

[Ruff #9585](https://github.com/astral-sh/ruff/issues/9585) reports that
pre-commit passed an excluded nested configuration to Ruff. We follow
[Ruff's hook practice](https://docs.astral.sh/ruff/settings/#force-exclude)
and force project exclusions on staged names. Otherwise passing a file
explicitly could make an excluded path count only in the hook.

[clang-tidy-diff](https://clang.llvm.org/extra/clang-tidy/#running-clang-tidy-on-diff)
filters diagnostics after analyzing whole files. Applying that model across
our project would spend time evaluating unrelated files and could expose
them to fixes. We need the wider set of paths only to establish absence.
The extra walk therefore supplies names and reports its own errors.

On an Apple silicon Mac, a local unoptimized build checked one staged path
among 1,000 Markdown files. A single override matched an unchanged file.
The median CLI time was 45.4 ms without the option and 49.1 ms with it
(11 runs each, alternating order after one warmup each, `--verbose`,
`--no-env-file`, `--pre-commit` and `--force-exclude`). The extra walk
listed 1,000 paths. These timings exclude Git and pre-commit startup.

### How other tools select files

Follow [Ruff](https://docs.astral.sh/ruff/configuration/#python-file-discovery)
on explicit inputs and `--force-exclude`. A named settings file still
has to be readable. Adapt [ESLint's configuration patterns](https://eslint.org/docs/latest/use/configure/configuration-files#specifying-files-and-ignores)
to a request for one rule. A path outside the article override can skip
that rule, but a request that checks no articles must fail.

[SonarQube Server](https://docs.sonarsource.com/sonarqube-server/2025.1/analyzing-source-code/incremental-analysis/introduction)
can skip unchanged files for independent analyses. Apply that distinction
to a hook. Checking the staged article can be local, while proving that
no path matches an override needs unchanged names too.
[Ekstazi](https://users.ece.utexas.edu/~gligoric/papers/GligoricETAL15Ekstazi.pdf)
tracks file dependencies to select affected tests. Prior reads alone
would miss a new match. Defer caching until we can invalidate listings
on additions, removals and ignore changes. Neither source measures this
hook or specifies how to report an incomplete override inventory.

## Pre-commit hook

[`.pre-commit-hooks.yaml`](../../.pre-commit-hooks.yaml) shall define one hook,
`omnicaliber`, for projects that use [pre-commit](https://pre-commit.com/).

- The hook shall run `omnicaliber check --force-exclude --pre-commit` on the
  paths that pre-commit passes. Keep `--` last in custom arguments.
  To replace a second hook that checks unused overrides, set
  `args: ["--error-on", "unmatched-override", "--"]` on the staged hook.
  The inventory sees the working tree that pre-commit presents to each batch.
  A deletion alone may start no batch. Keep a full check in CI.
- When those paths include the root `omnicaliber.json5` or `omnicaliber.json`,
  the CLI shall expand that path to the project directory. Discovery shall
  select the text formats below and respect ignore files and exclusions.
  Other paths in the batch remain explicit inputs. The CLI shall skip
  `--fix` for that batch and explain why on stderr. An invalid configuration
  shall fail the hook even when no document changed.
- For each explicit directory, including `.`, report a discovery error, name
  the path and suggest `omnicaliber check --force-exclude .`. Keep
  `--error-on unmatched-override` in the suggested command when present.
  Exit 2 and retain findings from valid files. Only the CLI can supply
  the project directory when it expands a staged root configuration.
- Treat each other name literally, including `-`, `--fix` and glob characters.
  Use `types: []` and `types_or: [file, symlink]`. Pass the original paths to
  [file-set selection](rules.md#staged-members) before ordinary filtering.
  A missing path fails discovery alongside any surviving findings.
- It shall use `language: system`, which runs the `omnicaliber` on `PATH`. The
  hook's `rev` therefore selects the hook definition and not the CLI version. A
  missing program fails the hook. pre-commit 4.4 renamed this language to
  `unsupported` and plans to deprecate `system`. We keep `system` because earlier
  versions accept only that name.
- Apply `--force-exclude` to ordinary checks and incoming links. Ordinary
  checks take regular files with default text extensions, including hidden
  files. Skip other JSON5 and binary formats. An explicit format overrides
  the extension filter. Never walk a staged directory link.
- Also accept a staged regular file when a selected rule declares its
  [exact text path](rules.md#exact-text-inputs) after path overrides.
  Apply `--force-exclude` as for other explicit files. Staging only
  `.env.example`, `.slugignore` or `names.txt` shall trigger a configured
  `name-sets` comparison with its unchanged peer. Matching names pass,
  differences fail with exit 1 and unreadable evidence fails with exit 2.
  Keep unrelated unknown files and undeclared plain text out of the hook.
  This exception does not expand directory discovery.
- It shall set `require_serial`, so one commit runs as few processes as
  possible. Each process already checks files in parallel and has its own limit
  on model requests.

[Pre-commit](https://github.com/pre-commit/pre-commit/blob/v4.7.0/pre_commit/git.py)
can pass additions, edits and rename destinations. Only those paths trigger
checks. A deletion or rename source can be absent. Run a full check in CI
to catch dangling links. Reading a second diff would disagree with
`--files`. Starting the CLI on unrelated edits costs time but avoids
duplicating set globs in a second pattern language.

Follow [pre-commit's type filters](https://pre-commit.com/#filtering-files-with-types)
for the broadest inputs the CLI can use. Clear the default file requirement
because it would reject a broken link before the CLI could report it.
Avoid [Lefthook-style glob filters](https://lefthook.dev/configuration/glob/)
at dispatch. They save a launch on unrelated edits, but adding
`service.pin` to a set would require a second edit. Generating a filename
regex has the same risk when the generated file goes stale. A project
that adds its own `files` or `exclude` filter accepts that gap.

[GitHub Actions path filters](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onpushpull_requestpull_request_targetpathspaths-ignore)
let one matching change trigger a workflow. We use the same trigger for
either side of a comparison. We avoid a separate filter list because it
can fall behind the rule configuration. Like
[Semgrep's diff-aware scans](https://docs.semgrep.dev/semgrep-ci/sample-ci-configs),
we limit what starts work. Restricting evidence to changed files would
hide a name missing from the unchanged side.

The Make example in
Build Systems à la Carte, section 2.1
uses declared dependencies and modification times. We use the declared
paths, but pre-commit already tells us which files to check. Comparing
timestamps could skip a path the caller explicitly requested. These
sources don't measure hook latency or missed comparisons for this case.

A full check on every commit would also run unrelated workers. Reserve
that cost for CI. A project that needs it locally can use a separate
`omnicaliber check .` hook with `always_run: true` and
`pass_filenames: false`. The stock hook treats globs as literal names.

[Prettier](https://prettier.io/docs/cli#file-patterns) accepts mixed files
and directories and skips symbolic links during expansion. We follow its
link policy for discovery. We reserve recursive expansion for ordinary
`check` because a directory in a staged batch could let `--fix` rewrite
unchanged files. Like [IntelliJ IDEA](https://www.jetbrains.com/help/idea/command-line-code-inspector.html#options),
we distinguish changes from a directory scope. We reuse the ordinary
command for directories because [pre-commit](https://pre-commit.com/#pass_filenames)
already lets a hook turn off filename passing.

The CLI checks the arguments itself because custom hook arguments can
bypass pre-commit's file filters. This applies the reasoning in
[End-to-End Arguments in System Design](https://web.mit.edu/Saltzer/www/publications/endtoend/endtoend.pdf)
by analogy. The paper studies system reliability. Neither it nor the tool
manuals measure how often a hook silently skips directories or whether
users prefer rejection to recursion.

### Search for referring files

When sync can run, search the checkout once for incoming value directives.
Use directory discovery, including hidden and untracked files, ignore files,
exclusions and each candidate's policy. Skip stdin alone. Match literal
names, in-tree destinations and symlinks along the path before choosing
the target provider. Keep the provider and bounded reads of the directive's
own path. See [incoming value directives](rules.md#incoming-value-directives).

Repeat the search on watch refresh, including after empty and failed scans.
Observe selected referrers. Report listing, ignore, read and resolution
errors with the surviving results and exit 2. With either baseline option,
reject a selected outside-directory referrer before checking any files.

For example, suppose an outer repository ignores `*.py` and an independent
repository inside it tracks `limit.py`, which refers to `setting.json`.
Checking just `setting.json`, including with `--pre-commit`, must report a
mismatch at `limit.py`. A matching rule in the inner `.gitignore` excludes
that source unless the caller passes `--no-ignore`.

We use [ripgrep’s ignore walker](https://docs.rs/ignore/latest/ignore/struct.WalkBuilder.html#method.require_git)
with repository detection inside Git. Disabling it everywhere lets an
unrelated checkout hide a mismatch. Requiring Git everywhere would lose
the filters in a source archive. Unlike [Git](https://git-scm.com/docs/gitignore),
we match paths without consulting the index so the same local patterns
work before and after staging.

Like [SonarQube Cloud](https://docs.sonarsource.com/sonarqube-cloud/managing-your-projects/project-analysis/setting-analysis-scope/other-adjustments),
we honor source control exclusions by default and let callers disable them.
Its documentation leaves nested repositories unspecified.
[Rothermel and Harrold](https://doi.org/10.1145/248233.248262) study how
to select regression tests without missing tests that could reveal a change.
We apply that goal to eligible referrers by searching beyond the staged
names. Their analysis concerns program changes and gives no rule for
where ignore inheritance should stop.

### Reusing dependency discovery

The CLI has no continuous change feed. Like Git after a gap in monitoring,
it enumerates eligible files again. Staged names alone miss untracked
referrers. Within a scan, prepare the rules once per ordered combination
of matching overrides. Report a failed selection for every affected path.
Discard those results at the end of the scan.

Recheck the literal marker on every eligible source and use a digest of
marked bytes, path, format and provider version to reuse parsed links.
Resolve aliases again and recollect selected sets. Publish the worktree
index atomically after complete discovery. Ignore missing, incompatible or
corrupt entries. Use `--no-cache` to compare with a fresh scan.

### Comparable hooks

These hook definitions were reviewed on 2026-12-11, and uv and shellcheck-py on
2026-12-14.

| Hook                                                                                           | What it does                                                                                                                             | What we follow                                                                    | What we don't follow, and why                                                                                                                                                                                                                                                                                                                                    |
| ---------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://github.com/astral-sh/ruff-pre-commit/blob/main/.pre-commit-hooks.yaml)          | Puts `--force-exclude` in `entry`, sets `require_serial`, and installs a prebuilt PyPI package from a separate hook repository           | The flag in `entry`, so a project that sets `args` keeps it, and `require_serial` | The PyPI package. We publish none yet, so [our separate repository](#hook-that-installs-the-cli) downloads the GitHub release.                                                                                                                                                                                                                                   |
| [uv](https://github.com/astral-sh/uv-pre-commit/blob/main/.pre-commit-hooks.yaml)              | Installs an exact version of the PyPI package from a separate repository                                                                 | The separate repository, with tags that match the program's versions              | The PyPI package, as for Ruff                                                                                                                                                                                                                                                                                                                                    |
| [shellcheck-py](https://github.com/shellcheck-py/shellcheck-py/blob/main/setup.cfg)            | Downloads the ShellCheck release with setuptools-download and pinned hashes, from a separate repository                                  | The whole design, including a fourth version number for a fix to the package      | Publishing the package to PyPI too                                                                                                                                                                                                                                                                                                                               |
| [typos](https://github.com/crate-ci/typos/blob/master/.pre-commit-hooks.yaml)                  | Puts `--force-exclude` and `--write-changes` in `args`. Offers PyPI, Docker, and Rust source installs                                    | Passing the flag                                                                  | The flag in `args`, which a project's own `args` would replace. `--write-changes`, because a hook that edits files is a choice for each project; add `--fix` to `args` for it. A `language: rust` install runs `cargo install --path .` at the repository root. Our root package is a library, so that installs no program, and a full build would take minutes. |
| [Black](https://github.com/psf/black/blob/main/.pre-commit-hooks.yaml)                         | Passes no exclusion flag, so each project adds `--force-exclude` or pre-commit's `exclude`                                               | `require_serial`                                                                  | Leaving exclusion to each project. Excluded files would be checked until someone noticed.                                                                                                                                                                                                                                                                        |
| [ESLint mirror](https://github.com/pre-commit/mirrors-eslint/blob/main/.pre-commit-hooks.yaml) | Installs from npm. Passes no `--no-warn-ignored`. Runs several processes at once                                                         | Nothing                                                                           | Several processes at once would multiply the limit on model requests.                                                                                                                                                                                                                                                                                            |
| [Biome](https://github.com/biomejs/pre-commit/blob/main/.pre-commit-hooks.yaml)                | Selects extensions in the manifest.                                                                                                      | Skip unsupported ordinary checks.                                                 | Filtering before set selection would hide lockfiles.                                                                                                                                                                                                                                                                                                             |
| [lychee](https://github.com/lycheeverse/lychee/blob/master/.pre-commit-hooks.yaml)             | Offers a script that downloads a release, a Docker image, and `lychee-system`, which uses the program on `PATH`                          | The program on `PATH`                                                             | The download script, which pins no hash and needs Bash. [Our separate repository](#hook-that-installs-the-cli) pins one. The `-system` suffix, because each repository has one hook, and its URL tells them apart.                                                                                                                                               |
| [Gitleaks](https://github.com/gitleaks/gitleaks/blob/master/.pre-commit-hooks.yaml)            | `gitleaks` and `gitleaks-docker` pass no file names and read the staged changes themselves. `gitleaks-system` uses the program on `PATH` | The program on `PATH`                                                             | Reading the staged changes. Pre-commit already selects the changed files and sets unstaged changes aside.                                                                                                                                                                                                                                                        |

### Hook that installs the CLI

[`omnicaliber/omnicaliber-pre-commit`](https://github.com/omnicaliber/omnicaliber-pre-commit)
shall publish the same hook with `language: python`, so that `rev` selects the CLI
version. Its Python package contains no OmniCaliber source. When pre-commit or uv
builds it, setuptools-download fetches the CLI archive from the GitHub release.

- The package shall pin the SHA-256 hash of each release archive. A wrong hash, or
  an operating system or processor without an archive, shall fail the installation.
  The package doesn't check the C library, so on Alpine Linux it installs a CLI that
  can't start.
- Its tags shall match CLI versions. A fix to the package alone adds a fourth
  number, such as `v0.3.0.1`. That isn't a semantic version, but the tag names a
  Python package, and Python and Dependabot both sort it after `0.3.0`. The
  alternatives are worse: in semantic versioning `0.3.0-1` is older than `0.3.0`
  and `0.3.0+1` is equal to it. Dependabot skips the first as a prerelease and can't
  parse the second. The package shall have no tags for release candidates, because
  `pre-commit autoupdate` would select them.
- The hook's fields other than `language` shall match this repository's hook at
  the same CLI version. Its CI shall compare them.
- Its CI shall install the CLI with pre-commit and uv on every release platform and
  check the version that the CLI reports.

It is a separate repository for two reasons. A tagged commit can't contain the
hashes of archives that are built from it. Pre-commit also installs the package at
the root of a hook's repository, and ours is the Python library, which compiles
Rust and has no `omnicaliber` command. Publishing to PyPI would remove only the first
reason.

The hook on `PATH` stays for people who build the CLI or manage its version with
another tool.

## Describe the effective ruleset

`omnicaliber describe [FILE...]` shall report the effective ruleset for the
given files or globs: for each resolved path, the rules that would run against
it with configuration resolved to effective values. It shall make the [plan](#the-plan) that
a check makes, with the same severity and confidence policy, reading no artifacts, requesting no
credentials, calling no model, and spending no budget
([ADR 0024](../decisions/0024-describe-effective-ruleset.md)). This surface is
for agents: reading it before writing content keeps agent guidance from drifting
from what is enforced.

- With no path it shall report the repository default set (base rules, no path
  overrides). Given paths shall be expanded like check inputs (directories and
  globs traversed with ignore handling, literal paths passed through), so a
  literal path that does not yet exist shall still be described, serving the
  read-the-rules-before-writing case. For file-set membership, treat missing
  literal inputs as proposed files. Apply the same set patterns, exclusions
  and Git ignore rules as for existing files. This projection shall neither
  create files nor supply members to a lint run.
  Because it inspects paths rather than
  content, `-` (stdin) shall be rejected with exit status 2. `--rule ID` shall
  restrict the reported rules; `--no-ignore` shall apply to discovery as it does
  for a check. Rules that [can't check a file](rules.md#rules-that-cant-check-a-file)
  shall be left out of its entry and summarized on standard error. It shall report
  [overrides that match no file](rules.md#overrides-that-match-no-file) there too.
- Each rule entry shall report the effective severity after overrides, a
  `blocks` flag (true exactly when that severity is `error`),
  `allow_inline_suppression`, the required
  analysis, its [locality](rules.md#rule-locality-and-incremental-execution), the [services](rules.md#services-that-rules-need) it needs, any effective confidence
  threshold (including a rule's declared default), the resolved parameters a rule
  carries (frequency maximum, HTML character limit, JSON Schema, glossary and its
  threshold), its configured [`derivations`](#rule-derivations), and the rule's trigger, rationale, and fix from the
  [rule-documentation contract](rules.md#rule-documentation). JSON entries
  shall also carry `limitations` when the rule declares any.
- A [worker rule](rules.md#worker-plugins) shall have an entry with the plugin's
  ID and version, effective options and projections, and severity. Its manifest
  supplies no analysis or trigger, rationale or fix, so the entry shall omit `analysis`,
  `summary`, `rationale`, and `fix`. `describe` shall read manifests and start no
  worker. The entry of a [file-set rule](rules.md#rules-over-file-sets) shall also give the
  patterns of its `sets`. Without `--for`, `rule explain` shall reject worker rule
  IDs and point to `describe`. Like `rule list`, this form reads only the built-in
  catalog. With `--for`, it can inspect configured worker rules.
- JSON shall also carry `settings`, which apply to the whole run: `formats`,
  `adapters`, `sources`, the `reporter`, the source memory limit, and each
  plugin's manifest and time limit.
- `--output-format <json|text|markdown|guidance>` shall select the serialization,
  defaulting to `json`. `json` shall emit a document carrying a top-level integer
  `version` (currently `4`) and a `files` array; the `version` is a public
  contract bumped by any breaking field change. `text` shall emit a
  human-readable listing grouped by path. `markdown` shall emit a fragment
  suitable to paste into an agent-guidance file.
- An unknown or disabled `--rule` selection shall fail with exit status 2, as it
  does for a check.

### Generate writing instructions

`omnicaliber describe --output-format guidance` shall render compact Markdown
from the same plan. Group identical instructions by their exact set of
matched paths. Show shared rules first, then smaller groups in descending
order of file count. State the common directory and use relative paths.
A heading may group files by extension and directory or list up to three
exceptions. List individual paths when a group cannot be shortened exactly.
Apply every matching section. A directory run covers only the current matches.
Pass new filenames explicitly. Repository defaults
exclude overrides and make no claim about file applicability. A filtered
selection shall say so. Discovery errors still mean status 2. Discard partial
output on failure.

Each instruction shall identify the rule and mark blocking findings as
**Required** and others as **Advice**. Show effective title and description
character limits, maximum lines and the em dash rate in their units. Retain
type conditions, confidence thresholds and bans on inline suppression.
Prefer the rule author's [instruction](rules.md#worker-rule-entries).
Fall back to the documented trigger when available.
Flag missing guidance, unavailable checks,
omitted options and input restrictions for local inspection. Treat labels as
data. Never interpolate arbitrary option values, examples or worker commands
into advice.

For both schema rules, show the configuration path relative to the working
directory when possible and a JSON Pointer to the effective schema. The last
matching entry that supplies options determines the pointer. A severity change
alone leaves it intact. If the source is unknown, say so and direct the reader
to the resolved settings. Show simple root `$ref` fragments, JSON filenames and
HTTP(S) references without credentials or queries. Omit references longer
than 160 bytes. Never fetch the reference
or print the schema. Per-file JSON includes the resolved `guidance` when
available and `options_pointer` for traceable option assignments. The base
configuration treats an empty options object like an omitted one and has no
pointer for either. An explicit empty override replaces earlier options and
keeps its pointer.

Like [ESLint's calculated configuration](https://eslint.org/docs/latest/use/configure/debug),
resolve each target before rendering it. [Copilot can combine instructions](https://docs.github.com/en/copilot/concepts/prompting-and-context/custom-instructions)
from several files, so avoid conflicting global defaults and local exceptions.
Keep detailed Markdown for troubleshooting. Research on
[context cost and compliance](https://arxiv.org/abs/2602.11988) gives little
reason to load the full configuration for every edit. Use on-demand lookup
for one-off paths or policies that depend on a schema or glossary.

#### Schema guidance before editing

For [frontmatter](rules.md#front-matter-schema-validation) and
[standalone data](rules.md#standalone-schema-validation), summarize the
effective schema's direct object fields. A writer can see the limit before
drafting a description. For example, a skill policy that also restricts the
characters in a name might produce this excerpt.

> Object fields include `name` (required, string of at most 64 characters),
> `description` (required, string of 1 to 500 characters),
> `summary` (if present, string of at most 80 characters).
> Schema details omitted. See `omnicaliber.json` at
> `/overrides/0/rules/omnicaliber~1front-matter-schema/options/schema`.

List up to eight fields, starting with root `required` names. Include other
fields only for direct string limits. Accept names of one to 48 ASCII letters,
digits, dots, underscores or hyphens, quoted as code. Skip unsafe names whole.
Mark omissions and retain the schema location when fields or constraints do
not fit, including patterns and restrictions on extra keys. Withhold the
field list for root references, conditionals, composition and ambiguous types.
Skip bounds on complex properties. Never copy schema prose, defaults, examples
or instance values. The proposed [secret option handling](rules.md#secret-options-in-writing-guidance)
would need more evidence before exposing configured values.

Follow [JSON Schema validation](https://json-schema.org/draft/2020-12/json-schema-validation)
for object membership and inclusive `minLength` and `maxLength` in characters.
Annotations give no evidence of a requirement. Without a declared type,
qualify the limit with `if a string`. A path alone cannot tell us
which [conditional branch](https://json-schema.org/draft/2020-12/json-schema-core#section-10.2.2)
will apply. Making that uncertainty visible lets writers check the source.

[VS Code completion](https://github.com/microsoft/vscode-json-languageservice/blob/main/src/services/jsonCompletion.ts)
suggests properties from matching schemas.
[Hovers and suggestions](https://code.visualstudio.com/docs/languages/json#_use-rich-formatting-in-hovers)
can display author descriptions. Adapt the contextual lookup to the target
path. A suggestion alone tells writers neither which keys they must supply
nor how long the values can be, and copying descriptions could expose secrets.
Borrow the explicit required flags and length bounds from
[json-schema-for-humans](https://github.com/coveooss/json-schema-for-humans/blob/main/json_schema_for_humans/md_template.py).
Leave its [branch-by-branch tables](https://github.com/coveooss/json-schema-for-humans/blob/main/docs/examples/examples_md_default/conditional_subschema.md)
to reference documentation so a short instruction cannot mix alternatives.

#### Check writing guidance in CI

Run `omnicaliber describe --check-guidance` to check repository defaults.
For example, if the only gap is a missing instruction for `team/check`,
the command exits 1 and writes this line to standard error.

```text
repository default: team/check: manifest has no guidance
```

Pass paths to cover overrides. For example, run
`omnicaliber describe --check-guidance new.md short.md` if the two files
use different word limits. A template that needs `{number:max}` can work for
`new.md` and fail for `short.md` if its override replaces the options with
an empty object. In that case only `short.md` gets a template diagnostic.

Check each rule that `describe` would list, including advisory rules.
Apply the same discovery, applicability and `--rule` filters. Skip disabled
rules. Explicit selection of a disabled or unknown rule remains an error.
A resolved instruction or a documented trigger gives the writer something
to act on. If neither exists, report the path and qualified rule ID and
distinguish missing guidance from an invalid or unresolved template.
Keep option values out of these diagnostics.

Exit 0 when every selected entry has guidance and 1 for any gap.
Configuration, selection and discovery errors take precedence with status 2.
When discovery returns paths alongside traversal errors, report guidance
gaps on those paths too. An argument error such as an unmatched glob can
stop discovery before any rules are resolved.
The check writes nothing to standard output and conflicts with explicit
`--output-format`. Serialization alone cannot enforce completeness.
Ordinary guidance still shows fallbacks and gaps.

[ESLint](https://eslint.org/docs/latest/extend/custom-rules#rule-structure)
requires documentation for core rules and leaves it optional for custom rules.
We follow that split. We adapt the opt-in policy of
[eslint-plugin's description rule](https://github.com/eslint-community/eslint-plugin-eslint-plugin/blob/0fdba97a6b6134b9bf58e8fbdee16f45df1be9b5/docs/rules/require-meta-docs-description.md),
which checks rule source for `meta.docs.description`. We check the effective
instruction because a declaration alone cannot establish that a writer sees it.
[Spectral's ruleset schema](https://github.com/stoplightio/spectral/blob/4a86665bbe6d7d94feed06812de9c88565364368/packages/core/src/ruleset/meta/rule.schema.json)
requires `given` and `then` on a full rule and type-checks optional descriptions.
We follow that approach for manifest structure. Requiring guidance at load
time would reject unused exports and still miss the broken override above.

Open Agent Guide can replace its manifest test if it checks every rule and
option combination its authors use. Keep the test if every export must carry
an instruction, including exports outside the selected configuration.
A pass establishes coverage only for the entries inspected.

#### Example with two page titles

Save this as `omnicaliber.json` in an empty project.

```json
{
  "rules": {
    "omnicaliber/html-title-length": {"severity": "error", "options": {"max_chars": 80}},
    "omnicaliber/html-description-length": {"options": {"max_chars": 120}},
    "omnicaliber/no-em-dash": {"enabled": false}
  },
  "overrides": [
    {"files": ["news/**"], "rules": {
      "omnicaliber/html-title-length": {"options": {"max_chars": 60}}
    }}
  ]
}
```

Run `omnicaliber describe --output-format markdown news/new.html index.html`
before creating the pages. Here is the title entry for the news page.

```markdown
- **`omnicaliber/html-title-length`** (error, **blocks**). The title is longer than the configured max_chars. _Fix:_ Shorten the title below the configured limit.
  - Enabled by rules, configured by rules, overrides[0].
  - Options: `{"max_chars":60}`
```

With `--output-format guidance`, the same paths produce these sections
(suppression rules and footer omitted).

```markdown
### All matched files

- **Advice** `omnicaliber/html-description-length`. Use at most 120 meta description characters. Inspect configured options locally.

### Additional rules for `news/new.html`

- **Required** `omnicaliber/html-title-length`. Use at most 60 title characters. Inspect configured options locally.

### Additional rules for `index.html`

- **Required** `omnicaliber/html-title-length`. Use at most 80 title characters. Inspect configured options locally.
```

#### Refresh and compare

Write "Read writing.md before editing either page" in `AGENTS.md`. Keep
handwritten decisions there. Commit `writing.md` as generated output. If a
feedback-to-rule skill turns an editorial correction into a new check, enable
it and refresh the fragment. Generation works with any enabled rule regardless
of how you authored it.

Save the following as `guidance.sh`. Run `sh guidance.sh refresh` to update
and `sh guidance.sh` in CI. Pin the CLI version and use the same relative
paths in the same order. As with [Rulesync's check](https://github.com/dyoshikawa/rulesync/blob/main/docs/guide/dry-run.md),
a difference fails CI. A separate file and ordinary comparison avoid adding
a file editor or check mode to the CLI.

```sh
set -eu
tmp=$(mktemp ./writing.XXXXXX)
trap 'rm -f "$tmp"' EXIT
omnicaliber describe --output-format guidance news/new.html index.html >"$tmp"
if [ "${1:-}" = refresh ]; then
  mv "$tmp" writing.md
else
  diff -u writing.md "$tmp"
fi
```

The footer shall include a SHA-256 digest of the JSON `files` array, including
omitted parameters and classification signals. Changes to provenance or docs
can also change it. It covers neither global run settings nor changes inside
a worker. Keep secrets out of policy files. A digest can confirm a guessed
value. Review paths and IDs before publishing.

The footer shall suggest `omnicaliber describe PATH` and `omnicaliber check PATH`.
Both commands shall include any explicit `--config` and `--format` arguments
before `PATH`, quoted for a POSIX shell. Omit discovered settings. If an
argument contains control characters or the configuration path is invalid
UTF-8, report an error instead of printing a command that could change it.

### Why a rule is on

CLI JSON and MCP shall report two fields for each selected rule. Text and
Markdown shall show the same sources, naming a sole enabling entry once.

- `origin` identifies what last turned the rule on. A rule enabled by the
  registry starts with `default`, even if the project sets its severity,
  options, or explicitly repeats `enabled: true`. A rule outside that set
  starts with `rules` if the base configuration enables it.
- `overrides[N]` becomes the origin when a matching patch introduces an
  enabled rule or turns a disabled rule back on. N is the zero-based index
  in the original array, including entries that didn't match. A new rule
  defaults to enabled. A disabled rule needs an explicit `enabled: true`
  to resume. File-set overrides can disable a rule or adjust its policy,
  but can't enable it.
- `configured_by` lists the explicit entries that name the rule in application
  order, including the enabling entry, repeated values and entries later
  superseded. It contains `rules` if present, followed by matching
  `overrides[N]` entries. An untouched default has an empty list.
  For example, a default with a project severity and a matching options
  patch has `"origin": "default"` and `"configured_by": ["rules", "overrides[0]"]`.

Worker rules follow the same policy. Their plugin supplies the implementation.
The configuration enables them. CLI `--rule` and the MCP rule filter preserve
the origin. Disabled defaults stay out of the report so agents can use every
entry as guidance for the requested file.

### Inspecting a disabled rule

`rule explain ID --for FILE...` shall emit a separate version 1 JSON
report with the config path, rule ID and policy for each literal file in
argument order. The command accepts prospective paths. Require at least one
file. Reject directories, globs, stdin, unknown rules, invalid configuration
and combinations with selection, format, discovery or rendering flags.
A report with no enabled paths succeeds. `describe --rule ID` still filters
the active rules in the ordinary description and requires strict selection.

Report the registry default, explicit base state (null when absent), each
override naming the rule and whether it applied, missed the path or excluded
it. Show whether the rule is enabled and whether a base or matching override
names it (`configured`). An untouched default has `configured: false`. Report top-level
discovery exclusion separately because explicit paths bypass it unless
`check` uses `--force-exclude`. Include effective options with the winning
JSON Pointer for supplied top-level keys and label values filled by the
definition as defaults. If a disabled rule has no options, return `null` for
`options` and an empty `option_sources` map. Treat this output as private configuration.
The report shall say no checks ran. It cannot establish format eligibility,
file-set membership or execution. Use `check --rule-coverage` for run evidence.

[Checkov combined three download flags](https://www.checkov.io/1.Welcome/Migration.html)
into one. We follow its example by giving configuration inspection one spelling.
Callers must change their command once. We expect that keeping two spellings
would make authors choose between commands for the same JSON and risk
different validation over time.

[ESLint's inspector](https://eslint.org/blog/2024/04/eslint-config-inspector/)
shows matching configurations and their merged effect. ESLint
[restored `extends` and added `globalIgnores()`](https://eslint.org/blog/2025/03/flat-config-extends-define-config-global-ignores/)
after users reported difficulty extending configurations and distinguishing
global ignores. We adapt the inspector to one rule across several paths.
Showing each override exclusion separately from discovery exclusion helps
authors tell why a draft still appears in a check. Keeping disabled entries
out of `describe` prevents agents from treating them as writing instructions.

[Ruff](https://docs.astral.sh/ruff/configuration/) uses the closest config
unless told to extend it. Its resolved settings view helps verify values,
but one file can supply both a project's disabled base and the override
that enables it. We show both locations.
[ReSharper](https://www.jetbrains.com/help/resharper/Configure_Code_Formatting_Rules.html)
lets users edit a settings layer. We stop at inspection because changing
the base could affect other paths. [ConfAid](https://www.usenix.org/legacy/events/osdi10/tech/full_papers/Attariyan.pdf)
traces runtime dependencies back to configuration tokens. We keep the
source locations but skip instrumentation so authors can inspect files
before writing them. Its experiments don't establish whether our report
helps authors diagnose lint failures.

### How other tools explain configuration

Most of these linters show the final values alone. After an upgrade, two
rules with the same severity can look identical even when the project chose
only one. Reporting the enabling source alongside the effective value lets a
reviewer spot new defaults without comparing two installations.

| Tool                                                                                                                                                 | What it shows                                                             | What we adopt and why                                              | What we leave out and why                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------- |
| [ESLint `--print-config`](https://github.com/eslint/eslint/blob/c3ca150eb0599a4ed17e421c2573ecf47e2474c0/lib/cli.js)                                 | Calculated JSON for one file without per-rule sources                     | Resolve by file because overrides depend on paths.                 | Values alone hide defaults.                                                                               |
| [ESLint Config Inspector](https://github.com/eslint/config-inspector/blob/19d8366da007c333313256ae7630e6352c0d942a/app/components/RuleStateItem.vue) | Rule states by config name or one-based position, including off states    | Keep ordered entries to explain successive patches.                | Use zero-based indices to match `unmatched_override` and omit inactive rules to keep guidance actionable. |
| [Ruff `--show-settings`](https://github.com/astral-sh/ruff/blob/b3347b3b5c3d52fb1f1a3dab8f84fe03a19c7006/crates/ruff/src/commands/show_settings.rs)  | Resolved settings and a settings path when available                      | Identify the target so users can check the right file.             | One settings path can't distinguish rules in the same file.                                               |
| [Stylelint `--print-config`](https://github.com/stylelint/stylelint/blob/75bd87550d5afcfbc4ff0301ccefb6a211dcf1a1/lib/printConfig.mjs)               | Resolved config for a single literal file without rule origins            | Keep effective options so callers need no merge logic.             | A single-file limit makes comparing paths harder.                                                         |
| [RuboCop `--show-cops`](https://github.com/rubocop/rubocop/blob/f6845f3ad93d15771ac353c9f862e6f6951cc548/lib/rubocop/cli/command/show_cops.rb)       | Each cop's settings for the working directory without per-setting sources | Support filtering to inspect one rule.                             | Directory context misses path-specific patches.                                                           |
| [Git `config --show-origin --show-scope`](https://github.com/git/git/blob/2b8f67cf026274450a444a363100d33b45040298/Documentation/git-config.adoc)    | Source type and location plus scope for each value                        | Label each entry because settings can come from different sources. | Git's system and user scopes don't describe our rule layers.                                              |

## Structured data validation

The CLI shall detect `.csv`, `.json`, `.jsonl`, `.ndjson`, `.yaml`, and `.yml`
extensions without regard to case. `--format csv`, `--format json`, `--format jsonl`, and
`--format yaml` shall override detection, including for stdin. Structured inputs
accept schema and selected-field prose rules as defined by
[structured records](structured.md). Linked-source rules can check the source
separately. The host [skips unsupported rules](rules.md#rules-that-cant-check-a-file).
A malformed input shall exit with code 2 if
a rule reads its records. It shall also exit with code 2 when no rule was
skipped for it, except when [linked-source rules report no targets](rules.md#scope-and-evidence)
for a JSON or YAML file.
Violations shall produce source-located findings and exit with code 1.
Prose rules require explicit field selectors for structured inputs, and are
skipped without them.

## Front-matter validation

The CLI parses YAML frontmatter in Markdown and MDX independently of rule
selection. Prose covers the body by default. Use `structured.front_matter_fields`
to [include titles and summaries](markdown.md#prose-in-frontmatter).
Malformed metadata is an input error with exit code 2; other files still run. The
file shall have one failure, with a line and column, however many built-in and
worker rules need the metadata or a [conceptual type](rules.md#conceptual-types)
that it might declare. None of those rules shall count as complete. `--fix` shall
not repeat the failure as the reason that it fixed nothing.
Schema violations are findings with exit code 1. The truncation rule warns by default.

## Reference checks

`--project FILE.json` shall load project inputs from explicit local project
roots as the inventory for [project relationships](references.md#project-relationships)
and the [reference checks](references.md). Its inventory traversal is separate
from the literal file arguments that select documents to lint. It enables no
rule. The configuration enables rules such as `omnicaliber/references-exist`,
`omnicaliber/valid-adr-replacement` and `omnicaliber/stale-adr-reference`. Each reports an execution failure
without the inventory or when the inventory
[can't be built](references.md#cli-project-inputs). Other rules still run. `--project` does not accept stdin. It replaces the configuration's
`project` file, which the CLI loads otherwise. It does not restrict input
formats; a document outside the declared projects receives no project
relationships.

### Repeated failures in reference checks

When citations reach a broken replacement, print the project, record,
configured field and reason once on standard error. List each affected
path with its line and column under that cause. Group blocked suppression
checks there too when that field alone prevented completion. Otherwise
report them separately. Keep records separate even if they name the same missing replacement. Preserve every citation
failure in JSON and SARIF, report independent findings and exit 2.

[ESLint's stylish formatter](https://eslint.org/docs/latest/use/formatters/)
groups messages by file. We keep file locations but group these errors by
the field the author can repair. In Spec Studio one bad replacement
affected several citations. We adapt [GitHub code scanning](https://docs.github.com/en/code-security/concepts/code-scanning/code-scanning-alerts),
which can show several paths to a problem in one alert. We have evidence
for each citation, so we list them all. Print these groups after the per-file diagnostics,
in order of first citation. Within each group retain input order.

## Credentials

Only a rule selected for at least one input after path overrides shall trigger
credential loading. An unmatched override enabling `omnicaliber/unslop-decision-model` shall not load
credentials. A rule that only
[requires a conceptual type](rules.md#when-classification-needs-a-model) shall
load them when the first file has a type that no signal decides.
The CLI shall read `OPENROUTER_API_KEY` from the process environment before the
dotenv values, including when the shell value is empty.

The default dotenv file shall be `.env` in the current directory. An absent
default file is allowed. `--env-file PATH` shall replace that path;
`--no-env-file` shall disable dotenv loading. These options conflict.
An explicit missing file or malformed dotenv syntax shall fail when credentials
are loaded. Loading shall not change the process environment or search parent
or home directories.

## Repository self-check

`scripts/lint-self.sh` shall invoke the Rust CLI on the repository root with
`omnicaliber.json5` and `lint-baseline.json`. Discovery, ignore files, and the
configuration's `exclude` shall select the inputs. The configuration shall exclude vendored files,
fixtures and demos with intentional violations, formats that baselines don't
support, and the baseline itself. The checks shall cover:

- Markdown, HTML, and SVG outside the excluded paths.
- Comments in source code outside the excluded paths.
- `schemas/**/*.json`, selecting titles and descriptions for prose checks.
- `.github/workflows/*.yml`, `.github/workflows/*.yaml`, and
  `.pre-commit-config.yaml`, selecting names for prose checks.
- `examples/ubiquitous-language-cases.jsonl` and `examples/logical-fallacies-cases.jsonl`,
  selecting each record's `text`.
- Workflows in `.github/workflows` and the templates in `scripts/publication/workflows`,
  which shall pin each action to one version. The `one-action-version` rule of the
  [file-set example](../../examples/file-sets/README.md) checks them.

Discovery also selects other JSON, JSONL, CSV, and YAML files. An override shall
disable the prose rules for them, because those rules need field selectors. The
run skips those rules and doesn't parse the files. The `check-json` and
`check-yaml` hooks report invalid syntax.

The repository configuration shall enable local `omnicaliber/no-em-dash` checks on those
fields and comments, and `omnicaliber/repeated-sentence` on Rust comments. Both
JSONL datasets shall require unique nonempty string `name` IDs and nonempty
`text` strings. Terminology cases shall have a boolean `violation`. Fallacy
cases shall have an `expected` array of distinct nonblank strings. The array
may be empty. Fallacy names and text shall reject whitespace-only values.
Neither schema shall allow extra properties. Intentional terminology violations shall not trigger
semantic checks. Structured demonstration fixtures with intentional violations
shall remain excluded.

The prose URL check shall omit this repository and its GitHub Pages URLs.
Repository links require private access. The Pages workflow checks the deployed
playground and documentation after publishing. Local browser tests check the
configured base paths before deployment. Prose checks cannot establish that
a pending deployment is available.

The default invocation shall check against the baseline; `--write-baseline`
shall regenerate it with the same file selection. Other arguments shall fail. The
check shall run on pre-push and in the applicable CI gate for every pull request
and push to `main`, without model calls or API keys.
Documentation-only PRs use the documentation job; other changes use the Rust job.

## Evidence

[CLI implementation](../../omnicaliber-cli/src/main.rs) and [CLI tests](../../omnicaliber-cli/tests/cli.rs).
Python and JavaScript have separate [binding interfaces](bindings.md).

## Rust composition and reporting

`execution::lint_document` shall compose the configured rules. Project
relationships, including a caller-supplied resolver and the
[reference overlay](references.md#reference-overlay) from the same document
snapshot, reach rules through `Services::project`. Findings shall survive reference failures and remain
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

Every operation requires an explicit command. Only help and version are
available at the root. `omnicaliber check FILE...` shall check paths, including
paths named after commands. Use `check -- PATH` for a leading hyphen. An unknown
command or misplaced option shall exit 2 before reading inputs. Catalog queries read
built-in metadata. Use `describe FILE` for the effective rules, including
overrides, before writing. Run `omnicaliber check FILE` after editing.

Review the command inventory in the CLI parser test with each change. Give an
example the closest existing command cannot express. Add a test showing the
new option changes its command's behavior. Keep options local to their consumers.
Use a single spelling for each operation and one singular noun per command group,
as in `plugin test-suite` and `rule list`.

Use one `--error-on WARNING` per discovery warning that should fail a check.
Repeating the option shall combine the selected conditions. Reject unknown
values. Leave other warnings at their usual level.

The configuration surface shall keep one obvious control per concern. Rule
selection, finding suppression, and baseline handling are distinct concerns, and
each shall have a single mechanism rather than several overlapping flags or keys. A
new flag or configuration key that overlaps an existing control has to clear a bar:
it must do something the existing control cannot, and the two must declare their
relationship with `conflicts_with` or `requires` so no run is ambiguous about which
applies. Sugar for an existing control shall be defined in terms of that control and conflict with it so the two
cannot diverge.

What to avoid: splitting one concern across several capability-named flags that a
later version is forced to consolidate (Checkov folded `--no-guide`,
`--skip-suppressions`, and `--skip-policy-download` into a single `--skip-download`);
adding an option because one user asked, with no bar for the next request (the
accretion Prettier resists by default); and a surface so entangled that no single
control can be removed without a breaking change (pre-flat-config ESLint, which its
maintainers found hard to unwind). When another tool or an existing mechanism is the
obvious owner of a concern, prefer ceding it to adding a second overlapping control.
The parser rejects `--quiet` with `--min-severity` because both set the
finding threshold.

When updating `reviewed_command_surface`, use the existing
review checklist.
Which controls overlap or conflict? Which inputs does each affect?
What happens if the selection is empty?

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
adapter, and `.mdx` files the [MDX reader](markdown.md#mdx). Stdin shall read as
Markdown. `--format html`, `--format mdx`, or `--format markdown` shall override detection for all supplied inputs,
including stdin. One invocation may mix Markdown and HTML files.

Per-file rule overrides shall resolve before capability checks. Rules that HTML
doesn't support, including reference checks, shall be [skipped](rules.md#rules-that-cant-check-a-file)
before provider credential loading or input checking.
HTML source and mapping errors shall not prevent checking remaining files.

Supported HTML rules and extraction behavior are specified in [HTML snapshots](html.md).
Reporting, baseline generation, and baseline matching shall use original HTML
source evidence with the existing exit-code and atomic-write semantics.

### Plain text

`.txt` files and `--format text` shall read the whole file as prose. A blank line
ends a paragraph. Indentation and punctuation have no other meaning, so no text
is left out. The file has no comments, so it holds no suppressions, and its
findings carry no fix. Directory and glob inputs shall leave out `.txt` files,
because many hold data, such as `requirements.txt`. Name them to check them.

### Unknown extensions

An [exact text input](rules.md#exact-text-inputs) lets a configured
linked rule read a named file when no format applies. This exception
does not select other document rules. Otherwise a
named file whose extension is missing or unknown shall fail. Reading it as
Markdown can skip text, such as an indented line, and still report a clean file.

- The message shall suggest `--format markdown` and `--format text`. For an
  unknown extension, it shall also name the extension and mention the
  [`formats`](rules.md#custom-formats) setting.
- The failure shall belong to that file. Other files shall still report, and the
  run shall be partial with exit status 2.
- When a file is checked or fixed, a path that doesn't exist shall fail as a
  missing file, not as an unknown extension.
- The CLI, the [bindings](bindings.md#checking-file-bytes), the
  [MCP server](mcp.md), and the [language server](lsp.md) shall use the same rule,
  for built-in and plugin rules.
  MCP tools take no format, so only a `formats` entry applies there.
- `describe` shall fail, because it has no rules to list for the file. It accepts
  `--format`. It doesn't report missing files, because it also describes files
  that aren't written yet.
- Stdin shall read as Markdown unless `--format` names another format, because it
  has no extension to misread. An editor buffer that was never saved and has no
  extension follows stdin.

To check a file with an unusual extension, a project can:

- name the file and pass `--format markdown` or `--format text`, which applies to
  every file in the run. A directory or glob still
  [leaves the file out](#a-named-format-and-discovery); or
- add a [`formats`](rules.md#custom-formats) entry, which maps the extension to an
  adapter. Directory and glob inputs then include it.

#### How other tools treat an unknown extension

The tools were run and their sources reviewed on 2026-12-12.

| Tool                                                                                                      | What it does with a named file it doesn't recognize                                                                                                                                                                                                                             | What we follow                                                           | What we don't follow, and why                                                                                                                                                                                                                                                                                                                                                                      |
| --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Prettier](https://github.com/prettier/prettier/blob/main/src/main/normalize-format-options.js) 3.10.2    | Reports `No parser could be inferred for file` and exits with 2. Other files are still processed. [Directories](https://github.com/prettier/prettier/blob/main/src/cli/expand-patterns.js) skip unknown files.                                                                  | Failing the named file, and skipping unknown files only during discovery | [Guessing from file names and `#!` lines](https://github.com/prettier/prettier/blob/main/src/utilities/infer-parser.js). It reads `README` as Markdown, but a `README` can be plain text. [`--ignore-unknown`](https://prettier.io/docs/cli#--ignore-unknown), which still prints that all matched files pass. Stdin without a name is also an error there; ours has documented Markdown behavior. |
| [Biome](https://biomejs.dev/reference/cli/) 2.6.11                                                        | Fails when no other file was processed. With another valid file, it succeeds and doesn't mention the unknown one. The reason needs [`--verbose`](https://github.com/biomejs/biome/blob/main/crates/biome_cli/tests/snapshots/main_commands_lint/unsupported_file_verbose.snap). | Nothing                                                                  | A result that depends on the other files. One unread file must fail any run.                                                                                                                                                                                                                                                                                                                       |
| [ESLint](https://github.com/eslint/eslint/blob/main/lib/eslint/eslint-helpers.js) 10.17.0                 | Warns that no configuration matched, and exits with 0                                                                                                                                                                                                                           | Naming each file that wasn't checked                                     | Exiting with 0. A script that reads only the exit status would take the file as checked.                                                                                                                                                                                                                                                                                                           |
| [Vale](https://docs.vale.sh/formats/text) 3.31.0                                                          | Reads the file as plain text if a configuration section matches it. Otherwise it reports 0 files and exits with 0.                                                                                                                                                              | Plain text as a format that leaves nothing out                           | Choosing it without being asked. Markup and code in the file would be checked as prose.                                                                                                                                                                                                                                                                                                            |
| [Ruff](https://github.com/astral-sh/ruff/blob/main/crates/ruff_python_ast/src/lib.rs) 0.17.7              | Reads the file as Python                                                                                                                                                                                                                                                        | Nothing                                                                  | A default language. Prose read as Python fails with syntax errors, but prose read as Markdown doesn't, so a wrong guess would go unnoticed.                                                                                                                                                                                                                                                        |
| [Stylelint](https://github.com/stylelint/stylelint/blob/main/lib/getPostcssResult.mjs) 18.2.0             | Reads the file as CSS unless `customSyntax` is set. Version 14 [stopped choosing a syntax from the file](https://stylelint.io/migration-guide/to-14).                                                                                                                           | Asking the user to name the syntax                                       | The default language, as for Ruff                                                                                                                                                                                                                                                                                                                                                                  |
| [textlint](https://github.com/textlint/textlint/blob/master/packages/textlint/src/createLinter.ts) 16.1.4 | Skips the file without a message and exits with 0                                                                                                                                                                                                                               | Nothing                                                                  | Skipping without a message                                                                                                                                                                                                                                                                                                                                                                         |
| [markdownlint-cli2](https://github.com/DavidAnson/markdownlint-cli2) 0.24.2                               | Reads every named file as Markdown                                                                                                                                                                                                                                              | Nothing                                                                  | The tool checks only Markdown, so the name settles the format. We read many formats.                                                                                                                                                                                                                                                                                                               |

Choosing a parser isn't enough if the parser drops text. Vale read
reStructuredText through Docutils, which
[dropped the body of every directive it didn't know](https://github.com/vale-cli/vale/releases/tag/v3.23.0)
until Vale 3.23.0. Our Markdown reader did the same to a `versionadded` body, so
we don't guess a format for `.rst`.

#### Someday: map an extension to a built-in format

[Vale](https://docs.vale.sh/topics/.vale.ini),
[Ruff](https://docs.astral.sh/ruff/settings/#extension), and
[Prettier](https://prettier.io/docs/configuration#setting-the-parser-option) can
map an extension to a built-in parser in configuration. Our `formats` setting
accepts only adapters, so a project that reads `.mkdn` as Markdown needs a separate
run with `--format markdown`. A `formats` entry that names a built-in format would
remove that step.

## Linked source files

`omnicaliber check`, the MCP server, and the language server run
[`omnicaliber/sync`](rules.md#synced-values) in a source stage of
[`lint_file`](#format-views). The host supplies the file's path in the checkout and a
reader for linked files. Core runs the stage before the file's views, so that
[unused directives](finding-management.md#directives-and-linked-source-rules) are judged
once, and combines the results. If a host supplies no linked files, each of these rules
fails by name. The stage runs for
each checked file with a first-party provider (code, JSON, YAML, TOML,
Markdown, and MDX), whichever reader handles the file's other rules, and its results join
the same artifact report. The stage's findings stay in the report even if the reader for
the other rules can't parse the file. Other rules read a code file through
[its comments](rules.md#code-comment-extraction). Malformed MDX
[fails the file](markdown.md#mdx) and each of these rules. An explicit
`--format` decides the comment syntax too, whatever the extension, and also applies to
linked Markdown and MDX files and to base revisions. A format without comments, such as
`text`, skips the rules. This [follows Prettier and Vale](markdown.md#comments-in-comparable-tools).
Apart from these, only [source-text rules](#format-views) read TOML, so each other
rule is [skipped and reported](rules.md#rules-that-cant-check-a-file).

Directory and glob inputs include code, TOML, and hidden files such as
`.github/workflows/ci.yml`, so `omnicaliber check .` checks every directive in the
project that ignore files and `exclude` don't cover.

For `check`, the checkout root is the Git work tree that contains the working
directory. The MCP server and the language server start from their workspace
root instead. Outside Git, the root is that starting directory. A checked file
outside the root is a failure for the rule, unless no provider reads it. The file's
other rules still report. Linked
files must stay inside the root after resolving symlinks. Each can contain
up to 4 MiB. For one checked file, linked rules share 32 distinct peers
except for the [separate comparison allowance](rules.md#comparison-file-limits)
of `omnicaliber/name-sets`. Each run, including
each watch cycle, reads them afresh, and `--fix` reads them again after it writes a file.
A file that links itself is read from the text being checked, so a fix pass sees its own
edits. These rules offer no fixes. `--fix` runs the ones that need no service on
each pass, and one that fails doesn't stop the others from fixing. `--watch` shall
[observe](#watch-mode) each linked path, including one that is missing, so an edit
to a target starts a cycle. A new commit doesn't, so with `--base` its effect shows
on the next cycle.

### Co-change base

`omnicaliber check --base <ref>` runs the rule's
[co-change](rules.md#co-change) check. The base is the merge-base of `HEAD` and
`<ref>`, so changes that landed on `<ref>` after the branch point never count as
this change's. The current side is the work tree, including uncommitted edits.
The host reads each file at the base with `git cat-file`, follows renames from
`git diff -M` between the base and the work tree, and lists files deleted since
the base so the rule can mark ambiguous moves. It never parses patch text, so
mode-only changes, binary files, and missing final newlines don't affect it.

Choose `<ref>` by how the change will merge:

| Workflow                             | Base                                                                                                |
| ------------------------------------ | --------------------------------------------------------------------------------------------------- |
| Pull request, squash or rebase merge | The target branch, such as `--base origin/main`                                                     |
| Pull request, merge commit           | The target branch; the merge-base excludes commits merged into it since                             |
| Merge queue                          | The queue entry's base, `--base "${{ github.event.merge_group.base_sha }}"`, after fetching it      |
| A push to the default branch         | The commit before the push, `--base "${{ github.event.before }}"`, which covers every pushed commit |
| A local check of uncommitted work    | `--base HEAD`                                                                                       |

A shallow clone needs enough history for the merge-base; fetch the base branch
first. A `<ref>` with no merge-base with `HEAD`, or with several (criss-cross
history), or a checkout outside Git,
leaves co-change incomplete with an execution failure, and existence and value
checks still run. Without `--base`, co-change doesn't run and the report records
the omission. The MCP server and the language server take no base.

## SVG inputs

`.svg` detection and `--format svg` shall use the [SVG adapter](svg.md).
Selected model rules shall load credentials only when their configured provider
requires them. Local System One shall require no credentials; image decisions
shall fail with an unsupported-input error.
SVG text, markup, and visual findings shall use the existing diagnostic and
baseline formats. Rules that SVG doesn't support shall be
[skipped](rules.md#rules-that-cant-check-a-file).

## Website capture inputs

`--format website` shall load captured image-occurrence JSON and verify its
neighboring manifest and PNG artifacts without fetching URLs. `omnicaliber/image-alt-decision-model`
shall use ordinary rule configuration, `--rule`, discovery, model settings,
accounting, and native text/JSON/SARIF reporting. `rule explain` and `describe` shall
expose its requirements. Captured website input supplies the image-alt analysis;
standalone HTML and raster inputs do not. Missing pixels shall be `failed` and unsure
model judgments `inconclusive`, both beside valid findings. Baselines and fixes are
unsupported for this adapter. See the [website contract](websites.md#semantic-image-alt-correspondence).

## Raster image inputs

PNG and JPEG input detection, local OCR, supported prose rules, and pixel
diagnostics follow [Raster images and OCR](images.md). Use `--format image` for
binary stdin. The `image-ocr` [extractor](#extractor-configuration) selects
Tesseract or an external JSON adapter and the OCR language.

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
Completed output shall retain argument order, including errors, except
for the [summary of blocked citations](#repeated-failures-in-reference-checks)
that follows the per-file output. At most `N`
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

### Configuration search

- Without `--config`, the CLI shall look in the current directory and then in
  each parent, and use the first directory that holds a configuration. It shall
  read that one file and merge nothing from other directories. If the directory
  has both file names, the run shall fail and require `--config`.
- The search shall stop at the root of the Git work tree, which is the nearest
  directory with a `.git` file or directory. A submodule or linked worktree is
  its own work tree. Outside Git, the search shall read only the current
  directory.
- On Unix, a configuration found in a parent shall apply only if the owner of the
  current directory also owns the file, every parent in the work tree, and the
  `.git` entry. Otherwise the run shall fail and name the file and the path whose
  owner differs. `--config` shall skip this check. The CLI doesn't compare owners
  on other platforms.
- If the search can't read a parent's `.git` entry, it shall read only the current
  directory, and the message below shall give the reason.
- Override patterns, `exclude`, `project`, and configured programs shall resolve
  against the configuration's directory, wherever the command runs.
- If the search finds nothing, the run shall use the default rules and say so on
  standard error, naming the directories that it searched. An explicit `--config`
  shall not print this message.
- `describe`, `suggest`, and the model settings of `plugins --budget` shall use
  the same search. `plugins` shall not print the message, because it reads its
  rules from its own `--config`. The [MCP server](mcp.md) and [language server](lsp.md) shall
  start it from their workspace root.
- The default [`.env` file](#credentials) and [cache directory](#caching-options)
  shall stay relative to the current directory. A run from a subdirectory that
  uses model-backed rules needs the key in the environment or `--env-file`, and
  has its own cache unless the caller selects shared storage.

Evidence: [search and its tests](../../omnicaliber-cli/src/config_file.rs).

The sources were reviewed on 2026-12-11.

| Tool                                                                                                                              | How it finds configuration                                                                                                   | What we follow                                                                                 | What we don't follow, and why                                                                                                                                                                                            |
| --------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [Biome](https://biomejs.dev/guides/configure-biome/)                                                                              | From the working directory through its parents, then the user's configuration directory                                      | Starting from the working directory, and resolving patterns from the configuration's directory | The user-level file. Two people would get different results from the same checkout.                                                                                                                                      |
| [Vale](https://docs.vale.sh/topics/.vale.ini)                                                                                     | From the working directory through its parents, then the home directory. A user-level file applies underneath the project's. | Starting from the working directory                                                            | The user-level file, and merging it with the project's, for the same reason.                                                                                                                                             |
| [golangci-lint](https://golangci-lint.run/docs/configuration/file/)                                                               | The working directory, then the first analyzed path and its parents up to the filesystem root, then the home directory       | Using one file for the whole run                                                               | Starting again from the analyzed path, and going on to the filesystem root                                                                                                                                               |
| [Ruff](https://docs.astral.sh/ruff/configuration/#config-file-discovery)                                                          | The closest file above each checked file, then a user-level file                                                             | The closest file wins, and parents aren't merged                                               | A separate search for each file. One run has one set of providers, extractors, and project inputs, so it needs one configuration. Overrides cover differences between paths.                                             |
| [ESLint](https://eslint.org/docs/latest/use/configure/configuration-files) and [Prettier](https://prettier.io/docs/configuration) | Upward from each checked file                                                                                                | No user-level file, which Prettier also rejects                                                | A separate search for each file, as with Ruff                                                                                                                                                                            |
| [EditorConfig](https://editorconfig.org/)                                                                                         | Upward from each file until one sets `root=true`, merging the files it finds                                                 | An explicit place to stop                                                                      | A `root` key. A project would have to set it before it was protected.                                                                                                                                                    |
| [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md)                                                             | Reads `.gitignore` files from parents in the same Git repository                                                             | Stopping at the repository                                                                     | Nothing                                                                                                                                                                                                                  |
| [Git](https://git-scm.com/docs/git-config#Documentation/git-config.txt-safedirectory)                                             | Upward to the nearest repository, and refuses one that another user owns                                                     | Failing, instead of trusting or ignoring a repository that another user owns                   | Comparing with the current user. We compare with the owner of the current directory, so a container that runs as root can check a mounted project. `safe.directory` exceptions, because `--config` already names a file. |

We found no other linter here that documents the Git root as its stopping point.
We stop there because a configuration can name programs to run through
`extractors`. One from an unrelated parent directory, such as a shared temporary
folder, must not run them. Anyone can create a `.git` entry in such a folder, so
the search also compares owners. The cost is that a project outside Git has to run the
CLI from the configuration's directory or pass `--config`. None of
these pages says whether the tool reports a run without configuration. We do,
because a check that passes under the wrong policy looks the same as a clean one.

[Git 2.98](https://blog.github.com/open-source/git/highlights-from-git-2-98/#the-tip-of-the-iceberg)
gives contributors a shared blame view by reading `.git-blame-ignore-revs`
at the worktree root. Nobody has to configure each clone. A checked-in
OmniCaliber configuration gives contributors the same convenience, but it
can also name an executable. That difference matters when deciding which
parent directories to trust.

### Comparison and rationale

These comparisons were reviewed on 2026-12-01. The linked sources describe
other tools; the requirements above define this CLI's behavior.

| Comparable implementation                                                                                  | Where we match                                                                                                                                                                          | Where we differ and why                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ---------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint multithread linting](https://eslint.org/blog/2025/08/multithread-linting/)                         | Complete files are worker jobs, with an explicit concurrency setting capped by file count.                                                                                              | ESLint defaults to concurrency off; its automatic mode uses half the available CPUs for sufficiently large projects. We enable file workers by default, capped at eight CPUs and the input count, and provide `--jobs 1`. Eight is an initial resource limit, not a measured optimum.                                                                                                                                                                                                                                                                                                                           |
| [Ruff check implementation](https://github.com/astral-sh/ruff/blob/main/crates/ruff/src/commands/check.rs) | Resolve inputs and configuration before parallel file checks; combine diagnostics deterministically.                                                                                    | Ruff uses Rayon and sorts combined diagnostics. We use Tokio blocking workers and preserve argument order with bounded buffering. A slow early file can delay later scheduling, which bounds the backlog of completed results. Ruff also persists caches; we cache remote decisions but not complete CLI file results.                                                                                                                                                                                                                                                                                          |
| [ripgrep traversal and filtering](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md)              | Keep file selection separate from checking; recurse directories, respect `.gitignore`/`.ignore` by default, and do not follow symlinks. Discovery runs on ripgrep's own `ignore` crate. | ripgrep skips hidden paths; we include them, [as linters do](#file-selection-in-comparable-linters). ripgrep applies its filtering only to recursive traversal and searches a path named explicitly even if ignored; we take the same rule, so a literal input is always checked and only directory/glob discovery is filtered. We additionally keep only lintable extensions, and an unmatched glob is an error. Reference inventories record symlinks as [other paths to their targets](references.md#symlinks) without walking through them; discovery [reports skipped links](#reporting-skipped-symlinks). |
| [Ruff `force-exclude`](https://docs.astral.sh/ruff/settings/#force-exclude)                                | Explicitly passed paths are analyzed even when an exclude rule would drop them.                                                                                                         | Ruff defaults to analyzing paths passed directly and added `force-exclude` so pre-commit (which passes explicit paths) can re-apply excludes. We match both behaviors. Ruff also accepts `force-exclude` in its configuration file; ours is only a flag, for the reason in [Exclusion format](#exclusion-format).                                                                                                                                                                                                                                                                                               |

Our additional remote workload requires a separate provider request limit.
File-worker count controls local work and OCR processes; the shared provider
semaphore controls requests across all files. The rule-level splitting contract
is in [content splitting and parallel files](rules.md#content-splitting-and-parallel-files).

### File selection in comparable linters

A missed file looks the same as a clean one, so we compare with linters and static
analyzers, whose users expect the whole project to be checked. We give less weight
to search tools, which choose defaults that keep their output short. The versions
shown were run on one project on 2026-12-13. The project had hidden, ignored, and
version-control files. For the tools without a version, we read the source or
documentation.

| Tool                                                                                         | What a directory input selects                                                                                                                                                                  | What we follow                                                                   | What we reject, and why                                                                                                                                                                                                     |
| -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://docs.astral.sh/ruff/configuration/#python-file-discovery) 0.17.7              | Python files, [including hidden ones](https://github.com/astral-sh/ruff/blob/main/crates/ruff_workspace/src/resolver.rs). Respects ignore files. A named file is checked even if it is ignored. | All three                                                                        | Its default `exclude` list, such as `dist` and `node_modules`. Ignore files normally cover these, and a built-in list can hide a project's own directory.                                                                   |
| [Oxlint](https://oxc.rs/docs/guide/usage/linter/ignore-files.html) 1.97.0                    | Script files, including hidden ones. Respects `.gitignore`. Skips `.git` and `.jj`.                                                                                                             | Including hidden files, and skipping version-control metadata always             | Following symlinks, which can leave the project or check a file twice. Skipping file names that contain `.min.`, `-min.`, or `_min.`, because a project's own file can have such a name, and nothing would report the skip. |
| [ESLint](https://eslint.org/docs/latest/use/configure/ignore) 10.17.0                        | Files that the configuration matches, including hidden ones. Skips `node_modules` and `.git`.                                                                                                   | Including hidden files, and running the same rules on named and discovered files | Reading `.gitignore` only on request. It checks build output until someone configures it.                                                                                                                                   |
| [Prettier](https://prettier.io/docs/ignore) 3.10.2                                           | Every file it has a parser for, including hidden ones. Respects `.gitignore`. Skips version-control directories and `node_modules`.                                                             | Selecting every supported type, and its list of version-control directories      | The `node_modules` default, as for Ruff's list                                                                                                                                                                              |
| [Semgrep](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/target_manager.py) | In a Git project, tracked files and untracked files that aren't ignored, including hidden ones. Then applies `.semgrepignore`.                                                                  | Including untracked files, so a new file is checked before it is staged          | Asking Git for the list. We read ignore files ourselves, so the result is the same outside Git. Also a separate ignore file for one tool, because `exclude` does that job.                                                  |
| [markdownlint-cli2](https://github.com/DavidAnson/markdownlint-cli2#configuration)           | Files that its globs match, including hidden ones. Reads `.gitignore` only if configured.                                                                                                       | Including hidden files                                                           | Ignoring `.gitignore` by default, as for ESLint                                                                                                                                                                             |
| [ifchange](https://github.com/slnc/ifchange/blob/main/src/cli.rs)                            | Every file, including hidden ones, for directives like `omnicaliber-sync`. Respects ignore files. Skips `.git`.                                                                                 | Finding directives in any file type that we can read, without naming it          | Skipping unreadable files without a message. We report them.                                                                                                                                                                |
| [ifttt-lint](https://github.com/simonepri/ifttt-lint/blob/main/src/vcs_git.rs)               | Globs match tracked files only, including hidden ones                                                                                                                                           | Including hidden files, so directives in workflows are checked                   | Leaving out untracked files. A directive in a new file would pass until it is staged.                                                                                                                                       |
| [typos](https://github.com/crate-ci/typos/blob/master/docs/reference.md)                     | All text files, but not hidden ones. Respects ignore files.                                                                                                                                     | Checking documents and source code in one run                                    | Skipping hidden files. It would miss directives in `.github` and report a clean run.                                                                                                                                        |
| [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md)                        | All files that aren't hidden or ignored                                                                                                                                                         | Its ignore-file rules, through the same library                                  | Skipping hidden files. It suits a search, not a check.                                                                                                                                                                      |

These defaults have costs:

- Prose rules run on code comments in a directory, including model rules that cost
  money. Use `overrides` or `exclude` to limit them, and
  [`--plan`](accounting.md) to see the cost first.
- Some hidden tool settings, such as `.vscode/settings.json`, are JSON with
  comments. Our strict parser can't read them, or a `tsconfig.json` that has
  comments. The run passes when it skips
  [every rule that would read the records](rules.md#rules-that-cant-check-a-file).
  If such a rule applies, the run is incomplete, with exit code 2. Add the files to
  `exclude`, or turn the rule off for them.
- The same is true of other files that we can't read. Examples are a YAML file with
  several documents, a file that isn't UTF-8, and, when a prose rule runs, source
  code that doesn't parse, such as a template. Passing them would hide that a rule
  didn't check them.

We considered adding code files only for the rules that read directives and TODOs.
The same file would then get different findings depending on how it was passed, and
no linter in the table works that way.

#### Reporting skipped symlinks

A publisher can copy the contents of a link that a linter never opened.
None of the tools below makes every skipped link a failure by default.
We keep that default and give publishers a way to require coverage at
each path. The links in the table pin the source revisions reviewed.

| Tool                                                                                                                                     | Recursive selection, reporting and failure                                                                                                                                                                                                                                                   | What we adopt and where we differ                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| [ripgrep](https://github.com/BurntSushi/ripgrep/blob/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f/crates/core/flags/defs.rs#L2364-L2375)     | Silently skips links. With `--follow`, loops cause errors.                                                                                                                                                                                                                                   | Keep the default boundary. Report skips because a successful check can authorize publication.                     |
| [Semgrep](https://github.com/semgrep/semgrep/blob/b4c8eefe0266a513f5e159ea8bd9ab8a9e7f8fef/src/targeting/Find_targets.ml#L316-L334)      | The filesystem filter silently drops links without failing. [Explicit roots](https://github.com/semgrep/semgrep/blob/b4c8eefe0266a513f5e159ea8bd9ab8a9e7f8fef/src/targeting/Find_targets.ml#L891-L905) can name linked files.                                                                | Keep explicit files reachable. Name skipped links so users know which arguments to add.                           |
| [Prettier](https://github.com/prettier/prettier/blob/3cab595e3c80cfa42552f65f930f8f4aaa2b7972/src/cli/expand-patterns.js#L51-L90)        | Globs skip links silently. An explicit link normally causes an error, as can an empty match.                                                                                                                                                                                                 | Keep the empty-match error. Allow explicit links so a caller can opt into reading one file.                       |
| [ESLint](https://github.com/eslint/eslint/blob/c3ca150eb0599a4ed17e421c2573ecf47e2474c0/lib/eslint/eslint-helpers.js#L315-L370)          | Matching file links can reach the linter. [The walker](https://github.com/humanwhocodes/humanfs/blob/09ccbe92bf14ad4a4ed01f55a3fb4a68e4f33973/packages/core/src/hfs.js#L524-L537) defaults to skipping directory descent through links. No skip error or list. Lint errors can fail the run. | Keep directory traversal bounded. A matching file name alone cannot authorize reading outside the project.        |
| [Ruff](https://github.com/astral-sh/ruff/blob/47386b1b1f1a21ca5351950e266b9deab86de387/crates/ruff_workspace/src/resolver.rs#L730-L758)  | Matches non-directory entries by name, including file links. No separate link report or skip failure. Linting the target can fail.                                                                                                                                                           | Match the link name against the glob. Report the match before opening anything because the target can be private. |
| [Biome](https://github.com/biomejs/biome/blob/f634a7c65fa9f28ed701b72ba7e7b95dad245ea1/crates/biome_fs/src/fs/os.rs#L619-L680)           | Follows files and directories and deduplicates targets. [Broken or deep links](https://github.com/biomejs/biome/blob/f634a7c65fa9f28ed701b72ba7e7b95dad245ea1/crates/biome_fs/src/utils.rs#L190-L244) produce warnings. Other I/O errors can fail the run.                                   | Use target identity to reduce noise in text only. Different paths can select different rules.                     |
| [pre-commit](https://github.com/pre-commit/pre-commit/blob/60fc0f46df50e81255d3db66477bcea4222f5155/pre_commit/commands/run.py#L74-L103) | Filters Git paths by [type](https://github.com/pre-commit/identify/blob/9648508bf76863f6e17d1ef5f82886a31fcb8ed7/identify/identify.py#L43-L52). File hooks skip links silently. A hook that selects symlinks can reject them.                                                                | Allow a project to reject links. A CLI flag also works for untracked bundles outside Git.                         |

#### A named format and discovery

`--format` doesn't change which files a directory or glob selects. Model rules can
send a file's text to a provider that runs on another machine. If `--format text .`
selected every file, it could send an `.env` file that nobody meant to check. To
check a file with another extension, name it.

We ran these tools on 2026-12-14, on directories that held `.env`, other unknown
extensions, and hidden files with a known extension. All of them read the last group.

| Tool                                                                 | With a language or parser named                                             | What we do                                                                                                                       |
| -------------------------------------------------------------------- | --------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| [Semgrep](https://semgrep.dev/docs/cli-reference) 1.189.0            | `--lang python` on a directory selects only Python files                    | Follow it: the extension filter stays on                                                                                         |
| [ast-grep](https://ast-grep.github.io/reference/cli/run.html) 0.51.4 | `--lang python` on a directory selects only Python extensions               | Follow it, except that a named file with another extension is checked. ast-grep skipped it without a message.                    |
| [Ruff](https://docs.astral.sh/ruff/settings/#extension) 0.17.7       | `--extension note:python` adds only that extension                          | Follow its narrow selection. We have [no such mapping](#someday-map-an-extension-to-a-built-in-format) for built-in formats yet. |
| [Prettier](https://prettier.io/docs/options#parser) 3.10.2           | `--parser yaml` on a directory or glob selects every file, including `.env` | Reject it. Prettier reads files locally, so an unexpected file costs less there.                                                 |

Skipping only hidden files under `--format` would still select visible files with
unknown extensions, such as `credentials` or `server.key`. None of these tools has
that exception.

### Exclusion format

Tools exclude files either with a dedicated field or with `!` entries in an
include list. We use a dedicated field, `exclude`. Its name, glob library, and
handling of files named directly follow Ruff. Its directory-relative patterns
follow ESLint.

| Tool                                                                               | How it excludes files                    | What we follow                                                                                                       | What we don't follow, and why                                                                                                                                                                                                     |
| ---------------------------------------------------------------------------------- | ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://docs.astral.sh/ruff/settings/#exclude)                              | `exclude` and `extend-exclude`           | The field name, `globset` patterns, skipping excluded directories during the walk, and checking files named directly | Ruff also matches a bare name at any depth. Our `overrides` patterns don't, and one configuration file should have one pattern syntax. Write `**/name`. We have no default exclusions to extend, so there is no `extend-exclude`. |
| [ESLint](https://eslint.org/docs/latest/use/configure/ignore)                      | `globalIgnores()`                        | Patterns relative to the configuration, and `dir/**` excluding the directory itself                                  | ESLint skips a file named directly and warns. We check it, because the user asked for that file. ESLint uses `!` to include a path again; see below.                                                                              |
| [typos](https://github.com/crate-ci/typos/blob/master/docs/reference.md)           | `files.extend-exclude`                   | A dedicated field, and skipping excluded directories during the walk                                                 | It uses gitignore syntax, which would be a second pattern syntax beside `overrides`.                                                                                                                                              |
| [Oxlint](https://oxc.rs/docs/guide/usage/linter/ignore-files.html)                 | `ignorePatterns`                         | A dedicated field with patterns relative to the configuration                                                        | It uses `!` to include a path again; see below.                                                                                                                                                                                   |
| [markdownlint-cli2](https://github.com/DavidAnson/markdownlint-cli2#configuration) | `ignores`                                | A dedicated field, applied before files are listed                                                                   | It also reads `ignores` from nested configuration files. We read one configuration file.                                                                                                                                          |
| [Biome](https://biomejs.dev/guides/configure-biome/)                               | `!` and `!!` entries in `files.includes` | Nothing                                                                                                              | This format needs an include list whose order matters. Our inputs come from the command line and the supported formats, so there is no include list to negate.                                                                    |

We reject `!` patterns for two reasons. To include a path again, the walk would
have to enter directories that it can otherwise skip. ESLint's documentation
shows the result: after `build/**`, a later `!build/test.js` has no effect.
Second, `globset` reads `!` literally, so accepting the pattern would silently
exclude nothing. The cost is that excluding all but one file in a directory takes
several patterns.

An override's field is also `exclude`, with the same pattern rules. At the top
level it keeps files out of discovery. In an override it stops that override from
applying. Ruff uses one name at several levels the same way, with `exclude`,
`lint.exclude`, and `format.exclude`.

#### Excluding files named directly

By default we check a file named directly, even if `exclude` covers it.
`--force-exclude` is for callers that don't choose the paths. The sources were
reviewed on 2026-12-11.

| Tool                                                                                                  | What it does with a named file that is excluded                                                                                                | What we follow                                                                                          | What we don't follow, and why                                                                                                                                                                                                                                   |
| ----------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://docs.astral.sh/ruff/settings/#force-exclude)                                           | Checks it, unless `--force-exclude` or the `force-exclude` setting is on. With no files left, it warns and succeeds.                           | The default, the flag's name and meaning, and success with a message when no files are left             | The setting. It would change what naming a file means for everyone who uses the configuration, and only the hook's command needs it.                                                                                                                            |
| [typos](https://github.com/crate-ci/typos/blob/master/docs/reference.md)                              | Checks it, unless `--force-exclude` is on. It then skips the file without a message.                                                           | The flag, which reuses the existing exclusion patterns, and checking each parent directory against them | Skipping without a message. The caller named the file, so a run that didn't check it says so.                                                                                                                                                                   |
| [Black](https://black.readthedocs.io/en/stable/usage_and_configuration/the_basics.html#force-exclude) | Formats it, unless it matches `--force-exclude`, which takes its own regular expression. With no files left, it prints a message and succeeds. | Success with a message when no files are left                                                           | A separate pattern. A project would have to list the same paths twice, and the two lists could come to differ.                                                                                                                                                  |
| [ESLint](https://eslint.org/docs/latest/use/command-line-interface#--no-warn-ignored)                 | Skips it and reports a warning. `--no-warn-ignored` hides the warning.                                                                         | Telling the user that a named file was skipped                                                          | Skipping by default, because a person who types a path wants that file checked. ESLint's message is a lint warning, so `--max-warnings 0` fails on it. Ours is a note on standard error and never affects the exit code, so it needs no second flag to hide it. |
| [Biome](https://biomejs.dev/reference/cli/)                                                           | Skips it. A run with no files left fails unless `--no-errors-on-unmatched` is on.                                                              | Nothing                                                                                                 | A second flag for the empty case. With `--force-exclude` that case is always expected. A directory or glob that matches nothing is still an error, because it is probably a typing mistake.                                                                     |

### Baseline files in discovery

| Tool                                                                                                  | What it does                                                                     | What we follow                              | What we don't follow, and why                                                                |
| ----------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------- | -------------------------------------------------------------------------------------------- |
| [Gitleaks](https://github.com/gitleaks/gitleaks/blob/master/detect/detect.go)                         | Skips the baseline and the configuration file that the run uses, by path         | Skipping the run's own baseline by path     | We still check the configuration file, because a project can write rules for it.             |
| [detect-secrets](https://github.com/Yelp/detect-secrets/blob/master/detect_secrets/filters/common.py) | Skips every file with the baseline's name                                        | Skipping the baseline with no configuration | We compare the whole path. A file with the same name in another directory is ordinary input. |
| [ESLint](https://eslint.org/docs/latest/use/suppressions)                                             | Stores suppressions in a JSON file, which its default configuration doesn't lint | Nothing                                     | We lint JSON by default, so we need the rule above.                                          |

Both scanners also skip a baseline that the user names as an input. We report an
error for `--write-baseline`, because the run would overwrite that input.

## Cost accounting

Price assumptions, shared budgets and usage reports follow the
[accounting contract](accounting.md). During a cost estimate the host makes
no model requests. Command workers retain network access under the
[worker threat model](rules.md#worker-threat-model).

For an ordinary check with `--budget`, keep the [cost summary](accounting.md#accounting-and-admission)
on stderr even with `--quiet`, `--verbose` or `--accounting-report`. Quiet mode
filters findings. A clean run can still cost money. Verbose mode adds cache
details but never dumps requests. Use the report file for individual attempts,
including on partial failure. This keeps JSON and SARIF findings on stdout
intact. With `--plan`, write the JSON ledger or its [summary](#choosing-a-preview-for-an-agent) to stdout and the
[cap comparison](accounting.md#comparing-a-full-plan-with-the-cap) to stderr.
Watch sessions keep one JSON ledger on stderr at session end.

Budgeted policy tests print the same short execution summary as checks.
Use `test --ledger-json` with a budget for the full execution ledger on
stdout instead of pass lines and trial statistics, even on partial runs.
Reject this option with `--list` or `--plan`.
Personal Skills
needed a short default. An opt-in stdout stream keeps diagnostics separate
and avoids introducing another file that could overwrite a fixture.

The [Command Line Interface Guidelines](https://clig.dev/#output) recommend
separating diagnostics from pipeline data and reducing output under `--quiet`.
We follow the stream convention and keep the single cost line visible under
the CLI's severity filter. [Claude Code's scripted mode](https://code.claude.com/docs/en/headless)
includes estimated conversation and model totals in JSON and offers streamed
events. We keep accounting in its own file so scripts can select it independently
of the findings format. [Aider's options](https://aider.chat/docs/config/options)
document single-message execution but give no quiet-mode cost guarantee.
These product comparisons use published documentation, without testing specific
installed versions.

[Shneiderman (1996)](https://www.cs.umd.edu/~ben/papers/Shneiderman1996eyes.pdf)
describes giving readers an overview and letting them request details.
We adapt that visualization principle to the summary and report file.
It supplies no evidence about which CLI stream or flag users prefer.

## Caching options

Remote execution shall enable the [decision cache](decisions.md#persistent-decision-cache)
by default. `--cache-dir DIR` shall select its directory, defaulting to
`.omnicaliber-cache` relative to the working directory. `--cache-ttl-seconds`
shall default to 1,209,600 and accept integers from one through 31,536,000.
`--cache-namespace` shall default to `default`; a changed value shall force misses.
`--no-cache` shall bypass cache initialization, reads, writes, and coalescing.

Keep cache paths stable across format changes. Use lowercase names for
cache directories and files. Put format versions in lookup keys or database
tables. The `views/` directory holds extracted content, `decisions.sqlite3`
holds decisions and network observations, and `links-<digest>.index` holds
the incoming link index for a project.

### Named remote caches

`omnicaliber check` shall use one persistent cache per invocation. For example,
CI and a developer can use the same project configuration.

```json
{
  "cache": { "remote": "docs-route-1" },
  "rules": { "omnicaliber/no-em-dash": {} }
}
```

Apply the [host overrides](#trusted-git-worktrees) before remote selection.
A remote run shall ignore existing worktree results. Use the remote name
as the cache namespace. Reject a conflicting nondefault namespace,
explicit worker storage, sandbox-only execution, watch mode and reuse
estimates when remote storage is active. Planning and `--no-cache` bypass
the adapter. Other hosts retain their own storage policy.

Read `OMNICALIBER_CACHE_ADAPTER` from the host process environment. It must
be an absolute executable path. The project cannot choose an executable,
endpoint, token or write policy. The host must authorize both the project
and the requested name before sharing results. Only enable the adapter
for trusted inputs and code. Every reader of a named cache must have
permission to read the option labels, source quotes and explanations
that reviews can store there.

1. Invoke the adapter directly with arguments `pull NAME DIR`. Give it a
   fresh temporary directory (mode `0700` on Unix) and private pipes for
   stdin and stdout. Discard adapter stderr for every operation. The adapter shall
   authorize the name, prepare `DIR/cache` for the check and write the
   line `ready` followed by LF. A failed handshake or missing directory
   stops the check with exit 2 before provider work.
2. Keep the adapter open throughout the check. For each batch of
   [eligible decisions](decisions.md#selective-remote-decisions), send
   one LF-terminated JSON array of distinct keys in first occurrence
   order. Each key is a 43-character
   digest. Collect up to 256 requests for up to two milliseconds after
   taking the first queued key. Allow one batch in flight and queue up to
   256 more requests. Wait for one LF-terminated JSON array of
   `[key, result]` pairs in the same order. Each result is a remote
   decision value or explicit `null` for a miss. Reject missing, extra or
   mismatched keys, invalid JSON and replies above 32 MiB including LF.
   For a reply that would exceed the limit, the adapter may return
   `split` followed by LF. Halve that group and retry both parts within
   the original deadline. Reject a split of a single key. Check framing, response shape and key
   order in all parts before releasing a miss to the provider.
   Fail the affected lookup before provider work on a protocol error.
   Close stdin after evaluation and require EOF and successful adapter
   exit before publication.
3. Only `OMNICALIBER_CACHE_PUBLISH=1` enables publication. Accept `0` or
   absence for read-only operation. Reject other values. When enabled,
   invoke `publish NAME DIR` with the same directory after the check returns
   an exit code, including 2 for a partial check. Skip publication if the
   check aborts or the reader fails. A failed publication returns 2 and
   preserves the check output. Allow 120 seconds
   each for startup, each exchange, shutdown and publication. Discard
   staging after the run. Never copy entries to
   or from a persistent local cache during remote operation.

Decide reuse separately for each model response and extracted view.
Keep complete, validated responses with their raw scores, even when a
rule finds a score inconclusive. On a hit, the rule applies its thresholds
again. Exclude failed, missing, malformed and skipped responses. Share
views only when the adapter allows them and the view qualifies for reuse.
Local caches save eligible entries as they finish. Remote publication
leaves the check status, findings, failures and usage accounting intact.

To measure a remote check, set `OMNICALIBER_CACHE_TRACE_DIR` to a fresh
private directory per check. After startup the CLI creates `batches.jsonl`.
Each row gives the distinct key count, first request's queue wait, collection and
exchange durations in microseconds, outcome, and validated hit and miss
counts (null on failure). The inclusive range from `first_group` through
`last_group` numbers outgoing lookup lines from one, including split parts.
Adapters can use those ordinals to correlate attempts without logging keys.
Trace creation and write errors fail the session. Leave the variable unset
for ordinary checks.

On Unix, stop the adapter and its descendants on timeout or termination.
Remove the directory when handling a termination signal. An uncatchable
signal such as `SIGKILL` can leave the directory behind.

### Remote checks in CI

Use `check --cache-access reader` or `check --cache-access publisher` with
the same configuration as the job. This command takes no files. It reads
the policy and prints JSON without starting rules or calling providers.
Only `{"role":"publisher","status":"allowed","reason":null}` confirms the
publisher permission. A rejection has status and reason `denied`. Other
failures have status `unknown`. Exit 0 only for allowed and 2 otherwise.

Invoke `probe-reader NAME DIR` or `probe-publisher NAME DIR` with fresh
staging. Require exit 0 and exactly `allowed` followed by LF. Exit 10
means authorization or scope rejection and 11 means `connectivity`.
Report `startup` for a missing executable or launch failure,
`connectivity` for timeout, and `unknown` for unsupported operations
or unrecognized responses. Report configuration errors as `configuration`,
a missing remote as `remote_required` and overrides as `remote_bypassed`.
Never pass through adapter error text. Limit probe and publication
output to 1024 bytes each and apply the same 120 second deadline.

For a check with files, `--require-remote` rejects local policy,
`--no-cache`, directory overrides including `OMNICALIBER_CACHE_DIR`,
worktree storage and incompatible host settings before provider work.
It conflicts with planning and watch mode. A probe cannot guarantee
that a later pull or write will succeed.

`--cache-only` implies this requirement and requires `--budget` and
`--accounting-report`. It prints the `cache_only` status as a JSON object on stdout in place of findings, never publishes
and records [outstanding work](accounting.md#cache-only-results).
Include `reason: null` for `complete` and `outstanding`. For `failed`, exit
2 and give a fixed reason on stdout even if no report was created.
Use `remote_required` and `remote_bypassed` for remote policy failures,
`startup` for staging failure, `pull_failed` for failure to open the
adapter session, and `lookup_failed` for a failed reader exchange or
shutdown. Use `report_failed` for report destination errors and
`check_failed` for other failures. Report the first recorded reason.
A failed pull alone cannot establish that a grant was denied. Never
include adapter output or raw error messages in the reason.
Use trusted rules and extractors. The provider block covers host model
requests. External programs retain their own network access.

After publication require one JSON object on stdout, for example
`{"inserted":1,"existing":2}`. Require exactly these two unsigned
64-bit integer counts with a representable sum. Missing or malformed
receipts fail the check even on exit 0. Preserve the
[reader and publication results](accounting.md#remote-reader-and-publication-results) on failure.

### Why separate permission, work and publication?

- Follow [Google Cloud IAM](https://docs.cloud.google.com/iam/docs/testing-permissions)
  in asking about the caller's permission on the selected resource.
  Expired grants can still produce a successful plan. Reject plans and
  read access as evidence of permission to publish.
- Follow [actions/cache](https://github.com/actions/cache) in exposing
  lookup results separately from saving. A single hit flag cannot describe
  a mixed run. Validate each returned decision because an existing key
  can hold an expired answer.
- Build Systems à la Carte
  separates the choice to rebuild from task ordering. Likewise count the
  work that needs a fresh result before admission. In one offline trial
  2,453 misses produced only 2,451 budget skips. Dynamic checks may discover
  more work after an answer arrives.
- Follow [PostgreSQL RETURNING](https://www.postgresql.org/docs/current/dml-returning.html)
  in reporting what the write actually changed. A comma broke a consumer
  of the publication message. Use typed counts and reject log parsing.
  None of these comparisons establishes the cost of downstream requests
  or proves that another reader can retrieve an acknowledged write.

### How other tools address a remote cache

The endpoint tells a client where to connect. The namespace identifies
which results it may request there. A host can reach the same service
through a loopback port or a private network address. Conversely, two
repositories can use the same origin and require separate namespaces.
An origin alone cannot distinguish those repositories. The adapter must
check the namespace against the host grant before sending credentials.

- Follow [Bazel](https://bazel.build/reference/command-line-reference)
  and [Pants](https://www.pantsbuild.org/dev/reference/global-options)
  in separating the server address from the instance name. Bazel uses
  `--remote_cache` and `--remote_instance_name`. Pants uses
  `remote_store_address` and `remote_instance_name`. Require an explicit
  name for remote checks so a missing name cannot select another project.
- Follow [sccache](https://github.com/mozilla/sccache/blob/main/docs/S3.md)
  in letting the host supply the endpoint independently of the key prefix.
  This lets a runner change network routes without editing project files.
  Treat the namespace as a selection, never as proof of access.
- [Nx](https://nx.dev/docs/reference/nx-json) permits `nxCloudUrl` in
  `nx.json`. [Turborepo](https://turborepo.dev/docs/reference/configuration)
  separates `apiUrl` from `teamId` in `turbo.json`. Adopt that distinction
  but keep destination authority on the host. A change to a checked-in
  file must not redirect a runner's token or transcripts to a new origin.
- [DVC](https://doc.dvc.org/user-guide/data-management/remote-storage/http)
  associates a name with a URL and supports local credential settings.
  Adopt the separation of credentials from project data. Defer a registry
  of multiple destinations until one runner needs to select among them.

### How other tools populate a remote cache

A developer can already have a transcript that CI needs. If a local hit
ends the lookup, the shared cache can stay empty. With remote storage
selected, the first authorized writer computes and publishes a remote
miss even when the same worktree has a copy. This can repeat work once.
It also avoids uploading results produced under a different trust policy.

| Comparison                                                           | Decision and reason                                                                                                                                                     |
| -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ccache](https://ccache.dev/manual/latest.html)                      | Adopt remote-only storage. Leave out its optional `reshare` behavior because a local hit does not establish permission to upload old results.                           |
| [Turborepo](https://turborepo.dev/docs/reference/run)                | Adopt the ability to omit a cache entirely and distinguish reading from writing. Exclude mixed and write-only combinations so every writer checks for prior work.       |
| [Bazel](https://bazel.build/remote/caching)                          | Adopt explicit control over uploads so CI can publish and developers can read. Keep the destination in host settings to prevent a project from redirecting credentials. |
| [Gradle](https://docs.gradle.org/current/userguide/build_cache.html) | Defer local-first lookup and copying remote hits back to disk. These introduce a second retention policy for transcripts and complicate the empty-remote case.          |
| [DVC](https://doc.dvc.org/command-reference/push)                    | Defer explicit synchronization of stored artifacts. A run should publish only eligible results from the authorized scope without an extra command.                      |

### Trusted Git worktrees

Native `check` reads the [project cache policy](rules.md#project-cache-policy)
from the same configuration that selects the rules. A project that sets
`cache.scope` to `repository` shares results across linked checkouts
without changing hook or agent commands. The default `worktree` scope
keeps the existing working-directory cache.

Apply these choices in order.

1. Planning and `--no-cache` bypass the shared store.
2. An explicit `--cache-dir` or `OMNICALIBER_CACHE_DIR` selects that
   directory, even when it spells the default path. The flag wins over
   the environment. This preserves a host's choice of storage in CI.
3. `--worktree-cache LABEL` selects repository sharing with a nonblank
   label for this run. Reject combinations with an explicit directory,
   `--worker-cache` or `--plugin-override`.
4. Otherwise use the [named remote cache](#named-remote-caches) if configured.
5. Otherwise apply the configured local scope. Repository scope uses the label
   `default`. A plugin override suppresses project-requested sharing so
   an unsigned build cannot publish there.

During watch mode, reapply the policy on each cycle. Replace the in-memory
network and decision caches when the selected store changes. Leave the
old files intact. Other commands and hosts retain their own storage policy.

[Resolve both Git paths](../../omnicaliber-cli/src/worktree_cache.rs) with
`git rev-parse --path-format=absolute --git-common-dir --show-toplevel`.
Place entries under `omnicaliber-cache` in the common directory, in a
subdirectory named by the SHA-256 digest of the label. Reject unavailable
Git metadata, symlinked cache directories and, on Unix, group or other
access to either directory. Report a setup error with exit code 2.
Outside a Git worktree, callers can choose `--cache-dir DIR` explicitly.

Share [complete views](prose.md#persistent-view-reuse), including supported
image and OCR derivations, [decisions](decisions.md#persistent-decision-cache),
[URL observations](url-reachability.md#retrieval-cache) and
[issue state](todo-conditions.md#cache). Preserve each cache's keys,
expiry, bypass and error behavior. The incoming link index keeps the
project's absolute root in its identity. Recompute findings against the
current checkout. Separate clones and different labels select different
directories. The shared store survives removal of a linked checkout.

Choose one label per trusted group with equivalent provider routing,
network access and GitHub visibility. Everyone with filesystem access
can read or replace cached evidence, including source text. A label
selects data and offers no protection against other processes running
as the same user. Keep untrusted jobs and repositories on separate
storage under separate permissions.

For decisions, URLs and issues, use a bounded set of file locks under
`pending` to coordinate disk reads through publication. Select one of
4,096 slots by key. After waiting, check the full key and the reader's
freshness policy. Collisions can delay unrelated requests. After five
seconds of contention or a lock error, allow independent work. A failed
or cancelled producer may leave no reusable row. Never infer a result
from lock ownership. View storage already locks each slot.

#### Which cache conventions we follow

[Turborepo](https://turborepo.dev/docs/crafting-your-repository/caching)
detects linked worktrees and shares the main checkout's cache automatically.
We follow its Git-based discovery and allow an explicit directory to take
priority. We require a project choice before sharing because cached views
can contain private text. Keeping the incoming link index specific to a
root avoids restoring absolute paths from a sibling checkout.

[Nx](https://nx.dev/docs/reference/nx-json) offers `cacheDirectory` in
project configuration and [shares across clones](https://nx.dev/blog/nx-23-2-release).
We follow its project-level setting so every agent sees the policy.
We stop at one Git repository. Independent clones can use different
credentials or deployments even when their remotes match.

[Gradle](https://docs.gradle.org/current/userguide/build_cache.html) offers
a persistent opt-in and a command-line switch. We follow that division
so developers can bypass reuse for one investigation.
[sccache](https://github.com/mozilla/sccache/blob/main/docs/Local.md)
lets the environment select a directory. We keep that control for
runners and avoid a user-wide default that mixes unrelated repositories.

[Git](https://git-scm.com/docs/git-worktree) shares local repository
configuration across worktrees by default. We use its common directory
for storage. We leave the scope in the versioned lint configuration so
reviewers can see the policy and new clones receive it. Giving that
file authority to grant worker access would let a branch enable data
exchange between plugins and other checkouts. The invoking host retains
that choice.

#### Why lock slots instead of the whole store?

[Go's module downloader](https://go.dev/src/cmd/go/internal/modfetch/fetch.go)
locks a module version and checks the archive again after waiting.
We follow that second check. A late reader can use a completed result
even if the producer has exited. We hash requests into a fixed number
of slots because creating one lock file per URL would grow the lock
directory even after older observations expired.

[Gradle's dependency cache](https://docs.gradle.org/current/userguide/dependency_caching.html)
releases its metadata lock during downloads. We also keep the database
free during network calls. A metadata lock alone would let several
agents pay for the same model request. Hold the separate slot lock
through the fetch and write, with a bounded wait like
[NGINX's proxy cache](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_cache_lock).
The timeout lets another agent proceed if the producer stalls.

Worker storage uses one short transaction lock for admission and
replacement because all plugins draw from the same byte budget.
Do not hold that lock between callbacks. A worker could wait on
another rule or never send a write. Two workers can still compute
the same missing value.

### Git visibility

When a native cache writer uses the default `.omnicaliber-cache` directory,
it shall try to add a local `.gitignore` before it writes generated files.
The rules cover the ignore file itself, sync indexes, view slots and locks,
and the decision and proposal databases with their SQLite sidecars.
A check in a fresh repository shall leave Git status unchanged.
The CLI shall preserve an existing ignore file, skip a symbolic link to a
cache directory, and leave other cache locations under user control.
If the CLI cannot install the rules, cache files can appear in Git status.
An ignore failure shall leave cache reads and writes available.

We follow [pytest's cache provider](https://docs.pytest.org/en/stable/_modules/_pytest/cacheprovider.html)
by keeping the rules inside the cache. We match generated names because
pytest's `*` would also hide a user's notes in an existing directory.
[Git](https://git-scm.com/docs/gitignore) scopes these patterns to that directory
and continues to track committed files.

[IntelliJ IDEA](https://www.jetbrains.com/help/idea/set-up-a-git-repository.html)
documents project exclusions and local Git exclusions. We leave both to the
user. Editing either would change repository settings during a check.
An [empirical study of GitHub repositories](https://arxiv.org/abs/2605.16701)
found that projects commonly include `.gitignore`. It did not compare cache
locations or measure accidental commits. We use Git status and repeat
checks to verify visibility and reuse.

### Cache reports

Native `check` shall enable [persistent view reuse](prose.md#persistent-view-reuse)
by default, including for local rules. Use the cache directory, namespace and
TTL above. Planning and `--no-cache` bypass view storage.
Report view hits, misses and skipped operations under `view_cache` in the
accounting ledger. With `--verbose`, print a summary when a view lookup occurs,
unless the ledger goes to stderr. Use the singular for one hit or one miss,
as in `View cache: 1 hit, 1 miss, 0 skipped`. Verbose watch mode shall print the counts for each
cycle it reports. An unchanged idle refresh stays silent.

When `check` opens the decision cache, it shall report hits, misses,
[hit rate and estimated savings](accounting.md#cache-accounting) on stderr. Watch mode
shall report session totals on exit. A ledger printed to stderr shall contain
the summary as JSON. Otherwise print one line, for example
`3 cache hits, 1 miss (75.0% hit rate), estimated savings $0.02 (50.0% reduction)`.
Omit unknown percentages and count unpriced hits separately. Show zero savings
for zero hits and `unknown` when every hit lacks a price. The text output of
`suggest` shall include the same summary for proposals during execution.

With `--verbose`, show how many distinct starting entries the run reused and
their percentage. The accounting ledger shall include these figures in
`decision_cache_utilization` whenever the decision cache opens. This
[database-wide measure](decisions.md#persistent-decision-cache) covers all
namespaces. A partial check can leave useful entries untouched.

The [GitHub cache action](../../github/setup-cache/README.md) sets
`OMNICALIBER_CACHE_DIR` and `OMNICALIBER_CACHE_NAMESPACE` in the process
environment. Commands that accept the corresponding flags use these values
before the built-in defaults. Explicit flags take precedence.

Only `check` accepts `--decision-trace FILE`. It requires `--trace-salt FILE`
and conflicts with `--no-cache`, `--plan` and `--watch`.
When the decision cache opens, the CLI reads 32 random bytes from the salt
file and creates a [private trace](decisions.md#decision-cache-measurements).
An existing output file or a salt of the wrong length fails initialization.
Local checks that never open the cache produce no trace.

Lint and [MCP](mcp.md#transport-and-invocation) accept the shared cache and
dotenv options. MCP resolves relative paths against its workspace root.
`plugin test-suite` accepts only `--no-cache` and `--cache-dir` for network
checks. `suggest` accepts dotenv options and its own proposal cache file and
namespace. It rejects `--no-cache`, `--cache-dir` and `--cache-ttl-seconds`.
Other commands reject these options.

URL reachability uses the same directory and SQLite database, with a separate
`url_fetches_v1` table. The CLI owns one retrieval service per invocation and
shares it across files and watch generations; client-construction failures
exit with code 2. `--no-cache` also bypasses URL caching. URL observations
use the [rule's TTL](url-reachability.md#retrieval-cache); the CLI TTL and namespace
options above apply to views and model decisions.

Local-only runs and `--plan` shall not open or create a decision cache. Remote
runs shall still require credentials even when every decision is cached.
Changing the provider key alone shall preserve cached decisions. Use separate
`--cache-namespace` values when accounts route the same model to different
deployments. Restrict access to the cache directory to trusted readers and
writers. Explicit cache options shall not cause local rules to require a provider.
A blank namespace shall fail when opening a cache. Invalid TTL arguments shall
fail argument parsing. Users may select a new namespace after a model update,
or bypass caching for independent repeated evaluations.

### Worker storage

Only `check` accepts `--worker-cache DIR --worker-cache-scope LABEL`.
Supply both to grant [local worker storage](rules.md#local-worker-cache).
Choose a dedicated private directory and a nonempty label for the trust
context. The directory is relative to the working directory. A plan never
opens it. The grant conflicts with `--no-cache` and `--plugin-override`.
When repository sharing is active, `--worker-cache-scope SCOPE` alone
grants access to the shared directory's `workers` store. An explicit
`--worker-cache DIR` keeps workers local even when project policy shares
built-in results. Without the worker scope, shared
built-in caches grant no worker access. The decision namespace, lifetime
and GitHub action have no effect on worker storage.

### Individual cache diagnostics

`check --cache-diagnostics FILE --trace-salt SALT` shall
write a separate JSON report, even with `--no-cache`. Require a new file
(owner access only on Unix) and a private salt of 32 random bytes.
Reject watch, plan, fix, dry-run fixes and simultaneous decision tracing.
A report write failure must surface alongside any check error. Leave
ordinary output, storage policy and provider admission unchanged.

Version 2 identifies the selected inputs by a salted fingerprint of their
sorted command-line names. The CLI shall record only the current observations.
Each report stands alone. Comparing reports requires no source, cache,
salt file or provider access.

Keep the working directory, input names and salt fixed across captures.
Before comparing, verify the version and input fingerprint in both reports.
Reject malformed observations. A damaged report can hide a second candidate
and make a match look unique.

Match a [view](prose.md#persistent-view-reuse) by artifact and step and a
[decision](decisions.md#persistent-decision-cache) by rule and host artifact
fingerprint. Request IDs and event positions only identify events within one run.
For repeated decisions, pair an exact request fingerprint only if it occurs
once on each side for that rule and artifact. Compare components only
for unique pairs. Report unmatched prior events separately from current
events with missing or ambiguous evidence. Matching inputs cannot establish
that a cache entry survived or that the two requests target the same passage.

Record each selected artifact rule with fingerprints for available source
bytes, evaluation identity, named inputs and returned findings. Record
local link lookups and their answers, including missing destinations.
Record file set membership separately. For [plugin collections](prose.md#plugin-collections),
accept `unverified_dependencies` and `implementation_changed` as reasons
to bypass a stored response or skip a write. In the comparison report,
`observed.view_hits` counts view hits in the second run. Keep these separate
from decision hits in `observed.cache_hits` and from estimated savings.

Report changes in these observations
even when the host cannot establish the full dependency scope.

Only count completed synchronous prose and Markdown checks on Markdown
inputs without explicit derivations. Require a complete artifact, no unread
text, identical source and evaluation inputs, and identical findings.
Treat missing evidence, ambiguous matches and unobserved dependencies as
unknown. Flag changed results under identical observed inputs as
`hidden_change` and exclude them from potential savings.

Compare model requests separately. Fingerprint validated answers to
ungrounded decision requests. Reusing an answer need not preserve the
rule's findings. Count only observed provider attempts whose requests and
answers matched, and only when every consumer of a shared call qualifies.
Require an explicit origin for shared hits. A null origin denotes a
stored result. A numeric origin must identify an observed attempt with
the same request inputs. Report hits separately. For one successful
attempt use the reported cost
or the accounting estimate when available. Leave the potential USD total
unknown for unpriced calls or retries. These estimates shall never affect
admission, accounting, storage or execution.

Keep both reports private. Rule IDs, routes and equality patterns are visible.
Fingerprint source and request components under separate names. Omit raw
paths, documents, prompts, answers, credentials and credential digests.
Never submit extra requests to explain a result.

#### Which comparisons apply

- Follow [Gradle and Develocity Build Scans](https://docs.gradle.org/current/userguide/build_cache_debugging.html)
  in showing which task inputs differ. Keep comparisons local because even
  pseudonymous reports link activity across runs.
- Use [Bazel's paired execution logs](https://bazel.build/remote/cache-remote)
  to isolate one edit. Reject a clean rebuild as a diagnostic prerequisite.
  Clearing the cache destroys evidence and can force paid calls.
- Follow [dbt's state selectors](https://docs.getdbt.com/reference/node-selection/methods)
  in separating categories of change. Reject treating an unseen request as
  new. A rule can submit several requests without stable node IDs.
- Follow [Apache UIMA views](https://github.com/apache/uima-uimaj/blob/main/uimaj-documentation/src/docs/asciidoc/tug/tug.multi_views.adoc)
  in separating one representation from its consumers. A route describes
  which rules can read a view. It cannot prove that an adapter ran.
- Borrow dependency fingerprints from the verifying traces in
  Build Systems à la Carte.
  Reject using the diagnostic trace to schedule work. Its fields explain
  differences and can omit dependencies that the real key must retain.

## Watch mode

`--watch` shall re-run the per-file pipeline, including
[worker rules](#worker-rules-in-the-main-command), whenever a watched file changes and
keep running until interrupted with Ctrl-C, exiting with status 0. Each cycle
shall re-read, re-parse, and re-check the current files, so a cycle's findings
equal a fresh one-shot run of those files. Findings shall be rebuilt against the
current snapshot every cycle, even when a reused judgment comes from the cache.
Cycle findings shall print to standard output and a one-line status to standard
error; input and configuration failures shall be reported without ending the
session so a mistake corrected on disk recovers on the next cycle. Directory and
glob inputs shall expand once, at startup, using the configuration's `exclude`.
`--force-exclude` filters named files at the same point, and the session shall
end at once if that leaves none. An invalid configuration at startup shall
therefore fail the run in both cases. Files created later and later edits to `exclude` take effect on restart.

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
OCR command adapter) shall be killed rather than run to its deadline, so no paid
extraction is billed for a superseded cycle, and an in-flight remote decision
request shall be abandoned rather than paying for an answer against stale input.
Extraction with no cancellation point, in-process PDF parsing, shall run to
completion, but its result shall be discarded with the superseded cycle; from
the session's view the cycle was cancelled. Any charge already incurred shall be
retained for budgeting, not erased. Ctrl-C during a subprocess-backed extraction
shall end the session promptly rather than waiting out the extractor's deadline;
in-process PDF parsing has no cancellation point and is drained first.

A change that arrives while a cycle runs shall start another cycle, even when the
first one finishes before the session can cancel it. The session shall not report
a cycle that a change has made stale.

`--watch-debounce-ms` shall coalesce a burst of filesystem events, defaulting to
250 and accepting integers from 0 through 60,000. Reading a watched file shall not count as a change.
`--watch-poll` shall poll for changes instead of using native events, for
filesystems without reliable native events such as Docker bind mounts and
network drives. Both options require `--watch`.

The watcher shall observe the named inputs, the configuration, and the files that
the configuration makes a check depend on: plugin manifests, worker programs and
scripts, `sources`, and extractor programs. It shall also observe the budget file
and the environment file. Without `--config`, it shall observe every path where the
[configuration search](#configuration-search) looks for a file, so a configuration
created later takes effect. If another file becomes the active configuration, or
the default rules start to apply, the session shall say so on standard error. It
shall also observe the target of a symbolic link to any of these files. It shall watch containing directories without recursing into them, so it
neither misses an editor's write-temp-then-rename save nor exhausts the operating
system's file-watch handles on a large tree. A missing file shall be observed
through its nearest existing parent. A watch error shall start a new cycle,
because the lost event may have been for an observed file. Polling reports the same
error again while it lasts, so a repeated error shall start no further cycle until
that path reports a change. A notice that the system dropped events shall start a cycle. A directory that is removed and created again shall be
watched again. A directory that can't
be watched shall end the session with an error, except for the linked files below. The session shall re-read the
configuration every cycle, so it never serves a stale ruleset, model, or provider.

The watcher shall also observe what the built-in rules read in other files:

- The [project inputs](references.md#cli-project-inputs) file, from `--project` or the
  configuration, and a declared root that is a symlink, is missing, or isn't a directory.
- Each path that a reference looks up in a project, whether or not it exists. For an
  identifier, these are the files that define it. For a directory, one file below it
  counts too, because an empty directory is missing.
- Each record of a declared supersession type.
- Each file that a [`sync` or `sync-consistency` directive](#linked-source-files) links.
- The symlinks inside the project or checkout that lead to any of these paths.

The code that reads these files shall record their paths. The session learns a path
only after a check has read it, and the file could change before the session observes
it. After a cycle that reads a path for the first time, the session shall therefore
run a refresh, described below, at once.

The text of a checked file decides which of these paths are read. One whose directory
can't be watched shall therefore not end the session. At the system's limit on
watches, the session shall stop watching every directory that only these paths need, so
that it can still watch the others. In both cases it shall say so on standard error, and
use timed refreshes until it ends.

A worker can read files that the configuration doesn't name, such as modules that
its script imports. The rest of a project's inventory can also matter. For example, a
new file can define an identifier, a symlink whose path defines one can be removed, an edit to `.gitignore` can add or remove targets,
and a directory that couldn't be read can become readable. The
session doesn't observe the whole inventory, because a large tree could exhaust the
file-watch handles. When a cycle runs a worker rule or a rule that reads project
inputs, or reads a file with a [format adapter](rules.md), the session shall therefore
run again after `--watch-refresh-seconds` without a change. The default is 30, from
1 through 86,400. A refresh shall check every input and print the completed report
only if it differs from the last one. Slow refreshes can still emit
[URL check progress](#url-check-progress) on standard error before the report
is ready. A refresh shall reuse cached model decisions, so it
repeats a paid request only with `--no-cache` or after the cache entry expires. A
refresh shall not cancel a running cycle. Other built-in rules on bundled formats
shall not cause timed refreshes.

Comparable tools also let the code that reads a file register it. Rollup has
[`this.addWatchFile`](https://rollupjs.org/plugin-development/#this-addwatchfile),
webpack has [`addDependency` and `addMissingDependency`](https://webpack.js.org/api/loaders/#thisadddependency),
and Sphinx has [`note_dependency`](https://www.sphinx-doc.org/en/master/extdev/envapi.html).
TypeScript's watcher also observes
[files that appear to be missing](https://www.typescriptlang.org/docs/handbook/configuring-watch.html).

`--watch` shall accept `--budget`. One account shall cover the whole session,
including cancelled cycles, and the session shall print its ledger to standard
error when it ends. A changed budget file shall fail each cycle with an error that
asks for a restart, because the new assumptions can't apply to money already
counted. Restoring the file shall let checks continue. Changes to process
environment variables also need a restart.

A configured `reporter` shall not run in watch mode, and the session shall say so
once. Output shall be text unless `--output-format` names another format.

`--watch` shall reject stdin and conflict with `--plan`, `--accounting-report`,
`--estimate-reuse-from`, and `--write-baseline`. A read-only `--baseline` and `--project`
remain supported and are re-read each cycle.

[Watch loop](../../omnicaliber-cli/src/watch.rs), [CLI tests](../../omnicaliber-cli/tests/cli.rs),
[worker rule tests](../../omnicaliber-cli/tests/plugin_watch.rs), and
[tests of rules that read other files](../../omnicaliber-cli/tests/watch_reads.rs) cover this behavior.

## Live website inputs

The separate [website capture host](websites.md) accepts an HTTP(S) URL, saves
browser evidence, and can invoke this CLI on the resulting HTML and images.
The Rust CLI itself continues to accept local files and stdin. Website capture
options and exit semantics belong to the host contract.

## Extractor deadlines

Each extractor's `timeout_seconds` shall bound each invocation, including pipe
I/O. The default is 60 seconds, or 600 for `audio-transcript`, and the range is
1 through 86400 whole seconds. Timeouts shall produce exit status 2 while
retaining independent completed findings. See the [image lifecycle contract](images.md#process-deadlines) and
[CLI deadline test](../../omnicaliber-cli/tests/adapter_deadlines.rs).

## Email input

The CLI shall detect `.eml` case-insensitively and accept `--format email` for
files or stdin. Email rules shall be explicitly configured and use the same
selection, overrides, baseline and exit-status contracts as other text formats.
MIME parsing failures shall produce input errors. Rules that email doesn't
support shall be [skipped](rules.md#rules-that-cant-check-a-file).
See [Email snapshots](email.md) for decoding and evidence limits.

## Sharing documentation presets

### Try a bundled policy pack

A pack is a versioned preset. For example, `rule list` shows individual rules
but cannot preview their combined effect before a project adopts them.
Run these commands from the repository root.
Use the same mapping options on each command.

```sh
omnicaliber pack list
omnicaliber pack inspect adr@1
omnicaliber pack try adr@1
omnicaliber pack init adr@1
omnicaliber check '**/*.md' 'docs/decisions/[0-9][0-9][0-9][0-9]-*.md'
```

The second glob requires evidence even if the first finds a guide. Keep both
in CI. A plain check of the guide alone cannot establish that the policy
still covers any decisions.

- `list` prints the offline catalog as JSON. Use the exact ID.
- `inspect` prints JSON with attributed layers, effective configuration,
  project inputs, file globs and any input discovery error. It checks discovery,
  not the contents of the records.
- `try` defaults to the regular JSON check report. For `adr@1`, offer a
  [summary](#choosing-a-preview-for-an-agent). Neither inspection nor preview
  writes project files or loads the checkout's policy. Preview uses temporary
  project inputs, bypasses caches and skips dotenv loading.
- `try --text` shall print normal text findings with locations and send rule
  coverage, failures and instructions for inspecting settings to stderr.
  Keep the check exit status. Reject combining this mode with `--summary`.
  Like [WebStorm's Problems window](https://www.jetbrains.com/help/webstorm/problems-tool-window.html),
  pair a problem with its source and let the author rerun the inspection.
  Adapt its source preview to a path and line. Omit decision excerpts so
  clean records cost no lines of body text. Use `pack inspect` to review
  settings or omit `--text` for JSON. A rerun reads current files and can
  see different evidence.
- `init` checks discovery and writes editable `omnicaliber-project.json`
  followed by `omnicaliber.json`. It prints their names as JSON. It refuses
  an existing discoverable configuration (including JSON5 or an ancestor)
  or inventory, even on a repeat. An existing `omnicaliber.plugins.lock`
  also blocks initialization because a saved check would load it.
  Each file uses exclusive creation.
  If the second write fails, review the first file before retrying.
  To combine policies, compare the inspected JSON with both local files
  and merge by hand.

Exit 1 means preview found errors. Missing records, incomplete evaluation,
invalid options and initialization conflicts exit 2. Success exits 0.
Initialization does not require a clean preview.

Before evaluating bundled `adr@1`, require at least one discovered record.
Otherwise exit 2 with the expected pattern and suggest `--records DIR`.
Emit no preview on that setup failure. Once a record matches, keep findings
alongside any independent discovery errors. The [pack comparison](#why-bundle-a-snapshot)
explains why we separate setup from review. None of those sources tests
this directory choice. A link outside the default directory can be correct
under the intended mapping, so asking for the directory comes first.

`adr@1` checks local Markdown links labeled `ADR 0001` or `ADR-0001`
against resolved decision filenames. In numbered records it checks
`superseded_by` frontmatter for invalid identifiers and cycles, and requires
level-two headings named Context, Decision and Consequences. It cannot
infer a missing replacement from prose. Other default rules are off.
Use `--records doc/adr` for another directory (ASCII letters, digits,
underscores and hyphens per segment, no symlinks). Use
`--section 'Context and Problem Statement' --section 'Decision Outcome'`
to replace the entire heading list. Use the globs from inspection after
remapping. For other numbering schemes edit the facet paths, override,
reference definition, link pattern and CI glob together.

### Which options belong to each source?

The same source rules apply to `inspect`, `try` and `init`. Reject mismatched
options before reading the source or writing project files.

| Source            | Settings                                                 | Approval                                                       |
| ----------------- | -------------------------------------------------------- | -------------------------------------------------------------- |
| Bundled `adr@1`   | `--records` and repeated `--section`                     | Reject `--approve`                                             |
| Local JSON file   | Use the published settings                               | Optional for inspection and trial, required for initialization |
| GitHub repository | Use the published settings. Only GitHub accepts `--tag`. | Same as a local file                                           |

Keep future policy settings in the pack's JSON rules and overrides. The
bundled decision directory affects both discovery and reference resolution,
so `adr@1` builds those settings together. Even an exported decision pack
uses the directory and headings its author chose. The
[`team@1` test policy](../../omnicaliber-cli/tests/packs.rs) enables
`omnicaliber/no-em-dash` only for `docs/**`. Its author can change the glob
or severity in one override and consumers can inspect the result. Adding
flags for those choices to every operation would invite consumers to
change the scope between review and installation.

[Checkov's migration guide](https://www.checkov.io/1.Welcome/Migration.html)
records the consolidation of three flags into `--skip-download`. A user
[reported breakage through a configuration file](https://github.com/bridgecrewio/checkov/issues/5689)
after flag removal. We follow the consolidation principle by sharing
source options across operations. We keep pack-specific flags out of new
policies to avoid a similar migration. Neither example needs a generic
parameter language.

### Why bundle a snapshot?

[Mintlify CI](https://www.mintlify.com/docs/deploy/ci) documents separate
pull request checks and warning versus blocking behavior. We followed the
separation of link checks from general prose advice. We adapted the
review step to a local preview before installation. A maintainer can
judge noise before making errors block CI, and an agent can read findings
without a deployment account. These are vendor descriptions. We did not
measure Mintlify's accuracy.

[Vale's Std package](https://vale.sh/explorer/std) lists rules and shows
both name-based sync to the latest version and a versioned archive URL.
We followed the visible rule list and exact selection. We rejected automatic
sync because a fresh checkout could enforce a different policy. Commit both
generated files and pin the CLI version shown by inspection separately.
To update, inspect the new version, diff both objects and apply selected
changes. This costs a manual merge but preserves local overrides. The CLI
never resolves a pack when reading saved configuration.

[Semgrep policies](https://docs.semgrep.dev/semgrep-code/policies) automatically
apply a ruleset's selected mode to future additions. We reject that behavior
for saved checks. We infer a risk from this design. A new rule could
block an unchanged checkout.
A GitHub tag selects a release. Only a matching `--approve` digest checks
that the policy bytes agree with the reviewed copy. Saving the effective
settings lets checks run offline even if the release disappears. Local
edits and changes to the installed engine can still change findings.

[Johnson and colleagues](https://people.cs.gmu.edu/~johnsonb/docs/icse2013.pdf)
interviewed 20 developers who identified false positives and warning
presentation as barriers to static analysis. The study concerned code.
It cannot tell us which headings a documentation team requires or predict
adoption by agents. In our own trial the default headings produced 57
irrelevant findings in MADR. Mapping two names removed them all. Show
the complete settings before adoption and keep unrelated defaults off.

The array in `layers` follows [0076](../decisions/0076-preset-snapshots.md).
The bundled layer has no dependencies. Its rules and overrides use the
same settings as the reference tool below. The CLI also materializes
facet and project inputs for native relationship checks. The reference
tool's restricted importer cannot run this pack. The CLI accepts one reviewed
layer per GitHub release. A pack selects installed rules by ID. Suite membership
stays with the host under [0047](../decisions/0047-self-contained-rule-definitions.md).

### Try a shared pack offline

From a checkout with the debug CLI built and jq installed, run
[the local example](../../examples/presets/try-pack.sh).

```sh
PATH="$PWD/target/debug:$PATH" bash examples/presets/try-pack.sh
```

The example exports a pack, finds a missing Consequences heading, saves
the reviewed policy and verifies a repair in a temporary directory.
To try a pack on your own files, pass a regular file ending in `.json`
instead of a repository URL. Omit `--tag`. The reader rejects symbolic
links and, on Unix, files with multiple hard links. The file and release paths
use the same validator, size limit and approval procedure. Inspection
reports the file path and `source.sha256`. Neither path accepts duplicate
JSON keys, including inside options.

### Share a pack through a GitHub release

Use the same repository URL and optional `--tag` as
[plugin add](#sandboxed-cli-plugins). Without a tag, the CLI requests
[GitHub's latest release](https://docs.github.com/en/rest/releases/releases).
An explicit tag can name a prerelease. Drafts never qualify. The CLI
requires exactly one uploaded `omnicaliber.pack.json` release asset
and reads at most 1 MiB. It uses the plugin downloader, including its
redirect restrictions and optional `GH_TOKEN`.

Publish a bundled decision policy with the following command. Attach the
result to the release. Change the mapping before export if necessary.
The CLI reconstructs the project inputs locally and requires the rules
and overrides to match the corresponding bundled policy.

```sh
omnicaliber pack inspect adr@1 > inspection.json &&
  jq '.layers' inspection.json > omnicaliber.pack.json
```

For a Markdown policy without project inputs, publish a single attributed
layer with the installed CLI version as `engine`. Use the reference tool's
`id`, `author`, `description`, `source`, `rules` and optional `overrides`.
The CLI permits heading-increment, required-sections, no-em-dash and
em-dash-frequency. Use qualified IDs and only `enabled`, `severity` and
`options` in each setting. Overrides can select files and exclusions.
A policy can put all its rules in overrides and leave `rules` empty at
the top level. Set `enabled` explicitly in each override for a rule absent
from the base. This avoids inheriting an implicit disabled default.
The CLI disables unspecified default rules, checks `**/*.md` and writes
only `omnicaliber.json`. Neither form accepts dependencies, component
requests, arbitrary configuration or local mapping flags.

Inspection shows the resolved release, asset ID and SHA-256 of the exact
bytes. Compare the layer and effective settings with your intentions.
Pass the digest with `--approve` to require those bytes on a repeat inspection
or trial. Initialization requires the digest. A moved tag or
replaced asset with different bytes fails before writing. The digest
identifies data. It establishes neither authorship nor permission to
execute code. Review a new digest for updates and merge the inspected
changes manually. Ordinary checks read local configuration offline.

We adapt the review step from [`plugin add`](#sandboxed-cli-plugins).
Its [release installer](../../omnicaliber-cli/src/sandbox/release.rs)
checks approval against the proposed lock, including asset digests and
selected exports. Pack approval covers only the policy bytes.

A publisher can distribute a worker alongside policy data. Selecting
the policy grants no permission to run it. The component example below
separates the request from the operator's lock and host approval under
[0068](../decisions/0068-cli-components.md). The bundled pack contains
no executable requests. Requiring separate approval costs an installation
step but keeps a shared policy from choosing a program to read private files.

### Reference tool

The [reference tool](../../examples/presets/preset.py) demonstrates
[0076](../decisions/0076-preset-snapshots.md). Use Python 3.11 or later
and the trusted OmniCaliber 0.12.0 CLI on PATH. Pin those tools separately
in CI. The tool checks the declared engine against its supported version.
It assumes the operator installed that binary.

### Try a link

From a trusted checkout with the debug CLI built, set these paths before
changing to the consuming project's root. A publisher can send a link to
[docs.json](../../examples/presets/docs.json) at a reviewed commit.
Save just that file as a local input in place of `$docs`. Never run a
script supplied with an untrusted preset.

```sh
export PATH="$PWD/target/debug:$PATH"
preset="$PWD/examples/presets/preset.py"
docs="$PWD/examples/presets/docs.json"
extended="$PWD/examples/presets/extended.json"
```

Run the following in a scratch directory or use an existing Markdown file.

```sh
printf '# Guide\n\n### Setup\n' > sample.md
python3 -I "$preset" inspect "$docs" --file sample.md
python3 -I "$preset" try "$docs" --file sample.md
```

Expect exit 1 and an `omnicaliber/heading-increment` error on line 3.
Change `### Setup` to `## Setup` for exit 0. Neither command changes the
gate. Repeat `--file` for other inputs.

### Compose and publish

Each file shall contain an array of layers. Supply project defaults first,
then shared bundles, then local settings. This tool uses only those inputs
and CLI defaults. It ignores the project's normal lint configuration.
For example, save this layer as `team.json` and publish the output of
`python3 -I "$preset" pack "$docs" team.json > guide.json` at a commit
or as a release asset. It retains the original author's layer.

```json
[
  {
    "id": "team@1",
    "engine": "0.12.0",
    "author": "Guide editors",
    "source": "guides/team.json",
    "description": "Allow a gradual rollout in agent instructions.",
    "extends": ["docs@1"],
    "rules": {},
    "overrides": [
      {
        "files": ["AGENTS.md"],
        "rules": { "omnicaliber/heading-increment": { "severity": "warning" } }
      }
    ]
  }
]
```

- Visit layers in input order, first visiting each layer's `extends` in
  order. Apply identical IDs once at first visit. Reject cycles, conflicting
  definitions, multiple versions of one name and duplicate JSON keys.
  Every supplied layer participates. Use a name made of ASCII letters,
  digits, dots, underscores or hyphens followed by `@` and a positive integer.
- Merge base rules by field. First mention enables a rule unless disabled.
  Later settings replace earlier ones, including the whole options object.
  Apply all [path overrides](rules.md#path-scoped-overrides) afterward in
  layer order, relative to the consumer's working directory. In `inspect`,
  read the winning base settings in `origins.base`. For each path, use
  `configured_by` indexes in the CLI report to look up `origins.overrides`
  and the corresponding settings in `config.overrides`. The last matching
  entry supplying a field wins.
- Allow only `enabled` and `severity` on `omnicaliber/heading-increment`,
  `omnicaliber/no-em-dash` and `omnicaliber/em-dash-frequency`. The last
  also accepts `options.max_per_1000_words`. Reject other settings. Missing
  layers, incompatible engine declarations and unavailable rules shall
  prevent adoption and yield exit 2 alongside independent trial results.
  Invalid structure or conflicting definitions shall stop composition.

### Review and upgrade

```sh
python3 -I "$preset" inspect guide.json --file AGENTS.md
python3 -I "$preset" adopt guide.json --approve "$DIGEST"
python3 -I "$preset" check --pin "$DIGEST" --file AGENTS.md
```

Set `DIGEST` to the reviewed top-level `sha256` from inspection.
Commit `preset.lock.json`. Keep the digest outside the checkout in CI
and repeat the last command there. Each input and the formatted snapshot
must fit in 1 MiB. To upgrade, repeat inspection with the candidate.
Review the unified diff of membership, settings, sources and dependencies,
including the plugin lock, and the effective plan. Adoption shall validate
the digest and CLI configuration before atomically replacing the snapshot.
Failure leaves the prior snapshot intact.

### Add a sandboxed phrase check

Pack `"$docs" "$extended"` together to include
[editorial@1](../../examples/presets/extended.json). Its example repository
is fictitious. For a real deployment, publish the
[sample component](../../wasm-sandbox/README.md#install-and-replay-a-release),
set the repository and tag in the layer and issue a new preset version.
In a staging directory use `plugin add` or `plugin update` with just
`--export avoid` and the requested tag. Follow the normal cooldown,
attestation, host approval and CI pin procedure. Keep the previous host
approval available until the new snapshot passes review.

Pass `--plugin-lock /path/to/omnicaliber.plugins.lock` to both inspection
and adoption. Require the requested repository, tag, manifest version,
`notes-phrases/avoid` prose export and no other grants. The plugin receives
decoded prose and a snapshot. Inspection shall print the verified lock and
grants without running the guest. Only a pinned check runs it. The preset
cannot grant access, select commands or call models. A trial always omits
the component and reports that omission as an error. A missing cache during
locked replay shall preserve independent findings. A host that rejects the
lock can block the invocation entirely.

Run `python3 examples/presets/test_preset.py -v` with the debug CLI built.
Build the guest first to include offline replay with synthetic attestations.

## Sandboxed CLI plugins

The native CLI shall read one `omnicaliber.plugins.lock` in the working
directory. The [author guide](../../wasm-sandbox/README.md) defines the two
release assets and external policy. [ADR 0068](../decisions/0068-cli-components.md)
describes the trust boundary.

- `plugin add` and `plugin update` shall resolve a GitHub repository or exact
  tag and verify both assets against the host's repository, tag and signing
  workflow. With no tag, choose the newest eligible full release among the
  first 100 results. Require publication and both asset updates to be at least
  `minimum_release_age_seconds` old, including for exact tags. Default to
  604800 seconds. Zero still rejects missing or future timestamps.
- Print the proposed lock, including requested data, limits, IDs, digests and
  selected exports. Only `--approve` with the exact review digest may replace
  the lock. Verify the assets, validate selected exports against the project
  configuration and compile the component before replacement. A failed update
  shall preserve the previous lock.
- `plugin fetch --locked` shall populate the host cache from pinned assets or
  `--from DIR` with offline evidence. It shall neither resolve versions nor
  restart the cooldown. Checking shall rehash both assets offline. A missing
  or changed cache entry shall fail dependent checks and preserve other results.
- `plugin inspect` and `describe` shall execute no guest code. Cost estimates
  shall enforce the same component grants and resource limits as checks.
  Inspection shall show source, runtime, verification, digests and grants.
- `plugin test-component MANIFEST -- FILE...` shall ignore project configuration and
  accept only explicit fixtures. `--plugin-override ID=MANIFEST` shall keep
  the approved exports and limits. Both shall report the actual digest and
  unverified status, leave the cache and lock untouched, and respect the
  host's development restriction. The JSON report shall include `component`
  and SARIF shall include it under the run's `properties`.
- `--sandbox-only` or the external policy shall reject command plugins,
  configured executable paths and named sources before execution.

### Repeated sandbox runs

Every invocation shall check host approval, publisher, workflow, grants,
receipt and asset digests before running a release. The host shall compile
portable bytes in the supervised child and reuse the component for that run.
Each call gets a fresh store with its approved memory, fuel and time limits.
Neither a plugin nor a checkout may supply native code to the component loader.

We follow [Wasmtime's parallel compilation guidance](https://docs.wasmtime.dev/examples-fast-compilation.html#enable-parallel-compilation).
Compiling independent functions together uses more CPU at startup but shortens
the part of a Python plugin run that takes the most time. The child still has
240 seconds to become ready.

Our [distribution benchmark](../../wasm-sandbox/README.md#fresh-cli-processes)
targets a median repeat under two seconds for the Python fixture on the
ten-core M1 Max, roughly a third of the serial baseline. Parallel compilation
reduced the median from 5.76 seconds to 0.93 seconds. This is a manual
performance target. It does not change the deadline or gate correctness CI.

[Zed](https://github.com/zed-industries/zed/blob/329ef4875474f3074993e546f7f64034836ef073/crates/extension_host/src/wasm_host.rs#L956-L981)
keeps a bounded cache of incremental compilation results in memory. We keep
compiled code in memory too. A second cache for individual functions would
disappear when the child exits, and the child compiles only one component.
We reject [dprint's on-disk cache of compiled plugins](https://dprint.dev/config/#cache-layout).
A digest of portable bytes cannot authenticate the
[native code Wasmtime would load](https://docs.wasmtime.dev/api/wasmtime/component/struct.Component.html#method.deserialize).
Recompiling avoids trusting another file and tracking engine, configuration,
target and CPU compatibility across upgrades.

## Format views

Choose the registration by what a consumer needs.

- For mapped prose, register an adapter and select it by extension in
  [custom formats](rules.md#custom-formats). For an unfamiliar text
  manifest, a provider can instead require `source`, parse the original
  bytes as UTF-8 and return located occurrences. The parser's structure
  stays private. The [catalog example](../../examples/file-sets/README.md#share-a-dependency-collector)
  uses this route without synthetic prose.
- For a project interpretation, bind a
  [semantic view](rules.md#semantic-views). It can interpret existing
  structure such as parsed JSON. Only file-set workers can consume it.
- For another artifact, select a registered derivation in `extractors`.
  A semantic provider cannot register a new edge.

### Someday

- A shared syntax adapter would need a versioned structure, parse errors
  and a mapping to original bytes before independent rules could use it.
- A plugin derivation could declare source and target formats, an edge
  name and a backend. Core would select the configured edge, validate
  each child snapshot and map child ranges through the parent. A YAML
  workflow could expose embedded Python this way. Report failed
  extraction or mapping as incomplete. A hook declaration shows intent.
  Proving execution needs a trace from the runner.
- A built-in `name-sets` consumer would need a projection from roles and
  fields to names, with an evidence handle per name. Missing fields or
  incomplete coverage would block absence claims.

### Registered routes

A component may supply mapped prose for a new extension or provide
`image-ocr` with a `recognition@1` view. Reject duplicate registrations,
unknown view schemas, incomplete recognition and mismatched snapshots.
Only the extractor receives the binary, up to 8 MiB. Core shall validate
word boxes and map evidence back to the image. OCR evaluation identities
shall include the component digest and selected export.

Watch mode accepts a component when its only approved export provides
`image-ocr`. Each cycle uses the component and grants approved at startup.
Restart the session to pick up a different build or policy. Unrelated edits
can reuse [cached recognition](images.md#reuse-of-images-and-ocr).
A superseding edit or Ctrl-C shall stop an in-flight sandbox compilation
or OCR call. After cancellation or a transport failure, the next check
shall start a new child from the approved component bytes. If startup fails,
report the error for each affected image and retry on the next cycle.

Core shall decide how each file type is visited
([ADR 0055](../decisions/0055-core-owned-format-views.md)). Each `Format`
shall list its media types and native views. `formats::DERIVATIONS` shall list
named extractor edges between formats:

| Derivation             | From  | To                  | Service                       |
| ---------------------- | ----- | ------------------- | ----------------------------- |
| `pdf-text`             | PDF   | text (mapped prose) | PDF text extraction (Poppler) |
| `pdf-embedded-images`  | PDF   | image               | embedded image extraction     |
| `pdf-rendered-pages`   | PDF   | image               | page rendering (`pdftoppm`)   |
| `docx-embedded-images` | DOCX  | image               | embedded image extraction     |
| `docx-text`            | DOCX  | text (mapped prose) | document text extraction      |
| `image-ocr`            | image | text (mapped prose) | OCR                           |
| `audio-transcript`     | audio | text (mapped prose) | audio transcription           |

Native views: a parsed document for Markdown, HTML, email, SVG, JSON, YAML,
JSONL, and CSV; PDF structure for PDF; pixels for images; mapped prose for
plain and derived text; comments for source code; and the capture for websites.
Every text format, including TOML, also has the source-text view, which is the file's
text as written. DOCX and audio have no native view. A [custom format](rules.md#custom-formats)'s adapter supplies
mapped prose or comments.

`Format::route` shall pick a rule's default route: the shortest chain of
derivations that reaches a native view providing its analysis, then table order.
A rule configured with `derivations` shall instead run on every route that uses
only those derivations, on formats that some listed derivation starts from. A native view needs no derivation, so a restriction
never hides it ([rule derivations](#rule-derivations)).

The source-text view belongs to the file alone. Text derived from a PDF, a DOCX file,
an image, or audio has lines that the file doesn't, so no derivation shall reach that
view. `lint_file` shall run source-text rules before the other views. Their findings
then stay beside a parse error, and the other views can count the directives that they
used. Input that isn't UTF-8 shall still fail the file.

`execution::views::validate` shall reject, before credentials load or inputs are
read, a rule that no route reaches, a route core has no adapter for (naming the
derivation), a rule on source code that doesn't support comment bodies, and
reference checks on any format but Markdown and comments. Core adapts PDF
text, [DOCX text](docx.md#docx-text-in-check), [audio transcripts](audio.md#audio-in-check),
and OCR of a whole image to mapped prose, and extracted or
rendered images to pixels or, through `image-ocr`, to the mapped prose of each
image.

`execution::views::lint_file` shall run each extraction at most once per file
and return one `RunReport`. Routes that start from the same image derivation
share one extraction, one artifact in the report, and one conceptual-type
classification per image: pixel rules read each image, and prose rules read
its OCR transcript, so `image-ocr` runs once per extracted image. A native image
file still reports one artifact per route. A finding over
that transcript chains two hops of evidence. Its fragments locate the words in
the image, its `origin` locates the image in the document, and its
`derivations` list both steps, such as `["pdf-rendered-pages", "image-ocr"]`.
A route whose extractor is missing or disabled, or whose input fails to load,
shall fail each of its rules by name, and the message shall start with the
route's derivation chain. A missing `image-ocr` extractor fails only the OCR
routes of a shared extraction. Findings from the other routes shall remain.
A single-derivation text route whose rules read no prose, such as one holding only
`omnicaliber/unused-suppression`, shall complete without running its
extractor. A text format's decoding or parse failure shall fail the file, unless the
host [skipped the rules that read its view](rules.md#rules-that-cant-check-a-file). Each finding from
a derived route shall record its derivations, in order, in `derivations`; JSON
and SARIF output carry the field, and `--verbose` text names it after the
producer.

The CLI `check` and `--fix` paths, the LSP server, MCP lint and fix, and the
Python and JavaScript `check_file` bindings shall call this entry point. They shall supply bytes and extractors, and project inventory when they have
one, and resolve policy and the display filter in one finalization step. They shall not
choose a pipeline by format or filter low-confidence findings themselves.
[Host boundary test](../../omnicaliber-cli/src/policy_tests.rs),
[routing](../../src/execution/views.rs), [registry](../../src/formats.rs).

### Extractor configuration

A configuration's `extractors` block shall name the backend for each derivation
([ADR 0056](../decisions/0056-configured-extractors-and-rule-derivations.md)).
`check`, `--fix`, the LSP server, MCP, and the plugin host shall build backends
from the same block, so a derivation has one implementation in every host.

```json
{
  "rules": {"omnicaliber/prose-placeholder": {}},
  "extractors": {
    "pdf-text": {"backend": "poppler", "command": "/opt/poppler/bin/pdftotext"},
    "image-ocr": {"backend": "tesseract", "language": "eng+fra"},
    "pdf-embedded-images": null
  }
}
```

| Derivation             | Backends               | Default               |
| ---------------------- | ---------------------- | --------------------- |
| `pdf-text`             | `poppler`              | `pdftotext` on `PATH` |
| `pdf-embedded-images`  | `poppler`, `command`   | `pdfimages` on `PATH` |
| `pdf-rendered-pages`   | `poppler`              | `pdftoppm` on `PATH`  |
| `docx-embedded-images` | `builtin`, `command`   | built-in DOCX media   |
| `docx-text`            | `xberg`                | none                  |
| `image-ocr`            | `tesseract`, `command` | `tesseract`, `eng`    |
| `audio-transcript`     | `command`              | none                  |

An entry shall replace its derivation's default, and `null` shall disable the
derivation. Each entry takes `backend` and optionally `command`,
`timeout_seconds`, `output_limit_mib` (`pdf-text`, `docx-text`, and
`audio-transcript` only), and `language`
(`image-ocr` and `audio-transcript` only). A bare `command` name shall be looked
up on `PATH`; a path shall resolve against the configuration's directory.
`command` is required for the `command` backend and forbidden for `builtin`.
Without it, `poppler`, `tesseract`, and `xberg` run the usual tool from `PATH`.
The CLI runs each configured `command`. The
[MCP server](mcp.md#executables-named-by-configuration) and the
[bindings](bindings.md#programs-named-by-configuration) need an opt-in first.
Each host shall state its choice when it resolves the extractors, and a blocked
entry shall have no executable to run. The `command` backends speak the
versioned JSON contracts in [images](images.md) and [audio](audio.md).
Configuration loading shall reject an unknown derivation, an unsupported
backend, and an out-of-range setting, naming the entry. Extractors apply to the
whole configuration; path overrides can't change them. [Extractors](../../src/extractors.rs).

#### Command cache keys and output metadata

For any extractor with `backend: "command"`, use
`cache_key: "provider"` when the command knows about dependencies the
host cannot see. For example, a wrapper can hash the active model revision,
prompt and nonsecret visibility scope without transcribing a recording.

```json
{
  "extractors": {
    "audio-transcript": {
      "backend": "command",
      "command": "./transcribe",
      "language": "en",
      "cache_key": "provider"
    }
  }
}
```

With this setting the approved command must handle `--cache-key` followed
by its ordinary non-input arguments. For example, the command above gets
`--cache-key --language en`. An extractor for embedded PDF images gets
`--cache-key --format pdf`. The host sends no source bytes or input path. Return one nonblank JSON string on stdout within
4096 bytes, exit successfully and leave stderr empty. For example,
`"speech-v4:en:public"` identifies a pinned deployment. Change the key for
any change that could affect the answer. Keep credentials out of it.
The operation must be cheap and make no paid requests. The normal command
timeout and cancellation apply to each invocation.

The host hashes the reply and combines it with the executable, settings
and exact input under the [view cache policy](prose.md#persistent-view-reuse).
It asks before lookup and checks again before accepting a hit or storing
a complete result. A failed or invalid reply, including `null`, gives
`unknown_dependency`. A different fingerprint gives `dependency_changed`.
Reject that hit or skip that write. Run the approved extraction on a
miss and keep its evidence even when storage fails. A provider that
reports a stale key can cause a stale hit.

Omit `cache_key` to rely on the executable and host settings alone.
Use `cache_key: "disabled"` for fresh work or unverifiable dependencies.
This skips both reads and writes and reports `disabled`. Planning and
`--no-cache` never request a key. These settings apply to this extraction
step alone.

The normal JSON response may include a top-level `cache` object alongside
the evidence. The host removes it before validating the domain value.
For example, `"cache": {"ttl_seconds": 300}` caps reuse at five minutes.
The lifetime must be a nonnegative whole number of seconds. Zero or
`"no_store": true` vetoes the write and reports `no_store`, even with a
positive lifetime. Omission leaves host policy in force. Invalid metadata
fails the response. A veto cannot block an earlier hit or impose a
retention policy on other steps. Enforce source restrictions before lookup
across all relevant stores.

### Rule derivations

A rule's `derivations` setting shall list the derivations it runs over, and an
override may replace the list. Unknown and repeated names shall be rejected when
the configuration loads. On a file whose format some listed derivation starts
from, the rule shall run on every route built only from the listed derivations,
so one rule can check a PDF's embedded figures and its rendered pages in the
same run. On any other format the rule shall keep its default route, so a
PDF-only list leaves DOCX and image files unchanged:

```json
{
  "rules": {
    "omnicaliber/image-visual-decision-model": {
      "derivations": ["pdf-embedded-images", "pdf-rendered-pages"]
    }
  }
}
```

Two rules with different lists split one file's routes between them. A rule
without `derivations` runs on its default route. `describe` reports the list.
The list, sorted, is part of the rule's evaluation identity, so changing it invalidates baseline comparisons and cached
results for that rule. The plugin host rejects `derivations`, because plugin
rules read mapped prose rather than routes.

### Format view limitations

These limits describe current behavior. Each names the issue that tracks it.

- **Xberg extraction gives partial coverage.** When the CLI runs Xberg,
  each rule on the `docx-text` route carries an inconclusive `coverage` outcome
  because Xberg can't establish complete coverage of the document. The gate
  is `error` and findings still report. The suppression finalizer alone
  completes without Xberg. See [DOCX text in `check`](docx.md#docx-text-in-check).
- **Hosts can't restrict extractors.** Every host that calls `lint_file` uses
  the configured extractors. A host may pass none, and then each derived route
  fails as unavailable while native views still run. The browser doesn't call
  `lint_file`.
- **Mixed image runs report per route.** An image checked with OCR and pixel
  rules yields one artifact per route under the same path. Host-stage failures,
  such as a failed fix pass, attach to the first route's artifact.
- **OCR text completes `omnicaliber/unused-suppression` unconditionally.**
  Recognized image text has no comments, so it can hold no suppression, and the
  finalizer reports complete even when a text rule failed.
- **Bindings supply no linked files or model provider.** `check_file` in the
  Python and JavaScript bindings fails linked-source rules by name, passes no
  model provider, URL retrieval, or project inventory, and blocks until
  extractors finish ([checking file bytes](bindings.md#checking-file-bytes)).
- **References come only from Markdown.** Core extracts references from the
  Markdown document view. HTML links and derived PDF text produce none
  (internal/522).
- **Media type lookup is unused by hosts.** `Format::from_media_type`
  recognizes types, but the CLI still selects formats by extension or
  `--format`. JSONL has no registered type; core accepts
  `application/x-ndjson` and `application/jsonl`.

### Format view comparisons

The format views research
compares how other tools route file types. This design follows these:

- **Vale [views](https://docs.vale.sh/topics/views).** Vale declares named
  extracts per file type, each with its own scope. Native views and named
  derivations are the same idea, applied to binary containers as well as markup.
- **veraPDF's [layered model](https://docs.verapdf.org/validation/rules/).** A
  PDF is several typed layers in one object graph. PDF structure stays a native
  view beside derived text and images rather than being flattened into prose.
- **lychee's [extractors](https://github.com/lycheeverse/lychee/blob/master/lychee-lib/src/extract/mod.rs).**
  Each format has its own extractor, every extractor returns the same span-bearing
  type, and checking never looks at the format. Derivations likewise produce
  mapped prose or images with original-file provenance.
- **MegaLinter descriptors and Semgrep's language table.** Both keep the mapping
  from file type to parser in core or configuration, not in each integration.
- **Stylelint's `Document` with several roots.** One file yields one report
  with an artifact per route.

It rejects these:

- **Host-side extraction, as in LanguageTool's `AnnotatedText` and Acrolinx
  integrations.** Each host rebuilds extraction and offset mapping, which is the
  drift between the CLI, LSP, and MCP that this design removes.
- **ESLint processors.** Each processor remaps its own locations, and linting a
  file's content and its embedded code takes separate runs and configurations.
  Here, adapters in core keep provenance, and one run covers every route.
- **One shared text tree, as in textlint's TxtAST.** PDF structure and pixels
  have no text form. textlint's shared link nodes still inform the planned
  reference overlay.
- **General recursive extraction, as in Semgrep's removed extract mode.**
  Routes are bounded, each edge is named, and only one-hop routes run until
  evidence can chain through two extractions.
- **Media type as an artifact's identity.** A rendered page and an embedded
  figure are both `image/png`. Core uses media types to recognize inputs, and
  the derivation name and the extractor's location to identify a derived artifact.

## PDF inputs

The CLI shall detect `.pdf` case-insensitively and accept `--format pdf`,
including binary stdin, following the [PDF contract](pdf.md). PDF input shall
support PDF publishing rules, extracted native prose, and image visual review
over embedded images or rendered pages. The CLI shall reject references for PDF
inputs and [baselines](#baseline-review) when a rule needs PDF structure, text or images.
Process and parse failures shall use the existing error exit status. Only selected PDF analyses
shall run. Completed independent findings shall be reported even if another
selected analysis fails; any such failure shall produce exit status 2 and name
the affected rules. A title-only selection shall not interpret page content.

## Original evidence reporting

Text and binary adapters shall validate primary, related, and frequency evidence
before reporting. Unsupported or missing original mappings shall produce errors.
These errors shall stay visible at every level of detail.

By default, text output shall give each finding a line with its location,
severity, rule ID, and message, followed by indented lines for:

- The record ID and field, for structured data.
- The excerpt, quoted and escaped so that it stays on one line. It shall be left
  out when it's empty, and for PDF and image observations, whose message already
  says what was observed. Evidence that covers a whole file of several lines shall
  print `(whole file)` instead. An excerpt of more than 640 characters shall print its
  first 512 and last 128, with the number left out between them. See
  [excerpt length](#excerpt-length-in-comparable-tools).
- `(approximate location)` after the excerpt, when the evidence is wider than the
  problem, such as a whole CSV row or a transformed YAML value.
- Each related fragment in source text, with its own location, record ID, and
  field. The primary location shall not be repeated.
- The original location of derived text: a word rectangle in pixels for OCR,
  start and end times for audio, a page and rectangle for PDF, or a node and its
  headings for DOCX. The words of native PDF text shall be reduced to one
  enclosing rectangle per page.
- The path of each related file, and the URL, title, and quotations of each cited
  source.

```text
guide.md:1:3: warning: omnicaliber/no-em-dash: Avoid em dashes in prose; use a comma, colon, or parentheses.
  "—"
```

Rules, workers, and checked files supply some of this text, and so do file names. Text
output shall escape what could change the terminal or imitate another finding:

- Control characters, line and paragraph separators, and bidirectional controls
  shall print as escapes such as `\n` and `\u{1b}`. This applies to file paths, finding
  messages, citations, and audio speaker names, so each stays on its line. Other
  Unicode shall print as it is. A backslash shall not be doubled, so an escape can
  look the same as text that contained a backslash. JSON settles which it was.
- Failures and unresolved targets, in text output and on standard error, shall
  keep their line breaks, because a worker's traceback needs them. Each later line
  shall be indented by two spaces. Tabs shall print as they are, and other control
  characters shall be escaped.
- JSON under `--verbose` shall escape the same characters as `\uXXXX`, so it parses to
  the original value.

The text output of `suggest`, `test` and `plugin test-suite` shall follow the same rules. The diff
that `--fix-dry-run` prints shall keep the original bytes, because it is a patch.

Shortening and escaping shall affect only what is printed. Baselines shall match on the
full excerpt, and JSON and SARIF shall keep the original messages and excerpts.
`--verbose` shall print full excerpts. A configured reporter gets the original text
and is responsible for what it prints.

`--verbose` shall replace the record and excerpt lines with byte spans and full
structured addresses, give related files their project, digest, and span, and add
the evidence fragments as JSON with snapshot digests and every word location. `--output-format json`
shall carry the same evidence at either level. `plugins` shall use the same
layout for its built-in text reporter. The library's `write_finding`,
`write_image_finding`, and `write_grounded_finding` functions shall always
serialize evidence, because their callers have no separate JSON report.
See [evidence provenance](evidence.md) and the
[text reporter](../../src/reporting.rs).

### Text layout in comparable tools

The sources were reviewed on 2026-12-11. For Ruff, Semgrep, ShellCheck, and
Gitleaks, we also ran the installed release on a small file.

| Tool                                                                                                                                    | Default text for one finding                                                                               | What we follow                                                    | What we don't follow, and why                                                                                                                                             |
| --------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff 0.17](https://docs.astral.sh/ruff/settings/#output-format)                                                                        | `full`: rule, message, location, and the source lines with a caret. `concise` prints one line.             | Source text by default, with machine data only in the JSON format | The source frame. A Markdown paragraph is often one long line, and PDF, OCR, and audio have no source line to frame. A separate `concise` format, until someone needs it. |
| [ESLint](https://eslint.org/docs/latest/use/formatters/)                                                                                | `stylish`: findings grouped under a path, without source text. Byte ranges are only in JSON.               | Byte ranges stay out of the default                               | Grouping by path. A full location on each line works with editors and `grep`. Omitting the source text, because many of our messages don't quote it.                      |
| [Vale](https://docs.vale.sh/topics/cli)                                                                                                 | A table for each file. The matched text and its span are only in JSON.                                     | Spans stay out of the default                                     | The table, for the same reason as ESLint's grouping, and leaving out the matched text.                                                                                    |
| [markdownlint-cli2](https://github.com/DavidAnson/markdownlint-cli2/blob/main/formatter-default/markdownlint-cli2-formatter-default.js) | One line with location, severity, rule, and message, then a quoted `[Context: "..."]`                      | A full location on the first line and a quoted excerpt            | Putting the excerpt on that line. Ours can be a whole sentence.                                                                                                           |
| [Semgrep 1.164](https://docs.semgrep.dev/cli-reference)                                                                                 | A path heading, the rule, the message, and numbered source lines. It shows at most 10 lines for a finding. | Source text by default, with a limit                              | The size of its limit, and keeping only the start. See [excerpt length](#excerpt-length-in-comparable-tools).                                                             |
| [ShellCheck](https://github.com/koalaman/shellcheck/blob/master/shellcheck.1.md)                                                        | `tty`: the source line with a caret, the message, and a suggested fix                                      | Source text by default                                            | The caret, for the same reason as Ruff's frame.                                                                                                                           |
| [Gitleaks 8.30](https://github.com/gitleaks/gitleaks)                                                                                   | Only a count. `--verbose` prints each finding, including its fingerprint.                                  | Identity data belongs under `--verbose`                           | Hiding the findings. A failed check has to say what failed.                                                                                                               |

### Unsafe text in comparable tools

On 2026-12-13 we ran ESLint, Semgrep, rustc, Ruff, ShellCheck, and Cargo with escape
codes or line breaks in their input. For rustc and Ruff we also read the source. For
Bazel and Oxlint we read only the source or its tests.

| Question                                       | What we follow                                                                                                                                                                                                                                                                                                                 | What we don't follow, and why                                                                                                                                                                                                                                                                                                                                                              |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| How does a message print control characters?   | [rustc 1.93](https://github.com/rust-lang/rust/blob/main/compiler/rustc_errors/src/emitter.rs) replaces ASCII control characters and most bidirectional ones in messages and source, whoever wrote them.                                                                                                                       | ESLint 10.17 and Semgrep 1.164 print a rule's message unchanged, so they changed the color of the terminal. rustc prints symbols such as `␛`. We print `\u{1b}`, as our excerpts do, because it can be searched for and needs no special font. rustc also removes zero-width joiners, which would split emoji, and prints the controls from U+0080 to U+009F, which some terminals obey.   |
| How does a message print line breaks?          | rustc indents the later lines of a message. We do this for failures.                                                                                                                                                                                                                                                           | ESLint prints the later lines without indentation, which is how our test message passed as a finding. We escape line breaks in a finding's message, because we promise one line for each finding's location, rule, and message, so that `grep` and editors can read it.                                                                                                                    |
| How does source text print control characters? | [Ruff 0.17](https://github.com/astral-sh/ruff/blob/main/crates/ruff_db/src/diagnostic/render.rs) and rustc replace them.                                                                                                                                                                                                       | ShellCheck 0.12 prints them unchanged. In a terminal, Semgrep lets color codes through. A checked file can then change how its own findings look.                                                                                                                                                                                                                                          |
| How is a child process's standard error shown? | [Cargo 1.93](https://doc.rust-lang.org/cargo/reference/build-scripts.html) prints a build script's output under a `--- stderr` label and indents it. [Bazel](https://github.com/bazelbuild/bazel/blob/master/src/main/java/com/google/devtools/build/lib/worker/ErrorMessage.java) marks where a worker's log starts and ends. | In a terminal, Cargo passes color codes through. We escape them. Bazel names the log file. We keep no file, so the failure has to hold the text. [Oxlint](https://github.com/oxc-project/oxc/blob/main/apps/oxlint/test/fixtures/lint_visit_error/output.snap.md) shows the exception that a JavaScript rule threw. Our workers can be in any language, and often exit without a response. |

### Excerpt length in comparable tools

We follow pytest's limit. Most of the other tools show the source around a problem, so
cutting it loses little. Our excerpt is the evidence for the finding, like pytest's
comparison of two values, and both tools have an option that prints all of it.

We ran each tool on 2026-12-13 with a line of at least 3,000 characters, except
markdownlint, which had a heading of 300. We read the source for the default limits.

| Tool                                                                                                       | Default limit                                                                                       | Its reason                                                                                                                                | What we follow               | What we don't follow, and why                                                                                                                                                                                                                                                                                                     |
| ---------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [pytest 9.2](https://docs.pytest.org/en/stable/reference/reference.html#confval-truncation_limit_chars)    | 8 lines or 640 characters, which is 8 lines of 80. It then names the option that prints everything. | Comparing large data would overload the console.                                                                                          | 640 characters               | Keeping only the start, because a [line limit](rules.md#line-limit) finding can have its only text at the end. The limit on lines, because our excerpt prints on one. Having no limit in CI: a 400 KB finding floods a CI log too, and `--verbose` and JSON have the full text. Settings for the limit, until someone needs them. |
| [Semgrep 1.164](https://docs.semgrep.dev/cli-reference)                                                    | 10 lines, with the number it hid. It wraps long lines and prints all of them.                       | We found none for 10 lines. Its option to limit characters is off by default, and exists because minified files produced enormous output. | Saying how much was left out | Having no default limit on characters, because a Markdown paragraph is often one long line.                                                                                                                                                                                                                                       |
| [rustc 1.93](https://github.com/rust-lang/annotate-snippets-rs/blob/main/src/renderer/mod.rs)              | The terminal's width, or 140 columns when it's unknown. It cuts the middle out of a long problem.   | We found none for 140. It draws a caret under the source line, so the line has to fit.                                                    | Keeping both ends            | The terminal's width, because output would differ between a terminal and a log. 140 characters would cut many single sentences.                                                                                                                                                                                                   |
| [Ruff 0.17](https://github.com/astral-sh/ruff/blob/main/crates/ruff_annotate_snippets/src/renderer/mod.rs) | About 140 columns around the problem. It prints a fix in full.                                      | As for rustc.                                                                                                                             | Nothing more                 | Cutting to the text around the problem. Our excerpt holds only the problem.                                                                                                                                                                                                                                                       |
| [Biome 2.6](https://github.com/biomejs/biome/blob/main/crates/biome_diagnostics/src/display/frame.rs)      | About 8 lines: with more than 10, it keeps 4 from each end. It also shortens a long line.           | We found none.                                                                                                                            | Keeping both ends            | A limit on lines, as for pytest.                                                                                                                                                                                                                                                                                                  |
| [markdownlint 0.42](https://github.com/DavidAnson/markdownlint/blob/main/helpers/helpers.cjs)              | 30 characters in some rules: the start, the end, or 15 from each. Other rules print the whole line. | We found none. The text shares a line with the finding.                                                                                   | Keeping both ends            | 30 characters, which is a hint about where to look. A different limit for each rule.                                                                                                                                                                                                                                              |
| ESLint 10.17                                                                                               | It prints no source text.                                                                           | None needed                                                                                                                               | Nothing                      | Leaving out the text, as [above](#text-layout-in-comparable-tools).                                                                                                                                                                                                                                                               |
| ShellCheck 0.12                                                                                            | None                                                                                                | None stated                                                                                                                               | Nothing                      | Printing every line in full.                                                                                                                                                                                                                                                                                                      |

We also measured the prose in this repository's Markdown files, which is the kind of text
that rules quote: 24,883 sentences and 7,084 paragraphs.

| Limit in characters | Sentences cut | Paragraphs cut |
| ------------------- | ------------- | -------------- |
| 140                 | 18.3%         | 83.7%          |
| 500                 | 0.3%          | 19.6%          |
| 640                 | 0.1%          | 9.1%           |
| 1,000               | 0.03%         | 2.2%           |

An earlier version of this spec rejected any limit, because shortening evidence could
hide the reason for a finding. One finding then printed 400 KB.

## Rule preflight

`rule list` and provider provisioning shall derive from the library's
[built-in contract](rules.md#built-in-applicability). Preflight shall validate
every file's effective selection and structured field selectors after path
overrides, before credentials, cache initialization, file reads, or OCR. It
shall [skip and report](rules.md#rules-that-cant-check-a-file) the rules that
can't check each file, so a rule that runs on no file needs no credentials.

[CLI preparation](../../omnicaliber-cli/src/main.rs) and
[contract tests](../../omnicaliber-cli/tests/applicability.rs) cover this ordering.

## Whole-run reports

`--output-format text|json|sarif` shall render captured results. JSON shall expose
the library report with `version: 4`, independently of worker protocol envelopes.
Accepted findings shall remain present with `accepted: true` in JSON. Text and
SARIF shall omit accepted findings. `--min-severity info|warning|error` shall
default to `info`. `--quiet` shall set the threshold to `error` and conflict with an
explicit `--min-severity`. Invalid severity values shall fail argument parsing.
These flags shall filter displayed findings after baseline handling and
gate computation, retaining error details and execution failures. Fix output
shall require text format.

Whole-run reports shall retain artifact paths and original snapshots, findings,
execution failures, selected and completed checks, completion state, and the
host's gate outcome. Named fact inputs shall retain source roles, paths, and
capture outcomes per rule, including clean checks. Text diagnostics shall use each
evidence fragment's original path. Unreadable files and planned inputs shall have
no snapshot. Text and worker reporters shall consume the captured results without
rerunning rules. Rule failures shall retain independent completed results.

Complete runs with unmatched error-severity findings shall return 1; complete
runs with only accepted or advisory findings shall return 0. Runtime failures
shall return 2. Planned runs shall return 0 with `not_evaluated`, never `clean`.
Partial runs shall have an `error` gate even if their findings are empty.
Reporters shall not choose the gate.

### Interrupting a run

Ctrl-C shall cancel the run, report the results that finished, and return 2, even
if every check finished. It shall write no baseline, and `--fix` shall rewrite no
more files. A
worker or subprocess-backed extractor that is running shall be killed, with the
[processes that it started](images.md#process-deadlines). A file
that hadn't started shall fail with `cancelled`. Ctrl-C during a worker reporter
shall stop the reporter and fall back to text. A second Ctrl-C shall end the
process at once, because in-process PDF parsing has no cancellation point.
Library hosts shall use a cancellation token.

`SIGTERM` and `SIGQUIT` shall end any `omnicaliber` command at once, as shall
`SIGHUP` in a process that writes to a terminal. Under `nohup`, hangups shall stay ignored.
Ctrl-C shall do the same for commands that have no partial results to report, such
as the servers. Each shall first kill the programs that are running. The exit
status shall be 128 plus the signal's number.
[ADR 0061](../decisions/0061-stop-program-descendants.md) compares this with other
tools.

[Report contract](../../src/execution/run_results.rs),
[text renderer](../../src/reporting.rs), and
[tests](../../omnicaliber-cli/tests/plugins.rs) define this behavior.
[ADR 0037](../decisions/0037-shared-run-results-and-baselines.md) records the
shared result and baseline ownership.

## DOCX embedded images

The CLI shall infer `.docx` case-insensitively and accept `--format docx`,
including binary stdin. Directory discovery shall include DOCX. The CLI shall
support [DOCX text extraction](docx.md#docx-text-in-check) and
[embedded image review](images.md#embedded-images-in-pdf-and-docx).
The CLI shall reject references and fixes for DOCX inputs. It shall reject
[baselines](#baseline-review) before execution when a rule needs to extract
text or enumerate images.

## Derived node locations in shared reports

Text output shall label mapped-text offsets as derived under `--verbose`, leave
them out otherwise, and always omit original-file
line/column prefixes for those findings. SARIF locations for derived evidence
shall retain artifact identity, provider node pointers as logical locations, and
full evidence properties. They shall not emit a physical byte or line region
from derived-text coordinates. Source-text findings retain their original ranges.

## Worker rules in the main command

Architecture: [ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md).

### One run

- `omnicaliber check FILE...` shall run every rule that the configuration enables,
  including [worker rules](rules.md#worker-plugins). No flag shall be needed to
  start a worker. This follows [Biome](https://biomejs.dev/linter/plugins/) and
  [TFLint](https://github.com/terraform-linters/tflint/blob/master/docs/user-guide/plugins.md),
  whose plugins run as part of the normal lint command. We don't follow
  [golangci-lint](https://golangci-lint.run/docs/plugins/module-plugins/), which
  needs a separate build step first.
- The command shall execute programs that the configuration names, with the
  user's permissions and environment. Help text and user documentation shall say
  so.
- The host shall capture each file once. Built-in and worker rules shall read
  the same snapshot.
- A [file-set rule](rules.md#rules-over-file-sets) shall run once when an input is in one of
  its sets. It can report findings in files that the command didn't name, and it
  [changes how some inputs fail](rules.md#when-the-rule-runs).
- One run shall produce one report, baseline, and exit status. A failed worker
  shall fail its own rule and leave other rules' findings in the report.
- `--jobs` shall bound concurrent files, and the members that file-set rules collect from. Worker calls for one file shall run one
  at a time, so the same limit applies to running rule and adapter workers.
- `--format` shall apply to worker rules too, but not to configured `sources`.
- `source_memory_mib` shall bound the bytes retained for worker inputs. A file
  with no worker rule shall not count toward it. A file over the limit shall fail
  its worker rules and keep its built-in findings.
- A file whose worker rule reads mapped prose, or plans its inputs, shall wait
  for the whole source-memory allowance. Files that use no worker inputs shall
  continue meanwhile.
- A selection with a worker rule that calls models shall fail preflight without
  `--budget`. Built-in model rules shall keep their current requirements. Both
  kinds shall share one provider and one ledger.
- The plugin entry's `timeout_seconds` shall bound each answer, including pipe
  I/O. A complete response shall establish that a rule finished. The worker's
  [process](rules.md#worker-processes) then serves the next file.
- The process boundary contains crashes and bounds pipe I/O. It is not a security
  boundary: a worker keeps the filesystem, network, and environment access of any
  child process. An untrusted plugin needs the WebAssembly tier in
  [ADR 0010](../decisions/0010-sandboxed-plugin-tier.md), which denies those by
  default.
- [ADR 0008](../decisions/0008-worker-plugins.md) and
  [ADR 0015](../decisions/0015-protocol-version-negotiation.md) define protocol
  versions and negotiation.

### Output

Text shall remain the default output. When the configuration names a `reporter`
and the user passes no `--output-format`, the reporter shall render the run. An
explicit `--output-format`, including `text`, shall override it. A failed
reporter shall fall back to text and exit 2. A `--plan` run shall not start the
reporter.

#### Repeated worker launch failures

When a program is missing, cannot start or exits without answering, the CLI
shall group failures on standard error by worker ID and exact diagnostic.
Include a file-set rule only when the same error prevented every member
from returning a collection and no other failure needs reporting. Keep
errors that a rule returns with its findings separate.

Print the cause once. Count each failed document rule on each input and
each affected set once. Count distinct paths separately. Name each rule
and set. Show one path per rule or set and the number
omitted. Offer `--verbose` to list every path. Keep each failure in the
structured report. A later launch may succeed, so keep checking inputs,
report completed findings regardless of earlier failures and exit 2.

[Prometheus Alertmanager](https://prometheus.io/docs/alerting/latest/alertmanager/#grouping)
combines alerts while keeping affected instances visible. We follow that
approach. Grouping by worker alone could hide a second cause.
[Datadog Error Tracking](https://docs.datadoghq.com/real_user_monitoring/investigate_problems/triage_errors_and_crashes/error_grouping/)
can ignore numbers and quoted text when matching messages. We keep both
because a version or executable path can identify the repair.

[He and colleagues](https://research.cuhk.edu.hk/en/publications/drain-an-online-log-parsing-approach-with-fixed-depth-tree-2/)
evaluated Drain, a parser that learns patterns from log messages. We avoid
inferring patterns here. A shared exit status and similar text cannot tell
us whether two inputs triggered the same bug. Even identical diagnostics
establish only what the host observed. These sources do not test which
path sample helps CLI users diagnose a broken worker.

### Planning

`--plan` shall require `--budget`. It shall apply the
[worker threat model](rules.md#worker-threat-model) and run the
[worker stages needed for estimates](accounting.md#semantic-worker-calls).
It shall list the members of
each [file-set rule](rules.md#rules-over-file-sets) in `file_sets`. It shall list each
selected worker rule that calls models in `unpriced_worker_rules`, with the number
of files and a null cost. When that list isn't empty, `estimated_usd` shall be
null and `priced_estimated_usd` shall hold the sum of the known costs. The
optimization totals shall be null too. No total may count an unknown cost as zero.

### Worker fixes

`--fix` and `--fix-dry-run` shall apply worker and built-in fixes in the same
passes, under the same tiers and conflict rules. Rules that call models shall run
once, after the last pass.

## Preview configured references

Run `omnicaliber reference preview FILE [--config FILE] [--project FILE]`
on one Markdown or MDX file. Use normal configuration discovery and let
`--project` override the configured project. The sandbox-only policy rejects
this command. Print the [match report](references.md#preview-configured-references)
as JSON without running rules. Exit 0 for complete extraction, including
zero matches or missing targets. Exit 2 for invalid input or incomplete
extraction. Keep partial matches alongside errors when available.

Follow GitHub CLI's [`gh issue list`](https://cli.github.com/manual/gh_issue_list)
and [`gh repo list`](https://cli.github.com/manual/gh_repo_list). A standalone
verb saves one level of help for a single operation, but readers would have
to guess the verb to find references. Listing `reference` beside `rule`,
`pack` and `plugin` gives them a starting point in root help.

Reject an alias under the [single spelling rule](#configuration-surface-discipline).
Two entry points could leave examples and scripts using different spellings. Both risks are inferences from the CLI audit,
which recorded command behavior without tracking how people use the CLI.

## Project policy tests

Run `omnicaliber test SUITE [--case NAME] [--verbose] [--budget FILE]` to
[test the project policy](rules.md#project-policy-tests). Only run trusted
suites. The configuration can call remote services and run programs with
your permissions and environment. Cases share the optional budget and use
process credentials without reading dotenv files. With `--budget`, print a cost
summary to standard error after all cases, including failures. The sandbox-only
policy rejects this command.

Use `omnicaliber test --list SUITE` to print one case name per line in suite
order. Reject names that require terminal escaping, including line breaks.
Otherwise a newline and a literal `\n` could print alike and select different
cases. Preserve literal backslashes. Reject `--case`,
`--verbose` and `--budget` with `--list`. Validate the whole suite structure and unique names
before printing anything or selecting a case. A malformed suite shall give
a diagnostic and exit 2. Listing exits 0 without loading configuration,
fixtures, workers or services. It cannot certify that a case will run.

Like [pytest collection](https://docs.pytest.org/en/stable/example/markers.html),
discovery gives authors identifiers they can use to select tests. Keep the
exact match from plugin suites. A substring filter like pytest's `-k` could
run several cases and spend the model budget on the wrong one. A policy case
can assert several rules, so listing a single rule beside its name would
misrepresent the case.

`--case` shall match one exact, case-sensitive name. Report the name and exit
2 if none matches. Load fixture files and run checks only for selected
cases. The selected case keeps its [rule selection](rules.md#focus-a-policy-case),
assertions and exit rules.
It starts with a fresh budget and worker pool. Previous cases in a full run
can consume budget or expose a stateful plugin.

With `--verbose`, write completed rule IDs per artifact to standard error.
Include skip reasons even for a comparison with no member among the inputs. Keep the trial JSON stream intact.
A completion records execution. A clean assertion still needs evidence
that the rule examined a target. Setup failures can prevent any report.

By default, each case starts fresh processes. A suite can put
`"reuse_workers": ["phrases"]` beside `config` to
[reuse selected processes](rules.md#reuse-in-project-policy-tests).
Validate all names before running any case. Report the offending ID and
exit 2 if it does not name a configured process plugin.

Report each case name and all checked paths. For
[isolated cases](rules.md#check-several-files-together), validate `check`
and expectation paths during listing. Reject `--fresh-trials` if any
selected case checks multiple paths. On failure show the expected and
actual lines and any asserted levels by rule or explain why the check failed. Continue with later
cases. Exit 0 when all pass, 1 for unmet expectations and 2 for invalid input
or an unexpected incomplete run. Exit 2 takes precedence. Both suite commands
shall show the underlying interruption and any withheld count separately
from the [assertion result](rules.md#expected-interruptions-in-either-suite).
A matched interruption alone does not raise the exit status.
Label each line paired with a severity, for example
`expected [line 2 error], actual [line 1 warning]`. For an empty `findings`
array suggest `"lines": []`. If `reuse_workers` has the wrong type or contains
a non-string entry, both suite commands shall exit 2, report the JSON
parser's line and column once and show `"reuse_workers": ["phrases"]`.

When a policy assertion fails, append each actual finding for that rule
and fixture to the comparison. Include the line, column, severity and
message. Escape line breaks and terminal controls so a message cannot
start another result. Keep passing cases to the case name and path.

For example, two names from `registry.py` can both point to line 1 in
`names.md`. If the author expected one finding there, either name could
be the extra one. Show both messages with their peer locations. Picking
one would guess which name the author meant.

Like the [Visual Studio Error List](https://learn.microsoft.com/en-us/visualstudio/ide/error-list-window?view=visualstudio),
pair each description with its location and severity. Keep them together
in one CLI message so authors can read it without a table.
[ESLint RuleTester](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester)
lets authors assert a message or message ID. Keep messages out of the
comparison so a wording change cannot break a line assertion.
Becker and colleagues studied richer
Java compiler messages for novices. Their study did not compare ways to
display several policy findings at one location.

[Serde](https://docs.rs/serde/latest/serde/de/trait.Visitor.html#tymethod.expecting)
lets the reader describe the expected value. We put the example there
and let the JSON parser supply the location. Wrapping a formatted error
in a new parser error repeats the coordinates.

The Skills review read `[2 error]` as two errors.
[Marceau, Fisler and Krishnamurthi](https://cs.brown.edu/people/sk/Publications/Papers/Published/mfk-mind-lang-novice-inter-error-msg/paper.pdf)
found that novice programmers misinterpreted terminology and source
highlighting in DrRacket. Their study did not test these labels or repeated
coordinates. We use the reported misreading to choose the word `line` and follow the
[Rust compiler](https://rustc-dev-guide.rust-lang.org/diagnostics/diagnostic-structs.html)
in giving concrete help. We leave the edit to the author because only
they know which workers can safely handle another request.

When no sentence qualifies for a clean glossary or Unslop assertion,
exit 1 unless another error takes precedence. If the filter excluded
sentences, suggest checking `candidate_contains` or testing
[exclusion](rules.md#project-policy-tests) with `"filtered": true`.
An exclusion assertion supplies no model label. Omit it from trial
statistics and JSON rows. A clean assertion with zero selected sentences
still records an abstention when the rule completes without a decision.

### Upgrade from 0.23.0 to 0.24.0

For a case with `files`, replace the case-level `"path": "a.md"` with
`"check": ["a.md"]`. Keep member paths. The two readers reject each
other's syntax with exit 2. One checked path makes the expectation path
optional. With several, each expectation must identify a checked path.

A focused `name-sets` check can locate a missing name outside the selected
paths. If only the peer contains the name, 0.24.0 points to that occurrence.
Version 0.23.0 pointed to line 1 of the selected file, where the author
could not see the unmatched name. To test the location, check both paths together.
A line alone can match a line in the peer.

The [fixture design](rules.md#why-use-an-explicit-inventory) combines
[ESLint RuleTester](https://eslint.org/docs/latest/integrate/nodejs-api#ruletester) line assertions
with the distinction between an open file and its peers in
[JetBrains project fixtures](https://plugins.jetbrains.com/docs/intellij/test-project-and-testdata-directories.html).
Explicit paths prevent a change in file order from selecting another target.
Following the controlled examples in [CheckList](https://aclanthology.org/2020.acl-main.442/),
keep the inputs fixed when comparing the two CLIs. Those sources do not establish how a location change affects existing baselines.

### Fresh trials for labeled policy cases

Preview the suite before authorizing requests.

```sh
omnicaliber test suite.json --case "allowed" --fresh-trials 3 --budget prices.json5 --plan
```

Require a budget file for `test --plan`. Reject `--list` and `--trial-json`.
Use the selected cases, their rule filters and fixture inputs in each round.
Skip assertions and bypass host decision caches. Make no host model calls.
Report each round on stderr and in `rounds` with its one-based number,
zero-based ledger offset `entry_start`, request count, cost and partial flag.
Check conditional prices for each round. For a partial round, give only the
priced subtotals and leave its totals null.
Compare the total with one suite cap. A failed fixture shall leave successful
estimates visible and exit 2. Follow the dry run comparison
for Spec Studio's repeated judgments. Multiplying a check on copied text
would lose fixture selection and preparation errors.

With `test --plan --summary`, write one JSON object on stdout. Both plans
list the selected `cases` by exact name in suite order, including cases that
failed preparation. Keep `rounds` and the same base cost, budget, missing
prices, unpriced workers and conditional stages as
[`check --plan --summary`](#choosing-a-preview-for-an-agent). Omit the request
entries. Round offsets refer to the full ledger. Failures still go to stderr
and keep their exit status. An invalid suite can fail before any ledger exists.
Planning can run trusted local code under [ADR 0085](../decisions/0085-worker-trust-in-plans.md).

#### From a preview to a verified correction

[pytest](https://docs.pytest.org/en/latest/example/parametrize.html) identifies
a failing parameter set by its test ID. We follow that link between displayed
ID and rerun. Copy the name into `--case` and drop `--plan --summary` to run
assertions. We reject [Cargo's substring filter](https://doc.rust-lang.org/cargo/commands/cargo-test.html)
for this step. A partial match could add paid cases. None of these examples
establishes how to price a conditional call, so the summary keeps the ledger's
unknowns even when every priced request fits the cap.

[ESLint RuleTester](https://eslint.org/blog/2026/02/eslint-v10.0.0-released/)
can require expected locations. [Semgrep](https://docs.semgrep.dev/writing-rules/testing-rules)
puts rule IDs next to example lines. We follow both in tying the assertion
to a rule and occurrence, but keep expectations outside the input so a test
can check JSON or a missing peer without adding comments. When an
`out_of_scope` assertion encounters an explicitly disabled rule, identify
the rule and path and suggest replacing that field with `"disabled": true`.
With incomplete evidence, report the cause and withhold that advice.

[Denny, Luxton-Reilly and Carpenter](https://doi.org/10.1145/2591708.2591748)
found no significant benefit from adding examples to compiler errors in
their novice programming study. We give a correction only where the check
can identify one. Their study did not test policy authors. Neither a shorter
report nor a passing rerun measures time saved.

#### Repeated trials

Run `omnicaliber test suite.json --budget prices.json5 --fresh-trials 3`
only with approval for repeated calls. Require 1 to 100 rounds and an
explicit `budget_usd` to limit accidental repeats even with cheap models.
Reject `--list`. In each round run the selected cases in suite order.
Keep one [admission budget](accounting.md) across cases, rounds and retries.
Disable host caching for these runs. The provider might still reuse answers.
A fresh request does not establish statistical independence.

Keep ordinary tests cacheable. The session ledger distinguishes cached
decisions, request attempts, budget refusals and spend. For fresh trials
also print a summary per case and rule with a `lines` or `findings` label.
An empty line list labels an allowed case. Any expected finding labels a
violation. Count one judgment when the rule completes with a fresh decision.
A finding on an allowed case is a false positive. Silence on a violation
is a miss. Exact line and severity assertions still determine test success.
A wrong line can fail the test while the binary label is correct.

Report budget skips, failed evaluations and abstentions separately from
judged samples. Count a refused request against that rule's trial even if
other requests succeeded. Keep successful scores. An inconclusive judgment
counts as an abstention. A failure in another rule cannot turn an abstention
into a failure. A completed rule with
no observed decision abstains from this measurement. This includes local
rules. Use one model candidate per case to avoid pooling different inputs.
Report the sample size and range by question, including scores too low to
produce findings. Separate the options of a choice question. For Pangram
prose, show passage scores for generation alone and for generation or
assistance. Read the series that matches the rule's settings. Set `"score_threshold": 0.8` on the
expectation to count scores at or above 0.8 and see whether the range
straddles it. Supply the cutoff used by the policy. This field accepts
values in [0, 1] and never changes the rule.

With `--trial-json`, require `--fresh-trials` and replace standard output
with one JSON array. With `--ledger-json` too, include the array as
`trials` inside the ledger. Keep failures and the cost summary on stderr. Preserve test exit codes. Emit a row per round and labeled case
and rule, ordered by round, case name and rule ID. Start `round` at one.
Include `case`, `rule`, `expected` (clean or violation), `outcome` (clean,
violation, failed, abstained or budget_skipped) and `fresh_decisions`.
These labels describe rule findings on the primary path, independent of
the exact assertions. Map each observed question to its list of numeric
values in `scores`, including successful observations from incomplete
rounds. Scores cover that rule across the case.
Use `decisions` to associate each validated response with
its `artifact`, ledger `request_id` and `answers` (question and score pairs).
For glossary and Unslop judgments, `target` gives zero-based UTF-8 byte
offsets `start` and exclusive `end` in the extracted prose and the document
word count `words` for a single target. A glossary batch sets `target`
to null and maps each indexed question in `targets` to its extracted prose
range (`start`, `end`). Count one decision per response with validated
scores, including partial batches. Other decisions have a null target. Match by artifact
and range within a case. Completion order can vary. A rule label alone
cannot identify which targets or questions should produce a finding.
Missing decisions provide no evidence that a target passed.

#### Prepare a calibration run

The skill recommends a setting from project policy and the cost of misses,
false alarms and review. When priorities are unknown, state provisional
assumptions and explain what would change the recommendation. Freeze
limits, case groups and labels before collection. Obtain permission for
sharing and spending.
The tool checks identities and splits, writes plans offline, pairs saved
answers and applies the chosen limits. The runner enforces the budget
for each invocation. Preparation and cutoff search make no provider calls.

Use one trial name per revision. A mapping assigns each trial a case,
revision and ordered target IDs. Reject duplicate keys, repeated case
revisions, missing labels or files, conflicting assignments and cases or
copies that cross splits. Compare text after collapsing whitespace.
Authors must still group paraphrases and related edits. Never infer their
identity from proximity.

Glossary plans identify sentence ranges in UTF-8 bytes. A pinned model
and prompt revision let the helper record the grouping and evidence for
each batch size. Comment plans record the policy, model, source and label
digests and one categorical judgment per file and rule. Consistency asks
whether the code supplies enough evidence before interpreting violation
probability. Keep deferrals separate from failed observations. Categorical
reports support comparison and inspection of failure reasons. Reject cutoff
search because those reports omit the scores needed to replay both decisions.

#### Which experiment conventions apply here?

These choices follow the tools' published documentation.

- Follow [LangSmith dataset versions](https://docs.langchain.com/langsmith/manage-datasets)
  by pinning inputs. Use local snapshots and digests so review can run
  offline and a later edit cannot silently redefine the intended cases.
- Use [Braintrust's custom comparison keys](https://docs.braintrust.dev/evaluate/compare-experiments).
  Reject its default of matching whole inputs. An edit can move the same
  claim, and two different claims can share text.
- Follow [Inspect's saved log scoring](https://inspect.aisi.org.uk/reference/inspect_score.html)
  for threshold changes. Exclude model grading from offline replay because
  it introduces new judgments and charges.
- Take explicit candidate lists from [GridSearchCV](https://scikit-learn.org/stable/modules/generated/sklearn.model_selection.GridSearchCV.html).
  Keep preference order and test the first qualifying cutoff once on reserved
  cases. Skip automatic refitting because choosing a threshold requires no new model.
- Separate proposing a trial from recording its outcome as in
  [Optuna's ask and tell interface](https://optuna.readthedocs.io/en/stable/reference/generated/optuna.study.Study.html).
  Skip adaptive sampling for a short list of cutoffs. Every candidate can
  reuse the same answers.
- Avoid automatic [Promptfoo variable combinations](https://www.promptfoo.dev/docs/configuration/guide/).
  Crossing prompts, models and batch sizes multiplies paid requests.
  Compare planned settings on the same cases and reserve funds for verification.

#### Compare saved judgments

The [calibration helper](../../skills/omnicaliber-calibrate/SKILL.md#compare-saved-decisions)
compares saved runs offline. Its plan fixes the split, policy, label source
and expected judgments. Pair each case, revision, stable target, rule,
question and round by mapping suite names and extracted locations in each
run. Normalize indexed glossary questions by range. Keep unmatched evidence
and valid siblings. Count missing and ambiguous answers against coverage.
Only an explicit inconclusive judgment can match an expected deferral.

For categorical comment reports, require the split and round number.
Each report pair covers one round. Preserve its number on each target
and show it with the split in the text summary. A missing or failed
baseline judgment cannot earn a gain. A correct baseline followed by
a lost answer still counts as a regression.

Report changes in correctness, false alarms and unresolved judgments.
Count distinct issues across revisions and rounds separately. Recall uses
every planned positive and stays unknown when there are none. Paired
comparisons and cutoff searches report precision as correct findings
divided by all findings. No findings leave precision unknown. Count each
ledger attempt once across shared answers, including retries. Keep estimates
separate and leave total charges unknown when any charge is missing.

The [sensitivity helper](../../skills/omnicaliber-calibrate/SKILL.md#test-sensitivity-offline)
freezes the labeled plan, sources, model, prompts and cutoffs before
collection. Preview all rounds and retries together. Compare fresh
same-round judgments and unchanged repeats separately. Rotate request
positions within fixed batches. For complete numeric repeats, show
paired score differences alongside each setting's observed range.
Compare question grouping and context windows against single requests.
Compare filtering against the same
batch size and report changed membership and omitted evidence.
Reject stale request IDs, reused samples and cache hits as independent
observations. Preserve valid siblings, excluded positives and unknown
charges. Flag uncertainty when repeats disagree or evidence is missing.

For a single sentence per case, the project runner shall save a plan
and identity before collection. Pin the executable that builds the prompt,
the model and the evidence. Keep the CLI trials and ledger together so
offline comparisons can check request IDs and account for reuse.
The sweep accepts this combined report or a trial array.

Before comparing cutoffs, the offline sweep shall reproduce judged
outcomes at the configured cutoff. The calibration helper's
[offline search](../../skills/omnicaliber-calibrate/SKILL.md#explain-a-miss-and-choose-a-cutoff)
shall check saved request identities and reject incompatible inputs.
For complete trials compare the reported outcome with the combined
target results. Preserve valid siblings in partial trials and identify
the earliest failure supported by target evidence. Leave the cause unknown
when a trial outcome cannot establish it. Apply evidence sufficiency before
violation probability. For single-target frequency checks, also require
a rate strictly above the document maximum.

Select the first development cutoff meeting the declared recall minimum
and false alarm and unresolved count limits across all planned rounds.
Undefined recall cannot qualify. Return no choice when none qualify.
Verify only the frozen choice against the same limits on separate cases.
Reuse the original accounting across cutoffs. Leave fallback costs unknown.

[Promptfoo](https://www.promptfoo.dev/docs/configuration/caching/) can reuse
answers by repeat index. Follow its uncached repeat mode because replay
cannot measure variation. Like [LangSmith](https://docs.langchain.com/langsmith/repetition),
retain individual trial results. Prefer ranges and threshold counts to
a mean alone. Scores of 0.7 and 0.9 average to 0.8 but disagree at that
cutoff. Neither tool's documentation establishes how many samples predict
accuracy for a particular policy.

To reproduce the cache, error and exhaustion checks without credentials
or a live service, run this local HTTP fixture from the repository root.

```sh
cargo test -p omnicaliber-cli --test cli project_policy_fresh_trials
```

### Choose cases for a cross-file policy

The [policy skill](../../skills/omnicaliber-policy/SKILL.md) shall derive
the expected relationships, scope, exceptions and uncertainties from
the owner's evidence before execution. The
[regression skill](../../skills/omnicaliber-regression/SKILL.md) shall
vary one input at a time, then challenge the fixed cases with a faulty
check in isolation. Require the predicted assertion failure. Report gaps,
incomplete runs and surviving defects alongside the patch and replay commands.

In the [color example](../../skills/omnicaliber-regression/examples.md#check-colors-by-name),
a value can survive under another name. Follow the
[oracle survey](https://ieeexplore.ieee.org/document/6963470) in separating
input choice from judging the answer. Adapting
[Diffblue Cover](https://cover-docs.diffblue.com/get-started/what-is-diffblue-cover)'s
practice of recording actual behavior would preserve that miss if we
used the output as the expected result.

Like [TestGen-LLM](https://arxiv.org/abs/2402.09171), run proposed tests
before accepting them. Require evidence of the policy distinction because
execution coverage alone missed the shared value. Adapt
[Stryker](https://stryker-mutator.io/docs/mutation-testing-elements/equivalent-mutants/)
by asking the agent to choose a plausible fault. A fixed list of edits
cannot decide which differences the owner permits.
[Schuler and Zeller](https://doi.org/10.1002/stvr.1473) studied coverage
as a clue to equivalence. Leave uncertain survivors for review.

## Plugin author commands

Architecture: [ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md).

Use one `plugin` group for component management and author commands.

When the same missing executable or launch error alone blocks several
file sets, the CLI shall print the cause once and name each affected rule
and set. Preserve individual member errors in JSON and keep exit 2.
[Pytest's short traceback modes](https://docs.pytest.org/en/stable/how-to/output.html)
reduce the detail per failure. We group identical setup failures instead.
One missing program needs one repair, and each affected set still matters.

- `plugin test-suite [--list | --case SELECTOR] SUITE...` shall load all
  [rule-test suites](rules.md#rule-testing-harness-for-plugin-authors)
  before selection. With no selector, run all cases. As in
  [Jest collection](https://jestjs.io/docs/next/cli#--collecttests),
  separate discovery from execution. Validate suite structure on `--list`
  without reading fixtures or starting workers.

  Print one selector per line in input order. Follow
  [pytest node IDs](https://docs.pytest.org/en/stable/how-to/usage.html)
  by including the path and test hierarchy. Use
  `@SUITE.CASE::PATH::RULE::NAME` with one-based positions in the argument
  list and case array. [ReSharper groups duplicate IDs](https://www.jetbrains.com/help/resharper/Reference__Windows__Unit_Test_Sessions.html)
  and runs only one test. Positions keep even identical entries selectable.
  Copy the whole line with the same suite arguments. List again after
  reordering. A position alone could silently select an unrelated name.

  In each field keep ASCII letters, digits and `._-/`. Encode every other
  UTF-8 byte as `%HH` with uppercase hex digits. This costs space for
  non-ASCII names but keeps separators distinct and makes each line a
  single shell word even with quotes or newlines. To stay within command
  argument limits, stop after the first complete byte that brings the
  encoded field to at least 256 characters. If bytes remain, append `~`
  and the lowercase SHA-256 hex digest of the full original field.
  Match an argument starting
  with `@` against the entire line so a name resembling an ID cannot shadow
  it. Otherwise match the exact case-sensitive name across all suites.
  Reject [Jest's regex matching](https://jestjs.io/docs/next/cli#--testnamepatternregex)
  because `stop [1]` should select itself.

  On zero or multiple matches, exit 2 before starting workers. Point
  unknown selectors to `--list`. For ambiguity print every matching line
  and tell the author to pass one to `--case`. Showing the available
  actions draws on [CommunityCommands](https://www.research.autodesk.com/publications/communitycommands-command-recommendations-for-software-applications/)
  and [Becker et al.'s review of error messages](https://doi.org/10.1145/3344429.3372508).
  Those studies cover command recommendations and compiler diagnostics.
  Neither tests whether authors can discover and copy these selectors.

  The sandbox-only policy shall reject suites and browser plans. It shall
  allow `plugin test-component` on named fixtures.

- `plugin preview-view BINDING ROLE [--config FILE] [--summary]` shall collect only
  the named [semantic view](rules.md#semantic-views) role. Validate the
  configuration, discover members and run the configured provider with
  its options. Require no enabled consumer and never call comparison.
  By default, print JSON with provider ID, version, capability, binding digest, role,
  completeness, inventory or revision errors and members in path order.
  Each member includes its path, snapshot when available, completeness,
  errors and validated occurrences with values and original UTF-8 byte
  spans. Exit 0 for complete coverage, including zero occurrences.
  Exit 2 for incomplete coverage and keep valid siblings. Invalid
  configuration, unknown bindings or roles and oversized inventories
  fail with exit 2 before collection.

- `plugin preview-declarations FILE [--config FILE]` shall print JSON
  with the member's `facts` and a `locations` map from evidence ID to
  half-open UTF-8 byte ranges (`start`, `end`). Use the configured provider
  without running comparison rules. Read the named file directly, even if
  directory discovery would exclude it. Exit 0 for complete extraction, including
  no declarations. Exit 2 for failures and keep recovered facts with parse errors.
  We follow [ESLint's opt-in debugging](https://eslint.org/docs/latest/use/command-line-interface#--debug)
  but choose a separate command like `reference preview`. Authors can inspect
  a passing input without adding source values to normal logs.

- `plugin read-source --config FILE PLUGIN/FETCHER URL` shall invoke the
  selected [source worker](rules.md#source-workers) and print its result
  as JSON. Exit 0 for complete coverage. Exit 2 for a partial result or a
  failure. Only a valid result goes to standard output. The command neither
  writes a capture nor runs rules.
  With `--enumerate`, print the selected fetcher's collection response
  without fetching deferred resources. Exit 2 on discovery errors. The
  batch host checks the coverage of individual captures separately.

- `plugin browser-plan --config FILE [--rule ID]... CAPTURE.html` shall print the
  [live-page plan](rules.md#live-page-scanner-providers).

[Commands](../../omnicaliber-cli/src/plugin_cli.rs).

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

CLI rule selection, configuration, `rule explain`, listings, effective descriptions,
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

## One owner for a run

Architecture: [ADR 0065](../decisions/0065-one-run-in-core.md), which compares this design
with other tools.

The command line, watch mode, MCP `lint` and `fix`, and `plugin test-suite` shall use one plan and
one run, both in [core](../../src/execution/run.rs). `describe` shall use the plan. The
language server shall use both, for one buffer.

### The plan

- The plan shall take the plugin host, the [inputs](#one-type-for-a-checked-input) to check,
  the arguments before any filtering, the rules that the caller named, and the
  [services](rules.md#services-that-rules-need) that the host offers.
- The host shall resolve the arguments against its base directory, as it does for inputs, to
  files, directories, and globs. Standard input isn't one of them.
- The plan shall use the arguments, and not the inputs, to find the
  [file-set rules](rules.md#when-the-rule-runs) that the run needs. A plan may have no inputs,
  for example when `--force-exclude` leaves none.
- It shall hold each input's rules, the file-set rules, each skipped rule with its reason, and
  the services that the remaining rules need.
- It shall keep the decision model that built-in rules need apart from the one that worker
  rules need. A blocked worker or a cost estimate shall add no need for a worker model
  service. The estimate can still run input planning in a trusted folder.
- A rule that the caller named, but that can check none of the inputs, shall be an error. For a
  file-set rule, the arguments decide this. An input that no format reads hides this error,
  because it already fails the run. A rule left out because the host doesn't offer a service
  isn't this error.
- It shall leave out a rule that needs a service that the host doesn't offer, and record which
  one. The language server offers none and leaves out file-set rules. `--plan` offers the
  [services that it can price](accounting.md#planning).
- Building the run plan may read manifests and list directories. It shall read no checked
  content, start no program, and open no connection. The `--plan` command then executes
  that plan to estimate costs.
- `describe` shall make one plan for all its paths, and offer every service. It shall list a
  file-set rule only for a path that would make the rule run, as if it were the only
  argument, or for every path when a set has no files, because the rule then fails every run.
  Without paths it reports the default
  rules, which depend on no input, so it shall not use the plan.
- `--plan` is a run that estimates cost. It needs the files' text, so it shall use the run as
  well as the plan.

When the selection is invalid for one input, the plan shall hold the error for that input.
The hosts shall treat it as they do now: MCP `fix` reports it and
[keeps the other proposals](mcp.md#fix), and the others fail before they check anything.

### The run

- The run shall take the plan, the connected services, and its settings together. It shall
  fail if the plan needs a service that it wasn't given. For a worker rule that calls models
  without `--budget`, the error shall name the rule and the option.
- The host may also give it a model for
  [classifying files](rules.md#when-classification-needs-a-model), which shall connect when the
  first file needs it. The plan can't list this need, because it depends on content. The run
  shall report each rule that it leaves out once a file's type is known. Without a
  classifier, it shall leave out and report a rule whose type only a model could decide. If the
  classifier can't connect, that rule shall fail.
- It shall only check or fix, once. Nothing outside core's execution module can start a
  file-set rule.
- It shall give the host each file's result in input order, as soon as that file and those
  before it finish. A file with an unmet sentence minimum waits for later files
  with the same rule options before baseline matching and output. Preserve input
  order while it waits. The files that only a file-set rule reports shall come last.
- A failure in one file or rule shall leave the other results in the report.
- Results shall have their severity, confidence, and baseline matches. The host shall render
  them, and shall write any baseline.
- The host may supply text for any path, including one that isn't an input. Core shall read
  that text instead of the file, which needn't exist, for inputs, linked files, project
  references, file-set members, and configured `sources`. The language server shall supply
  every open buffer.

### Fixing several files

- `--fix`, `--fix-dry-run`, and MCP `fix` shall fix every file before they check any.
- When core reads another file of the run for a rule, it shall use the fixed text, even if the
  host didn't write it to disk. For example, when a fix renames a heading, `omnicaliber/references-exist`
  shall report a link to the old heading, whatever the order of the arguments.
- A worker that opens a file itself reads the disk, so in `--fix-dry-run` and MCP `fix` it
  finds the original text.
- If the host can't write a file, the run shall report the failure, read the file from disk
  again, and check that text. Another program may have changed it since the first read. Other
  rules shall read the disk too.
- If two arguments name one file, such as a file and a symlink to it, `--fix-dry-run` and MCP
  `fix` shall check each against its own fixed text, because different rules can apply to each
  name. If a name can't be fixed, its check shall use the original text. Rules that read
  several files shall use the text of the last name. Such a rule shall fail for a name whose
  text differs, because its positions don't fit that text.
- An invalid [project inputs](references.md#cli-project-inputs) file shall fail the run before
  any file is written. If it can't be read again after the
  fixes, for example because another program changed it, the run shall report that failure and still check every file.
- `--fix-dry-run` shall print every diff before the first finding.
- An interrupted run shall report `cancelled` for each file that it didn't check, including
  one that it already fixed.

### How other tools do it

ADR 0065 compares who owns a run. This table compares the behavior above. The links are to
the revisions that we read.

| Behavior                    | What we follow                                                                                                                                                                                                                                                                                                                          | What we reject, and why                                                                                                                                                                                                                                                                                                                                                                                                          |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| When fixes are applied      | [Ruff](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/linter.rs#L525) and [RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L451) fix one file until nothing changes, and report what is left in the fixed text. | Reporting each file without waiting for the fixes of the others. With `UseProjectIndex`, RuboCop also [builds its index of the project](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L88) before it corrects any file. A rule that reads other files can then report on text that a later fix replaces. Our cross-file rules are built in, so we fix every file first. |
| Rules that read other files | RuboCop says that cross-file offenses ["must not depend on which files a particular run happens to include"](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L134). Ours must not depend on the order of the arguments either.                                                   | Fixing every file first only when such a rule is enabled. The order of the output would depend on the configuration, and two sequences could drift.                                                                                                                                                                                                                                                                              |
| Checking after fixes        | The same two tools check the fixed text again.                                                                                                                                                                                                                                                                                          | [golangci-lint](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/result/processors/fixer.go#L60) applies fixes after all linters finish, and passes on the issues that had no fix without linting again. It can't report a problem that a fix caused.                                                                                                                                 |
| Who writes the fixes        | ESLint returns the fixed text, and the [command](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/cli.js#L444) writes it in a separate call. MCP `fix` needs the text without a write.                                                                                                                | Writing only after everything is checked, with no check that the file is unchanged. We [compare the file with what we read](#fix-writeback) first.                                                                                                                                                                                                                                                                               |
| Content without a file      | ESLint's [`lintText`](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/eslint/eslint.js#L1158) takes text and an optional path, which selects the configuration.                                                                                                                                      | A separate method for text. One input type sends files and text through the same run.                                                                                                                                                                                                                                                                                                                                            |
| Order of results            | RuboCop checks files in parallel and [reports them in input order](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L212) as they finish.                                                                                                                                         | ESLint's [`lintFiles`](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/eslint/eslint.js#L1008) returns only when every file is done. A run that calls models can be slow, so we show results sooner.                                                                                                                                                                                          |
| One check fails             | RuboCop [keeps the other cops' offenses](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L586) and lists the error.                                                                                                                                                              | golangci-lint's command [drops every issue](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/commands/run.go#L343-L346) when the run returns an error. Valid findings would be lost.                                                                                                                                                                                                  |

### Acceptance

- [One test](../../omnicaliber-cli/tests/parity.rs) shall run the same configuration through
  the command line, watch mode, MCP, and `plugin test-suite`, and compare the findings, failures,
  and skipped rules. It shall list the language server's
  [documented differences](lsp.md#rules-that-need-a-service).
- Its cases shall include a file-set member with an unknown extension, a directory whose only
  files are such members, a file-set rule that an override turns off for the only named file,
  and the renamed heading above.
- Other tests shall cover `--force-exclude` that leaves no inputs, a file whose type only a
  model can decide, and a linked file that is open in the editor.

## Fix writeback

`--fix` shall capture file identity, UTF-8 contents,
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
[fix order and passes](../../src/execution/run/fixing.rs),
[plugin fix path](../../omnicaliber-cli/src/plugin_cli.rs), and
[fix ordering contract](rules.md#applying-fixes-adr-0019).

## Saved run comparison

A single check with `--save-run FILE` shall write unfiltered version 4 JSON
after command finalization, alongside normal output. Reject planning and watch
mode. Include `saved_run: 1`, `tool_version`, `format_override`, each artifact's
`local_rules` and `has_directives`
and each diagnostic's `fingerprint` from the SARIF evidence digest. Preserve
accepted and low-confidence findings. Ordinary display JSON lacks evidence
about hidden findings. SARIF carries locations, messages, partial fingerprints
and invocation notifications but lacks completed rules for clean artifacts.
Neither display format shall substitute for the saved run.

For completed direct Markdown reference checks, save `links` on the artifact.
Include a digest of project declarations and canonical roots, the referring
artifact, source digest, occurrence count and [link observations](references.md#findings-and-completeness).
Omitted evidence cannot establish resolution.

`omnicaliber run-diff OLD NEW [--output-format text|json]` shall read only
the two saved runs. Like [diff-cover](https://github.com/venmo/diff-cover),
let callers choose the comparison point. Require explicit reports including
the head so review doesn't depend on a working tree, models or Git history.
Use [saved evaluation matching](finding-management.md#comparing-saved-evaluations)
across all paths. After matching unique fingerprints, compare remaining
excerpts. A same-line edit can shift a finding's column without making it
new. Keep ambiguous copies together as uncertain.
Text shall show totals, both command outcomes, completion,
gates, coverage and evidence for changes. Omit unchanged detail to reduce
[review noise](https://research.google/pubs/tricorder-building-a-program-analysis-ecosystem/).

After the totals and run statuses, show findings before coverage. Explain
each uncertain occurrence beside its evidence. Use the matching decision for
that group. A repeated passage can prevent a unique match even when both
checks completed. For an old finding with no counterpart, name the obstacle
to confirming absence, even if coverage didn't change.

For example, creating a missing link target can leave a clean gate.
The saved lookup confirms the repair only when the reports contain
comparable link evidence. These excerpts omit diagnostic details.

```text
With link evidence
resolved old "guide.md":1:8 "omnicaliber/references-exist" …
  link resolution: target_verified

Without link evidence
uncertain old "guide.md":1:8 "omnicaliber/references-exist" …
  cannot confirm absence (missing or inconsistent link lookup evidence). Save both checks again with --save-run and complete project link lookups for this source. The new gate found no blocking findings in the checks it ran.
```

Text and the JSON group's `reason` shall give the same
[recheck advice](finding-management.md#when-a-clean-gate-leaves-a-finding-uncertain).
Keep the path and the diagnostic's rule ID beside it. If the new check
omitted `guide.md`, include that file in the new check with the original
policy, for example `omnicaliber check --save-run after.json guide.md`.
If the tool or evaluation identity changed, save both revisions under
matching conditions before comparing again. Keep any
[model explanation](decisions.md#model-output-in-saved-comparisons) separate.

Show coverage changes by path and rule even when neither run found anything.
Keep failures and route losses visible. For each rule and named file set,
count additions, removals and changed members by path. Show up to five paths
per category in path order and state how many more were omitted. Show read
errors even outside that sample. For example, editing one file in a large
set used to print both lists of snapshots. Now the reader sees just the edit.

```text
Before
file_sets null … [{"rule":"project/docs","sets":{"pages":{"members":[…]}}}] -> […]

After
file set "project/docs" "pages"
  1 changed: "07.md"
```

Follow [GitHub code scanning](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support)
in using fingerprints with consistent paths and rules to track findings
across line shifts. Reject automatic closure when a path disappears. A
narrower scan could have missed it. Adapt
[SARIF baseline states](https://docs.oasis-open.org/sarif/sarif/v2.2/csd01/sarif-v2.2-csd01.html)
by separating a confirmed resolution from an uncertain absence. SARIF's
`absent` records non-detection alone. The repaired link illustrates why
the brief’s principle of preserving evidence and uncertainty
requires evidence that the checks were comparable. For large changes, adapt
[Git's bounded diffstat](https://git-scm.com/docs/git-diff) with separate
limits and explicit omission counts. A single cutoff could hide every loss
behind a long list of additions.

JSON version 1 shall carry the following fields.

- `old` and `new` retain tool version, command with notifications, completion
  and gate. A failed command can have a clean gate. Preserve both. A saved
  command can't record later output errors. Keep the process exit separately.
- `counts` gives new, resolved, changed, unchanged and uncertain totals.
  Count uncertain groups by old occurrences. `findings` groups all except
  unchanged by path and state with old and new diagnostic arrays, evidence,
  representation coordinates and a `comparable` flag for absence claims.
  For a resolved reference, text and the JSON group's `resolution` distinguish
  [`removed` from `target_verified`](finding-management.md#when-a-broken-link-disappears).
- `coverage` lists artifact and rule additions, removals and scope records,
  with old and new evidence including skips, failures, named inputs and
  file sets. Report observed selection changes. A missing path alone can't
  distinguish exclusion from deletion. A different tool version prevents
  resolution even if matching evidence remains.

A successful comparison shall exit 0 even for partial evaluations and failed
commands. Missing, invalid or incompatible reports shall exit 2 with a
diagnostic or JSON `version: 1` and `error`. Never count a missing run as clean.

### GitHub comparison summary

The [Action](../../github/README.md#compare-two-runs) shall accept optional
`base-run` and `head-run` files and reuse the CLI JSON. With neither, keep
existing publishing. A head alone shall pass the same report validation and show unknown changes.
Invalid SARIF shall leave the comparison available and flag publication failure
in the job summary and any requested comment. An explicit
unreadable or incompatible input, missing head with a base, or publication
failure shall return 2. Otherwise preserve the supplied lint status.
Workflows must bind inputs to the expected revisions and discard stale data.

Keep [reviewdog's added-line filter](https://github.com/reviewdog/reviewdog#filter-mode)
for inline comments. Include off-patch results and coverage in a bounded job
summary. With `summary-comment: 'true'`, update one marked Actions bot
[issue comment](https://docs.github.com/en/rest/issues/comments) on the event
PR. Replace it even when the comparison becomes unavailable. Unlike
[Chromatic's accepted snapshots](https://www.chromatic.com/docs/branching-and-baselines/),
the previous review never determines the base. Escape report text and keep
write credentials out of jobs that execute PR code. Annotation mode without
summary comments shall require no write access.
