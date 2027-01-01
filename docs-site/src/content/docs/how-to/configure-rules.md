---
documentation-type: how-to
title: Select rules for a file
description: Make a configuration file and use it to check a file.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

With 0.8.0, omit `check` after `omnicaliber`.

## Make the configuration file

1. Make `my-rules.json` in the directory that contains your file.

2. Put this configuration in the file:

   ```json
   {
     "rules": {
       "omnicaliber/no-em-dash": { "enabled": false },
       "omnicaliber/repeated-sentence": { "enabled": true }
     }
   }
   ```

Since version 0.5.0, this configuration disables `omnicaliber/no-em-dash` and enables
`omnicaliber/repeated-sentence`. The other
[default rules](/reference/configuration/#rule-selection)
stay enabled.

In version 0.4.0, the `rules` object replaces the default rules.
With this configuration, only `omnicaliber/repeated-sentence` runs in 0.4.0.

## Use the configuration

1. Replace `document.md` with the path to your file. Then run this command
   in the same directory.

   ```sh
   omnicaliber check --config my-rules.json document.md
   ```

2. Read the findings and errors.

For automatic configuration selection, use the filename `omnicaliber.json` in
the root directory of your project.
[Configuration](/reference/configuration/) gives the rules for file
selection and the two em dash rules.

## Check why a rule runs

CLI 0.6.0 and later show what enabled each rule.
Run this command in the directory that contains `my-rules.json`.

```sh
omnicaliber describe --config my-rules.json --output-format text document.md
```

Look for `Enabled by rules` under `omnicaliber/repeated-sentence`. The rules
marked `Enabled by default` would run even if you left them out of the file.
The report omits `omnicaliber/no-em-dash` because you turned it off.

After an upgrade, omit `--output-format text` to get JSON. Look for rules
with `"origin": "default"` and an empty `configured_by` list to find defaults
your configuration leaves untouched. If you see `overrides[0]`, check the
first entry in your `overrides` array.

## Enable a rule for some files

With CLI 0.18.0 or later, you can omit the top-level `rules` key when you use only overrides.
The default rules still apply.
To turn off a rule, you can set `"enabled": false` alone.
Supply the required options when you enable it again.

If you supply options for a disabled rule, supply all required settings. For example,
`"omnicaliber/required-sections": {"enabled": false, "options": {"level": 2}}`
fails because `names` is missing. Even an override that supplies names
cannot repair the base. Save this correction as `omnicaliber.json`.

```json
{
  "rules": {
    "omnicaliber/required-sections": {
      "enabled": false,
      "options": { "level": 2, "names": ["Usage"] }
    }
  },
  "overrides": [
    {
      "files": ["docs/**"],
      "exclude": ["docs/draft.md"],
      "rules": { "omnicaliber/required-sections": { "enabled": true } }
    }
  ]
}
```

```sh
omnicaliber rule explain omnicaliber/required-sections --for docs/guide.md docs/draft.md README.md
```

Use `rule explain ID` alone for built-in documentation. Add `--for` to see
configuration as JSON, even before creating the files.

The first override enables the rule for the guide. Look at
`option_sources.names` to see that the base supplies `Usage`.
The override excludes the draft and does not match `README.md`. Both keep the rule
off. Inspecting those two paths alone returns two disabled entries.

Use `describe --rule ID FILE` to filter the active rules. It requires the rule
to be enabled for every file, as does `check --rule ID` by default.

Create the three files and run the following command.
It skips the draft and `README.md`. Without the guide, no file qualifies and the command exits with code 2.

```sh
omnicaliber check --selection configured --rule omnicaliber/required-sections --rule-coverage --output-format json docs/guide.md docs/draft.md README.md
```

Read `rule_coverage` for the run. Check the guide alone for evidence about
that file. A guide without a `## Usage` heading should have a finding.

## Require a check on every guide

<!-- TODO(release:0.25.0): Verify the required sections example with a disabled override. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If necessary, [build the CLI from `main`](/how-to/build-cli/).

Use the configuration above. Give `docs/guide.md` a `## Usage` heading.
Run these commands separately.

```sh
omnicaliber check --require-complete omnicaliber/required-sections docs/guide.md
omnicaliber check --require-complete omnicaliber/required-sections docs/guide.md docs/draft.md
```

The first command should pass. The second exits 2 because the override excludes the draft.
Use `--require-complete` only on files that must pass through the rule.
It leaves other enabled rules active. Use `--rule` to select just one rule.

For [a repository audit](/tutorials/first-check/#require-the-check-to-run), check the project root.
A successful audit can still include skipped files when the rule ran elsewhere.
For worker rules, you can also [require a minimum target count](/reference/command-line/#require-coverage-in-ci).

## Limit model calls to Markdown tutorials

A tutorial rule can read both Markdown and comma-separated values (CSV).
Asking whether a table explains how to verify success wastes a model call and can produce misleading findings.

Keep the rule out of the top-level `rules` object.
Add this override to the configuration that loads your worker and sets the model.
The pattern starts at the configuration directory.

```json
{
  "rules": {},
  "overrides": [
    {
      "files": ["docs/tutorials/*.md"],
      "rules": {
        "team/tutorial-outcome": { "severity": "warning" }
      }
    }
  ]
}
```

With this pattern, only Markdown files directly under `docs/tutorials` qualify.
Use `docs/tutorials/**/*.md` to include subdirectories.
Check the selection before making paid requests.

```sh
omnicaliber describe --config omnicaliber.json --output-format text docs/tutorials/start.md
omnicaliber describe --config omnicaliber.json --output-format text docs/tutorials/results.csv
```

Look for `team/tutorial-outcome` only in the first report.
Check both files together without `--rule` so the configuration selects rules for each path.
Explicitly requesting a rule disabled for the table causes an error.

## Test an exemption before a full run

Use the [required sections configuration](#enable-a-rule-for-some-files).
Save this case in `suite.json` beside `omnicaliber.json`.
It tests the draft without creating the file on disk.

```json
{
  "config": "omnicaliber.json",
  "cases": [
    {
      "name": "draft exemption",
      "path": "docs/draft.md",
      "text": "# Draft",
      "rules": ["omnicaliber/required-sections"],
      "expect": [
        { "rule": "omnicaliber/required-sections", "out_of_scope": true }
      ]
    }
  ]
}
```

Save this example as `budget.json`. A budget needs at least one model.
This local rule makes no requests. Use actual prices for your own models.

```json
{
  "source": "Example prices",
  "budget_usd": 0.1,
  "models": {
    "example/model": {
      "per_request": 0.01,
      "input_per_million": 1,
      "output_per_million": 2,
      "bytes_per_token": 4,
      "output_tokens": 100
    }
  }
}
```

```sh
omnicaliber test suite.json --list
omnicaliber test suite.json --case 'draft exemption' --budget budget.json --plan --summary
```

Look for `draft exemption` under `cases`, zero estimated requests and `partial: false`.
A plan skips assertions. Run the case to test the expectation.

```sh
omnicaliber test suite.json --case 'draft exemption'
```

The case fails. The message names `docs/draft.md` and the rule.
The base configuration turns the rule off for this file.
Use `out_of_scope` only when the file has no setting for the rule.
Replace `"out_of_scope": true` with `"disabled": true` and repeat the command.
Look for `PASS draft exemption`.

Remove `--case 'draft exemption'` from the plan to price the full suite.
Check the [preview fields](/reference/command-line/#read-a-compact-preview) before you run paid cases.

## Limit a glossary check to specific terms

Suppose you want to check whether writers confuse a ruleset with a rule suite.
A ruleset contains selected rules and settings. A rule suite defines rules.

If a phrase is always wrong, use `omnicaliber/preferred-terms` for a local check.
For example, it can flag "utilize" whenever you prefer "use".
Choose a model when the same phrase can be right or wrong depending on its meaning.

Open the repository root. The example policy in `examples/docs/glossary/policy.json` asks a model to judge only sentences containing a listed phrase.

<!-- example: examples/docs/glossary/policy.json -->

```json
{
  "rules": {
    "omnicaliber/ubiquitous-language-decision-model": {
      "options": {
        "language": {
          "glossary": "A ruleset contains selected rules and their settings. A rule suite is a crate that defines rules. Prefer rule suite over rule package for such a crate.",
          "threshold": 0.9,
          "candidate_contains": ["ruleset", "rule suite", "rule package"],
          "context_radius": 1
        }
      }
    }
  }
}
```

The file `examples/docs/glossary/article.md` contains four sentences.

<!-- example: examples/docs/glossary/article.md -->

```markdown
We maintain several documentation projects.
Each project selects rules and sets their severity.
Review this rule suite.
Ask a teammate to confirm your choice.
```

Estimate the cost without an API key or a model call.

```sh
omnicaliber check --config examples/docs/glossary/policy.json \
  --budget examples/budget.json5 --no-env-file --plan examples/docs/glossary/article.md
```

Look in `selections` for `selected: 1` and `excluded: 3`.
Only the third sentence contains a listed phrase.
The second sentence explains why "ruleset" fits better.
With `context_radius` set to 1, the request includes sentences two through four.
The radius counts sentences on each side of the match.

Try replacing the second sentence with "This Rust crate defines the rules."
Now "rule suite" can refer to the crate.
The filter selects the same sentence in both versions.
Compare the two judgments before you rely on the model.

- Set `context_radius` to 0 to send only the selected sentence with the glossary.
  Omit the option when a distant definition matters.
- The `candidate_contains` filter matches substrings and ignores case.
  Omit it to catch unexpected synonyms.
  Suppressed sentences never enter the request.

To try batching, remove `context_radius` and `candidate_contains` from the example.
Set `"batch_size": 4` inside `language` and plan again.
The four sentences now share one request.
Each sentence still gets its own score and location.

Use a size from 1 to 8. The default is 1.
Compare findings with size 1 on the same text because grouping can change scores.
Larger batches require full context.

To check your own document, replace the article path and plan again.
Before a paid run, verify the prices and set a spending limit in the budget file.
Set `OPENROUTER_API_KEY` and replace `--plan` with `--accounting-report costs.json`.
Compare the [estimated and reported costs](/reference/command-line/#cost-estimate).

## Read terms from a manual

Name the manual relative to your configuration file. Choose a unique heading.
This example sends the body of `Rules and checks` and its subsections with the
reviewed prose to your decision model.

```json
{
  "sources": { "manual": "docs/terms.md" },
  "rules": {
    "omnicaliber/ubiquitous-language-decision-model": {
      "options": {
        "language": {
          "glossary": { "source": "manual", "section": "Rules and checks" },
          "threshold": 0.9
        }
      }
    }
  }
}
```

For a dedicated glossary, use `"glossary": { "source": "manual" }` to send
the whole file. Keep qualifications and exceptions in the selected text.
A missing file or an empty or ambiguous section fails the check.

For a custom layout, see the
[tab-separated glossary example](https://github.com/omnicaliber/omnicaliber/tree/main/examples/plugins#read-a-tab-separated-glossary).
Review worker code before planning costs. A plan can start that worker.

## Select Unslop questions for release notes

Suppose you want to flag empty praise and announcements that describe a goal without naming the change.
Use the policy in `examples/docs/unslop/policy.json`.

<!-- example: examples/docs/unslop/policy.json -->

```json
{
  "rules": {
    "omnicaliber/unslop-decision-model": {
      "options": {
        "context": "paragraph",
        "detectors": {
          "goal_as_object": {
            "candidate_contains": ["added", "launched", "released", "shipped"]
          },
          "puffery": {
            "candidate_contains": ["pivotal", "revolutionary"]
          }
        }
      }
    }
  }
}
```

Each key under `detectors` names a check to run.
Use `{}` for a detector to check every sentence.
Omit the entire `detectors` option to run all checks.

To count scores of 0.85 or higher, set `"threshold": 0.85` inside the `puffery` object.
Use a value above zero and at most one.
The cutoff changes which sentences count toward the rate. It leaves the allowed rate unchanged.

Try the policy on `examples/docs/unslop/article.md`.

<!-- example: examples/docs/unslop/article.md -->

```markdown
The editor now saves a copy after every change.
We shipped a revolutionary improvement.
We added a button to restore the last copy.
```

Run this command from the repository root. It makes no model calls.

```sh
omnicaliber check --config examples/docs/unslop/policy.json \
  --budget examples/budget.json5 --no-env-file --plan examples/docs/unslop/article.md
```

Look for two requests in `entries` and three questions in the [selection counts](/reference/command-line/#sentence-selection-counts).

- The first sentence supplies context. Neither detector selects it.
- The second contains "shipped" and "revolutionary". Both questions share one request.
- The last contains "added". Only `goal_as_object` asks whether the sentence names a concrete change.

Set `context` to `sentence` to compare costs without surrounding text.
With `paragraph`, each judgment can use the other sentences in the same prose block.
Suppressed sentences stay out of both steps.

The filter ignores case and matches parts of words.
Try the same policy without the filters to check for missed wording.
Unslop still measures matches per 1,000 words across the eligible prose.

## When to write custom guidance

The published CLI supports `describe --output-format guidance` from version 0.8.0.
Before you edit a file, check what an agent will read. You can name a new file.

```sh
omnicaliber describe --config my-rules.json --output-format guidance document.md
```

Keep the default if it already tells the writer what to avoid. For example,
the built-in check for duplicate HTML titles says the page has more than one
title element. A custom message would repeat the same information.

Write a short instruction when it adds a limit, a condition or a way to
prevent the problem. For example, tell the writer to check other workflows
before choosing a version of a GitHub Action. A worker has no built-in
description.

Version 0.8.0 supports the optional `guidance` field in worker manifests.
Version 0.7.0 rejects the manifest if it contains this field.
Before you add it, update every pinned CLI to 0.8.0 or later, including local hooks and CI.
Put the instruction in the worker manifest beside `options_schema`.
For a built-in rule, set `RuleDefinition::GUIDANCE`.

For a numeric `max` option, write `Use at most {number:max} lines.`
The agent sees the limit after overrides. Use
`{bool:key}` for a boolean. The host leaves out the instruction if a value
is missing or has the wrong type. Keep strings, secrets and commands out of
the message. Use plain text without square or angle brackets.

Preview paths with different overrides. Check that each instruction agrees
with the settings from `omnicaliber describe` for that path.
