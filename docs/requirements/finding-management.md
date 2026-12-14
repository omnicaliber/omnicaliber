---
visibility: public
---

# Suppressions and baselines

These contracts apply to the Rust runners and CLI.

## Inline suppressions

The runner shall recognize real HTML comments with these directives:

```markdown
<!-- omnicaliber-disable omnicaliber/no-em-dash -->
<!-- omnicaliber-enable omnicaliber/no-em-dash -->
<!-- omnicaliber-disable-line omnicaliber/no-em-dash -->
<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash omnicaliber/em-dash-frequency -->
```

MDX has no HTML comments. There, the same directives shall go in an expression that
holds only block comments, such as `{/* omnicaliber-disable-line */}`. A comment in an
import or export block, or beside other code in an expression, shall affect only the
rules that [read comments](cli.md#linked-source-files), as it does in a JavaScript
file. It shall not affect prose rules or the
[references that `omnicaliber/references-exist` finds](references.md#comments-in-mdx). [Other tools](markdown.md#comments-in-comparable-tools)
are split on this.

Rule IDs shall be whitespace-separated. Omitting IDs shall apply to all rules.
The runner shall [report unknown IDs](#mistakes-in-directives). A bare `enable` shall reset earlier region
suppressions. A rule-specific `enable` after a bare `disable` shall re-enable
only that rule. Regions shall not nest; an unclosed region shall last to EOF.

Directives shall apply to whole physical lines, including their own line.
`disable-next-line` shall target the line after the comment's opening delimiter.
Region directives on one line shall apply in source order. Line and next-line
directives shall suppress their target regardless of region state. Examples in
code or escaped comments shall have no effect.

Frequency rules shall exclude suppressed occurrences from their numerator and
retain all prose words in their denominator. The semantic rule shall use the
sentence's first source position to decide suppression. Suppression shall happen
before baseline generation and comparison.

### Mistakes in directives

A mistake in a directive can hide findings. If the `enable` that ends a region is
misspelled, the region runs to the end of the file. The runner shall report:

- An unknown directive, such as `omnicaliber-enabel` or `omnicaliber-disable-file`.
  It shall have no effect.
- A malformed rule ID. The whole directive shall have no effect.
- A rule ID that no built-in rule or configured plugin defines. The directive shall
  still apply to the other rules that it names.

Each mistake shall be one failure of the `suppressions` stage, located at the
wrong word. The run shall keep its findings and exit 2, and no rule shall count as
complete for that file. `omnicaliber/unused-suppression` shall judge nothing there.
No rule setting, severity, or directive shall turn the report off. Severity doesn't
apply, because the failure says that the check is incomplete.

A rule that is defined but disabled, or that didn't run, shall not be reported. A
host that has only the configuration text doesn't read plugin manifests, so it shall
report unknown IDs only in the `omnicaliber` scope. Rules that a caller prepares
without a configuration carry no list of IDs, so their runs shall not report
unknown IDs.

Other comments can start with `omnicaliber-`. [`omnicaliber/sync`](rules.md) reads
the ones that start with `omnicaliber-sync` or `omnicaliber-label` and reports
malformed ones itself. A comment can also start with one of our package names, such as
`omnicaliber-cli`, which the runner shall never report. It shall report any other
unknown directive only when at least one of these is true:

- Its verb is within one typo of `disable` or `enable`, ignoring case. A typo is one
  letter added, removed, or replaced, or two neighbors swapped. The words `enabled`,
  `enables`, `disabled`, and `disables` don't count, because prose uses them.
- It is the comment's only word. In code, YAML, and TOML, the lines above and below it
  shall also have no comment text, because a long comment can wrap before any word.
- A rule ID follows it.

The runner shall not report a misspelled `omnicaliber-` prefix. It shall report a
mistake only in a comment that a running rule reads for directives. In source code,
YAML, and TOML, a [source-text rule](#directives-and-source-text-rules) reads them
only after it finds something. When no rule runs on a file, nothing is hidden, so the runner
shall report no mistakes there.

We compared how other linters handle both mistakes:

| Tool                                                                                                                                                              | Unknown directive                                                 | Unknown rule                                                    |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | --------------------------------------------------------------- |
| [ESLint](https://github.com/eslint/eslint/blob/main/lib/shared/directives.js)                                                                                     | Ignored                                                           | Always an error: "Definition for rule '...' was not found"      |
| [Biome](https://github.com/biomejs/biome/blob/main/crates/biome_suppression/src/lib.rs)                                                                           | `biome-ignor` is ignored; `biome-ignore-strat` is always an error | Always an error, except that any `lint/plugin/` name is allowed |
| [RuboCop](https://docs.rubocop.org/rubocop/cops_lint.html#lintcopdirectivesyntax)                                                                                 | `Lint/CopDirectiveSyntax`, on by default                          | The same rule                                                   |
| Ruff ([RUF103](https://docs.astral.sh/ruff/rules/invalid-suppression-comment/), [RUF102](https://docs.astral.sh/ruff/rules/unknown-rule-in-suppression-comment/)) | A rule, off by default                                            | A rule, off by default; `lint.external` lists allowed codes     |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/main/pkg/result/processors/nolint_filter.go)                                                       | Ignored                                                           | A warning in the log                                            |
| [markdownlint](https://github.com/DavidAnson/markdownlint/blob/main/helpers/helpers.cjs)                                                                          | Ignored                                                           | Ignored                                                         |

For each decision, this is what we follow and what we reject.

**Unknown rule IDs.** We follow ESLint. It always reports an error, applies the
directive to the other rules, and accepts a rule that is defined but off. We reject:

- golangci-lint's log warning, because the run still passes.
- Biome's acceptance of any plugin rule name. Our plugin manifests list their rules,
  so we can check the name.
- Ruff's `lint.external`, which allows codes that belong to other tools. Several
  Python tools share `# noqa`, but only OmniCaliber reads our directives.

**Unknown directives.** We follow RuboCop, which reports them by default. We reject
the silence of ESLint, golangci-lint, and markdownlint. A misspelled `enable` then
hides findings in a run that passes. We share markdownlint's comment syntax, but not
this.

**Turning the report off.** We follow ESLint and Biome, whose reports aren't rules. We
reject making the report a rule, as RuboCop and Ruff do. A project could turn the
rule off, and a typo would then hide findings again.

**Exit status and severity.** No tool here does what we do. ESLint, Biome, and RuboCop
give the mistake a severity and list it beside the findings. ESLint and Ruff exit 1
for a problem in a file, and keep 2 for a run that didn't work. We exit 2, because a
broken directive can hide any number of findings, so the result for the file is
incomplete. We already did this for a malformed ID.

**Other comments with the same prefix.** RuboCop and Ruff put a colon after their name,
as in `# ruff: disable`, so they can report every unknown word there. Ruff exempts the
two words that belong to its other comments, `noqa` and `isort`. We exempt the
`sync` and `label` comments for the same reason. We can't report every other word,
because `omnicaliber-` also starts our package names. That is why the conditions above
exist. RuboCop also catches a misspelled `rubocop`. We don't, because without the
colon a comment that starts with a similar word is often prose.

## Unused suppressions

A built-in `omnicaliber/unused-suppression` rule shall report directives that suppressed no
finding on a run, following the engine-tracked-consumption pattern in the
research note. One shared
suppression instance per document shall record, as each directive fires, which
rule it suppressed; a single instance is threaded through every evaluator in a
capability's run (prose, language, unslop, HTML, SVG, and email), and dead
directives are reported once at that capability's seam. A blanket directive
(no rule IDs) shall be reported when it suppressed nothing; a directive naming
rule IDs shall report each named rule that fired nothing, and the whole directive
when every named rule is dead. A named rule absent from the run shall be left
unjudged rather than reported, since it never ran. The rule shall default to
`error` severity and carry a `Safe` fix that deletes a wholly dead directive
comment (the whole line when the comment sits alone on it, otherwise the comment
and one leading space); a directive spanning lines and a partially dead directive
shall report without a fix. An explicit `disable omnicaliber/unused-suppression` shall silence
the report; a blanket `disable` shall not hide the dead directive it would report.
Derived or per-field prose (image OCR transcripts, structured-record fields) hold
no document directives, so they shall not emit `omnicaliber/unused-suppression`.

### Directives and worker rules

Inline directives shall apply to worker findings whose primary evidence is in the
checked file, in Markdown, HTML, and code comments. In a code comment, a directive
covers only that comment. A finding on the whole comment counts as one on its
first line that has text. The host shall apply directives after the worker responds and
before it evaluates `omnicaliber/unused-suppression`. A suppressed worker finding
shall count as a use of its directive. When a worker rule fails, directives that
name it shall stay unjudged, and so shall bare directives in that file. The same
shall apply to a rule that the host leaves out, such as a rule that calls a model
in the language server or in a `--fix` pass, and to a project-relationship rule
that can't run on code comments because the project inventory is unavailable. If the
host can't read a file's directives, it shall keep the findings and record a
failure.

A [file-set rule](rules.md#suppressions-and-baselines) reads directives as a source-text
rule does.

Workers shall not receive directives or suppression state.

This follows [ESLint](https://eslint.org/docs/latest/use/configure/rules), whose
disable comments "also work for plugin rules". We don't follow
[Biome](https://biomejs.dev/linter/plugins/), which puts plugins under a separate
`lint/plugin` prefix, because worker rules already have their own scoped IDs.

### Directives and source-text rules

A [source-text rule](cli.md#format-views), such as
[`omnicaliber/max-lines`](rules.md#line-limit), reads the whole file, so a directive
shall cover it from the directive's line on. That includes directives in code
comments, which cover only their own comment for other rules. The host shall read
directives from Markdown, MDX, HTML, SVG, source code, custom formats whose adapter
supplies comments, and YAML and TOML. In YAML and TOML, a directive shall be on its own
`#` line, outside any value. JSON, JSONL, CSV, email, and plain
text have no comments. [Path overrides](rules.md#path-scoped-overrides) exempt those
files.

In a code comment, the host shall accept two forms. Built-in prose rules and worker
rules accept only the first. [Comment rules](cli.md#linked-source-files) accept only
the second:

```python
# <!-- omnicaliber-disable omnicaliber/max-lines -->
# omnicaliber-disable omnicaliber/max-lines
```

`omnicaliber/unused-suppression` shall judge directives that name a source-text rule
in Markdown, MDX, HTML, and SVG. In other formats it shall leave them unjudged,
because it reads one comment or field at a time. A bare directive there that hid a
source-text finding shall not be reported as unused.

If the host can't read a file's directives, it shall keep the findings. It shall also
record a failure, except where the document's own parse error already reports the
problem.

### Directives and linked-source rules

[Linked-source rules](cli.md#linked-source-files), such as
[`omnicaliber/sync`](rules.md#synced-values) and `omnicaliber/todo-date`, shall run
before the file's views, and shall tell them which directives hid a finding. In
Markdown and MDX, `omnicaliber/unused-suppression` shall then judge both bare
directives and those that name a linked-source rule. In MDX this covers `{/* */}`
comments. A `//` directive in an import or export block shall stay unjudged, because
the view doesn't read it. When a rule fails, directives that
name it shall stay unjudged, and so shall bare directives in that file.

A linked-source rule shall check for a suppression before it calls a model or looks up
an issue, so a suppressed TODO or block costs nothing. Skipping the call means nobody
knows whether the rule would have reported a finding. These directives shall therefore
count as used:

- one on a TODO that `omnicaliber/todo-issue` or `omnicaliber/todo-world-claim` would
  have looked up
- one on a block that `omnicaliber/sync-consistency` would have judged
- one on a linked block that `omnicaliber/sync` checks, with or without a
  [base revision](cli.md#co-change-base). Whether the block has a finding depends on
  the base, so a directive that one change needed would otherwise fail the next change

`--fix` runs only rules that need no service. A directive that names a rule such as
`omnicaliber/todo-issue`, and any bare directive in the file, shall therefore stay in
place. The check that follows the fixes runs every rule and shall report such a
directive if it is unused.

In code, YAML, and TOML, these rules read `// omnicaliber-disable-next-line` and
`# omnicaliber-disable-next-line`. The view doesn't read that form, so directives that
name a linked-source rule shall stay unjudged there, as they do for source-text rules.
If any directive in the file hid a linked-source finding, bare
`<!-- omnicaliber-disable -->` comments in that file shall stay unjudged too.

Where a host supplies no linked files, each linked-source rule shall fail by name. In
Markdown and MDX, the bare directives that it might have used shall stay unjudged.
`check_file` and `checkFile` supply none. They also run no worker or file-set rules. If
the configuration selects one, bare directives shall stay unjudged in every format.

Other linters order their checks and judge unused directives in these ways:

| Tool                                                                                                                                                | We follow                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | We reject, and why                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| --------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Ruff](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/linter.rs#L121)                       | One function runs every kind of check on a file, including [checks on its path](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/linter.rs#L174), and [judges `noqa` comments last](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/linter.rs#L323). The language server [calls the same function](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_server/src/lint.rs#L228). | The [`external` setting](https://docs.astral.sh/ruff/settings/#lint_external), which lists codes that Ruff doesn't run so that it keeps their comments. Our host knows which rules it left out. Also [reporting a code whose rule is disabled](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_linter/src/checkers/noqa.rs#L203-L208), because a rule that didn't run gives no evidence that its directive is unused. |
| [ESLint](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/linter/linter.js#L1342)                                 | It judges directives once, after every rule has run. If a configured rule was filtered out, it [doesn't judge bare directives](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/linter/apply-disable-directives.js#L542-L560).                                                                                                                                                                                                                                                                      | Applying directives only after the rules finish. Our linked-source rules can call a paid model or GitHub, so they check for a suppression first.                                                                                                                                                                                                                                                                                                                  |
| [RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L349)                              | The check for redundant directives runs last and receives the offenses that the other cops found.                                                                                                                                                                                                                                                                                                                                                                                                                                     | [Skipping that check](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L397) under `--only`. We can still judge a directive that names a rule that ran.                                                                                                                                                                                                                                                     |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/result/processors/nolint_filter.go#L92) | It handles unused `nolint` reports after all other issues, across every linter.                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Filtering issues after the linters run, for the same cost reason as ESLint. Also keeping the [order of its steps in comments](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/runner.go#L82) such as "Must be after Cgo". `lint_file` fixes the order in one place.                                                                                                                                              |

Evidence: [source stage](../../src/execution/linked_source.rs),
[stage order](../../src/execution/views.rs),
[CLI tests](../../omnicaliber-cli/tests/sync.rs), and
[browser parity tests](../../bindings/browser/tests/cli_parity.rs).

## Baseline storage and matching

`--write-baseline PATH` shall record all current unsuppressed findings.
`--baseline PATH` shall report only unmatched findings. These options conflict.
Both require named input files lexically within the current directory; stdin
shall fail. Paths shall be normalized relative to that directory with `/`
separators. This path normalization is not a filesystem security boundary.

The JSON format shall have version `4` and an `entries` object keyed by the
recording path. Each entry stores a version-1 acceptance record: the full
predecessor revision and the set of accepted snapshot-local occurrence IDs.
The revision retains logical document identity, original and analysis digests,
evaluation scopes, all occurrences, and failures. Unknown fields and unsupported
versions shall fail. There is no migration from older formats.

Default source hosts shall identify documents by path and use qualified rule ID,
finding code, normalized source-line context, relative UTF-8 ranges, and all
supporting evidence. CRLF and CR normalize to LF. Absolute line numbers, message
wording, and measured rates shall not participate. Each rule's
[evaluation identity](#evaluation-identity) shall guard acceptance compatibility.

Baseline comparison shall consider the complete current finding set together.
Across changed snapshots, every required operand must be exact and unique in
both input scopes, and the finding correspondence must be one-to-one. Counts
shall include overlapping input occurrences and occurrences that did not produce
findings. Duplicate evidence
shall remain ambiguous, including when one of several prior copies disappears.
Within the same immutable snapshot and dependency representation, exact operand
addresses may distinguish duplicates. Competing findings at identical addresses
shall remain ambiguous.

A completed default source rule shall cover its previously observed subchecks.
Disappearing subchecks may resolve only with compatible semantics and complete
coverage. Explicit caller-owned revisions shall supply their own completed scopes.

Inserting lines above unique unchanged evidence shall preserve a match. Changing
required evidence or effective rule semantics shall prevent transfer. Default
path identity shall treat a move as a new document. Model rules shall still run
when a baseline is used. Matching shall not create or move inline directives.

A baseline check shall exit 1 when a new, unmatched `error`-severity finding
passes its confidence threshold, 2 for errors, and 0 otherwise, including when
the only new findings are below `error` severity or their confidence threshold.
Severity is resolved from configuration as in
[Finding severity and confidence](rules.md#finding-severity-and-confidence); the
gate applies after baseline matching. New warning and info findings are reported
without failing the run. Fixed findings shall not fail the run. Existing entries
shall remain until the user regenerates the baseline; they can match reintroduced
violations in the meantime. Baseline generation shall record a finding's identity
and evidence, not its severity. Findings below their confidence threshold shall
remain in predecessor evidence without being accepted.

Generation shall exit 0 and replace the output only after all inputs and rules
succeed. Errors shall preserve an existing baseline. The CLI shall reject a
baseline output with the same normalized path as an input file that the user
named. [Discovery](cli.md#inputs-and-output) leaves out the run's baseline files.

## Reviewing stored baselines

`baseline-diff OLD NEW [--output-format text|json]` shall compare two version-4
baseline files without writing either input, loading source files, discovering
configuration, or executing rules. It shall use the existing revision matcher
on the complete occurrence census, then compare the selected acceptance sets.
Only exact correspondence accepted on both sides shall count as unchanged.
Changing acceptance membership alone shall produce an addition or removal.

Unique evidence may match after location-only shifts. Default path identities
shall treat file moves as different documents; an explicit stable logical ID
may preserve correspondence through a rename. Changed required evidence shall
remain an addition and removal. Ambiguous or unassessed correspondence shall
retain candidate IDs and reasons, never an inferred changed-finding pair.
A removal means removal from the baseline and shall not claim a fixed defect.

The report shall group accepted additions and removals by rule and recording
path, with stored occurrences, evidence, and correspondence assessments. Native
check identities shall display their qualified rule ID; explicit revisions shall
use their caller-owned check identity when no native encoding is present.
Captured revision findings shall carry the same qualified rule ID. A check
identity that names no valid rule ID shall record a revision failure instead of
a finding.
Unchanged occurrences shall contribute counts without their evidence payloads.
Exact matches recorded under a new path shall count under that new path.

JSON review schema version 1 shall contain `version`, `uncertain`, `counts`,
`groups`, and `scope_changes`. Counts shall contain `added`, `removed`, and
`unchanged`. Groups shall contain `rule`, `file`, `counts`, `added`, and `removed`;
each change contains `occurrence` and `correspondence`. The latter contains
`state`, `candidates`, and `reason`. Correspondence is assessed
from the other baseline toward the occurrence being displayed. Removal
membership follows the forward OLD-to-NEW comparison. Evaluation scope changes
shall retain both scope sets, including semantics and extraction settings, even
when no findings are accepted. `uncertain` shall flag ambiguous or unassessed
changed entries. It does not certify completeness of a new analysis.

Text shall show totals, changed groups, available evidence, uncertainty reasons,
and scope changes. Both formats shall order groups by rule then file. The command
shall exit 0 for a completed report, including differences and reported
uncertainty; it is a review command, not a lint gate. Invalid input, unsupported
versions, incomplete stored acceptances, I/O errors, and matcher limits shall
exit 2. JSON-mode read/validation/comparison errors shall produce
`{"version":1,"error":"..."}` instead of empty counts. Argument errors shall use
the CLI's normal stderr diagnostics and exit 2. Exit 1 is unused.

The command shall not migrate older schemas, accept findings, infer renames,
or evaluate whether missing baseline entries were fixed. See the
comparison research,
[ADR 0041](../decisions/0041-baseline-acceptance-review.md),
[library implementation](../../src/finding_management/baseline/diff.rs),
[CLI renderer](../../omnicaliber-cli/src/baseline_diff.rs),
[library tests](../../tests/baseline_diff.rs), and
[CLI tests](../../omnicaliber-cli/tests/baseline_diff.rs).

## Autofix interaction

The deterministic autofix engine
([ADR 0019](../decisions/0019-fix-application-and-validation.md)) applies to
built-in and worker rules. `--fix`, `--unsafe-fixes`, and `--fix-dry-run` shall
observe two rules. A suppressed
finding shall not be auto-fixed: suppression filtering runs before fix selection,
so applying a fix can never silently overturn a recorded exception. And applying
a fix changes a finding's evidence, so by the "changing its evidence shall make it
new" rule above the fixed finding shall no longer match its baseline entry, which
is correct, because it is resolved, not accepted; the stale entry persists until
the baseline is regenerated and can still match a genuine reintroduction in the
meantime. A fixed finding shall not fail the run, as the baseline gate already
specifies.

`--fix` rewrites each changed file in place and re-checks; `--fix-dry-run` prints
a unified diff and writes nothing. Both reject inputs they cannot honor: stdin (no
file to rewrite), image and PDF inputs (no editable source text), and an aggregate
`--output-format` (the diff and findings share stdout). A dry run cannot
regenerate a baseline, since the fixes it previews are never applied.

## Evidence

[Suppressions](../../src/finding_management/suppressions.rs), [baseline format](../../omnicaliber-cli/src/baseline.rs),
[suppression tests](../../tests/suppressions.rs), and
[baseline CLI tests](../../omnicaliber-cli/tests/cli.rs). The `check`-surface autofix wiring and
its baseline/suppression interaction live in [`src/main.rs`](../../omnicaliber-cli/src/main.rs)
(`run_fix`, `FileContext::fix_file`, `validate_fix`), with
[fix CLI tests](../../omnicaliber-cli/tests/cli.rs) (`fix_*`).

## Library matching

`finding_management::baseline::Baseline` shall expose version-4 decoding,
encoding, recording, and whole-set matching independently of filesystem I/O.
Callers shall supply findings with valid spans from the supplied snapshot.
The CLI owns path normalization and atomic storage.

`insert_revision` shall record caller-selected acceptances with the full prior
finding census. `apply_revision` shall compare one explicit predecessor by
namespaced logical document identity. Callers may preserve that identity through
a rename; copies require new IDs. Content equality shall not merge documents.
The matcher shall never union acceptance from multiple branches.

Every required operand shall retain its role, story, exact matching text, and
occurrence count within its dependency scope. Display context and provider node
IDs shall not establish cross-revision identity. Supporting-passage changes shall
invalidate a match. Unknown counts shall produce unassessed decisions. SDK and
adapter authors own the truth of supplied scope, count, and semantic-revision
claims; the matcher validates their structure and does not reconstruct extraction
or rule history.

Each comparison shall preserve current findings and prior assessments, including
candidate IDs and reasons. States shall be `exact`, `ambiguous`, `unmatched`, or
`unassessed`. Only exact correspondence may inherit an explicitly recorded
acceptance. No fuzzy matching or automatic similarity-based acceptance is
implemented. Missing prior findings shall be resolved only after successful,
compatible evaluation with `absence_complete` coverage of their dependency scope.
Evaluation completion alone shall not establish extraction completeness.

The matcher shall reject revisions over 100,000 occurrences and comparisons over
1,000,000 candidate edges. Limit errors shall not return a truncated success.

Structured record IDs and field pointers shall remain display metadata in default
source baselines. Selected original scalar excerpts shall remain qualified by
source role. Reformatting source evidence can invalidate a match. Explicit
revision contracts may use mapped text evidence instead of physical JSON lines.

`fingerprint_digest` and `diagnostic_digest` shall expose stable candidate-evidence
digests. These digests exclude correspondence guards and do not authorize
acceptance transfer. SARIF shall name this algorithm `omnicaliberEvidence/v1`.

## Finding finalization

Finding management shall resolve severity, confidence, baseline acceptance, and
presentation visibility before the CLI renders document, OCR, whole-image, or
embedded-image findings. Finalization shall retain every input finding with its
resolved decision, including hidden and accepted findings. Only unaccepted
error findings at or above their confidence threshold shall block evaluation.
Missing confidence shall pass the threshold.

Producers shall construct each `Diagnostic` with at least one fragment, the
first being primary. A new diagnostic is unaccepted and not low-confidence.
Only run-report and accumulator policy operations shall set acceptance,
confidence status, and configured severity.

`RunReport` shall own completion, blocking policy, and exit-code derivation.
Run artifacts shall retain their effective confidence policy alongside resolved
diagnostic severities. Baseline matching, path normalization, and report
reassembly shall preserve that policy, including distinct thresholds per artifact.

Presentation filters shall not change the gate or baseline eligibility.
Low-confidence findings shall remain in the baseline's predecessor evidence but
shall not be accepted. Recording a baseline shall not fail because of the
findings being recorded. Execution
failures shall still prevent writing the baseline. Shared finalization shall
apply baseline acceptance only to fully evaluated artifacts. A failed sibling
artifact shall not revoke acceptance on a completed artifact. Baseline generation
shall still require the entire run to complete. A baseline comparison failure shall report an error and leave current findings unaccepted.

Partial execution shall produce an error gate while preserving valid findings.
Planning shall produce a not-evaluated gate and hide findings; execution failures
shall take precedence over planning. Evidence conversion and output failures
shall remain separate from policy decisions. A failed conversion shall report
an output error and preserve other reportable findings.

Evidence: [finalization and policy matrix](../../src/finding_management/finalization.rs),
[CLI adapter tests](../../omnicaliber-cli/src/policy_tests.rs), and
[renderers](../../omnicaliber-cli/src/rendering.rs).

### Design rationale and rejected alternatives

Finalization belongs in `finding_management` because document, OCR, whole-image,
and embedded-image paths need identical policy decisions. The library retains
findings with resolved severity, visibility, baseline eligibility, and blocking
status, then computes the gate. CLI renderers consume those decisions and own
format-specific evidence conversion and output. This prevents a policy change
from requiring coordinated edits to rendering loops.

The pinned Ruff, ESLint, and RuboCop comparison
supports separating failure decisions from formatters. It does not require the
same call order or module layout. We compute the gate before rendering so output
code receives a completed policy decision. Output failures can still produce
exit status 2 without changing a finding's policy classification.

| Alternative                                                                          | Decision and reason                                                                                                                                                                                                               |
| ------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Let each format's rendering loop resolve severity, confidence, and acceptance.       | Reject. These rules are shared policy; separate implementations can disagree when one caller misses an update. Format-specific evidence conversion remains in the renderers.                                                      |
| Compute the gate from visible findings.                                              | Reject. Hiding output must not erase a policy violation. ESLint's separate printable results and error counts provide a useful precedent. RuboCop's display-dependent success predicate does not meet our contract.               |
| Skip warning rules when `--quiet` is set, as ESLint can do.                          | Reject. A presentation option must not change selected checks, paid model work, baseline inputs, or the evidence available to other consumers. Rule selection remains an explicit execution concern.                              |
| Drop accepted or low-confidence findings during finalization.                        | Reject. Retaining the original findings and their decisions supports auditing and keeps presentation separate from baseline eligibility. Accepted findings and findings below their confidence threshold do not block evaluation. |
| Abort a file's reporting after a baseline comparison or evidence conversion failure. | Reject. The failure cannot establish a clean result or invalidate independent findings. Report baseline errors without accepting current findings. Report conversion errors while continuing with valid findings.                 |

Baseline generation is an explicit finalization mode. Eligible findings being
recorded do not fail that operation, but execution failures still prevent the
baseline from being written. Recomputing or resetting the gate in the CLI after
rendering would put that policy back in a caller.

## Shared run policy

Execution shall own one accumulator for SDK, worker, and native checks. It shall
record selected work before collecting results and determine completed checks
only after collecting failures, input errors, and target outcomes. A failed,
cancelled, unresolved, or unexecuted selected check shall prevent complete
execution. Duplicate selections, duplicate results, and results for unselected
checks shall retain an execution failure. Independently valid findings shall
remain available alongside failures. Accumulator fields shall be private, and
adapters shall record findings and failures through its methods. Both streamed
native findings and batched results shall clear prior acceptance and retain a
failure when a finding's rule identity differs from its check. Recording a
streamed finding shall not mark its check as returned.

Finalized artifact and run fields shall be private. Readers shall use immutable
accessors; serialization shall retain the version-4 report shape. Run construction
shall derive completion from finalized artifacts and the gate from shared finding
policy. Planning shall remain `planned` and `not_evaluated`, including empty
plans. Preparation failures shall still produce a partial error result.
A host failure added after evaluation shall consume the artifact and
invalidate its completion before the enclosing run is assembled.

Baseline application shall validate every comparison before changing a report,
then update acceptance and comparisons together and recompute the gate. A failed
application shall leave the report unchanged. Acceptance shall never turn partial
execution into complete execution. Path normalization shall validate all new
paths before updating a report and shall clear prior correspondence and acceptance.
Display filtering shall operate on a reporting projection and leave captured
findings, completion, and gate unchanged.

See the [shared accumulator](../../src/execution/run_results.rs),
[invariant tests](../../src/execution/accumulation_tests.rs), and
implementation comparisons.

`Baseline::from_report` shall require complete selected/completed coverage and
no execution failures. It shall retain the complete finding census but record
acceptance only for findings that pass their confidence threshold.
`Baseline::apply` shall mark accepted occurrences without
removing findings, failures, or dependencies, and shall attach the comparison to
the artifact report. Each application shall start from the supplied predecessor.
Native findings shall qualify their IDs with `omnicaliber/`; workers retain
`plugin-id/export-name`.

Shared run reports shall use version 4. Artifacts shall expose
`evaluation_identities`, an optional explicit `revision`, and an optional `comparison`. Explicit revision
occurrences shall correspond in order and count to captured diagnostics.
Python and TypeScript `run` entry points shall pass `semantics` and optional
`revision` through the Rust boundary. Custom callers must change `semantics` when
callback behavior changes; the default is `source-check-v1`.

The host owns mapped evidence and revision policy. Worker findings continue to
use version-1 protocol spans. The tool does not select historical baselines or
manage vintages. See [ADR 0040](../decisions/0040-revision-correspondence-and-acceptance.md),
[matcher](../../src/finding_management/revisions.rs), and
[revision tests](../../tests/revisions.rs).

### Evaluation identity

A report shall record an evaluation identity for each selected rule in
`evaluation_identities`, keyed by rule ID. Baseline matching shall compare the
identity of the finding's own rule. Enabling, disabling, or reconfiguring another
rule shall not change it.

A built-in rule's identity shall cover its ID, semantics, options, derivations,
and any structured selection that applies to the file. It shall cover the model
settings when the rule calls models, and the extractor's settings when the rule
reads extracted content. A worker rule's identity shall cover:

- its plugin's ID and version, its manifest entry, and its options and
  projections;
- its command, with the digest of each program or script file that the command
  names by path;
- the named sources it declares, with their paths, or every configured source
  when the rule plans its inputs;
- the patterns of its [sets](rules.md#rules-over-file-sets), but not the files that they
  match;
- the adapter that supplies its view or inputs, with that adapter's options and
  digests;
- the relationship declarations, when the rule reads relationships;
- the extractors that supply its inputs, under the same digest rule;
- the model settings, when the rule calls models.

A built-in rule that reads an adapter's view shall also include that adapter.
The same digest rule shall apply to an extractor that sets `command`.

A program found on `PATH`, such as `python3` or `pdftotext`, shall count by name
only. Its build differs between machines, and a digest would return findings that
were accepted elsewhere. An upgrade of such a program therefore keeps accepted
findings whose evidence still matches.

Model settings shall cover the model, the request dialect, the endpoint, and any
web-grounded verifier that the rule uses. Credentials, concurrency, retries, and
timeouts shall not count, because they differ between contributors and don't
change a judgment that completes. Extractor timeouts shall not count either.

Within one run, the host shall still compare the digests of every worker program,
including those from `PATH`. If one changes, only the rules that depend on it
shall fail.

SDK `run` shall apply the caller's `semantics` value to each callback rule in the
call. Callers pass one value, so changing it affects all of their callback rules,
but not built-in rules in the same run.

The per-rule scope follows ESLint's
[bulk suppressions](https://eslint.org/docs/latest/use/suppressions), which are
recorded for each file and rule. We don't follow their use of violation counts,
because the same count can hide a new problem that replaced an old one.
Baselines here keep matching source evidence.

See the [built-in identities](../../src/execution/identity.rs),
[worker identities](../../src/plugins/dependencies.rs), and
[identity tests](../../tests/rule_identity_baseline.rs).

### Implementation precedents

The accumulator follows [Ruff's `Diagnostics` aggregation and `FixMap` encapsulation](https://github.com/astral-sh/ruff/blob/3f402a3514438c74b99592db99c4c5cf9564cc1c/crates/ruff/src/diagnostics.rs).
Collection operations belong to their owning type. OmniCaliber applies that
pattern to check results so SDK, worker, and native callers share completion
operations instead of maintaining selected/completed collections independently.

Gate derivation follows [ESLint's result assembly](https://github.com/eslint/eslint/blob/0360aa7980be6805660d9d3535e67758176a82ee/lib/eslint/eslint-helpers.js)
and [suppression application](https://github.com/eslint/eslint/blob/0360aa7980be6805660d9d3535e67758176a82ee/lib/services/suppressions-service.js).
ESLint derives counts from messages and recalculates them after suppression.
OmniCaliber likewise derives the gate after capture and recomputes it after
baseline acceptance changes, keeping policy state consistent with the findings.

Two patterns are deliberately rejected:

- Ruff's source-error handler can log an I/O failure and return empty diagnostics
  when its I/O rule is disabled. OmniCaliber must retain execution failures
  independently of finding policy, so disabled rules cannot hide failed work.
- ESLint's mutable result objects and diagnostic counts are insufficient as
  OmniCaliber's finalized report contract. Independently writable findings and
  summaries allow stale policy state, and counts do not record unexecuted checks
  or uncertain targets. OmniCaliber uses private report fields, immutable readers,
  and explicit selection and completion instead.

The comparison note records the inspected
implementations. These choices enforce the ownership established by
[ADR 0037](../decisions/0037-shared-run-results-and-baselines.md).

## Model-generated suggestions

The native Rust `proposals` service shall generate one bounded replacement for
an existing finding on an immutable source snapshot. The host shall supply an
editable source-byte span, explicit style policy, complete rule configuration
and revision, and the names of its deterministic validators. The service shall
reproduce the originating finding before generation. Missing context, invalid
UTF-8 boundaries, and oversized requests shall fail before dispatch.

The model shall return replacement text, without source offsets. Empty,
unchanged, oversized, declined, malformed, or truncated responses shall fail.
The host shall construct one `display` edit. Neither passing validation nor
`--unsafe-fixes` shall make that suggestion automatically applicable. Previewing
against different source bytes shall fail.

Validation shall recheck the complete candidate document within the host's
declared scope. Any finding inside the replacement shall reject the candidate.
Findings outside it shall match original rule IDs, finding codes, and byte spans after
adjusting for the replacement's length; changed messages and new findings shall
reject the candidate. Relational, structured, and aggregate evidence is unsupported:
its presence before generation shall fail admission, and its appearance afterward
shall make validation incomplete.
A validator error shall produce `incomplete` evidence alongside the candidate.
Passing validation establishes only that the target cleared without new findings
in the declared scope. It does not establish preservation of meaning, facts, or
syntax outside that scope. Hosts own validator completeness and configuration;
checks omitted from the scope remain unvalidated.

The service shall leave original findings available to its caller on every
outcome. Generation errors shall retain request attribution. Proposals shall
report the originating rule and finding span, requested and provider-returned
model identifiers, source digest, cache
status, display edit, validation scope, and validation outcome. The API shall
provide no file-writing or acceptance operation.

### CLI generation and comparison with other tools

`omnicaliber suggest` shall explicitly request generation. It shall never write
source files or offer an automatic-application option. Ordinary linting and
`--fix` shall not invoke model generation.

[ESLint](https://eslint.org/docs/latest/extend/custom-rules#providing-suggestions)
attaches suggestions to findings during linting. Its JSON formatter exposes the
suggestion descriptions and edits; editor actions apply them individually, while
`--fix` excludes them.
[Ruff](https://docs.astral.sh/ruff/linter/#fix-safety) shows suggested fixes in
full output and exposes their applicability in JSON. Unsafe fixes require
`--fix --unsafe-fixes`; manual-only suggestions remain excluded.
[Biome](https://biomejs.dev/guides/linter/) offers unsafe fixes as individual
editor actions and applies them in bulk with `--write --unsafe`.

OmniCaliber shall use a separate `suggest` command because model suggestions take
longer to generate than deterministic edits and may cost money with a paid model.
Displaying a finding shall not implicitly authorize that latency or expense.
The command shall retain the review-only semantics of ESLint suggestions and
Ruff's manual-only edits, with explicit generation and budget admission.

The command shall read normal rule configuration, including path overrides and
`--rule` selection. The initial scope is Markdown and MDX files and synchronous
rules; unsupported inputs, provider-backed checks, and facet routing shall report
errors. Generation settings and style shall come from `--generation-config`;
`--model` may override the configured model. `--budget` shall be required and
include a finite spending limit and pricing for that exact model. One account
and `--max-candidates` limit shall cover every file in the run. `--plan` shall
estimate requests without credentials or provider calls.

Each candidate shall use an original snapshot independently. Its editable range
shall be the enclosing parsed paragraph or heading. Validation shall rerun the
selected deterministic rules and check the document's block structure. In MDX, the
replacement shall also keep every component's opening tag, its nesting, and every
expression unchanged. All available deterministic fixes shall be shown without application, including
`safe`, `unsafe`, and `display` tiers. Their presence shall avoid model generation
for that finding. Text shall show the safety tier and edit preview; JSON shall
retain the fix on its original finding. Omitted counts shall exclude findings
with either a deterministic fix or a generated suggestion.
The two-rule example shall use `omnicaliber/no-em-dash` and the `documentation` sentence-length
check, neither of which provides a deterministic rewrite.

Text output shall show original findings, before/after edits, model identifiers,
cache status, validation outcomes, errors, omitted counts, and accounting.
Version-1 JSON shall preserve the same evidence in a per-file report, with
findings in the shared run-report diagnostic shape. Generation
and validation failures shall exit 2; successful execution shall exit 0 without
claiming the original findings were fixed. MCP, LSP, and worker protocol
integration remain outside this initial CLI scope.

Evidence: [proposal service](../../src/proposals.rs),
[contract tests](../../tests/proposals.rs),
[CLI](../../omnicaliber-cli/src/suggest.rs), and
[example](../../examples/model-fix-proposals.md).

## Browser accessibility reports

The browser host shall emit accessibility findings through the shared RunReport
version 4 shape with qualified `axe-core/<rule-id>` identities. Violations,
execution failures, and inconclusive target outcomes shall remain distinct.
Baseline matching, suppressions, revision acceptance, and fixes are unsupported
for these reports; selectors shall not act as cross-revision identity.
See the [website contract](websites.md#browser-accessibility-analysis) for impact
mapping, coverage, evidence association, and combined exit policy.

### Host execution boundary

The CLI, watch loop, and MCP validation shall combine `RunReport` values instead
of collecting a second finding model or taking the maximum of per-file statuses.
Loaded document dispatch and fix eligibility shall live in core execution.
Hosts shall own loading, configuration, persistence, transport projection, and
rendering. LSP diagnostics shall use captured severity and confidence decisions.
Worker failures shall remain in the combined report beside completed files.

Check-local findings, captured diagnostics, and harness candidates shall share
one ordering function. SARIF shall use the baseline evidence digest. Baseline
creation shall return a successful command status when it records a complete
run, including findings; failed or planned evaluation shall prevent creation.

## Canonical first-party rule identities

Driving issue: internal/414.
This section applies the
[rule identity contract](rules.md#self-contained-rule-definitions)
to suppression and acceptance. First-party identities retain the same scope
through evaluation, capture and stored acceptance.

Suppression directives shall use qualified first-party IDs, for example:

```markdown
<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->
```

Bare IDs and `builtin/<name>` shall be rejected as obsolete identity syntax,
with a diagnostic identifying the directive. Unknown well-formed qualified IDs
shall retain the current no-effect/unjudged behavior. Blank ID lists shall still
mean all applicable rules. The engine rule shall be
`omnicaliber/unused-suppression`; its timing, scope and completeness requirements
shall follow the dispatch contract.

Findings, check coverage, error contexts, fixes, revision scopes and baseline
records shall carry the exact same canonical rule identity. Capture and
finalization shall not prepend another scope or strip `omnicaliber/`. Package,
suite and loading-mechanism changes alone shall not change identity. Changed
rule semantics or effective options shall still prevent unsupported acceptance
transfer, even when the canonical ID is unchanged.

Baseline reads containing bare first-party identities or `builtin/` identities
shall fail explicitly and preserve the original file. No automatic conversion or
alias matching shall reinterpret prior acceptance. Repository baselines shall be
regenerated and reviewed against complete runs when the implementation changes
IDs. Third-party qualified records for rules absent from the current run remain
historical records; absence shall not establish that their findings resolved.

Acceptance fixtures shall cover old-identity rejection, canonical-ID round trips,
unchanged identity across package moves, semantic incompatibility despite equal
IDs, and suppression bookkeeping with a failed sibling check. Existing evidence,
ambiguity, severity and gate behavior shall remain unchanged.
