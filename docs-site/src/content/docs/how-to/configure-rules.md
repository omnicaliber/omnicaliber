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

<!-- TODO(release:0.18.0): Verify that the feature shipped. -->

**Unreleased.** This notice applies before publication.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If your release lacks this feature, [build the CLI from `main`](/how-to/build-cli/).

You can omit the top-level `rules` key when you use only overrides.
The default rules still apply.
To turn off a rule, you can now set `"enabled": false` alone.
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
