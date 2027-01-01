---
documentation-type: reference
title: Configuration
description: Configuration files, rule selection, structured records, suppression comments, and em dash settings.
---

The command-line interface, or CLI, accepts JSON and JSON5 configuration files.

## File selection

| Input                                      | Behavior                                                    |
| ------------------------------------------ | ----------------------------------------------------------- |
| `--config PATH`                            | The CLI uses the specified file.                            |
| `omnicaliber.json` or `omnicaliber.json5`  | The CLI uses the nearest file if no explicit path is given. |
| The two default filenames in one directory | The CLI fails unless `--config` selects a file.             |
| No default configuration file              | The CLI uses its default rules and writes a message.        |
| Missing or invalid explicit file           | The CLI gives an error.                                     |

The CLI looks for a default filename in the current directory. Then it looks in
each parent directory, up to the root of the Git work tree. Outside a Git work
tree, the CLI looks only in the current directory. Paths and patterns in the
file are relative to the directory that contains the file.

On macOS and Linux, the CLI uses a file from a parent directory only if one user
owns the file and all the directories. If the owners are different, the CLI gives
an error. Use `--config` to select the file.

The default `.env` file is in the current directory.

Files with the `.json5` extension accept comments, trailing commas, and unquoted
keys. Other configuration files must use JSON syntax.

## Cache settings

By default, `omnicaliber check` saves extracted views in `.omnicaliber-cache/views` under the current directory.
These files can contain readable source text.
For model checks, the CLI also saves decisions in `.omnicaliber-cache/decisions.sqlite3`.
The CLI applies the current rules when it reports findings.

- `--cache-dir DIR` selects the directory. It takes precedence over `OMNICALIBER_CACHE_DIR`.
- `--cache-ttl-seconds SECONDS` sets the maximum age of views and decisions. The default is 14 days.
- `--cache-namespace NAME` selects a separate set of views and decisions. The default is `default`. This option overrides `OMNICALIBER_CACHE_NAMESPACE`.
- `--no-cache` skips cache reads and writes. A provider can charge again for a repeated request.

URL checks and GitHub issue checks have separate time limits.
See [how to check local reuse](/how-to/check-local-files/#check-local-reuse) and
[how to reuse model decisions in GitHub Actions](/how-to/github-cache/).

### Git worktrees

The optional `cache.scope` setting applies to the native `check` command.
The default value, `worktree`, keeps the cache in the current directory.
The value `repository` selects storage in the common Git directory.
An explicit cache directory overrides either value.
Only share data between trusted worktrees with the same access permissions.
See [how to share a cache across Git worktrees](/reference/command-line/#share-a-cache-across-git-worktrees).

### Remote cache

In `omnicaliber.json5`, set `cache.remote` to your cache name.
Replace `docs-route-1` with that name and keep your existing rules.
Omit `cache.scope`.

```json
{
  "cache": { "remote": "docs-route-1" },
  "rules": { "omnicaliber/no-em-dash": {} }
}
```

The host selects the adapter. Keep credentials and server addresses outside the project.
Use the adapter only for trusted projects.
Each cache reader must have permission to read all source files that contribute to the cache.

For one read-only check, replace the example path with the absolute path to your adapter.
Run the command from the project root.

```sh
OMNICALIBER_CACHE_ADAPTER="/opt/omnicaliber/cache" \
OMNICALIBER_CACHE_PUBLISH=0 \
omnicaliber check README.md
```

The adapter must accept the cache name.
The CLI uses temporary storage and skips the worktree cache.
By default, the CLI only reads shared results.
Set `OMNICALIBER_CACHE_PUBLISH=1` only on hosts with permission to publish results.

These options take precedence over `cache.remote`. In each case, the CLI skips the adapter.

- `--plan` and `--no-cache` skip cache reads and writes.
- `--cache-dir DIR` or `OMNICALIBER_CACHE_DIR` selects a local directory.
- `--worktree-cache LABEL` selects the repository cache. You cannot combine this option with an explicit cache directory.

#### Upgrade a cache adapter for 0.22.0

Update the adapter before running a paid check with publication enabled.
The CLI now discards adapter stderr.
An adapter that reports counts only on stderr can store results and still fail the check after you pay.

When `publish NAME DIR` succeeds, exit 0 and write one JSON object to stdout.
For an empty batch, return both counts as zero.

```json
{ "inserted": 0, "existing": 0 }
```

Report new entries in `inserted` and entries the cache kept in `existing`.
Both counts and their sum must fit in an unsigned 64-bit integer.
Omit all other fields.
A missing or invalid receipt makes the CLI exit 2.

For access checks, support `probe-reader NAME DIR` and `probe-publisher NAME DIR`.
The CLI supplies the cache name and a fresh staging directory.
On success, exit 0 and write only `allowed` followed by a line feed to stdout.
Exit 10 for denied access or a scope mismatch and 11 for connection failures.

#### Check remote access

Set `OMNICALIBER_CACHE_ADAPTER` to the absolute path of your adapter.
Use `reader` to check read access or `publisher` to check permission to publish.
Only the JSON status `allowed` confirms access.
A cost plan cannot check permissions.

```sh
omnicaliber check --cache-access reader
```

Before a paid run, check the publisher's permission with the same configuration and credentials.

```sh
omnicaliber check --cache-access publisher
```

Stop if the probe fails.
A successful probe checks permission only.
The lookup below skips publication even when the host enables it.

To check stored decisions without model requests, use your budget file and a new report path.

```sh
omnicaliber check --cache-only --budget budget.json5 --accounting-report lookup.json README.md
```

Stop on exit 2.

Read `reason` on stdout even if the CLI could not create the accounting report.
For example, `{"cache_only":"failed","reason":"pull_failed"}` means the CLI could not open the adapter session.
Run the access check with the same grant before you conclude that the server denied access.
On a successful lookup, `reason` is `null`.

The report lists misses and estimated costs by file under `outstanding`.
A cost of `null` means the price is unknown.

Two identical uncached decisions in one file give `misses: 2` and `requests: 1`.
If several files share a request, only the first file in label order includes the request and its cost.
Each file keeps its own miss count.

To test the receipt, choose a file whose lookup reports `cache_only` as `complete`.
Copy your budget file to `zero.json5` and set `budget_usd` to `0`.
Use a positive `per_request` estimate for each model so the budget blocks requests on unexpected misses.

```sh
OMNICALIBER_CACHE_PUBLISH=1 omnicaliber check --require-remote --budget zero.json5 --accounting-report publish.json README.md
```

Use a fresh report path and stop on exit 2.
Check `reader.status` in `publish.json` even when the budget blocked requests.
A value of `failed` means a lookup or reader shutdown failed.
A value of `complete` confirms only that the reader finished successfully.
If the status is missing, treat the outcome as unknown.

Verify that `publication.status` in `publish.json` is `published` before you allow paid requests.

For an approved check with model requests, use `--require-remote` to reject local overrides.

#### Publish results from a partial check

With `OMNICALIBER_CACHE_PUBLISH=1`, an ordinary check can publish valid results and exit 2.
For example, one rule can finish before another exceeds the budget.
The CLI can publish the completed decisions and reusable views.
It skips publication if the reader fails or the check aborts.
A receipt confirms publication only. Check the exit code before you accept the results.

## Editor support

The `$schema` field tells an editor which schema describes the file. An editor
that supports JSON Schema can then complete rule names and show errors. The CLI
does not read the value.

```json
{
  "$schema": "https://www.omnicaliber.com/schemas/omnicaliber.schema.json",
  "rules": {
    "omnicaliber/no-em-dash": { "enabled": true }
  }
}
```

This address gives the newest schema. Thus the schema can contain rules that
your version of the CLI does not have. The CLI gives an error for other fields
that it does not know.

## Check workflow runtime versions

To check runtime versions, configure [workflow pins](/reference/rules/#omnicaliberworkflow-pins).
Run `omnicaliber check .github/workflows` after you change a runtime version.
Checking only the version file does not check the workflows.

Each configured action must appear at least once across the YAML files you check.
Set `"require_match": false` on a pin to allow a subset without that action.
Each matching step still needs its input.

<!-- TODO(release:0.25.0): Breaking change. Verify workflow pin precision and file diagnostics. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for partial versions and required runtime files.
If your release lacks these checks, [build the CLI from main](/how-to/build-cli/).

To make every setup step read the same files, put `24` in `.nvmrc` and `3.14` in `.python-version`.
Save this policy in `omnicaliber.json`.

```json
{
  "rules": {
    "omnicaliber/workflow-pins": {
      "enabled": true,
      "options": {
        "pins": [
          {
            "action": "actions/setup-node",
            "input": "node-version-file",
            "file": ".nvmrc"
          },
          {
            "action": "actions/setup-python",
            "input": "python-version-file",
            "file": ".python-version"
          }
        ]
      }
    }
  }
}
```

Save this workflow as `.github/workflows/runtimes.yml`.

```yaml
on: push
jobs:
  versions:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: actions/setup-node@v6
        with:
          node-version-file: .nvmrc
      - uses: actions/setup-python@v6
        with:
          python-version-file: .python-version
      - run: node --version && python --version
```

A literal overrides the file even when both agree.
Remove the literal and use the configured path exactly.

To allow literals too, change only `input` in each policy.

| Action                 | Require the file                 | Allow a literal or the file |
| ---------------------- | -------------------------------- | --------------------------- |
| `actions/setup-node`   | `"input": "node-version-file"`   | `"input": "node-version"`   |
| `actions/setup-python` | `"input": "python-version-file"` | `"input": "python-version"` |

Node `24.12.0` satisfies `24`. Python `'3.14'` allows any patch on that line.
A job requesting `24` can leave a project pin of `24.12.0`.
Quote two-part versions in YAML so `'3.10'` stays distinct from `'3.1'`.

Other actions require identical numeric versions.
The rule cannot check zero-padded calendar versions like `26.04` or date strings like `2026-04`.

### Before you upgrade

If you use workflow pins, earlier checks required three components and treated Python file inputs alone as missing.
Major and minor lines now count, and both setup actions accept the configured file.

A wrong Node file path used to leave the check incomplete (exit 2).
It now produces a finding (exit 1 at error severity).
Check scripts that distinguish these codes.

If you need an exact release, keep all three components in the project file.
For shared files, switch the policy inputs as shown above and remove literal overrides.
Run `omnicaliber check .github/workflows` and confirm that replacing a required file input with a matching literal fails.

## Excluded files

The `exclude` array contains patterns for files and directories. The CLI does not
check these files when the input is a directory or a pattern.

| Pattern or input               | Behavior                                             |
| ------------------------------ | ---------------------------------------------------- |
| `vendor`                       | The CLI does not check the directory or its content. |
| `**/*.generated.md`            | The CLI does not check files that match.             |
| A pattern that starts with `!` | The CLI gives an error.                              |
| The path of one file           | The CLI checks the file.                             |

Patterns are relative to the directory of the configuration file.

With the `--force-exclude` option, the CLI also ignores excluded files that you
give by name.

## Overrides that match no file

Each item in the `overrides` array has a `files` array of patterns. If you rename
a directory, a pattern can stop matching. The rules in that item then have no
effect.

When the input is a directory that contains the configuration file, the CLI
writes a warning for each item that has such a pattern:

```text
overrides[1] applies to no eligible project path: "old-docs/**" matches no file
```

The number is the position of the item. The first item is 0. The warning also
tells you if the pattern matches only files that the CLI skips.

Put each directory in its own pattern. The CLI does not find an old name in a
pattern such as `{docs,old-docs}/**` if `docs` matches.

The CLI also writes the warning if an item is only for files that Git ignores
and for other files that the CLI skips. To prevent this, give these files by
name together with the directory.

The warning does not change the exit code. With the
`--error-on unmatched-override` option, the exit code is 2.
You cannot use it with `--watch`.
See [discovery warnings](/reference/command-line/#fail-on-discovery-warnings) for focused checks.

JSON and SARIF reports also contain each pattern and the reason. In JSON, read
`command.notifications`. With the option, such a pattern makes the value of
`command.outcome` `failed`. In SARIF, read `toolConfigurationNotifications` and `executionSuccessful`.

## Optional file patterns

In a worker rule, use this entry to compare the main settings with local settings when present.

```json
{"sets": {"settings": {"files": ["settings.json"], "optional_files": ["settings.local.json"]}}}
```

Every pattern in `files` must match. A pattern in `optional_files` can match zero files.
The rule must still read every matching file. Use at least one pattern across the two lists.

## Rule selection

These rules are on by default:

- `omnicaliber/front-matter-truncated-value`
- `omnicaliber/suppression-reason`
- `omnicaliber/unused-suppression`

The `rules` object adds to the default rules. To disable a default rule, set `enabled`
to `false`:

```json
{
  "rules": {
    "omnicaliber/suppression-reason": { "enabled": false }
  }
}
```

Other rules are disabled if they are not in the `rules` object.

If a default rule cannot check a file, the CLI skips the rule.
If you enable `omnicaliber/no-em-dash` for a PDF, DOCX, image, or audio file, an
extractor supplies the text. If the extractor is not available, or if it cannot read a scanned page, the run fails. To
check these files without their text, disable the rule.

Some rules cannot check some types of file. Use `--verbose` to see which
rules the CLI skips and why. If `--rule` selects a rule that cannot check
any of the files, the CLI gives an error.

### Keep the em dash check

Since version 0.16.0, the CLI skips `omnicaliber/no-em-dash` unless you enable it.

To keep the warning from version 0.15.0, add `"omnicaliber/no-em-dash": { "enabled": true }`
to the `rules` object in `omnicaliber.json`. Keep the other settings.
This example keeps the check for repeated sentences.

```json
{
  "rules": {
    "omnicaliber/repeated-sentence": {},
    "omnicaliber/no-em-dash": { "enabled": true }
  }
}
```

If the rule already has an entry, set `enabled` to `true` in that entry.
An empty entry (`{}`) also enables the rule.

For example, put `One &mdash; two.` in `note.md`.
Run `omnicaliber check note.md`. With this configuration, the CLI gives one warning and exit code 0.
With the new defaults alone, it gives no warning and the same exit code.
To get exit code 1 for this finding, set `"severity": "error"` in the rule entry.

`--rule` selects only rules that the configuration or the defaults enable for the file.
If the rule is off, `omnicaliber check --rule omnicaliber/no-em-dash note.md` gives exit code 2.

## Markdown frontmatter

By default, prose rules check only the body of Markdown and MDX files.
In 0.10.0, adding a rule that reads Markdown frontmatter could change which text a prose rule checked.
Review your field selection before upgrading.
To include titles and summaries, add this setting alongside `rules`:

```json
{ "structured": { "front_matter_fields": ["title", "summary"] } }
```

Use the exact names of top-level YAML keys. For example, use `Title` if
your files use a capital T. The CLI reads each selected string once.
Workers and models that receive prose also receive these strings.

A schema check can require fields. A selected value of another type appears as unread.
Malformed frontmatter makes the check incomplete.
Use a [project policy test](/reference/command-line/#test-the-project-policy) to verify the selection.

## Structured records

Some rules check records in JSON, JSONL, YAML, and CSV files. For example,
`omnicaliber/unique-values` finds records that have the same value. The
`structured` object selects the records and their text:

| Setting         | Default | Behavior                                                                                         |
| --------------- | ------- | ------------------------------------------------------------------------------------------------ |
| `records`       | `"$"`   | Selects the records.                                                                             |
| `fields`        | `[]`    | Selects the strings in each record that prose rules check.                                       |
| `record_id`     | None    | Selects the ID that findings show for each record.                                               |
| `require_match` | `false` | If `true`, each file must have a record. Each item in `fields` must find a value in each record. |

A check fails if `fields` selects a value that is not a string. It also fails if
`record_id` does not select one string in each record. An ID must not be empty. Two
records in a file must not have the same ID.

Each item in `fields` must find a value in one or more records of each file. If it
finds no value in all the records, the prose rules fail and the exit code is 2.
Some records can be without the field. If some files do not have the field, use
`overrides` to set `fields` only for the files that have it.

Each selector is a [JSONPath](https://www.rfc-editor.org/rfc/rfc9535) expression.
The `records` selector starts at the root of a JSON or YAML file. In a JSONL file, it
starts at each line. In a CSV file, it starts at each row. The other selectors start
at the record.

By default, a full JSON or YAML file is one record. If the root of the file is a
list, set `records` to `"$[*]"` to make each item a record. For a list below a
`services` key, use `"$.services[*]"`.

For example, two items in `services.yaml` have the same ID:

```yaml
- id: billing
- id: search
- id: billing
```

This configuration in `omnicaliber.json` checks that each ID occurs only one time:

```json
{
  "rules": {},
  "overrides": [
    {
      "files": ["services.yaml"],
      "structured": { "records": "$[*]" },
      "rules": {
        "omnicaliber/unique-values": {
          "options": { "unique": { "key": "$.id" } }
        }
      }
    }
  ]
}
```

The command `omnicaliber check services.yaml` gives an error for the two items:

```text
services.yaml:1:7: error: omnicaliber/unique-values: $.id has the same value in 2 records
  field "/0/id"
  "billing"
  services.yaml:3:7: field "/2/id": "billing"
```

Without the `structured` object, the full list is one record. The rule does not find
`id` in that record, and the exit code is 2.

A `structured` object that is not in `overrides` applies to all JSON, JSONL, YAML,
and CSV files. This includes the configuration file if the CLI checks it. An object
in `overrides` replaces the full object for the files that the item selects. Settings
that it does not contain get their default values.

The path in `records` must be in each file. If it is not, all the rules for
structured records fail for that file, and the exit code is 2. For example,
`"$.entries[*]"` fails if the file has only an `items` list. If some files do not have
the list, use `overrides` to set `records` only for the files that have it.

An empty list is not an error. The file has no records to check and gives no
findings. To make an empty list an error, set `require_match` to `true`. The CLI
does not find an incorrect name in a filter, such as `"$.items[?@.knid == 'a']"`.

The CLI skips prose rules for a structured file without `fields`.

The [structured data specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/structured.md)
in the source repository gives the full contract.

## Suppression comments

Prefer a comment next to the affected source when the file and policy permit it.
The reason stays with the code when you move them together.
If you need a record of who approved the exception, use a
[separate approval](/how-to/github-pull-requests/#record-an-intentional-exception).

A suppression comment in a document hides the findings of a rule for a part of the
file. The comment contains a directive and the rule IDs, with spaces between them.
By default, you must give a reason after a colon when you disable a rule.
The em dash examples assume that you [enabled the rule](#keep-the-em-dash-check).

```markdown
<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: quoted from the style guide -->
```

| Directive                       | Effect                                                                        |
| ------------------------------- | ----------------------------------------------------------------------------- |
| `omnicaliber-disable`           | Hides findings from this line to `omnicaliber-enable` or the end of the file. |
| `omnicaliber-enable`            | Stops the effect of `omnicaliber-disable`.                                    |
| `omnicaliber-disable-line`      | Hides findings on this line.                                                  |
| `omnicaliber-disable-next-line` | Hides findings on the subsequent line.                                        |

A directive without rule IDs applies to all rules. In an MDX file, use
`{/* omnicaliber-disable-line: quoted from the error message */}`.

In code, put the directive in a comment using the language's comment marker.
For example, if your project has a rule called `team/pk`, this Python comment
hides its finding on the next line.

```python
# omnicaliber-disable-next-line team/pk: this model uses the legacy key
if self.pk is None:
    refresh()
```

You can also wrap the directive in an HTML comment. Both forms work for
built-in rules and plugins. Count lines in the file, including blank lines.
A region stays in effect across separate comments until you end it.

```typescript
// <!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: verbatim quote -->
// Wait—what?
```

In YAML and TOML, put either form on its own `#` line outside a value.

In Markdown, put the directive in the body of the document.
The CLI ignores directives in YAML comments and strings inside the frontmatter.

### Protect a rule from suppression

Set `allow_inline_suppression` to `false` on a built-in, worker or model rule.
The default is `true`. For example, this configuration keeps the line limit
in force even if a comment disables every rule.

```json
{
  "rules": {
    "omnicaliber/max-lines": {
      "options": { "max": 300 },
      "severity": "error",
      "allow_inline_suppression": false
    }
  }
}
```

A disable that names the rule or names no rules gives an
`omnicaliber/forbidden-suppression` error at the comment. This applies even if
the file has 300 lines or fewer. The rule still reports any violation. The comment
can still hide findings from other rules.

To make an exception, set `allow_inline_suppression` to `true` for that rule
in a path override. A reason in the comment does not grant permission.

Since version 0.6.0, a protected rule does not also cause an `omnicaliber/unused-suppression` finding.
If a directive names only protected rules, `--fix` can remove the single-line comment.
If it names both protected and unprotected rules, the CLI keeps the comment.
Only unprotected rules that ran and hid nothing can cause an unused suppression finding in that comment.

### Give a reason

To give the reason for a suppression, add a colon and the reason after the rule IDs:

```markdown
<!-- omnicaliber-disable-line omnicaliber/no-em-dash: quoted from the style guide -->
```

The `omnicaliber/suppression-reason` rule makes a reason mandatory. It is one of the
default rules. It identifies each directive that hides findings and has no reason. A
suppression comment cannot hide these findings. To make a reason optional, disable the
rule:

```json
{
  "rules": {
    "omnicaliber/suppression-reason": { "enabled": false }
  }
}
```

The CLI can report a misspelled directive or an unknown rule ID as an execution
failure with exit code 2:

```text
notes.md:3:6: suppressions: unknown suppression directive "omnicaliber-enabel", which has no effect; use omnicaliber-disable, omnicaliber-enable, omnicaliber-disable-line, or omnicaliber-disable-next-line
```

The CLI does not report a rule that the configuration disables. No setting stops
these reports.

The CLI does not find all mistakes. For example, it does not report a comment in a
file that no rule checks, or an incorrect `omnicaliber-` prefix. The
[specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/finding-management.md#mistakes-in-directives)
gives the conditions.

## Em dash rules

| Rule                            | Setting                            | Behavior                                                         |
| ------------------------------- | ---------------------------------- | ---------------------------------------------------------------- |
| `omnicaliber/no-em-dash`        | `enabled: true`                    | Identifies each em dash in eligible prose.                       |
| `omnicaliber/em-dash-frequency` | `options: {max_per_1000_words: 5}` | Identifies a rate above five em dashes per 1,000 eligible words. |

These rules run locally. No model provider or API key is necessary.
This table gives information about only the two em dash rules.

[Select rules for a file](/how-to/configure-rules/) gives the
procedure. [Rules](/reference/rules/) gives the list of all
first-party rules. The
[rule specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/rules.md)
gives the full contract.
