---
documentation-type: reference
title: Command line
description: The exit codes, text output, and report status of the omnicaliber command.
---

This page gives the exit codes and output of `omnicaliber` for file checks.
Run `omnicaliber --help` to list commands. Each command has its own `--help`.

| Task           | Command                                              |
| -------------- | ---------------------------------------------------- |
| Rule IDs       | `omnicaliber rule list`                              |
| Rule rationale | `omnicaliber rule explain ID`                        |
| Active rules   | `omnicaliber describe FILE`                          |
| Check files    | `omnicaliber check FILE...`                          |
| Project policy | `omnicaliber test SUITE`                             |
| One rule       | `omnicaliber plugin test-suite SUITE`                |
| Test component | `omnicaliber plugin test-component MANIFEST -- FILE` |

Put options after the command. Use `omnicaliber check -- -draft.md` for a path that starts with a hyphen.

Use [`baseline-diff`](#check-a-baseline-after-an-upgrade) to compare accepted findings.
Use [`run-diff`](#save-and-compare-runs) to compare the results of two checks.

## Options by task

Run `omnicaliber COMMAND --help` for the accepted values and conflicts.

### File checks

- `--base` selects the Git revision for a comparison of synchronization blocks.
- `--jobs` limits the number of files that the CLI checks in parallel.
- `--env-file` selects the file with provider credentials.
- `--unsafe-fixes` includes changes that need review. Use `--fix-dry-run` to inspect them before you use `--fix`.
- `--watch-poll` checks for changes at intervals. Use it when the file system does not send change events.
- `--watch-debounce-ms` sets the delay in milliseconds after a change in watch mode.

### Cache and diagnostics

- `--cache-access` tests access to a remote cache for a reader or publisher.
- `--require-remote` rejects local cache overrides and attempts to bypass the remote cache.
- `--cache-only` checks the remote cache without provider requests. Use `--accounting-report` to record misses.
- `--cache-ttl-seconds` limits the age of cached views and decisions.
- `--cache-namespace` selects a separate set of cache entries.
- `--decision-trace` records cache lookups for analysis. Use `--trace-salt` to specify the salt file.

### Plugins and policy packs

- `--tag` selects a release. Use `--approve` with the SHA-256 digest that you reviewed.
- `plugin add` and `plugin update` accept `--export` to select exports by name.
- `plugin fetch --locked` uses the versions in the lockfile. Use `--from` for a local directory with assets and attestations.
- `check --plugin-override` tests an unsigned build for one run.

### Suggestions and servers

- `suggest --generation-config` selects the generation settings. Use `--model` to override the model identifier.
- `--max-candidates` limits generation attempts. The suggestion cache at `--cache` can contain text from the source.
- `mcp` and `server` use `--root` to select the workspace. Use `--allow-config-commands` only for trusted configurations.

## Upgrade from 0.18.0 to 0.19.0

If your script reads the JSON ledger from standard error, add `--accounting-report costs.json` and read that file.
Ordinary [budgeted checks](#cost-estimate) now print a summary on standard error.
Choose a path outside the files you check. Create its parent directory first.
The CLI rejects a ledger path that matches a selected file, configuration, budget or another output.

The PNG and SVG visual rules now check only for defects.
To keep warnings about pie and doughnut charts, enable `omnicaliber/image-pie-chart-decision-model` for PNG or `omnicaliber/svg-pie-chart-decision-model` for SVG.
Each rule makes a separate request. Check the estimate with `--plan` before running both rules.

## Upgrade from 0.17.0 to 0.18.0

Check your policy case names for line breaks and terminal control characters.
The CLI rejects these names even when you select another case.

A hook that checks one file can now report a name missing from the other file.
Review [name comparisons](/how-to/sync-values/#compare-the-names-in-two-files) before you update a baseline.
If you use `omnicaliber/version-pins`, check the [development dependencies](/how-to/pre-commit/#check-development-dependencies-and-a-script-lock) in every group.
A malformed requirement gives exit code 2 even when the known pins agree.

## Upgrade from 0.16.0 to 0.17.0

Replace these rule IDs in configuration files, `--rule` arguments and suppression comments.
Keep the `omnicaliber/` prefix. The CLI rejects an old ID in a configuration file with exit code 2.

| Old ID                                | New ID                                           |
| ------------------------------------- | ------------------------------------------------ |
| `omnicaliber/documentation-jev`       | `omnicaliber/documentation-decision-model`       |
| `omnicaliber/image-alt-jev`           | `omnicaliber/image-alt-decision-model`           |
| `omnicaliber/image-visual-jev`        | `omnicaliber/image-visual-decision-model`        |
| `omnicaliber/svg-visual-jev`          | `omnicaliber/svg-visual-decision-model`          |
| `omnicaliber/ubiquitous-language-jev` | `omnicaliber/ubiquitous-language-decision-model` |
| `omnicaliber/unslop-jev`              | `omnicaliber/unslop-decision-model`              |

[Compare the baselines](#check-a-baseline-after-an-upgrade) before you accept findings under the new IDs.
A change of ID can make a previous finding appear new.

## Upgrade from 0.9.0 to 0.10.0

- Review [rule tests](/how-to/python-rule/#assert-the-location-and-reason) that match text across comment lines.
  Replace joined words such as `laterphase` with `later phase`.
- Check expectations for `omnicaliber/json-schema` findings on individual records.
  For a missing field, match text unique to the affected record, such as `id: missing`.
  For an unexpected key or an empty array, match the key or `[]`.
- Before accepting findings again, review changes to
  [worker dependencies](/how-to/python-rule/#keep-accepted-findings-when-another-rule-changes).
  Adding `implementation_files` changes which baseline entries apply.

### Source locations

Comment checks can read TypeScript declaration files with a redundant `declare` inside an ambient module when parsing finishes.
Declaration extraction still reports `TS1038`.

The HTML reader treats Django conditions between table rows as static text.
It keeps the original positions of table cells and suppression comments.
If the reader cannot map the text back to the file, the check remains incomplete.

## Upgrade scripts from 0.8.0 to 0.9.0

Use `check --no-env-file` to skip reading `.env` in 0.9.0.
Remove the option from `describe`, `plugin test-suite` and `run-diff`.
These commands reject it with exit code 2. Moving it before the command
also fails because the CLI has no global `--no-env-file` option.

| 0.8.0                                                       | 0.9.0                                         |
| ----------------------------------------------------------- | --------------------------------------------- |
| `omnicaliber --no-env-file README.md`                       | `omnicaliber check --no-env-file README.md`   |
| `omnicaliber describe --no-env-file README.md`              | `omnicaliber describe README.md`              |
| `omnicaliber plugins test --no-env-file suite.json`         | `omnicaliber plugin test-suite suite.json`    |
| `omnicaliber run-diff --no-env-file before.json after.json` | `omnicaliber run-diff before.json after.json` |

For Git hooks, see [Update a custom hook](/how-to/pre-commit/#update-a-custom-hook).

## Check files from a list

Use `--files-from FILE` when the names might exceed the command-line length
limit. The CLI checks the files in one run, so rules that compare files can
run once across the set. Use `--files-from -` to read the list from stdin.

```sh
omnicaliber check --format text --files-from paths.txt
find copy -type f -print0 | omnicaliber check --format text --files-from - --null
```

Write one UTF-8 path per line (LF or CRLF). Use `--null` for NUL-separated
paths when a filename can contain a newline. The final separator is optional.

Resolve relative paths from the working directory. Keep spaces and quotes exactly
as they appear in the name. The CLI checks hidden files and treats glob
characters literally. Use `--force-exclude` to apply configuration exclusions.

When merging lists, use one spelling per path. The CLI checks identical entries
once. If you list both `limit.md` and `./limit.md`, the CLI keeps the first
spelling. It warns once on standard error or in the JSON or SARIF report.
The warning leaves the exit code unchanged. Separate symlinks can
select different rules, so the CLI checks each link without this warning.

An empty list, blank entry, missing file or directory gives exit code 2.
Use `./-` for a file named `-`. The list replaces all path arguments,
including `-` for a document on stdin. This option works only for a single
check and cannot be combined with `--watch` or another command.

## Fail on discovery warnings

Repeat `--error-on` to choose which warnings cause exit code 2.
For example, run this command from the directory with your configuration file.

```sh
omnicaliber check --error-on skipped-symlink --error-on unmatched-override .
```

- `skipped-symlink` applies when a directory search or glob skips a symbolic link.
  Another path to the same file can have different rules.
- `unmatched-override` applies when an override pattern matches no eligible project path.
  This choice conflicts with `--watch`.

The CLI still reports findings for the files it checked.

With CLI 0.19.0 or later, use `omnicaliber check --error-on missing-comparison-file docs` to catch
renamed files in `omnicaliber/name-sets` comparisons. Even if neither file
runs, the command checks both configured paths. It names the missing path
and comparison and exits 2. Update the path in your configuration after a
rename, including a change in capitalization. The audit adds no files to lint and conflicts with `--watch`.

Suppose the first override has `files: ["docs/guide.md"]` and the README passes.

```sh
omnicaliber check --error-on unmatched-override README.md
```

With the guide in place, the command exits 0. It checks only `README.md`.
Remove the guide and repeat the command. It exits 2 and prints this message.

```text
overrides[0] applies to no eligible project path: "docs/guide.md" matches no file
```

A focused check skips override warnings by default. With this option and
overrides to check, the CLI also walks the configuration directory.
Even a single file can cost a full directory scan. `--verbose` prints
`Override inventory: N project paths`. This counts paths from the extra walk,
including any requested files it finds. The walk adds no files to lint or fix.

The walk counts file types the CLI discovers in directories. It skips symbolic links,
ignored files and paths under the top-level `exclude`. Use `--no-ignore` to
disregard ignore files. Files you name directly count even if ignored or
excluded. Use `--force-exclude` to apply the top-level `exclude` to them too.

Members of a selected file set also count for overrides that configure its rule.
Each override still applies its own `exclude`.

Pass the configuration directory or a parent to reuse the full search.
The CLI then warns by default. Watch mode skips these warnings.
If discovery fails anywhere in the inventory, the CLI exits 2 and reports
the error. It keeps findings from valid inputs and omits unmatched claims.

See [how to check staged files](/how-to/pre-commit/#check-overrides-in-the-staged-hook).

## Exit codes

| Exit code | Meaning                                                                                           |
| --------- | ------------------------------------------------------------------------------------------------- |
| 0         | There are no findings, or only warning and info findings.                                         |
| 1         | There are one or more error findings.                                                             |
| 2         | An input, option, configuration, rule, provider, or output failed, or a check gave no conclusion. |

Exit code 2 has priority over exit code 1. With exit code 2, the result can be
incomplete. The output can contain findings from the checks that completed.

These conditions also apply:

- **Interrupted run.** Ctrl+C gives exit code 2 for a single run and 0 in [watch mode](#watch-mode).
- **Low confidence.** An error finding below the confidence threshold of its rule
  does not cause exit code 1. `--show-low-confidence` shows these findings, but it
  does not change the exit code.
- **Display options.** `--quiet` and `--min-severity` do not change the exit code.
- **Fixes.** With `--fix` or `--fix-dry-run`, only error findings that remain after
  the fixes cause exit code 1. Thus `--fix-dry-run` can give exit code 0 for a file
  that has errors. It does not change the file.
- **Comparison with a baseline.** With `--baseline`, only error findings that are
  not in the baseline cause exit code 1.
- **New baseline.** With `--write-baseline`, error findings do not cause exit
  code 1. If a check fails, the exit code is 2 and the CLI does not write the file.
- **Media and baselines.** In 0.10.0, both baseline options allow media that all selected rules skip.
  This includes images, PDFs, DOCX files, audio and website captures.
  If a selected rule needs the media, the CLI exits with code 2 and leaves the baseline unchanged.
- **Cost estimate.** With `--plan`, the CLI hides findings. Exit code 0
  shows only that the CLI made the estimate. `--plan` also requires `--budget`. See
  [Cost estimate](#cost-estimate).
- **Files that the CLI cannot parse.** An example is a JSON file with comments. The
  exit code is 2 if a rule must read the content of the file. If the CLI skips all
  such rules because they do not apply to the file, the file does not cause exit
  code 2. Use `--verbose` to see every rule the CLI skips.
- **Excluded files.** With `--force-exclude`, the configuration can exclude all the
  files in the command. A file-set rule can still run if you named a member.
  With no file sets to check and no `--rule`, the CLI gives exit code 0.
- **Discovery warnings.** [Select warnings with `--error-on`](#fail-on-discovery-warnings) to make them cause exit code 2.
- **Incorrect suppression comments.** A misspelled directive or an unknown rule ID in a
  [suppression comment](/reference/configuration/#suppression-comments)
  can cause exit code 2.

With CLI 0.12.0, both baseline options allow media when only `omnicaliber/unused-suppression` runs and needs no extraction.
For example, a PNG beside a Markdown file can stay in the directory if no rule needs its text or pixels.

CLI 0.13.0 counts only members of a file set as inputs to that comparison.
For example, a workflow comparison can share a directory with a PDF that all other rules skip.
If a rule needs the PDF's text, the baseline check still fails.

[Check results and their limits](/explanation/check-results/)
explains the difference between a finding and a check that does not complete.

### Locate an invalid rule option

If an option fails schema validation in JSON or JSON5, the CLI exits with code 2.
The error gives the rule ID and the option path.
For an override, it includes the override index.

The CLI underlines the invalid value in the source line.
For a missing property, it marks the object that needs the property.
If you omitted `options`, it marks the rule entry.
If the CLI cannot identify a unique location, it gives the error without a source line.

## Check a baseline after an upgrade

Run the same check with the existing baseline before you accept any new findings.
Before you check a directory, add `baseline.json` and `candidate.json` to the [`exclude` array](/reference/configuration/).
The CLI automatically skips only the baseline that you name in each command.
Without these exclusions, the next baseline can include findings from the previous baseline file.

```sh
omnicaliber check --baseline baseline.json .
```

Read each `baseline unused` message before you remove an accepted finding.
The CLI found no match after a complete check of the rule and its inputs.
A `baseline unassessed` message shows why the CLI has insufficient evidence.
For example, a staged check can exclude a file.
Use `--output-format json` to read the messages in `baseline_usage`.
These messages do not change the baseline or the exit code.

When you check part of a project, the CLI counts baseline entries for unchecked paths.
The count also appears with `--quiet`.
Use `--verbose` to list each entry.
A project scan lists each entry even if you deleted the file.
An unchecked path alone does not prove that you deleted a file.

A finding can appear again if the CLI cannot verify that the rule checked the same inputs.
For example, 0.11.0 included selected frontmatter fields when it recorded a body finding for `omnicaliber/no-em-dash`.
Version 0.12.0 evaluates the body separately.
An upgrade can also affect [Python worker findings](/how-to/python-rule/#compare-saved-findings).

Compare the results from both versions without `--baseline` on the same checkout.
Check the rule settings and inputs. If the existing baseline still applies, keep it.

To change the accepted findings, use an unused filename inside the current directory.
Use the same input files for both checks.

```sh
omnicaliber check --write-baseline candidate.json . &&
  omnicaliber baseline-diff baseline.json candidate.json
```

A removal can mean that the new check omitted a file.
Verify which files and rules the CLI checked before you replace `baseline.json`.
For evidence of a repair, [compare saved runs](#save-and-compare-runs).

CLI 0.13.0 changes the JSON report for `baseline-diff --output-format json` from version 1 to version 2.
If a script reads this report, check its `version` field.
In version 2, `rules` gives totals by rule and `affected_files` counts files with additions or removals.
Use the indices in each rule's `groups` array to find the file details in the top-level `groups` array.
The first index is 0.

New baselines keep settings only for checks that produced findings.
The first rewrite can remove old settings even if all accepted findings stay the same.
A missing record cannot tell you whether a check ran.

Text groups identical settings changes and counts the files in each group.
For the paths and stored values, inspect `scope_changes` in the JSON report.

```sh
omnicaliber baseline-diff baseline.json candidate.json --output-format json
```

## Rule selection

`omnicaliber describe document.md` shows the rules for a file without running the checks.
Use `--output-format text` to read the list.
Version 0.6.0 added two fields to the default JSON output.

- `origin` identifies what last enabled the rule. Its value is `default`, `rules` or `overrides[N]`.
  The first override has index 0.
- `configured_by` lists the configuration entries that name the rule, in application order.
  The list is empty if no entry names the default rule.

For example, if you change only the severity of a default rule in `rules`,
`origin` stays `default` and `configured_by` is `["rules"]`.
See [Select rules for a file](/how-to/configure-rules/#check-why-a-rule-runs).

## Writing guidance

Use `omnicaliber describe --output-format guidance document.md` to read writing instructions before editing a file.
The report can show gaps in the instructions.

Run `omnicaliber describe --check-guidance document.md` to catch those gaps in CI.
Omit the path to check repository defaults. Pass paths to include their overrides.
The command writes diagnostics to standard error and leaves standard output empty.
Use it without `--output-format`.

| Exit code | Meaning                                                                   |
| --------- | ------------------------------------------------------------------------- |
| 0         | Each active rule has an instruction or a description of what triggers it. |
| 1         | At least one active rule lacks both.                                      |
| 2         | An input, option or configuration error prevented a complete check.       |

## Rule coverage

With version 0.8.0, use `omnicaliber --rule-coverage document.md`.
With 0.9.0 or later, use the explicit `check` command.

`--rule-coverage` shows which rules ran on the requested files.
For example, a rule can have no findings because no fields matched its selector.
The summary counts that result as `empty`.

In 0.10.0, a worker can [report how many targets it examined](/how-to/python-rule/#report-rule-coverage).
The CLI cannot verify that selection, so the coverage status can still be `unknown`.
Saved runs include the summary and each worker's counts.

For example, suppose three checks report four targets, zero targets and no count.
The summary's `worker_targets` gives `examined: 4`, `reports: 2` and `zero_reports: 1`.
The third check's count remains unknown.

```sh
omnicaliber check --rule-coverage document.md
```

With `--output-format json`, the report includes `rule_coverage` by rule ID.
Other formats send the summary to standard error. Use `--verbose` for skip details.

To require at least one eligible input, select the rule with `--rule`.
The command exits 2 if the rule cannot check any input.

### Require coverage in CI

<!-- TODO(release:0.25.0): Breaking change. Verify the new coverage condition and options. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If necessary, [build the CLI from `main`](/how-to/build-cli/).

Run the first command at the project root.
It fails if a rule skips every input or a file set has no selected member.
Use the second command for a worker that must check every tutorial and report at least one target in total.
Replace `team/tutorial` with your worker rule.

```sh
omnicaliber check --error-on ineligible-rule .
omnicaliber check --require-complete team/tutorial --min-worker-targets team/tutorial=1 tutorials/
```

You can use either option alone. Repeat each option for other rules.
`--require-complete` fails on skipped, empty, missing or incomplete document checks.
A worker can complete and report zero targets.

`--min-worker-targets` adds the counts that the worker reports.
A missing count cannot satisfy the minimum by itself.
A cached decision counts even if the provider receives no request.

A failed requirement gives exit 2. Standard error identifies the rule and explains the failure.
In JSON, `command.outcome` is `failed`.
Look in `command.notifications` for `kind: rule_coverage`, `rule` and `requirement`.
Add `--rule-coverage` for counts. The report keeps findings from other checks.

If your Rust code matches every `Condition` variant, add an arm for `Condition::RuleCoverage { rule, requirement }`.
Run `cargo check` to find matches that omit this variant.

### Check what a selector matched

Two empty lists can agree even when a pattern no longer matches.
Use `--rule-coverage` to see how many distinct names each side selected.
In JSON, look for `target_selections` in the coverage entry for the rule.
Each artifact also includes its counts without `--rule-coverage`.

For `omnicaliber/name-sets`, put `"require_match": true` beside `file` on each side that needs at least one name.
If that side selects no names, the check exits with code 2.
By default, zero matches can give exit code 0.

If no path matches, the check can exit with code 0.
Pass a file from either side to start the comparison.

With `--rule-coverage`, the text report groups the two selectors under each comparison.
It counts paths outside all comparison patterns separately.

Suppose a comparison names `.nvmrc` and `.tool-versions`.
A directory scan checks the pair when it finds both files, even without recognized extensions.
Exclusions still apply.

One comparison can run while another never starts.
Look for `unstarted` in the text report or `unstarted_comparisons` in the JSON coverage entry.
An unstarted comparison alone does not change the exit code.
Check a file from the omitted pair to run that comparison.

<!-- TODO(release:0.25.0): Breaking change. Verify unstarted-comparison and coverage for disabled and unselected pairs. -->

**Unreleased.** Check your [release](https://github.com/omnicaliber/omnicaliber/releases). Version 0.24.0 could omit pairs from coverage when no selected file used their options.
Coverage and saved runs now include every declared pair, even in disabled overrides.

Run this step from the checkout root on every CI run, including deletions that give a hook no filenames.

```sh
omnicaliber check --error-on unstarted-comparison --rule-coverage .
```

This also checks file paths, so drop `--error-on missing-comparison-file` from this command.
Exclusions, disabled overrides and `--rule` can now leave a gap that exits 2.
Restore the file or enable the rule on a member, then rerun and check both counts.
Move optional pairs to another configuration.
Leave the gate off staged checks and intentional subsets.

Coverage shows `partial` when some pairs ran and `unstarted` when none ran.
Missing files, extraction failures and empty required selections also exit 2.
Read `command.notifications` and `command.outcome` alongside findings in JSON.
A disagreement normally exits 1.
Exit 0 means every declared pair ran, required selectors found names and no finding blocked the check.
The command cannot detect a pair you removed from the configuration.

For a glossary, set `language.require_match` to `true` to require a sentence across files with the same rule options.
The [sentence counts](#sentence-selection-counts) show how many sentences the filter excluded.

## Test the project policy

Run `omnicaliber test suite.json`.
By default, the CLI checks each example with all the rules for its path.
To [test one rule](/how-to/python-rule/#test-a-rule) in isolation, use `omnicaliber plugin test-suite`.

To try the **Markdown · Check the title, skip the note** playground example locally,
save this configuration as `omnicaliber.json` in an empty directory.
It selects the [title for prose checks](/reference/configuration/#markdown-frontmatter).

<!-- example: examples/docs/frontmatter/omnicaliber.json -->

```json
{
  "structured": { "front_matter_fields": ["title"] },
  "rules": {
    "omnicaliber/no-em-dash": {},
    "omnicaliber/front-matter-truncated-value": {}
  }
}
```

Save `suite.json` beside it. The second case changes only the title.
Both cases should pass when you run `omnicaliber test suite.json`.

<!-- example: examples/docs/frontmatter/suite.json -->

```json
{
  "config": "omnicaliber.json",
  "cases": [
    {
      "name": "check the title",
      "path": "post.md",
      "text": "---\ntitle: Backups — a guide\nnote: Draft — ask Sam\n---\n\nReplace the dash in the title with a comma. Keep the note as it is.",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [2] }]
    },
    {
      "name": "skip the private note",
      "path": "post.md",
      "text": "---\ntitle: Backups, a guide\nnote: Draft — ask Sam\n---\n\nReplace the dash in the title with a comma. Keep the note as it is.",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [] }]
    }
  ]
}
```

The CLI resolves `config` from the suite directory and `path` from the configuration directory.
It keeps the example in memory. Other files come from disk.
Run only trusted suites. Configured rules can run programs and call remote services.
Use `--budget FILE` to share a budget across cases.

List every primary line for each rule you want to check. Repeat a number for two findings on one line.
An empty list requires evidence that the rule checked a target.
For document workers, [report a positive target count](/how-to/python-rule/#report-rule-coverage) for that file.

Other findings do not fail the case. Exit code 1 means an expectation failed.
Invalid input or an unexpected incomplete check takes precedence and gives exit code 2.

### Test a sentence filter

For glossary and Unslop model rules, use `"lines": []` when the rule must judge a sentence.
A cached answer counts. If `candidate_contains` excludes every sentence, the test fails.

To test the filter itself, use this expectation on a sentence without the configured terms.

```json
{ "rule": "omnicaliber/unslop-decision-model", "filtered": true }
```

The filter must exclude at least one sentence and select none.
The case gives no model score.

### Run one policy case

Run `omnicaliber test suite.json --case 'check the title'` to select an exact name.
For multiline text, replace the case's `text` field with `"fixture": "title.md"`.
Save that file beside the suite. Keep `path` as `post.md` so the same overrides apply.

With CLI 0.18.0 or later, run `omnicaliber test --list suite.json` to see the case names in order.
The command checks the suite without loading the configuration or reading fixture files.
Run a separate command to use `--case` or `--budget`. The CLI rejects either option with `--list`.

### Upgrade policy cases from CLI 0.23.0 to 0.24.0

If a case has `files`, replace the case-level `"path": "a.md"` with `"check": ["a.md"]`.
Keep the `path` in each member of `files`.
Cases without `files` keep their syntax.

Update the CLI and the suite together.
CLI 0.23.0 rejects `check`. CLI 0.24.0 rejects a case-level `path` with `files`.
Each error gives exit code 2.
With one checked path, you can omit `path` from the expectation, as in the next example.

### Select rules for a case

Use `--case` to choose a case. Add `rules` to that case to limit which rules run.
Omit `rules` to check the full policy. Use `expect` to check the results.

For example, this case needs no files for unrelated comparisons.

```json
{
  "name": "dash",
  "check": ["a.md"],
  "rules": ["omnicaliber/no-em-dash"],
  "files": [{ "path": "a.md", "text": "Here — there." }],
  "expect": [{ "rule": "omnicaliber/no-em-dash", "lines": [1] }]
}
```

Use `omnicaliber test suite.json --case dash --verbose` to see completed and skipped rules.
List each ID once. Include every rule in `expect` or `stop` in the selection.
Path overrides still apply.

For the comparison below, add `"rules": ["omnicaliber/name-sets"]` to check only the setting names.
Use `"rules": ["omnicaliber/name-sets", "omnicaliber/no-em-dash"]` to check both names and prose.

<!-- TODO(release:0.25.0): Verify comparison selection in policy cases. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
To [test one pair](https://github.com/omnicaliber/omnicaliber/blob/main/examples/name-sets/README.md#test-one-comparison), give it a unique `"id": "routes"`.
Set `"comparison": "routes"` and `"rules": ["omnicaliber/name-sets"]` on the case.

Check only members of that pair. Supply its peers even when other comparisons share the checked file.
Omit both fields to test the full policy.

### Isolate a comparison or repeat a model check

Put all inputs in `files`. List the paths to evaluate in `check`.
Other files supply context. When you check multiple paths, give each member expectation a checked `path`.

The paths in `files` and `check` start at the configuration directory.
Paths in `name-sets` selectors start at the Git checkout root.
This example puts the configuration at that root and compares settings in the README and server.

```json
{
  "name": "document each server setting",
  "check": ["README.md", "config.ts"],
  "files": [
    { "path": "README.md", "text": "APP_PORT" },
    { "path": "config.ts", "text": "env.APP_PORT" }
  ],
  "expect": [
    { "path": "README.md", "rule": "omnicaliber/name-sets", "lines": [] },
    { "path": "config.ts", "rule": "omnicaliber/name-sets", "lines": [] }
  ]
}
```

<!-- TODO(release:0.25.0): Breaking change. Verify primary paths in project test assertions. -->

**Unreleased.** This notice applies before publication.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If your release lacks this feature, [build the CLI from `main`](/how-to/build-cli/).

If you check only `README.md`, an extra setting in `config.ts` can still trigger a finding.
Previously, `"lines": [1]` on the README could match line 1 in the server file.
Now a `lines` assertion fails whenever that check reports a finding in another file.
Replace it with `"findings": [{"path": "config.ts", "line": 1, "severity": "error"}]` in the README expectation.
Use the severity your rule emits.
Run `omnicaliber test suite.json` again and verify that changing the finding path to `README.md` fails.

For a file-set worker, use `{"rule":"links/check","clean_comparison":true}` without a path.
The comparison must finish, report a positive target count and produce no findings across all files.
For `"lines": []` on one file, name that file in `examined_files` during comparison.
In Python, call `sets.report_targets(1, files=[member])` after checking one target in that member.

Use one checked path for `stop` or `--fresh-trials`.
A missing peer fails the comparison even if it exists on disk.
Workers that open files directly still see the checkout.

### Verify the location of a missing name

Suppose an `equal` comparison for `omnicaliber/name-sets` uses the files below.
Only `y/a.txt` contains `TWO`.
The command `omnicaliber check y/b.txt` reports the missing name as an error in these two versions.

| CLI    | Location      | Exit code |
| ------ | ------------- | --------- |
| 0.23.0 | `y/b.txt:1:1` | 1         |
| 0.24.0 | `y/a.txt:2:1` | 1         |

CLI 0.24.0 shows where the name occurs, even if you check only the other file.
Keep findings for paths outside the command arguments.
In a policy case with only `y/b.txt` in `check`, the line number can come from `y/a.txt`.
To verify the file and line together, put the two paths in `check`.
Give each expectation its own checked path.

```json
{
  "name": "missing name",
  "check": ["y/a.txt", "y/b.txt"],
  "files": [
    { "path": "y/a.txt", "text": "ONE\nTWO\n" },
    { "path": "y/b.txt", "text": "ONE\n" }
  ],
  "expect": [
    { "path": "y/a.txt", "rule": "omnicaliber/name-sets", "lines": [2] },
    { "path": "y/b.txt", "rule": "omnicaliber/name-sets", "lines": [] }
  ]
}
```

### Test a missing link

To test a missing link, enable `omnicaliber/references-exist`.
Set `"project": "project.json"` in the configuration.
Save this project file beside the configuration.

```json
{
  "projects": [{ "name": "docs", "root": ".", "revision": "local" }]
}
```

Add this case to `cases` in your suite.

```json
{
  "name": "missing link target",
  "check": ["a.md"],
  "rules": ["omnicaliber/references-exist"],
  "files": [{ "path": "a.md", "text": "See [documentation](disk.md)" }],
  "expect": [{ "rule": "omnicaliber/references-exist", "lines": [1] }]
}
```

Run `omnicaliber test suite.json`.
The case passes even if the checkout contains `disk.md`.
For a valid link, add `{ "path": "disk.md", "text": "# Guide" }` to `files`.
Set `lines` to `[]`.
The rule reads headings from the fixtures when the project enables heading checks.
Use case-level `text` or `fixture` without `files` to check links against the checkout.

### Repeat a model check

For model rules, run `omnicaliber test suite.json --fresh-trials 3 --budget prices.json5` only after approving repeated charges.
Set `budget_usd` for the whole run.
Each round bypasses the host cache.
Add `"score_threshold": 0.8` to a glossary expectation to count scores meeting that cutoff.
Compare false alarms and misses against judged samples.
Check failures, abstentions and budget skips before trusting a low error count.

### Compare score cutoffs offline

The glossary in `examples/docs/trials/policy.json` distinguishes the app Orbit from planetary orbits.
Each case asks one question about one sentence.
Run the first command only after approving the charges and checking the example prices.
Set `OPENROUTER_API_KEY` in your shell.

```sh
omnicaliber test examples/docs/trials/suite.json --budget examples/budget.json5 \
  --fresh-trials 3 --trial-json --ledger-json > trials.json
python3 examples/docs/trials/sweep.py trials.json \
  omnicaliber/ubiquitous-language-decision-model terminology --configured 0.8 0.5 0.95
```

Check the test exit code before running Python.
A mismatch can still produce useful scores.
The CLI writes test failures to standard error.

To preview three rounds without model requests, run this command before the paid test.

```sh
omnicaliber test examples/docs/trials/suite.json --budget examples/budget.json5 \
  --fresh-trials 3 --plan
```

The CLI shows each round and compares the sum with one spending limit.
Budgeted tests now print a short cost summary on standard error.
Use `--ledger-json` for the full ledger on standard output.
With both JSON options, read the scores from the `trials` field.
The Python script reads this field and ignores the cost data.
It also accepts the array from `--trial-json` alone.

For each round, `--trial-json` writes one row per expectation with `lines` or `findings`.
If the only expectation is `out_of_scope`, the test can pass with exit code 0 and an empty array (`[]`).
Check that the array contains the cases and rules that you want to measure.

Each JSON row gives the case, rule, round, expected label, outcome, decision count and scores.

For batched reviews, inspect each entry in `decisions`.
Its `answers` list pairs each question with a score.
Match `request_id` to the ledger for that run.
For a single glossary or Unslop sentence, `target` gives the document word count and a byte range in extracted prose.
The end offset is exclusive.
Other decisions have a null `target`.

For a glossary batch, `target` is null.
Use the question ID in `targets` to find the byte range for each answer.

The Python script compares cutoffs without calling the model.
Pass the policy threshold with `--configured` to check that it reproduces each judged outcome.

It counts each judged round once and lists excluded rounds by reason.
Precision and recall use judged rounds only.
The denominator for `share_of_all_positives` also includes excluded rounds labeled as violations.
A zero denominator gives `null`.

The script rejects judgments with multiple decisions or questions.
Use a single target per case because a rule label covers the whole case.
Repeated rounds measure variation on these examples. Use separate cases to evaluate a new cutoff.

### Preview configured references

Run `omnicaliber reference preview post.md --project project.json` to inspect configured matches.
The JSON shows each match, its line and byte column, and how the captured identifier resolves.
A missing target still gives exit 0. Use `omnicaliber check` with
`omnicaliber/references-exist` enabled to validate targets.
If extraction is incomplete, the CLI exits with code 2. Read `errors` alongside any matches.

### Test an exemption and a severity level

Use CLI 0.12.0 or later.

Save this configuration as `omnicaliber.json`.

```json
{
  "rules": { "omnicaliber/no-em-dash": { "severity": "error" } },
  "overrides": [
    { "files": ["transcripts/*.md"], "rules": { "omnicaliber/no-em-dash": { "enabled": false } } }
  ]
}
```

Save this suite as `suite.json` and run `omnicaliber test suite.json`.

```json
{
  "config": "omnicaliber.json",
  "cases": [
    {
      "name": "article",
      "path": "articles/a.md",
      "text": "Hello — world",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "findings": [{ "line": 1, "severity": "error" }] }]
    },
    {
      "name": "transcript",
      "path": "transcripts/a.md",
      "text": "Hello — world",
      "expect": [{ "rule": "omnicaliber/no-em-dash", "disabled": true }]
    }
  ]
}
```

Both cases pass. Change `error` to `warning` in the configuration. The article now fails on line 1.
Remove the override. The transcript also fails. Only an explicit exemption for a known rule passes that test.

Use one assertion per rule.
Repeat each line and level pair as often as it occurs. Order has no effect.

### Check which files a rule covers

Suppose only numbered decision records need a Decision section.
Put the rule and its options in the override for `adrs/[0-9][0-9][0-9][0-9]-*.md`.
Use this expectation for `adrs/README.md`.

```json
{ "rule": "omnicaliber/required-sections", "out_of_scope": true }
```

The rule must be known and have no entry for that path after defaults and overrides apply.
Use `disabled: true` for an explicit exemption.
Use `lines: []` for a numbered record that passes the check.
A skipped check satisfies none of these assertions.

From the repository root, run `omnicaliber test examples/adr-scope-suite.json`.
Both files have a Decision section.
Change the pattern in `examples/adr-scope.json` to `adrs/*.md` and run the suite again.
The index now fails because the rule applies to it.

### Test a worker failure

Use CLI 0.12.0 or later.

Suppose `team/check` reports `bad-header: missing title` for an article without a title.
Add `"stop": {"rule":"team/check","status":"failed","reason_contains":"bad-header"}` to the article case.
Keep the finding expectation. Both assertions must pass. Supply the title and the failure assertion fails.

Use a stable error token or a distinctive part of the reason. The match is case-sensitive.
For a named target, include both `input` and `target`. Use `inconclusive` for insufficient evidence.
For a [collection error](/how-to/python-rule/#test-an-incomplete-comparison), use `incomplete` and name the set and member.
See [comparison errors](/how-to/python-rule/#when-every-file-loads) for cases where every file loads.

The command shows the error even when the case passes. Any unexpected error fails the case.

### Test both sides of a comparison

Suppose both sides of the first `omnicaliber/name-sets` comparison require a match for `(version)`.
Use a nonempty array under `stop` to check both errors in one project case.

```json
{
  "name": "both selectors miss",
  "check": ["a.md"],
  "rules": ["omnicaliber/name-sets"],
  "files": [
    { "path": "a.md", "text": "other-hook" },
    { "path": "b.md", "text": "other-hook" }
  ],
  "stop": [
    { "rule": "omnicaliber/name-sets", "status": "failed", "reason_contains": "comparisons[0].left" },
    { "rule": "omnicaliber/name-sets", "status": "failed", "reason_contains": "comparisons[0].right" }
  ]
}
```

Run `omnicaliber test --verbose suite.json` with the case in your suite.
To inspect an error, temporarily change one fragment to a string that cannot match.
Read the unexpected error and use the lowercase status in `stop`.
Choose a fragment that distinguishes the selector. Both errors contain `require_match selected 0 names`.

Each entry must match a separate error in any order. Two left errors leave the right entry unmatched.
Keep `expect` to check findings in the same case. Plugin suites accept one `stop` object.

## Read one resource with a worker

Select a trusted worker by its plugin ID and export name.
The command runs the configured program with your permissions.
Use an HTTP or HTTPS URL without credentials, a query or a fragment.

```sh
omnicaliber plugin read-source --config policy.json tracker/ticket https://example.org/tickets/42
```

The command prints the resource ID, scope, artifacts and errors as JSON.
It exits with status 2 if the worker reports incomplete coverage or fails.
It does not run lint rules.
To save the files and check them, follow the [ticket example](/how-to/remote-content/#use-a-source-worker-for-another-service).

To inspect a collection, add `--enumerate` and supply the collection URL.
The plugin must list the fetcher in `enumerators`.
This command prints the inventory and leaves deferred resources for the batch command.

## Read a compact preview

Use `--summary` to get one JSON object on standard output.
Remove it for the full report.

```sh
omnicaliber plugin preview-view api python --config roles.json --summary
omnicaliber check --plan --budget budget.json5 --summary .
omnicaliber pack try adr@1 --records decisions --section "Decision Outcome" --summary
```

- In `roles.json`, select the binding under `semantic_views` and the role under its `roles`.
  Compare each value with the quoted source at the given line and byte column.
- Check the request count, estimated cost and budget.
  If `partial` is true, the priced requests cover only part of the work.
- Check each decision path for a matching heading or a missing section.
  Add `--full-excerpts` to read the full text of each selected section.

```sh
omnicaliber test suite.json --case dash --budget budget.json5 --plan --summary
omnicaliber pack try adr@1 --records decisions --section "Decision Outcome" --text
```

For `test`, `--summary` requires `--plan` and a budget.
The plan lists exact names in `cases` and estimates in `rounds`.
Check `summary.estimated_requests`, `summary.estimated_usd` and `summary.budget_usd`.
If `summary.partial` is true, totals can be null.
Use `priced_requests` and `priced_estimated_usd` only as subtotals.
Inspect `missing_prices`, `unpriced_worker_rules`, `conditional_stages` and standard error.

Planning can start local workers. It skips assertions and host model calls.
A failed fixture gives exit code 2. Other estimates can still appear.

Remove `--plan --summary` to run assertions. This can start paid requests.
[Try an exemption](/how-to/configure-rules/#test-an-exemption-before-a-full-run) to see a failed assertion and its correction.

For `pack try`, `--text` sends findings to standard output and coverage to standard error.
Exit code 1 indicates findings. Exit code 2 indicates an incomplete check or an error.
Remove `--text` for the JSON report. You cannot combine `--text` and `--summary`.
[Preview a pack](/how-to/install/#preview-the-rules-as-text) before you save its configuration.

## Inspect a semantic view

Run a trusted provider on one configured role with `plugin preview-view BINDING ROLE [--config FILE]`.
Try the [route example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#inspect-a-collector-before-writing-a-comparison) in `examples/file-sets`.

```sh
printf '# endpoint PUT /users\n' > server.py
omnicaliber plugin preview-view api python --config roles.json
```

The command runs collection without comparison. JSON lists the provider, role, member paths, occurrences and byte spans.
Exit 0 includes a complete result with no occurrences.
On exit 2, inspect both the top-level errors and each member's errors.
Partial results retain valid occurrences. Configuration errors go to standard error.

## Find a case and inspect declarations

For CLI 0.24.0, install the matching Python worker.
Get the examples from the same tag and open the file-set directory.

```sh
git clone --branch v0.24.0 --depth 1 https://github.com/omnicaliber/omnicaliber.git
cd omnicaliber/examples/file-sets
```

Run these commands in `examples/file-sets`.

```sh
omnicaliber plugin test-suite --list rules.cases.json
omnicaliber plugin test-suite --case "changed label" rules.cases.json
omnicaliber plugin preview-declarations actions.ts
```

`--list` checks the suite structure without reading fixtures or starting workers.
A missing fixture can still cause a case to fail with exit code 1.
For a unique name that does not start with `@`, you can use the name alone.
A missing or ambiguous name gives exit code 2. Use `--list` and `--case` in separate commands.

For duplicate names or names starting with `@`, copy a whole line from `--list` into `--case`.
Keep the suite paths in the same order. Leave escapes like `%20` intact.

```sh
omnicaliber plugin test-suite --case @1.7::rules.cases.json::project/action-parity::changed%20label rules.cases.json
```

The preview reads the named file directly, even when directory checks exclude it.
Use `--config FILE` to select the configuration that supplies the declaration provider.

The JSON contains `facts` and `locations`. A complete result gives exit code 0 even with no declarations.
A parse error gives exit code 2. Check `facts.errors` and any declarations the parser recovered.
Use a part's `id` or `key_id` in `locations` to find the byte range of its value or key.

## Reuse workers between test cases

By default, `omnicaliber plugin test-suite` starts separate workers for each case.
To reuse a process, put `"reuse_workers": ["phrases"]` beside `config` as in the
[example suite](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/phrases.cases.json).
Use the process plugin ID from your configuration.
An unknown ID or a component causes exit code 2.

List a plugin only if all its exports handle each request independently.
For example, two cases can supply different text for the same path.
A worker that caches text by path can return the first case's text for the second case.

The CLI discards the workers after a failed assertion, cancellation or incomplete check.
Fix checks and separate suites always start new workers.

For `omnicaliber test`, put the same `reuse_workers` list beside `config` in the project suite.
Worker reuse does not change which rules run.
The CLI starts new processes for plugins outside the list.

## Inspect a rule's dependencies

Use `--dependency-report` to list the files the host associated with a check.
The report includes files even when the rule found nothing.

```sh
omnicaliber check --dependency-report deps.json --dependency-rule blog/internal-links --dependency-target post.md post.md index.md
```

Both documents still run. The report shows only the named rule on `post.md`.
For a file-set rule, a matching member selects the whole comparison.
Use the exact path from the run. Omit either filter to see more checks.

Choose a new file for each report. Use a `.json` suffix for JSON or another suffix for text.
The report requires a single check without `--plan` or `--watch`.

Look for `baseline_content` to see which implementation files can reopen an accepted finding.
A `fallback` means the rule omitted its own list, so every helper declared in the plugin counts.
The host cannot see files that a worker reads privately.
That is why `worker_reads` stays unknown even when the check completes.

## Save and compare runs

`--save-run FILE` writes an unfiltered JSON report in addition to the usual output.
It includes accepted findings and findings below the confidence threshold.

Both `--save-run` and `--rule-coverage` require a single check.
Neither works with `--watch` or `--plan`.

With version 0.8.0, omit `check` in the first two commands.
Both versions accept the `run-diff` example below.

```sh
omnicaliber check --save-run before.json document.md
# Edit document.md.
omnicaliber check --save-run after.json document.md
omnicaliber run-diff before.json after.json
```

`run-diff` reads the two saved reports without running the checks again.
Ordinary `--output-format json` reports lack the data for this comparison.
The text report skips unchanged coverage and explains uncertain findings.
For example, if a check failed, a missing finding alone cannot confirm a fix.

A clean gate means the checks that ran found no blocking findings.
If the second check omitted `document.md`, repeat it with that file and `--save-run`.
For `omnicaliber/link-text-matches-destination`, adding both destination files cannot confirm a label correction.
The saved link lookup verifies that a target exists. It cannot verify the label.

CLI 0.13.0 gives instructions for uncertain findings in the text report and the JSON `reason` field.
For example, if the CLI version changed, run both checks again with the same version and policy.

In 0.11.0, a document worker can [declare its dependencies](/how-to/python-rule/#compare-saved-findings).
If both checks completed under the same policy and the declared values match, a missing finding can count as resolved.
An unknown or changed dependency leaves the result uncertain.

With 0.12.0, you can [verify a file-set repair](/how-to/pre-commit/#verify-a-file-set-repair) by checking one changed member.
The worker must compare the same members under the same policy with known dependencies.
Removing a member leaves the result uncertain.

In 0.10.0, editing one term can move a second finding on the same line without making it new.
If several findings have identical excerpts, the comparison can remain uncertain.
Use `run-diff OLD NEW --output-format json` for a JSON comparison.

Exit code 0 means the comparison succeeded. Check both command outcomes
and completion states because either saved run can have failed or stopped early.
A missing, invalid or incompatible report gives exit code 2.

## URL check progress

The CLI writes a line
to standard error every five seconds while URL checks are pending.

```text
URL checks: 12 completed, 3 pending
```

The counts start over on each watch cycle. Progress can appear even when the
report stays the same. JSON and SARIF on standard output stay separate from
these lines. Use `--quiet` or `--min-severity error` to hide progress and
findings below error severity.

CLI 0.14.0 hides routine rule skips by default. To try the example, put this
configuration in `omnicaliber.json` in the directory with your files.

```json
{"rules": {"omnicaliber/heading-increment": {}}}
```

The first command shows heading warnings in Markdown.
The second command shows why the rule skipped the file.
The third command gives counts for each rule.

```sh
omnicaliber check --rule omnicaliber/heading-increment readme.md data.json
omnicaliber check --verbose --rule omnicaliber/heading-increment readme.md data.json
omnicaliber check --rule-coverage --rule omnicaliber/heading-increment readme.md data.json
```

With CLI 0.19.0 or later, each command also warns that no content rule applies to `data.json`.
The CLI shows this warning for files you specify, even with `--quiet`.
Make sure that the file patterns in your overrides are correct.
Enable a rule for the file format if necessary.
The warning does not change the exit code.

Use `--quiet --verbose` to see all skipped rules and only error findings.
The CLI still shows errors and identifies text it could not check.

## Select a rule across different paths

Suppose an override enables the schema rule only for articles.
Use this command to check articles and skip the settings file.

```sh
omnicaliber check --rule omnicaliber/front-matter-schema --selection configured post.md .claude/settings.json
```

The default, `--selection strict`, fails because the settings file omits the rule.
Use `--selection` only with `--rule`. With `configured`, the
CLI exits 2 if any named rule has no eligible input. This also applies in
strict mode, even when `--force-exclude` removes all the files.
A named member can still satisfy a file-set rule.
Use `--verbose` to see which paths the CLI skipped.

To see why the settings file skipped the rule, run
`omnicaliber rule explain omnicaliber/front-matter-schema --for post.md .claude/settings.json`.
The JSON shows where options came from. It cannot tell you whether the rule
ran. Use `check --rule-coverage` for that.

## Share a cache across Git worktrees

Set `cache.scope` in `omnicaliber.json5`. Keep your existing rules.

```json
{
  "cache": { "scope": "repository" },
  "rules": {}
}
```

Run the same command in each trusted worktree.

```sh
omnicaliber check --verbose README.md
```

A later run can reuse extracted views, model decisions, URL checks and
GitHub issue observations. The first process can exit before the next
starts. Compare the view hits in the verbose output. Edited inputs still
need a fresh extraction.

Only share between agents allowed to read and write each other's data.
Use the same provider settings and GitHub permissions. Anyone with
access to the shared directory can read cached text and change results.

The default scope is `worktree`. For one run, use `--worktree-cache team`
to share under the label `team` or `--cache-dir .omnicaliber-cache`
to keep storage local. Repository scope uses the label `default`.
A directory set through `OMNICALIBER_CACHE_DIR` also overrides project policy.

Add `--worker-cache-scope development` to let document workers share
values for the same project. Omit it to keep worker storage disabled.
If two workers request the same missing value, one can wait up to one second for the other.
Both workers can fetch the value if the wait ends before the first worker saves it.

With an explicit cache directory, supply both `--worker-cache DIR` and `--worker-cache-scope LABEL` to enable worker storage.
Use a private directory for worker data.
Omit both worker options to use `--no-cache` for an independent run.

## Semantic view cache results

Use `check --verbose` twice with the same file and cache directory.
On the second check, the CLI can use complete collections from the first check.
The CLI reads the current files and does each comparison again.
A change to one member can give one miss and hits for the other members.

| Observation                                                                       | Meaning                                                          |
| --------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| `collection.semantic_view.reused` in JSON output                                  | A second consumer used the same collection during this check.    |
| `semantic_view` with outcome `hit` in [cache diagnostics](#diagnose-a-cache-miss) | The CLI used a collection from the view cache.                   |
| `store` with outcome `incomplete`                                                 | The CLI kept valid facts for this check only.                    |
| `store` with outcome `unverified_dependencies`                                    | The provider gave no declaration or specified an external input. |

Use `--no-cache` for a fresh check.
The rules can still share a collection during this check.
The CLI needs no worker cache grant to keep semantic views.

## Diagnose a cache miss

Use CLI 0.13.0 or later.

Use one file and change one input between checks. This example uses a
local rule and makes no model requests. Run it in a shell with OpenSSL.

```sh
study=$(mktemp -d)
cd "$study" || exit 1
openssl rand -out salt 32
printf '%s\n' '{"rules":{"omnicaliber/no-em-dash":{}}}' > omnicaliber.json
printf '%s\n' 'Read this sentence.' > note.md
omnicaliber check --rule omnicaliber/no-em-dash --trace-salt salt \
  --cache-diagnostics before.json note.md
printf '%s\n' 'Read **this** sentence.' > note.md
omnicaliber check --rule omnicaliber/no-em-dash --trace-salt salt \
  --cache-diagnostics after.json note.md
cat before.json after.json
```

Find the `markdown` view in each report's `events` array.
Compare `inputs.source`. The fingerprints differ even though the words stayed the same.
Repeat the second check with a new output name. Expect a view hit.

To investigate a model rule, use your usual configuration and budget.
Both checks can cost money. Keep the file name, directory, cache and salt
the same. Use a new salt for each experiment. Keep reports and salts private.

Read `route` for the rules that share a view. Match a `decision` to its
`lookup` and `attempt` events by `id`. A `shared_hit` can point to another
request through `origin`. A view miss with a decision hit needs no new
provider call for that request. If `context` changed, inspect the text
your rule sends with the candidate.

An `absent` entry has no recorded cause. Matching fingerprints alone cannot prove that a cache entry survived.
Use request IDs only within one report. Across reports, match decisions by rule and artifact fingerprint.
If several candidates match, isolate one candidate before repeating the experiment.

### Trace rule evaluations across files

Add `--cache-diagnostics` and `--trace-salt` to each check.
Use a new report name each time. Keep the same salt and input names.
For example, continue in the directory from the previous example.

```sh
printf '%s\n' 'Another sentence.' > other.md
omnicaliber check --trace-salt salt --cache-diagnostics first.json note.md other.md
printf '%s\n' 'An edit.' > other.md
omnicaliber check --trace-salt salt --cache-diagnostics second.json note.md other.md
```

In version 2 reports, match each `evaluation` by `artifact` and `step`.
Only one `inputs.source` value changes here.
Check `inputs.policy` for rule changes and `result` for changes to findings.
If `complete` is false, the trace cannot establish reuse.

An `answer` event identifies a model result by its fingerprint.
A `price` event gives the reported or estimated cost in USD when available.
Reports can contain prices even when you omit the accounting report.

## Watch mode

`omnicaliber check --watch docs` checks the files in `docs` and runs the checks again
when an input or the configuration changes. The CLI selects files in directories
and glob patterns only at the start. To include new input files, start the command again.

The CLI also monitors the project file and the targets of links that built-in rules check.
For example, if you add a missing file, `omnicaliber/references-exist` checks
the link to it again. The CLI also checks files again when the target of a `sync` or
`sync-consistency` directive changes.

Some rules depend on files that the CLI cannot monitor. For worker rules,
file-set rules and rules that check project relationships, the CLI checks all
inputs again after 30 seconds without a change. The CLI does the same when
it uses a format adapter.

If the CLI cannot monitor a linked path, it gives a warning and uses the same
interval. Use `--watch-refresh-seconds` to change the interval.

The CLI shows the report for a timed check only if the report changes.
If you use `--no-cache` or a cache entry expires, the CLI can repeat a paid
model request even when the report stays the same.

An incomplete directory or glob search prevents watch mode from starting.
It also prevents the CLI from writing a baseline. Correct the search error and start the command again.

An error in a file does not stop watch mode. After you correct the file, the CLI
checks it again. Ctrl+C stops watch mode with exit code 0.

## Check a proposal against a contract

The sample proposal promises phone support at all hours.
The contract limits phone support to business hours. Only email support is available at all hours.

Run this command from the repository root to estimate the cost of selecting sentences.
It makes no network requests. The estimate excludes the cost of comparing claims with the contract.

```sh
omnicaliber check examples/approved-source/proposal.md \
  --config examples/approved-source/policy.json \
  --budget examples/verification-budget.json --plan
```

For a paid check, review the model prices and spending limit in the budget file.
Set `OPENROUTER_API_KEY` and replace `--plan` with `--output-format json`.
The check sends document text to OpenRouter.

Inspect `artifacts[].document_reviews` for evidence and unresolved claims.
Exit code 0 does not mean the contract supports every claim.
Keep the report private because it includes text from the contract.

To check your own files, set `options.scope` and `options.references` in the policy.
Use paths relative to the repository root for the references.
Pass the proposal as the input file.

## Troubleshoot a decision request

If `check` or `test` reports `OpenRouter HTTP 400 Bad Request`, check
`decisions.model` in the configuration file. For example, compare the full
identifier `typesafe/jev-latest` with the provider's catalog for the Decisions API.
Other request parameters can also cause this error.

For HTTP 401 or 403, check the API key and its permissions.
For HTTP 429, wait or decrease `decisions.concurrency`.
For HTTP 5xx, check the service status before you try again.

## Cost estimate

`--plan` estimates model costs. The host makes no model requests.
Command workers can read files, write files and use the network with your permissions.
Run estimates only with commands you trust. Use `--sandbox-only` to reject command plugins.

Estimates run deterministic workers and prepare inputs for worker rules that need a model.
The cost of those rules stays unknown.

The estimate requires `--budget`, which gives the path of a JSON5 file. The file gives the price
of each model and the source of that price:

```sh
omnicaliber check --plan --budget budget.json5 .
```

Add `--estimate-reuse-from HEAD` to estimate savings if you could reuse results for files unchanged since that commit.
The report still shows the full cost. You cannot combine `--plan` with `--baseline`.

The plan compares first attempts with the limit before cache lookup.
Read `summary` in the JSON output and check `conditional_stages` for possible extra requests.
An estimate above the limit produces a warning and can still exit 0.
Check `summary.partial` before you use the estimate.
After execution, compare the estimate with reported charges on standard error.

The optional `budget_usd` field in the file sets a spending limit for one run.
The CLI uses estimates to decide whether to send each request. Actual
charges can exceed the limit.

The repository has an
[example of a budget file](https://github.com/omnicaliber/omnicaliber/blob/main/examples/budget.json5).

With CLI 0.19.0 or later, `check --budget` shows the request count and cost on standard error.
This summary excludes `--plan` and `--watch` runs.
You also get this summary with `--quiet` or `--verbose`.

Each retry counts as a request. Cache hits do not count.
The CLI also excludes requests that the budget prevents it from sending.
If the provider omits a charge, the CLI uses an estimate and marks the charge as unknown.

Use `--accounting-report` to save the details of each attempt, even if a rule fails.

```sh
omnicaliber check --budget budget.json5 --accounting-report costs.json docs
```

### Sentence selection counts

For [glossary checks](/how-to/configure-rules/#limit-a-glossary-check-to-specific-terms) and [Unslop](/how-to/configure-rules/#select-unslop-questions-for-release-notes),
the plan and accounting report include `selections`.
Each record identifies the input in `context.artifact` and the rule in `context.rule_id`.

- `selected` counts sentences chosen before cache lookup and budget checks.
- `excluded` counts sentences outside the filter. They can still supply context.
- `suppressed` counts sentences removed from both judgment and context.
- `filtered` indicates a substring filter or a restriction on the enabled detectors.
- `context_kind` identifies the evidence scope.
  Glossary checks use `document` or `window`. Unslop uses `sentence` or `paragraph`.
- `context_radius` gives the number of neighbors per side for a window. Other scopes report `null`.
- `question_counts` shows how often the rule selected each enabled question.
  Several questions about the same sentence can share one request.

For example, a cached judgment counts toward `selected` and adds no paid request.
Check `entries` for attempts and `budget_skipped` for refusals.
A plan with no matches tells you nothing about the excluded sentences.

## Text output

The CLI writes each finding on one line, followed by the text that caused it. It
changes some of this text to make the output safe to read:

- **Control characters.** The CLI shows them as escapes, such as `\n` and `\u{1b}`.
- **Long text.** If the text that caused a finding has more than 640 characters, the
  CLI shows the first 512 and the last 128. Between them, it writes the number of
  characters that it removed, such as `[characters left out: 361]`. `--verbose`
  shows all the text.
- **Failure messages.** These messages can have more than one line. The CLI adds two
  spaces before each subsequent line.

JSON and SARIF reports contain the full text without these changes.

## Command status in reports

A JSON or SARIF report tells you if the command failed. Thus a program that reads
only the report can find a failure that is not in the results for a file.

Some failures prevent a report. For example, the CLI writes no report if the
configuration is incorrect. Always read the exit code also.

| Information                          | JSON                    | SARIF                                                          |
| ------------------------------------ | ----------------------- | -------------------------------------------------------------- |
| Status of the command                | `command.outcome`       | `executionSuccessful`                                          |
| Conditions that apply to the command | `command.notifications` | `toolConfigurationNotifications`, `toolExecutionNotifications` |

The value of `command.outcome` is `failed` or `succeeded`. Error findings alone do
not change it to `failed`. Each notification has a `kind`:

- `no_applicable_rule` gives the `path` of a named file that no content rule checked.
  This warning leaves a successful command and its exit code unchanged.
- `unmatched_override`: A pattern in `overrides` matches no eligible project path.
- `skipped_symlink` gives the `path` and `reason` for each link skipped during
  directory or glob discovery. Text counts links with unchecked targets.
  Use `--verbose` to list all skipped links or `--error-on skipped-symlink`
  to exit 2 even when another path reached the same file. To check a linked
  file, pass its path directly.
- `discovery_error` names a path the CLI could not read during a directory or glob
  search or a configured path that failed the comparison audit.
  The report still includes findings from readable files. The CLI exits 2.
- `interrupted`: Ctrl+C stopped the command.
- `baseline_not_generated`: The CLI could not make the baseline.

The CLI writes the baseline file after the report. If it cannot write the file, the
report does not show the failure. Standard error and the exit code show it. Reports from watch mode do not
contain `command`.

### Read a JSON report in CI

A dashboard that checks only `completion` and `gate` can show a failed scan as
clean. Save the exit code before you read the report. For a single check, treat
exit 2 or `command.outcome` of `failed` as a command failure. Exit 1 means the
command succeeded and findings block the change.

Try these commands in an empty directory on a system with symbolic links.
The quotes around the glob let the CLI find the broken link.

```sh
echo "{rules: {'omnicaliber/max-lines': {severity: 'error', options: {max: 1}}}}" > omnicaliber.json5
echo ok > clean.md
ln -s missing.md link.md

exit_code=0
omnicaliber check --output-format json --error-on skipped-symlink '*.md' > links.json || exit_code=$?
echo "$exit_code"

exit_code=0
printf 'clean.md\0missing.md\0' | omnicaliber check --output-format json --files-from - --null > files.json || exit_code=$?
echo "$exit_code"

printf 'one\ntwo\n' > long.md
exit_code=0
omnicaliber check --output-format json long.md > lines.json || exit_code=$?
echo "$exit_code"
```

| Report       | Exit | `command.outcome` | `completion` | `gate`     |
| ------------ | ---- | ----------------- | ------------ | ---------- |
| `links.json` | 2    | `failed`          | `complete`   | `clean`    |
| `files.json` | 2    | `failed`          | `partial`    | `error`    |
| `lines.json` | 1    | `succeeded`       | `complete`   | `findings` |

Use `jq` to read the reason for each failure and keep findings from every
file, even on exit 2.

```sh
jq '{outcome: .command.outcome,
     notifications: [.command.notifications[] | {level, kind, message}],
     files: [.artifacts[] | {path, failures, outcomes, findings}]}' links.json files.json lines.json
```

In `links.json`, discovery skipped `link.md` before the checks ran. The only
file left to check, `clean.md`, passed. That explains the clean gate. The
`skipped_symlink` error in `command.notifications` explains exit 2.

In `files.json`, the input list explicitly named `missing.md`. The CLI tried
to check it, so evaluation is partial and the gate reports an error. Look in
that file's `failures` even if the command has no notifications.

A worker can report an `inconclusive` result when it has insufficient evidence.
The entry in `outcomes` gives the target and the reason.
The corresponding entry in `failures` has the same `status`.
If the worker also reports an invalid target, the CLI adds a separate
failure with status `failed`. The report keeps the valid findings.

For a single check, mark the scan as failed if the report is missing,
invalid or lacks `command`. Show the exit code and standard error. For
example, `omnicaliber check --config missing.json --output-format json clean.md`
exits 2 before it writes a report.
SDK, browser, MCP and watch reports can omit `command`. In that case the
command status is unknown. See the
[command outcome contract](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/cli.md#command-outcome).
