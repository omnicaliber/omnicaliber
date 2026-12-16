---
documentation-type: how-to
title: Select rules for a file
description: Make a configuration file and use it to check a file.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/omnicaliber/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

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

In version 0.5.0 and on `main`, this configuration disables `omnicaliber/no-em-dash` and enables
`omnicaliber/repeated-sentence`. The other
[default rules](/omnicaliber/reference/configuration/#rule-selection)
stay enabled.

In version 0.4.0, the `rules` object replaces the default rules.
With this configuration, only `omnicaliber/repeated-sentence` runs in 0.4.0.

## Use the configuration

1. Replace `document.md` with the path to your file. Then run this command
   in the same directory.

   ```sh
   omnicaliber --config my-rules.json document.md
   ```

2. Read the findings and errors.

For automatic configuration selection, use the filename `omnicaliber.json` in
the root directory of your project.
[Configuration](/omnicaliber/reference/configuration/) gives the rules for file
selection and the two em dash rules.

## Check why a rule runs

[Build the CLI from main](/omnicaliber/how-to/build-cli/) to see what enabled each rule.
Version 0.5.0 does not show this information.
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
