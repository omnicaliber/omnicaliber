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
`disable-next-line` shall target the line after the comment's last line, as in
[ESLint](https://eslint.org/docs/latest/use/configure/rules#comment-descriptions). For a plain directive inside a block comment, the next line is the one after
the directive itself.

When `omnicaliber/unused-suppression` reports a next-line directive, its
message shall name the physical target line. If a formatter inserts a blank
line after a directive ending on line 4, the message names line 5. A finding
on line 6 remains visible. Skipping blank lines would silently widen the
author's exemption.

Region directives on one line shall apply in source order. Line and next-line
directives shall suppress their target regardless of region state. Examples in
code or escaped comments shall have no effect.

Frequency rules shall exclude suppressed occurrences from their numerator and
retain all prose words in their denominator. The semantic rule shall use the
sentence's first source position to decide suppression. Suppression shall happen
before baseline generation and comparison.

### Forbidding inline suppression

A project can require a file to stay under a line limit, yet let an author
quote a sentence with an em dash. Set `allow_inline_suppression` to `false`
on `omnicaliber/max-lines` and leave it at its default of `true` on
`omnicaliber/no-em-dash`. A [path override](rules.md#path-scoped-overrides)
can restore permission for generated files.

For each protected rule selected for the file, the runner shall report
`omnicaliber/forbidden-suppression` at each `disable`, `disable-line`, or
`disable-next-line` that names the rule or names no rules. The finding covers
the directive and its IDs. The message and finding code identify the protected rule so a baseline can accept one exception at a bare directive without accepting another. An
`enable` restores checks and needs no report.

- The attempt is an error even with a reason or on a clean line. A bare
  directive can hide a violation introduced by a later edit. Reporting it
  now makes the author narrow the exception while they know why they need it.
- No directive can hide this error. The engine reports it independently of the
  selected checks, including when only a worker runs. A baseline can still
  accept findings.
- The protected rule shall evaluate the same occurrences as if the directive
  were absent. This includes the numerator of a frequency rule and the claims
  sent to a model. Keep the original finding with its severity, confidence
  and fix so the author can see what to change.
- Other rules shall honor the same directive as before. Only occurrences
  actually hidden count toward [usage](#unused-suppressions).
- `omnicaliber/unused-suppression` shall skip protected rules. If a directive
  names both protected and allowed rules, it shall report only the allowed
  rules that ran and hid nothing. Neither check shall delete a mixed directive.
- When a file has a protected rule, `omnicaliber/unused-suppression` shall
  skip bare directives even if they hide nothing. The forbidden check already
  reports them.
- If a single-line directive names one or more rules and all are protected,
  `omnicaliber/forbidden-suppression` shall offer the same safe deletion as
  a wholly unused directive.

The [directive parser](../../src/finding_management/suppressions.rs) applies
this policy before evaluation. The [worker stage](../../src/execution/worker_stage.rs)
and [file-set checks](../../src/execution/file_sets.rs) apply it when the
host reads the file's comments. The [CLI tests](../../omnicaliber-cli/tests/worker_run.rs),
[MCP tests](../../omnicaliber-cli/tests/mcp.rs) and
[editor tests](../../omnicaliber-cli/tests/server.rs) cover the shared behavior.

#### How other tools restrict suppressions

- [Stylelint `reportDisables`](https://github.com/stylelint/stylelint/blob/75bd87550d5afcfbc4ff0301ccefb6a211dcf1a1/docs/user-guide/configure.md) puts the switch on the rule and reports the comment. We follow both
  choices. A reviewer can see the limit and who may waive it in one place.
  Our setting also says what happens to the original finding.
- [RuboCop `DisallowedCops`](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/cop/style/disable_cops_within_source_code_directive.rb) catches a disable of all rules and can protect its own check.
  We follow both choices because a bare comment could otherwise silence the
  enforcement check itself. We reject a second list of rule IDs because it
  can fall out of date when rules change.
- [ESLint `no-restricted-disable`](https://github.com/eslint-community/eslint-plugin-eslint-comments/blob/de11b0e6db111ca9b605661f38521777e99d52bd/docs/rules/no-restricted-disable.md) also catches a bare disable. We follow that behavior but omit the
  plugin's pattern list. A pattern can silently cover a new rule whose author
  intended to allow exceptions.
- [Rust `forbid`](https://github.com/rust-lang/rust/blob/5f505b92bb71ad0d0c7cecfe82f7edac074ddac9/src/doc/rustc/src/lints/levels.md) makes an attempt to lower a lint an error. We follow that consequence
  but keep the permission separate from severity. A project can warn about
  long files and still require a reviewer to approve exceptions.
- [ESLint `noInlineConfig`](https://github.com/eslint/eslint/blob/953b339487e9f2c5672a7b7b7320ed5659a301a7/docs/src/use/configure/rules.md), [Semgrep `--disable-nosem`](https://github.com/semgrep/semgrep/blob/b4c8eefe0266a513f5e159ea8bd9ab8a9e7f8fef/cli/src/semgrep/commands/scan.py), [Ruff `--ignore-noqa`](https://github.com/astral-sh/ruff/blob/b6c60810341b0c8133a29f831c5f70655910cdb9/crates/ruff/src/args.rs) let a project ignore inline controls across the run. We reject a
  global switch because it would also prevent the exception for quoted text.

### Reasons

A suppression is a decision not to follow a policy. The directive should say why, so
that a reviewer can judge the decision and a later reader can tell when it no longer
applies. A colon shall start the reason, after the directive and any rule IDs:

```markdown
<!-- omnicaliber-disable-line omnicaliber/no-em-dash: quoted from the style guide -->
<!-- omnicaliber-disable-next-line: generated by the release script -->
```

Everything after the first colon is the reason, including other colons. It shall not
change what the directive hides. Rule IDs go before the colon, and a directive that
has them only after it is a [mistake](#mistakes-in-directives). A
project can make reasons optional by turning off the rule below. An `enable` can give one too.

In a document, the reason can wrap onto more lines of the comment. Code, YAML, and TOML
comments are read one line at a time, so start the reason on the directive's line there,
and keep a `disable-next-line` directive and its reason on one line.

A reason that starts with dashes, as in ESLint, shall be one
[mistake](#mistakes-in-directives). Its message shall say to use a colon.

#### Requiring a reason

The `omnicaliber/suppression-reason` rule shall report each `disable`, `disable-line`,
and `disable-next-line` directive that gives no reason. It is one of the
[default rules](rules.md#rule-selection-and-defaults), so it runs unless a
configuration turns it off. To make reasons optional, set `enabled` to `false`:

```json
{ "rules": { "omnicaliber/suppression-reason": { "enabled": false } } }
```

- Core shall own the rule, as it owns `omnicaliber/unused-suppression`. Both check
  directives, which are part of the engine, so they need no rule suite.
- The finding shall cover the directive and its rule IDs. It has no fix, because only
  the author knows the reason. The default severity is `error`.
- The directive shall keep hiding its findings, so a missing reason is one finding.
- Blank text after the colon shall count as no reason. The rule shall not judge the text.
- No directive shall hide the finding, including one that names this rule. Otherwise a
  directive could excuse itself. `omnicaliber/unused-suppression` reports a directive
  that names this rule where it judges directives.
- A [path override](rules.md#path-scoped-overrides) can exempt files, and a
  [baseline](#baseline-storage-and-matching) can accept the directives that a project
  already has.

The rule is a [source-text rule](#directives-and-source-text-rules). It shall check the
directives that any rule reads in Markdown, MDX, HTML, SVG, source code, YAML, TOML, and
custom formats that supply comments. In MDX that includes comments in import blocks,
export blocks, and expressions. If a source file has a syntax error and contains a
directive, the rule shall fail for that file, because the parser might have missed
comments.

The rule doesn't check these:

- Directives in email bodies and in the fields of JSON, JSONL, and CSV records.
  The source-text stage doesn't read those comments. If another selected rule reads the
  body or the fields, and the file has an HTML comment that starts with
  `omnicaliber-disable`, the rule shall fail for that file, so the gap isn't reported
  as a completed check.
- Rules that the configuration turns off. JSON5 configuration has comments for that.
- Findings that a baseline accepts. A baseline records many findings at once, when a
  project adopts a rule.

#### Reasons in other tools

We compared these tools on 2026-12-14, from their documentation or source.

| Tool                                                                                                                                                                                                                       | How to write a reason                       | Can a project require it?                                                                                                                                                                                                               |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/docs/src/use/configure/rules.md)                                                                                                   | After two or more dashes                    | Yes, with the plugin rule [`require-description`](https://github.com/eslint-community/eslint-plugin-eslint-comments/blob/de11b0e6db111ca9b605661f38521777e99d52bd/docs/rules/require-description.md), which also covers `eslint-enable` |
| [Stylelint](https://github.com/stylelint/stylelint/blob/75bd87550d5afcfbc4ff0301ccefb6a211dcf1a1/docs/user-guide/options.md#reportdescriptionlessdisables)                                                                 | After two dashes                            | Yes, with the option `reportDescriptionlessDisables`                                                                                                                                                                                    |
| [typescript-eslint](https://github.com/typescript-eslint/typescript-eslint/blob/d97e372439b0998590dbc06e499e5f44deeb3a04/packages/eslint-plugin/docs/rules/ban-ts-comment.mdx)                                             | After `@ts-expect-error`                    | Yes, with `ban-ts-comment`, which can also set a minimum length or a pattern                                                                                                                                                            |
| [Biome](https://github.com/biomejs/biome/blob/480011558bf1b87f3a16b6df2d4728026ca05d88/crates/biome_suppression/src/lib.rs)                                                                                                | After a colon                               | Always required                                                                                                                                                                                                                         |
| [Staticcheck](https://github.com/dominikh/go-tools/blob/8371db75e9daf10073dc2ba684c2a24a1d6ead95/lintcmd/directives.go)                                                                                                    | After the check names                       | Always required, and a directive without one hides nothing                                                                                                                                                                              |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/8249ae592bd04683ad84a1615f25de738f643915/.golangci.reference.yml)                                                                                           | After `//`                                  | Yes, with the `nolintlint` option `require-explanation`; `allow-no-explanation` exempts linters                                                                                                                                         |
| [Clippy](https://github.com/rust-lang/rust-clippy/blob/3908db84fa183f43713298ae61603ddaca755559/clippy_lints/src/attrs/mod.rs)                                                                                             | `reason = "..."` in the attribute           | Yes, with the opt-in lint `allow_attributes_without_reason`                                                                                                                                                                             |
| [StyleCop Analyzers](https://github.com/DotNetAnalyzers/StyleCopAnalyzers/blob/59f14a32f2284c8ecdcbd4518c2ee44ca4247f83/src/StyleCop.Analyzers/MaintainabilityRules/SA1404CodeAnalysisSuppressionMustHaveJustification.cs) | `Justification = "..."` in the attribute    | Yes, with the rule SA1404, which also rejects its own `<Pending>` placeholder                                                                                                                                                           |
| [RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/cop/lint/cop_directive_syntax.rb)                                                                                   | After two dashes                            | We found no setting                                                                                                                                                                                                                     |
| [Checkov](https://github.com/bridgecrewio/checkov/blob/cff67cf32c09a4d481a096b2b8e0d3ac8ef04f50/docs/2.Basics/Suppressing%20and%20Skipping%20Policies.md)                                                                  | After a colon                               | Optional; the output shows it                                                                                                                                                                                                           |
| [markdownlint](https://github.com/DavidAnson/markdownlint/blob/92992da11c2da77f8c4261378563098f3dc77f80/README.md#configuration)                                                                                           | None documented                             | No                                                                                                                                                                                                                                      |
| [Snyk](https://docs.snyk.io/manage-risk/prioritize-issues-for-fixing/ignore-issues) (commercial)                                                                                                                           | A field in the web app, the CLI, or `.snyk` | Yes, with an organization setting                                                                                                                                                                                                       |
| [GitHub code scanning](https://docs.github.com/en/code-security/code-scanning/managing-code-scanning-alerts/resolving-code-scanning-alerts) (commercial)                                                                   | A choice from a list, and a comment         | The choice is recorded with each dismissal; the comment is optional                                                                                                                                                                     |
| [SonarQube Server](https://docs.sonarsource.com/sonarqube-server/latest/user-guide/issues/managing/) (commercial)                                                                                                          | A comment when accepting an issue           | The comment is optional                                                                                                                                                                                                                 |

**The separator.** We follow Biome and Checkov. A rule ID can't contain a colon, so the
first one is never ambiguous. We reject the two dashes of ESLint, Stylelint, and RuboCop.
[XML](https://www.w3.org/TR/xml/#sec-comments) doesn't allow `--` in a comment, so an SVG
file with one fails to parse. We also reject accepting both forms, because a
project would then have two ways to write the same thing.

**Required by default.** We follow Biome and Staticcheck, which require a reason without
any setting. Our defaults nudge projects toward best practice, and it is always worth
saying why a policy isn't followed. People and agents rarely change a default, so an
opt-in rule would leave most projects without reasons. We
reject the opt-in of ESLint, Stylelint, golangci-lint, and Clippy. We also reject having
no way to turn it off, as in Biome, because whether to require reasons is the project's
own policy.

**A rule.** We follow ESLint's plugin, Clippy, and StyleCop. A rule already has a
severity, path overrides, baselines, and `rule explain`. We reject a separate option like
Stylelint's, which would need its own version of each.

**A directive without a reason.** It still works, as in ESLint. We reject
Staticcheck's choice to ignore it, which reports two problems for one omission.

**Excusing the requirement.** We follow Staticcheck, where no ignore comment hides the
report of a missing reason. We reject StyleCop's documented way to suppress SA1404
itself. Writing a reason takes no more effort than naming the rule.

**What counts as a reason.** We follow ESLint's plugin, which accepts any text. We reject
typescript-eslint's minimum length and pattern, because a long reason can still be
empty of meaning and a short one such as an issue link can be enough. We insert no
placeholder, so we need no check for one. Reviewers judge the text.

**Categories.** We reject GitHub's fixed list of reasons. Its list serves alerts about
code. Our rules also cover prose, images, and project policy, so one list wouldn't fit.

**`enable` comments.** We follow Stylelint, which checks only the comments that disable.
ESLint's plugin also reports `eslint-enable` unless a project exempts it, but an `enable`
brings the policy back, so there is nothing to explain.

**Exempt rules.** We reject golangci-lint's `allow-no-explanation`. An exception to any
policy deserves a reason.

**Reasons in reports.** Checkov prints the reason beside each skipped check, and
[SARIF](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html) has a
`justification` property for it. Our reports leave suppressed findings out, so they have
nowhere to put a reason. It stays in the file, beside the text that it explains.

Two studies show why the reason is worth writing down.

- Hu et al. looked for the reasons
  behind suppressions in commit histories. Many commits gave none, so the authors also
  read code changes, wrote to developers, and used student reports. False positives were
  the most common reason, at 34.4% of cases. Another 26.8% were warnings that the
  developer agreed with and chose not to fix. In 4.8% the reason stayed unknown.
- [Liargkovas et al.](https://arxiv.org/abs/2311.07482) studied suppressions in Java
  projects and found that false positives were only a minor share.

The reason for a suppression therefore can't be assumed. Neither study measures whether
requiring one improves the code, and we found no study that does.

Evidence: [the rule](../../src/rules/definitions/suppression_reason.rs),
[directive parsing](../../src/finding_management/suppressions.rs), and
[tests](../../tests/suppression_reason.rs).

### Mistakes in directives

A mistake in a directive can hide findings. If the `enable` that ends a region is
misspelled, the region runs to the end of the file. The runner shall report:

- An unknown directive, such as `omnicaliber-enabel` or `omnicaliber-disable-file`.
  It shall have no effect.
- A malformed rule ID, or a [reason](#reasons) that starts with dashes. The whole
  directive shall have no effect.
- Rules after the colon, as in `omnicaliber-disable: omnicaliber/no-em-dash`. Ruff's
  `noqa` and Semgrep's `nosemgrep` put rule IDs there. Here the directive would hide the
  findings of every rule, with the IDs as its reason. When a directive names no rule and
  every word of its reason is a rule that the host defines, with or without the
  `omnicaliber/` scope, the runner shall report a mistake. A reason that mentions a rule
  among other words, or starts with a path such as `docs/style.md`, is not a mistake.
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
only after it finds something. Protected rules and `omnicaliber/suppression-reason`
also read them in every file that contains `omnicaliber-disable`. When no rule runs on a file, nothing is hidden, so the runner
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
directives are reported once at that capability's seam. Unless a [protected rule](#forbidding-inline-suppression)
applies to the file, the check shall report a blanket directive (no rule IDs)
when it suppressed nothing. For a directive that names rules, the check shall
report each unused, unprotected rule and the whole directive when every named
rule is unused and unprotected. A named rule absent from the run shall be left
unjudged rather than reported, since it never ran. The rule shall default to
`error` severity and carry a `Safe` fix that deletes a wholly dead directive
comment (the whole line when the comment sits alone on it, otherwise the comment
and one leading space); a directive spanning lines and a partially dead directive
shall report without a fix. An explicit `disable omnicaliber/unused-suppression` shall silence
the report; a blanket `disable` shall not hide the dead directive it would report.
Derived or per-field prose (image OCR transcripts, structured-record fields) hold
no document directives, so they shall not emit `omnicaliber/unused-suppression`.

### Directives in code, YAML, and TOML

Every rule that reports findings on source lines shall accept both forms below.
The first starts a region and the second ends it. Either form works for all four
[directives](#inline-suppressions).

```python
# omnicaliber-disable team/pk: legacy model
if self.pk is None:
    refresh()
# <!-- omnicaliber-enable team/pk -->
```

The host shall read plain directives at the start of a comment line and HTML
comments in its Markdown. It shall use the language's comment syntax, including
comments from a configured adapter. If an adapter supplies comments for a
built-in language, its comments determine which directives apply even when
a linked-source rule uses the native parser to find TODOs or declarations.
In YAML and TOML, only a standalone `#` line outside a value counts. A string that looks like a directive has no effect.

Count physical lines in the original file. A blank line consumes
`disable-next-line`. A region can cross code, separate comments and record
boundaries. A finding uses its primary source location. A worker finding on a
whole comment uses its first line with text, even if the opening delimiter
sits alone. The [rules that check directives](#unused-suppressions) keep their
own restrictions on what can hide their findings.

In code, `omnicaliber/unused-suppression` shall judge directives once per file,
after all comment bodies and other stages have accounted for their uses. A use
in any stage counts. A failed or omitted rule leaves its named suppressions and
bare directives unjudged. The checker shall offer no deletion in code. In YAML
the linked source stage shall judge explicit directives for its completed
rules when the unused suppression rule is enabled. It has the whole file
and the locations it suppressed. Leave bare directives and names from
other stages unjudged because a field or worker may have used them.
Offer no YAML deletion. TOML directives remain unjudged.

#### How other linters handle code comments

- [ESLint](https://eslint.org/docs/latest/use/configure/rules#disable-rules)
  applies the same line and region directives to built-in and plugin rules.
  We follow it so moving a check into a worker doesn't break existing exceptions.
  We also accept HTML comments because documentation comments can contain
  Markdown with directives of their own.
- [golangci-lint](https://golangci-lint.run/docs/linters/false-positives/#nolint-directive)
  limits a trailing `//nolint` to its line, as we do with `disable-line`.
  We reject its convention that moving the same comment above a block can
  exempt the entire block. A reviewer should be able to tell how many lines
  an exception covers without knowing how each language groups statements.
- [Biome](https://biomejs.dev/guides/suppressions/) lets a comment excuse the
  next line or a range. We use both scopes. We reject its separate
  `biome-ignore-all` placement rule for files. A region that starts at the top
  already covers the file, and a later `enable` can narrow it.
- [Ruff's RUF100](https://docs.astral.sh/ruff/linter/#detecting-unused-suppressions)
  checks whether a suppression actually hid a violation. We follow that
  usage test across stages.
  We reject automatic removal in code. An adapter can return just the words
  inside a block comment, so deleting the reported span can leave a broken
  comment or remove part of a reason.

### Directives and worker rules

Inline directives shall apply to worker findings whose primary evidence is in the
checked file, in Markdown, HTML, MDX, and
[code, YAML, and TOML](#directives-in-code-yaml-and-toml). The host shall apply directives after the worker responds and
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

### Directives and source-text rules

A [source-text rule](cli.md#format-views), such as
[`omnicaliber/max-lines`](rules.md#line-limit), reads the whole file. The host shall
read directives in Markdown, MDX, HTML, SVG, and
[code, YAML, and TOML](#directives-in-code-yaml-and-toml). JSON, JSONL, CSV,
email, and plain text have no source comments. Use
[path overrides](rules.md#path-scoped-overrides) to exempt those files.

If the host can't read a file's directives, it shall keep the findings. It shall also
record a failure, except where the document's own parse error already reports the
problem.

### Directives and linked-source rules

[Linked-source rules](cli.md#linked-source-files), such as
[`omnicaliber/sync`](rules.md#synced-values) and `omnicaliber/todo-date`, shall run
before the file's views, and shall tell them which directives hid a finding. In
Markdown, MDX, and code, `omnicaliber/unused-suppression` shall then judge both bare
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

Where a host supplies no linked files, each linked-source rule shall fail by name. In
Markdown, MDX, and code, the bare directives that it might have used shall stay unjudged.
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

A baseline records which occurrences the team allows while it reduces
existing debt. It supplies no evidence of reviewer intent. Keep any required
approval separate. See [explicit approvals](finding-approvals.md). Writing or comparing a baseline has no authority to
grant, renew or withdraw an exception.

`--write-baseline PATH` shall record all current unsuppressed findings.
`--baseline PATH` shall report only unmatched findings. These options conflict.
Both require named input files lexically within the current directory; stdin
shall fail. Paths shall be normalized relative to that directory with `/`
separators. This path normalization is not a filesystem security boundary.

The JSON format shall have version `4` and an `entries` object keyed by the
recording path. Each entry stores a version-1 acceptance record: the
predecessor evidence and the set of accepted snapshot-local occurrence IDs.
The revision retains logical document identity, original and analysis digests,
evaluation scopes for checks with occurrences, all occurrences, and failures.
Unknown fields and unsupported versions shall fail. There is no migration from older formats.

A baseline shall have an entry only for a file with at least one occurrence. A file
whose occurrences are all unaccepted shall keep its entry, because they are
predecessor evidence. A baseline thus can't show whether a file without an entry was
clean or wasn't checked. A finding in such a file is new. See
[the comparison with other tools](#clean-files-in-other-tools-baselines).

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

### Baseline destination errors

The CLI shall normalize the `--write-baseline` destination the same way it
normalizes input paths so it can detect attempts to overwrite an input.
If the destination falls outside the working directory, the CLI shall exit 2
without writing, name the flag and the supplied path, and suggest a path
inside the working directory. An outside input shall keep its own diagnostic.

[ESLint](https://github.com/eslint/eslint/blob/8f5174c30536b9eef15fad4251d9ed86f6693414/lib/cli.js)
names the output path and explains when it points to a directory. We follow
that pattern and name the flag so users can tell which argument to change.
[Microsoft's linker](https://learn.microsoft.com/en-us/cpp/error-messages/tool-errors/linker-tools-error-lnk1104?view=msvc-170)
uses the same file-open error for reads and writes. A shared message here
would leave users guessing even though the CLI knows which path failed.

[Becker et al.](https://doi.org/10.1145/3344429.3372508)
review examples in programming error messages and caution that a suggested
fix can misinterpret intent. We show a local example and leave the choice to
the user because automatically redirecting the write could replace an existing
file. The review doesn't test baseline paths or this wording.

### Upgrading with accepted findings

Discovery skips
only the baseline named in the current command. Before running these examples
with `.`, include both `baseline.json` and `candidate.json` in the configuration's
`exclude` list. Otherwise the candidate can record findings from the committed
baseline itself. If you name source files explicitly, use the same files for
both runs.

Update the CLI, hook and matching worker package together. Run the same
targets with `omnicaliber check --baseline baseline.json .`. A pin change
shall preserve each acceptance whose evaluation identity and source evidence
still match. No write is necessary. With the same storage
contract, policy, inputs and results, repeated complete writes shall produce
identical bytes. To check this in a clean checkout, run these commands twice.

```sh
omnicaliber check --write-baseline baseline.json .
git diff --exit-code -- baseline.json
```

Review unmatched findings before writing. When accepting new debt or retiring
old entries, choose an unused name in the working directory.

```sh
omnicaliber check --write-baseline candidate.json .
omnicaliber baseline-diff baseline.json candidate.json
```

Check removals against the files and rules that actually ran. An omitted
target can look like a fix. Replace the committed file only after reviewing the candidate.
A storage redesign can change the entire file. Review that change separately.
We provide no compatibility reader.

#### When an upgrade changes identity

Two releases can print the same diagnostic and write different evaluation
identities, even within baseline version 4. The matcher shall leave such
findings visible as unassessed. Compare the unfiltered results on the same
checkout with both versions. Check the affected rule settings and inputs
before accepting the candidate. If an input failed, restore it and rerun
the check first. A stored occurrence missing its required anchors shall
fail validation.

The [CLI tests](../../omnicaliber-cli/tests/plugins.rs) replay files written by
the published [0.11.0](https://github.com/omnicaliber/omnicaliber/releases/tag/v0.11.0)
and [0.12.0](https://github.com/omnicaliber/omnicaliber/releases/tag/v0.12.0)
CLIs with matching Python workers. Both checked the same Markdown body.

- With no field selection, the body's `no-em-dash` acceptance survived.
  Selecting `title` in `front_matter_fields` made 0.11.0 include the selection
  in `rule-evaluation-v1`. Version 0.12.0 used `rule-definition-v2` for the
  body. The old digest cannot establish which parts of the evaluation changed.
- The 0.11.0 worker digest covered the raw script, including its package pin.
  Version 0.12.0 excludes the [recognized pin](#rules-in-one-worker).
  Both digests say `worker-rule-v1`, but the old digest cannot prove that
  only the pin changed. Review that finding once. With the 0.12.0 CLI,
  switching the phrase worker from 0.11.0 to 0.12.0 produced identical files.

Keep the published files intact. To repeat the experiment, use the policy
and input in `replay_published_baseline`. Copy `phrases.json` and `rule.py`
from `examples/plugins` at tag `v0.12.0` into a clean directory. Prepend
the test's script metadata to `rule.py` and install the pinned worker for
`python3`. Run each release's CLI with
`check --config policy.json --write-baseline accepted.json a.md`.
For the 0.12.0 fixture, write with either worker pin and compare the bytes.
The offline tests use the checkout's Python package. They cover one worker
and cannot establish that other packages preserve judgments across versions.

For upgrades, we keep [ESLint's file and rule scope](https://eslint.org/docs/latest/use/suppressions)
and [GitHub code scanning's stable fingerprints](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support).
Neither an unchanged count nor a matching line fingerprint proves that a
new version of a rule made the same judgment.

Spacco, Hovemeyer and Pugh
[paired FindBugs warnings](https://static.aminer.org/pdf/PDF/000/508/970/tracking_defect_warnings_across_versions.pdf)
with progressively looser criteria. We follow their precise first pass and
reject a fallback that ignores changed evaluation evidence. Their study
tracks warnings across program revisions and gives no error rate for
transferring acceptance across analyzer upgrades.

#### Reviewing generated files

**What changes in Git.** A generated occurrence ID shall combine a digest of
the check and ordered anchors with an ordinal among identical copies. The ID
names a row within the revision. Only the matcher can transfer acceptance.
Keep each distinct evaluation once per file. Keep absolute operand positions
for repeated evidence and explicit revisions. Unique source evidence needs
only relative ranges. Editing one line can change the document digests, but
shall leave other unique occurrences and their accepted IDs intact. Keep
messages for offline review. Whole-file findings without a source excerpt
use their message as evidence. A wording change there requires review.

**What a field selection changes.** Adding `Title` and `Summary` to Markdown
prose can expose a new em dash without changing the ones in the body.
For occurrence-local checks, compare the same rule and evidence separately
in the body and frontmatter. A missing field finding cannot prove a fix
because the selection may have narrowed. Keep the full selection in the run
identity for coverage comparisons and for document-wide judgments such as
dash frequency. Changing a schema can change the meaning of every violation
under that schema. Recheck its findings even if their wording survives.
We cannot infer which clauses were equivalent from equal output.

### Lessons from other baseline implementations

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions)
keep a small file and make pruning explicit. We follow explicit removal.
If a count rises, ESLint can report the whole group. If one error replaces
another, the count can stay level. Consider two identical `publish()` calls.
The author fixes the first missing authorization check and breaks the second.
The rule, message, source line text and count all agree. Requiring unique
evidence or the same immutable operand addresses prevents silent transfer.

[detekt's 2.0 migration guide](https://detekt.dev/docs/next/introduction/migration/)
describes retaining a faulty signature format in 1.x to avoid invalidating
baselines, then requiring regeneration. We accept a deliberate format break
and reject carrying a faulty signature forward. The
[parameter-list report](https://github.com/detekt/detekt/issues/8785)
illustrates the cost of including every parameter in identity. Dropping them
can conflate overloads. We keep required evidence even when that forces a
second review. The report describes a case, not its prevalence.

[SonarQube's tracker](https://github.com/SonarSource/sonarqube/blob/507c962ee362d04a75d408c2da4e57371b1876c8/sonar-core/src/main/java/org/sonar/core/issue/tracking/Tracker.java)
can follow a rule across message edits. We adopt that for source spans.
We reject its fallback to rule, line and message because the operand at that
line can change. Server history gives no guarantee about committed file
diffs. [Qodana](https://www.jetbrains.com/help/qodana/baseline.html) supports
a version-controlled SARIF baseline and warns that refactoring can reopen
findings. We follow file review but keep tool versions and run metadata in
reports. The guide gives no tie rule or byte stability guarantee for upgrades.

[Li and Yang](https://arxiv.org/abs/2210.02651) trace false reports of new
or removed warnings to renames and changes near a warning. We follow their
practice of testing correspondence across edits. We reject inferring acceptance
from a likely rename. A reviewer can investigate a likely match, but an
incorrect automatic match can hide an error. Their tracking study does not
measure approval safety or Git churn.

### Clean files in other tools' baselines

We read the source of each tool at the linked commit.

| Tool                                                                                                                                                                                                                                                                                          | What its baseline records                                                                                      | What we follow                      | What we don't follow, and why                                                                                                                            |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [ESLint](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/services/suppressions-service.js)                                                                                                                                                                 | A violation count for each file and rule that has violations. Pruning deletes a file when no counts are left.  | No entry for a clean file           | Counts in place of evidence. One violation can replace another without changing the count.                                                               |
| [basedpyright](https://github.com/DetachHead/basedpyright/blob/5684da2cb9ac28a52d37d6d34bd4c3f311475c98/packages/pyright-internal/src/baseline.ts)                                                                                                                                            | The rule, column range, and line count of each diagnostic, by file. Writing removes files without diagnostics. | No entry for a clean file           | Keeping the earlier entries of files that the run didn't check. `--write-baseline` records the current run, so an old acceptance can't remain unnoticed. |
| [PHPStan](https://github.com/phpstan/phpstan-src/blob/0185e9fb64ede3ae3b0a57719d489d7affc6caed/src/Command/ErrorFormatter/BaselineNeonErrorFormatter.php)                                                                                                                                     | The message, identifier, count, and path of each ignored error.                                                | No record for a file without errors | Matching on message text. Rewording a message would make an accepted finding new.                                                                        |
| detect-secrets [results](https://github.com/Yelp/detect-secrets/blob/5e141933554a0b74e7341841f318be21e895339c/detect_secrets/core/secrets_collection.py) and [settings](https://github.com/Yelp/detect-secrets/blob/5e141933554a0b74e7341841f318be21e895339c/detect_secrets/core/baseline.py) | Potential secrets by file, and the plugin and filter settings once for the whole baseline.                     | No entry for a clean file           | Settings stored once. Our rules and options can differ by file, and matching needs the settings that applied to each accepted finding.                   |

All four leave out clean files. We follow them because a clean file has nothing to
accept, and an entry for it adds only diff noise and merge conflicts.

We extend ESLint's file and rule selection to individual checks. After merging
artifacts for a file and validating the entire run, the writer shall keep every
evaluation of each check with an occurrence. This includes checks with only
unaccepted findings. An incompatible second evaluation can block a match even
if it produced nothing. Keeping only the evaluation attached to an accepted
finding would lose that guard. Dropping other occurrences would hide duplicates.
The [comparison tests](../../tests/baseline_diff.rs) exercise both cases, including
the asymmetric transfer decision when one side has conflicting settings.

Keeping every selected check would let reviewers see more configuration changes.
It also rewrites every file with findings when an unrelated check changes.
A shared table like the settings in detect-secrets would still need a reference
for each file and check to preserve overrides. A single global value could
transfer acceptance across incompatible settings. We keep the relevant records
local so reviewers can inspect each file independently. Changes to those settings
still touch each affected file. The first regeneration of a larger version-4
baseline can also delete redundant records. Reading it shall preserve the
stored evidence.

## Reviewing unused acceptances during a check

Suppose a rule reports four inconsistent labels. An author corrects three.
The next `check --baseline` shall identify those three occurrences and leave
the fourth matched. A new label can fail the same check. Even if the total
stays at four, the author needs to see which acceptances went unused.

Text shall print notices on standard error. JSON shall include a
`baseline_usage` array with `path`, `rule`, `occurrence` (the stored ID),
`message`, `state` and `reason`. Omit exact accepted matches and occurrences
outside the accepted set. Keep current findings, matching, exit status and
baseline bytes unchanged. The notices describe the use of an acceptance.
A change to the evidence can still leave the defect in place.

When the run has no record for a path, report it as unchecked. A file
outside the selection and a deleted file can leave the same gap, even
on a project scan. Do not infer deletion or probe the current filesystem.
Multiple artifact records for one path mean the run checked it more than
once. Both cases leave the acceptance unassessed.

For a focused check, including a pre-commit file list, print one count of
acceptances on unchecked paths. Keep this count with `--quiet`. Print
each notice with `--verbose` or when discovery covers the project root.
Always show other notices and warnings individually. Keep every notice
in JSON and saved runs. Use the run's evidence to assess peers before
grouping notices, since an explicit path can select a whole file set.

- Report `unused` only when the complete, compatible check found no
  candidate. Use the revision matcher's previous occurrence assessment,
  then check dependencies across the run. A local built-in rule must need
  no external service. Incomplete scopes, unread text and inline
  directives can hide findings.
- Report `unassessed` with a reason for other entries. Examples include
  duplicate candidates, a changed evaluation identity, a disabled rule,
  an unchecked path and a failed worker. A model can give different
  judgments on identical inputs. A single clean answer cannot establish
  absence. Document workers and project rules without comparable dependency
  evidence also leave the entry unassessed.
- Assess each covered scope even in a staged or filtered run. A file-set
  rule can check a peer that the command did not name. A clean peer can
  have only a collection record. Require the same complete membership,
  effective policy, views, subject coverage and known dependencies for
  collection, adapters and comparison. Ignore subject order. Reject suppressed or withheld
  results. Check each member snapshot against its own run so authors
  can change the bytes.

The version-4 writer records a digest per eligible file-set rule with
findings in `file_set_scopes`. This keeps clean peers out of the acceptance
list. Missing digests preclude confirmation. The digest covers the whole
rule, so changing one subject can leave another unassessed. As in
[worker comparisons](rules.md#evidence-for-file-set-comparisons), we trust
the worker's declarations. We cannot detect undeclared reads.

Before retiring an entry, run the full policy with `--write-baseline` to
a separate candidate file. Use `baseline-diff` to inspect every addition
and removal before replacing the baseline. Generating a candidate can
accept unrelated findings.

### Why report unused entries this way?

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions)
flag unused suppressions during lint and separate pruning from detection.
Follow both choices so authors can review changes while the edit is fresh.
Reject the default failing exit status because cleanup should not block
a passing check. Reject file and rule counts because a replacement finding
can hide a removal.

[JetBrains Qodana](https://www.jetbrains.com/help/qodana/baseline.html)
can include absent problems in a baseline run. Follow that distinction
between old and current results. Reject an opt-in flag because the normal
hook would stay silent. Its documentation does not establish how a failed
peer or a variable judgment affects absence. Require affirmative coverage
as in [saved comparisons](#verifying-a-file-set-fix).

[Spacco, Hovemeyer and Pugh, MSR 2006](https://static.aminer.org/pdf/PDF/000/508/970/tracking_defect_warnings_across_versions.pdf)
describe collisions between warning signatures. Follow their practice of
tracking individual warnings. Reject occurrence order as a tie breaker
across edits because deleting the first duplicate renumbers the rest.
Their Java results do not measure accuracy for prose or model judgments.

[Johnson et al., ICSE 2013](https://people.cs.gmu.edu/~johnsonb/docs/icse2013.pdf)
found that warning presentation discouraged developers from using analysis
tools. A count keeps a long list of unrelated acceptances from obscuring
an ambiguous match. ESLint's `--pass-on-unpruned-suppressions` can silence
unused suppression errors. We keep the count visible so authors know
which checks remain incomplete. Qodana's absent category alone cannot
distinguish a skipped file from repeated checks. Neither tool's cited
documentation specifies how to handle duplicate run records, and the
interviews did not test this summary or its effect on hook users.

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

JSON review schema version 2 shall contain `version`, `uncertain`, `counts`, `rules`,
`groups`, and `scope_changes`. Counts shall contain `added`, `removed`, and
`unchanged`. Groups shall contain `rule`, `file`, `counts`, `added`, and
`removed`; each change contains `occurrence`, `observations` and `correspondence`. The latter
contains `state`, `candidates`, and `reason`. Correspondence is assessed from the
other baseline toward the occurrence being displayed. Removal membership follows
the forward OLD-to-NEW comparison. Evaluation scope changes shall retain both
scope sets, including semantics and extraction settings, even when no findings are
accepted. They shall cover only documents with an entry in both baselines, so a
changed rule configuration isn't reported for clean files. `uncertain` shall flag
ambiguous or unassessed changed entries. It does not certify completeness of a new
analysis.

Each entry in `rules` shall give the `rule`, its `counts` across all paths,
the number of distinct paths with additions or removals (`affected_files`),
and their zero-based indices in `groups`. A rule with only unchanged
acceptances shall have no affected paths. Text shall show the rules in order
before the detailed evidence and identify the first numbered group for each
changed rule. The summary's `observations` shall count each label once per
addition or removal that carries it. Labels can overlap.

- `acceptance_edit` requires exact correspondence to an unaccepted occurrence.
  Otherwise report `cause_unknown`, even if other differences are visible.
  A reverse exact match to an accepted occurrence cannot overturn a forward
  refusal to transfer acceptance.
- For the same logical document, compare the snapshot and representation
  digests independently (`source_changed`, `representation_changed`).
  One source edit can change both.
- Report `check_missing` when the opposite document has no stored evaluation
  for that check. This cannot tell us whether the rule ran or was enabled.
  Otherwise report `identity_changed`, `extraction_changed` or `scope_changed`
  only when every evaluation of that check on the opposite side records
  a nonempty, different value for that field. A missing document supports none of
  these comparisons.

Text shall show totals, changed groups, available evidence, uncertainty reasons,
and stored scope differences. After the findings, text shall group identical
old and new evaluation sets by check and count documents once per group. A
rename counts once. These counts are independent of `affected_files`. With
one scope on each side, show only differing fields. With multiple scopes,
show set differences without pairing evaluations. For one-sided records,
group by check and side alone and count each file once, even when it has
multiple scopes. Retain all settings per file in JSON. Both formats shall order groups by rule
then file. The command
shall exit 0 for a completed report, including differences and reported
uncertainty; it is a review command, not a lint gate. Invalid input, unsupported
versions, incomplete stored acceptances, I/O errors, and matcher limits shall
exit 2. JSON-mode read/validation/comparison errors shall produce
`{"version":2,"error":"..."}` instead of empty counts. Argument errors shall use
the CLI's normal stderr diagnostics and exit 2. Exit 1 is unused.

One baseline comparison showed six identical old-only lines because settings that differed
in storage never appeared in the text. We adapt [Sentry's issue grouping](https://docs.sentry.io/concepts/data-management/event-grouping/)
by choosing a key for the review question. Sentry can use a stack trace or
message to group events. We reject message matching here because different
checks can share the same wording. A one-sided entry tells us where the
record exists. It cannot explain why the other baseline lacks it.

The [three-file CLI fixture](../../omnicaliber-cli/tests/baseline_diff.rs)
changes the preferred replacement for `utilize` from `use` to `employ`.
Each file has one accepted dash and no use of that word. At commit
`691ec717`, regeneration added three lines and deleted three in the JSON
diff. Default review text took 7,804 bytes. With the same inputs and only
relevant checks stored, the files were byte-identical and text took 250 bytes.

### Reviewing repeated changes

[Critics](https://web.cs.ucla.edu/~miryung/Publications/fse2014demo-critics.pdf)
lets reviewers find similar edits with a change template. We adapt the idea
of reviewing repeated changes together but require identical stored values.
Similarity could hide a file override. The paper studies code edits and gives
no threshold for grouping rule identities. We follow Qodana's separation of
new and unchanged findings. Its [baseline guide](https://www.jetbrains.com/help/qodana/baseline.html)
doesn't specify how to group metadata changes. JSON keeps both full stored
sets for inspection. The [CLI tests](../../omnicaliber-cli/tests/baseline_diff.rs)
check that a distinct override stays visible and a new finding still appears
when the previous file lacks a record for its check.

### Why review by rule?

The blog upgrade produced 69 additions and 69 removals alongside 13 unchanged
acceptances. Both releases printed the same warnings. A reviewer needs to
see which rules account for the volume and still find a new warning in
a batch like this one.

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions)
count violations by file and rule. We sum those counts across files for
review. Equal totals can hide a replacement, so the mixed upgrade test
keeps a new finding visible even when additions balance removals.
[Qodana](https://www.jetbrains.com/help/qodana/baseline.html) warns that
refactoring can make an existing problem appear new. We preserve that
uncertainty but reject a resolved status for removals because neither file
records a fresh analysis of all targets.

[SonarQube Server 10.8](https://docs.sonarsource.com/sonarqube-server/10.8/user-guide/issues/solution-overview)
considers rule parameters and implementation upgrades when dating findings.
We distinguish source and evaluation evidence but cannot backdate a finding
without line history. The published worker fixtures show the limit of
version 4. A digest can cover policy, code or model settings together.
Its value alone cannot identify which input changed. The report shall keep
messages, including any model comments, separate from observations. It shall
neither require a rationale nor infer why a verdict changed.

[Spacco, Hovemeyer and Pugh](https://static.aminer.org/pdf/PDF/000/508/970/tracking_defect_warnings_across_versions.pdf)
study duplicate warnings and progressively looser matching in FindBugs.
We retain competing candidates but reject fuzzy pairing. Java warning
history gives no guarantee that a repeated phrase identifies the accepted
copy. The mixed test checks that both candidates survive. These comparisons
do not measure how much time reviewers save.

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
its baseline/suppression interaction live in [core's run](../../src/execution/run/fixing.rs)
(`Run::fix`), [`src/main.rs`](../../omnicaliber-cli/src/main.rs) (`validate_fix`), and
[the writer](../../omnicaliber-cli/src/fix_writeback.rs), with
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
findings being recorded. Baseline generation shall require a complete run.
A baseline comparison failure shall report an error and leave current findings
unaccepted.

When a worker fails to start for a document or reports an incomplete file
set, the CLI shall report the failure and exit 2. A partial run shall never
create or replace a baseline. A failure on another artifact shall not revoke
acceptance.

For source findings, a failure that names a selected rule shall leave that
rule incomplete. It shall neither inherit acceptance nor resolve earlier
findings. A completed rule on the same file shall keep its exact matches.
For example, suppose a file has one accepted dash and one new dash. If a
link worker fails to start, report its error and the new dash.
Show both dashes if the matcher can't tell them apart.

A failure confined to one selected rule shall prevent claims of resolution
for that rule. Independent completed rules on the same file can still
establish absence. A failure outside the selection or a host stage failure
prevents resolution across the artifact.
A host stage failure, a failure outside the selection, an unresolved target
or an input error shall block acceptance across the artifact. Explicit
revisions shall still require complete selected scopes and no failures.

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

[RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L586)
keeps other checks' findings when one check fails. We follow that approach
and use each source rule's completion record for acceptance. Revoking every
match on the file would bury the worker error under findings the reader
already reviewed. Reporting success would hide the gap in link coverage.
A host failure can affect several rules, so we require
evidence that the failure belongs to a selected rule.

We include the rule in the match, as
[detekt](https://detekt.dev/docs/introduction/baseline/) does, because two
rules can flag the same text. We check [file set coverage](../../src/execution/file_sets.rs)
separately because the rule ID alone can't establish completion.

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions)
track counts by file and rule. We follow that separation but reject counts
for acceptance. Replacing one dash with another leaves the count unchanged.
[Li's study](https://arxiv.org/abs/2103.13548) found tracking errors even
with improved matching across revisions. We reject approximate matches
because a false match hides a new finding.

We follow [Qodana](https://www.jetbrains.com/help/qodana/baseline.html)
in distinguishing new, unchanged and resolved problems. We also leave
missing findings unassessed after a failure on the file. An exact match
proves that one finding persists. It can't establish what the worker would
have reported, so replacing the baseline could erase earlier findings.
These sources don't establish how a worker startup failure affects
acceptance on the same file. Our [CLI tests](../../omnicaliber-cli/tests/plugins.rs)
cover that case.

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
- the paths and content digests of its declared `implementation_files`;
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

#### Rules in one worker

For document, fact and file-set rules, a nonempty `implementation_files` list
declares every implementation dependency beyond the command. The host shall
hash the files itself. A change to a listed file makes previous entries for
its dependents unassessed, even if the finding text stays the same. Changes to
the launcher or plugin version affect every rule in the worker, with one
exception for the worker package pin.

For a UTF-8 Python launcher ending in `.py` up to 1 MiB, the host shall
ignore the release number in an exact `omnicaliber-worker==X.Y.Z` dependency
in leading [script metadata](https://packaging.python.org/en/latest/specifications/inline-script-metadata/).
Only this dependency in the top-level `dependencies` array qualifies.
Recognize a direct script, the first argument to `python` or `python3`, and
the script operand of `uv run --script` with recognized options. Hash other
file arguments as data, even if they look like Python scripts. Cache the
result by the raw digest so a shared launcher needs one extra read.
Keep other packages, executable statements, command arguments and declared
implementation files in the digest. Fall back to the file digest for
unrecognized metadata. The size limit bounds the extra read. During the run
the host still checks the original bytes, including the pin.

This assumes the worker package preserves the meaning of its protocol.
If an SDK change alters judgments, the plugin author must change the
plugin version or the affected rule implementation. A pin cannot tell us
that the same source now means something different.

For a rule with an absent or empty list, or for an adapter, the host shall
include every file declared by any rule in that plugin, including disabled
rules. Without any declarations, only the command identifies local code.
The host cannot discover arbitrary imports or check that an author's list
is complete. If dependencies are uncertain, list every possible file or keep
the code in the command script. A helper that nobody declares can change
without invalidating acceptance.

The host shall watch every declared file. Before reusing a process it shall
verify the whole plugin's files, since a worker can keep imports in memory.
If verification fails, the host shall discard the process after the request.
A restart alone shall leave unrelated acceptance intact.

For each evaluation the host shall check implementation revisions before
capturing the baseline identity and again after the worker answers. For a
single document, the first check follows memory admission. For a file set,
it precedes collection and the last check follows comparison. Unreadable
files or a revision mismatch shall fail the rules that depend on them.

#### Dependency tracking precedents

| Source                                                                                                                                                   | What we follow or adapt                                                                              | What we reject and why                                                                                                     |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Open source, [Bazel Skyframe](https://bazel.build/reference/skyframe)                                                                                    | Invalidate consumers of changed inputs. Treat an unknown dependency set conservatively.              | Requiring workers to read every input through the host. Workers can import modules directly, so authors declare the files. |
| Commercial, [SonarQube Server](https://docs.sonarsource.com/sonarqube-server/2025.4/analyzing-source-code/incremental-analysis/introduction)             | Check dependencies across files and configuration before reusing prior results.                      | Skipping analysis of an unchanged file on the strength of a baseline. Acceptance requires current finding evidence.        |
| Academic, Build Systems à la Carte, section 4.2.2 | Adapt verifying traces by hashing dependency names and contents into the rule's evaluation identity. | Copying the implementation trace per finding. Every subject uses the same implementation.                                  |

A function body hash misses changes to imported helpers. A version string
alone relies on someone remembering to update it.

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

The command shall report findings of rules that read a file's text as written, such as
`omnicaliber/suppression-reason` and `omnicaliber/max-lines`, but request no suggestion
for them. A model can't know why someone suppressed a finding, and no edit to one block
fixes a file's length.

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

## Comparing saved evaluations

[Run comparison](cli.md#saved-run-comparison) shall describe observations in
two evaluations. It shall never change acceptance. Keep clean artifacts too.
A baseline of accepted debt can't tell us whether a clean artifact lost coverage.

In `OLDA and OLDB here.`, replacing `OLDB` with `y` changes the line digest
for both terms. Only `OLDB` disappeared. With comparable checks and the same
judgment on `OLDA`, report one resolution and one unchanged finding.

### Matching across edits

Compare findings within each literal artifact path and qualified rule.

1. Reserve pairs with the same baseline diagnostic digest, derivation chain
   and ordered fragment paths and roles. Include the decoded destination for
   comparable links. The digest covers the finding code, original context and
   relative offsets. A line insertion can move the pair without changing it.
2. Group the remaining candidates by finding code, reference type, derivation
   chain, cross-artifact targets with anchors and the ordered list of fragment
   paths, roles, structured addresses, representation kinds and exact excerpts.
   An empty excerpt keeps the original key. For `omnicaliber/references-exist`,
   use this second match only with a comparable direct link and include its
   decoded destination. A definition elsewhere can change the target.
3. In either pass, pair only one old finding with one new finding when every
   fragment's context occurs exactly once in its own source. In the second
   pass also require each fragment to start on the same line as its counterpart.
   A shorter replacement can shift columns. If both line and context change,
   the same words could be a new occurrence elsewhere. Even on one line, a
   deletion and reinsertion of identical text can look like a surviving term.

Keep both candidate lists as uncertain when a group spans both runs without
a unique pair. Deleting one of two copies in `OLDA and OLDA` leaves no proof
of which survived. Never break ties by position or occurrence order. If
distinct contexts establish a pair first, an extra copy with its own context
counts as new. For old findings with no counterpart, evaluate absence by
original fingerprint group. A repeated excerpt in a derived view mustn't
block resolution of a separate finding with unique context. A pair
establishes no coverage for other findings.

### Evidence behind the matching rules

The sources describe algorithms or reported experiments. We ran the term
example in OmniCaliber. The other tools' results on it are unknown.

| Source                                                                                                                                                                                         | Evidence                                                                                                     | What we use                                                                     | What we reject and why                                                                                       |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| [Qodana](https://www.jetbrains.com/help/qodana/baseline.html)                                                                                                                                  | Saved problems. Edits can produce false additions. The page gives no tie rule for copies or same-line edits. | Compare saved reports so reviewers can inspect both sides.                      | Absence alone could close a warning on a skipped file.                                                       |
| [SonarQube Server 10.5](https://docs.sonarsource.com/sonarqube-server/10.5/user-guide/issues)                                                                                                  | Rule and line hash, with a same-line, same-message fallback after edits.                                     | Try context first, then allow a changed line with matching excerpts.            | Two violations can share a message and line. A message change also deserves review.                          |
| [Semgrep documentation](https://docs.semgrep.dev/semgrep-code/remove-duplicates) and [Community Edition source](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/rule_match.py) | Path, rule, substituted pattern and index. A neighbor outside the pattern can change independently.          | Compare the matched text of every fragment.                                     | Deleting the first copy can give its index to the second.                                                    |
| [CodeQL Action fingerprint code](https://github.com/github/codeql-action/blob/main/src/fingerprints.ts)                                                                                        | Rolling window from the line start with a count for repeated hashes.                                         | Keep context to distinguish identical excerpts in different sentences.          | A window alone changes when the neighboring term changes. Counts can shift after deletion.                   |
| [Li and Yang, StaticTracker](https://jinqiuyang.github.io/papers/staticdiff-tse24.pdf)                                                                                                         | Location, snippet and refactoring evidence feed a global assignment. The paper reports mistaken pairings.    | Consider competing candidates together before deciding which warnings survived. | A best assignment can hide a regression when copies tie. Prose lacks the refactoring evidence used for code. |

### Judgments and absence

- Count a unique pair as changed when severity, message, acceptance, confidence
  or low-confidence status differs. Otherwise count it as unchanged. These
  compare visible facts even across policy changes. An accepted finding still
  exists. A changed judgment needn't imply a source edit.
- A head-only group is new to these reports, even on a newly checked file.
  Exact matching can split a rewritten passage into two groups. A rename loses
  the old path and adds the new one. Don't guess whether a file moved.
- Resolve an old-only group only with one matching selection on each side,
  equal tool versions, equal nonempty evaluation identities, completed checks,
  snapshots, equal format overrides, equal external inputs and equal
  extraction evaluations. Explicit revisions require successful extraction and
  complete absence coverage. An artifact failure, unresolved target, unread
  text, skip of the rule, missing dependency or inline directive prevents the claim. Require a built-in rule with known local scope,
  a [comparable document worker](#verifying-a-worker-fix), a [verified file-set comparison](#verifying-a-file-set-fix) or the link evidence below.
  Other project and worker rules lack proof about external dependencies.
  Derived evidence also requires unique fragment contexts. These conservative limits can leave genuine fixes
  uncertain. Other artifacts can still establish resolutions.
- Resolution means the evidence disappeared under comparable checks. It
  doesn't establish intent or a deterministic fix. Inline directives can hide
  findings before capture, so treat even unrelated directives on that artifact
  as possible interference. See the
  [study of suppressions](https://arxiv.org/abs/2311.07482).

### When a clean gate leaves a finding uncertain

In Open Agent Guide, a link labeled `ADR-0001` opened decision 0002.
Changing the label to `ADR-0002` cleared the gate even when both checks
included both decisions. The old finding had no match. The rule
`omnicaliber/link-text-matches-destination` needs project context, and
the saved lookup for `omnicaliber/references-exist` establishes only
whether a target exists. Neither the old related location nor a list of
checked files supplies a comparable label check. Report that adding files
cannot verify this repair. A clean gate means the checks that ran found
nothing blocking. The command can still fail.

Follow [GitHub Code Security's tool status page](https://docs.github.com/en/enterprise-cloud%40latest/code-security/concepts/code-scanning/tool-status-page)
by showing coverage and failures separately. GitHub can count a partly
processed file as scanned, so reject file coverage alone as proof for an
individual rule. Like [coverage.py](https://coverage.readthedocs.io/en/7.18.0/messages.html),
distinguish a missing input from one that changed. Name a missing dependency
only when the report identifies it. Neither tool's documentation establishes
how to compare two label checks.

Follow [Karimi and colleagues](https://arxiv.org/abs/2002.06278) in
distinguishing a difference from an action that can change the outcome.
Their work concerns recourse for model decisions. Here we can test the
action directly. Omit a repaired source from a check for
`omnicaliber/no-em-dash`. The comparison shall recommend including that
path. Saving the same check with the source included can confirm the repair.
Reject a blanket instruction to scan more files because it fails the label
example. Advice shall never change matching, completion, failures or gates.

### Verifying a file-set fix

Compare only the saved [file-set records](rules.md#evidence-for-file-set-comparisons).
After matching findings, verify a unique old occurrence against one complete
evaluation per run. Require the same tool, format, nonempty rule identity,
sets, membership, collection policy, views and known external revisions.
Verify each snapshot against its own run. A repair can change member bytes.
A full run and a focused check can supply the same evidence.
For a [semantic view](rules.md#semantic-views), compare provider identity,
binding and dependencies. Ignore occurrence positions and the reuse flag.
A repair can move a span and a focused run can omit the first consumer.

A missed collection, changed implementation, suppression, conflicting
snapshot or missing declaration leaves the result uncertain. Explain why
in JSON and text. Evaluate unrelated rules separately. As with
[GitLab vulnerability detection](https://docs.gitlab.com/user/application_security/vulnerabilities/),
a missing detection alone cannot establish a fix.

Suppose a worker compares a Dockerfile at Moto 5.2.4 with a lockfile at
5.2.7. Restoring either pin can resolve the mismatch. Removing the
Dockerfile cannot. For a worker checking individual images, require the
same subject key in both coverage lists. Checking Redis instead of Moto
can preserve the count while leaving Moto untested. Match findings by
subject as well as location. A zero count or a count that disagrees with
the subject list cannot establish coverage. If a finding lacks a required
key or names an unchecked subject, retain it and leave missing findings
for that rule uncertain. The worker may have reported the same problem
under the wrong key.

#### Two repairs in one file

In the blog trial,
fixing a menu link alone confirmed the repair. Fixing a featured URL in
the same edit changed a file lookup and left both findings uncertain.

With the [worker declarations](rules.md#evidence-for-file-set-comparisons)
for each subject, the menu depends only on the shared evidence. Confirm its repair
in either edit. If the featured file changes from missing to present, the
artifact finding stays uncertain. The same holds if several of its
values change. If both links depend on that lookup, declare it once at
comparison scope. A change then leaves both uncertain.

After verifying shared evidence, require the same known names and
revisions for the finding's subject in both runs. If either run supplies
`subject_dependencies`, require an explicit entry on both sides. A missing
entry or unknown value leaves that subject uncertain. Report the reason
in text and JSON. The host saves a null map when the worker
declares only shared inputs. Two explicit nulls use that shared evidence.
A missing field in a saved comparison leaves the scope unknown.
Never infer independence from separate source spans or a clean gate.

[Visual Studio C++](https://learn.microsoft.com/en-us/visualstudio/extensibility/visual-cpp-project-extensibility)
groups reads by source. One record per file costs less space but puts
both URLs back in the same group. Follow [Bazel](https://bazel.build/remote/caching)
in declaring inputs for each independent action. Use the checked subject
as the unit because a clean run has no finding to carry a declaration.

Like the verifying traces in Build Systems à la Carte,
compare saved dependency values. Store shared inputs once plus one map
per subject that uses this feature. A value used by a subset costs one
copy per affected subject. A table of references would save repeated
revisions at the cost of validating each reference. A single digest
would hide which values were unknown. These sources give no storage
measurements for saved findings or way to verify a worker's claim that
the menu ignores the lookup.

### Verifying a worker fix

Issue 929
asks when a missing worker finding can count as resolved. In the
personal-skills run,
the author removed a wall-clock reference. The comparison left the finding
uncertain. The host had no record of what the rule depended on.

Consider a rule that flags `today` unless a file called `allow` exists.
The author could replace `today` with a date, or someone could create
`allow` while leaving the sentence intact. Both runs could report one
examined paragraph. Even a log of successful file reads would miss the
first failed lookup. A change to an environment variable or a remote
exception list could have the same effect.

#### What other systems establish

These are documented behaviors, source inspection and a research model.
We haven't run the example on these systems. Their behavior on this rule
is unknown.

[Visual Studio's C++ build](https://learn.microsoft.com/en-us/visualstudio/extensibility/visual-cpp-project-extensibility)
records source dependencies in read logs. The IDE uses read and write logs
for its up-to-date check. Tasks can track file access automatically or
write logs for known inputs. Follow the commercial product's practice of
keeping evidence per source, including checks with no findings. Reject
file timestamps and a read log alone. The documentation gives us no
guarantee that the log covers failed lookups, environment reads or service
responses. Tracing subprocesses would also require platform-specific
instrumentation and a way to detect gaps.

[Bazel actions](https://bazel.build/remote/caching) declare inputs and
include the command and environment. Its
[sandbox documentation](https://bazel.build/docs/sandboxing) warns that
absolute paths can expose undeclared files. The open-source
[Linux sandbox](https://github.com/bazelbuild/bazel/blob/master/src/main/tools/linux-sandbox.cc)
makes network isolation optional. Follow Bazel in comparing the execution
inputs. Reserve access restrictions for the
[worker threat model](rules.md#worker-threat-model). A private working
directory provides insufficient isolation. A worker can open an absolute path outside it, and hashing a
service URL says nothing about the response.

Andrey Mokhov, Neil Mitchell and Simon Peyton Jones, Build Systems à la Carte (2018), section 4.2.2
describe verifying traces. A build can check the hashes of dependencies
that a task requested on its previous run. Adapt that comparison to two
completed evaluations. A prose edit can change which inputs a rule asks
for, so the old trace alone can't describe the recheck. The model tracks
requests through the build system. It supplies no evidence for a direct
read that bypasses the host.

Their [2020 journal article, sections 8.1 and 8.3](https://ndmitchell.com/downloads/paper-build_systems_a_la_carte_theory_and_practice-21_apr_2020.pdf)
models a missing file as a value and discusses rerunning tasks with
untracked dependencies. Apply the first idea to the `allow` example.
A worker that checks for the file can report its absence for comparison
with the later lookup. A permission error would leave the answer
unknown. Rerunning alone helps a build get fresh output, but it can't
tell a reviewer whether the prose or the exception changed.

#### Open-source implementations to study

These links point to implementation choices. We haven't benchmarked them
with OmniCaliber workloads.

- [MSBuild, CanonicalTrackedInputFiles](https://github.com/dotnet/msbuild/blob/main/src/Utilities/TrackedDependencies/CanonicalTrackedInputFiles.cs)
  is the open-source log reader behind the tracking APIs. Study how it
  groups dependencies by source for minimal rebuilds. That index could
  let several findings share one dependency record. The code doesn't
  establish what every Visual Studio tool logs.
- [Bazel, SandboxStash](https://github.com/bazelbuild/bazel/blob/master/src/main/java/com/google/devtools/build/lib/sandbox/SandboxStash.java)
  reuses sandbox directories to reduce setup work. Look for costs that
  can move outside the per-document call. The CLI already shares compiled
  code. Reusing guest memory would let one document influence the next.
- [Shake, file rules](https://github.com/ndmitchell/shake/blob/master/src/Development/Shake/Internal/Rules/File.hs)
  compares file metadata and digests under different change policies.
  Its digest comparison checks size first. For saved runs, reuse the
  capture digest instead of reading the file again. A timestamp shortcut
  could miss a same-size edit with a preserved modification time.

#### Comparing document workers

Keep the [absence checks](#judgments-and-absence) for both runs. Replace
the built-in locality requirement for worker rules with a
[dependency declaration](rules.md#declaring-worker-dependencies).
Trust the worker to describe its inputs and the caller to supply authentic
reports. The host needn't trace reads or inspect component imports.

Compare the saved evidence offline. Require the same rule, evaluation
identity and dependency declaration on both sides. Match each primary
path and snapshot to its own artifact and allow the document bytes to change.
Require exactly one primary capture and no capture error.
Require equal, known values for every additional dependency. Apply the
same test to each worker adapter that produced the checked text. Missing
adapter evidence leaves the result uncertain. A count of examined targets
alone says nothing about dependencies.

A command worker that declares only the document can now resolve the
`today` finding after a complete recheck of the edited sentence. If it
declares the `allow` lookup too, two confirmed absences match. Creating
the file or getting a permission error leaves the finding uncertain.
If the author forgets to declare the lookup, the comparison may wrongly
report a resolution. We accept that risk under the
[worker threat model](rules.md#worker-threat-model).

In text and JSON, give a specific reason for uncertainty
when a declaration or value changes, evidence is missing, or a check skips,
fails or loses coverage. Preserve sibling findings and the existing matching,
ambiguity and link checks.

### When a broken link disappears

For `omnicaliber/references-exist`, require one route per source and the
[complete Markdown link overlay and lookup results](references.md#findings-and-completeness)
from both checks. Match the project declarations, resolved roots, source
namespace, project-relative path and declared revision. Each overlay must
describe its own source snapshot. Match one old `missing` or `missing-fragment`
finding to a direct link or image by its exact source span and lookup result.
For comparable links, include the decoded destination in the grouping key.
A reference definition can change while the usage line stays the same.
Require unique context and a unique decoded destination, even when two labels
differ. Keep configured patterns, derived views and ambiguous matches uncertain.

- Report `removed` when the source bytes changed and the new overlay contains
  no occurrence of that destination. Deleting the link or replacing it with
  another destination qualifies. A broken replacement still counts as new.
  This says nothing about whether the old target exists.
- Report `target_verified` when the destination occurs once in the new overlay
  with the same link or image role and the resolver identified a file, including
  any requested fragment. Creating the file can therefore resolve a finding
  without changing the source. A directory answer alone doesn't qualify.

A changed label can break fingerprint matching while the same destination
still fails. Keep the previous finding uncertain in that case. A change
elsewhere in the inventory proves nothing by itself. The resolver's answer
for this destination accounts for the dependency even if unrelated files
also changed. Missing evidence or an inventory gap leaves the result uncertain.
The brief requires evidence for absence. Preserve other findings even when
this check can't support that claim.

### Why require lookup evidence?

[Qodana](https://www.jetbrains.com/help/qodana/baseline.html) calls absent
problems resolved and warns that edits can defeat matching. Adopt its saved
comparison, but reject absence alone as proof. A baseline of problems can't
show that a clean source was still in scope.
[SARIF baseline states](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html)
describe detection relative to a previous run. Adapt its fingerprints for
identity and split absent results by evidence. Neither a fingerprint nor
the absent state certifies extraction coverage or a successful lookup.

GitHub code scanning [matches alerts by rule, path and fingerprint](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support).
An alert can be [fixed in one configuration and open in another](https://docs.github.com/en/code-security/how-tos/manage-security-alerts/manage-code-scanning-alerts/resolve-alerts).
Follow that distinction by requiring comparable selections. Reject closing
the old finding on a path change because the old source may have dropped
out of scope. Even matching configurations can't identify a repaired target.
For that, follow [Lychee's lookup statuses](https://docs.rs/lychee-lib/latest/lychee_lib/enum.Status.html),
which separate success from exclusion, timeout and unsupported checks.
A successful lookup alone can't identify an old occurrence or prove deletion,
so pair it with the source overlay.
