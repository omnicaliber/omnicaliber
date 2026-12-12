---
documentation-type: how-to
title: Select rules for a file
description: Make a configuration file and use it to check a file.
---

A CLI build is necessary for this procedure. See
[Check a local file](/omnicaliber/docs/how-to/check-local-files/) for build
instructions.

## Make the configuration file

1. Make `my-rules.json` in the repository directory.

2. Put this configuration in the file:

   ```json
   {
     "rules": {
       "omnicaliber/no-em-dash": { "enabled": true }
     }
   }
   ```

This configuration selects only `omnicaliber/no-em-dash`. It replaces the default ruleset.

## Use the configuration

1. Replace `document.md` with the path to your file. Then run this command.

   ```sh
   ./target/release/omnicaliber --config my-rules.json document.md
   ```

2. Read the findings and errors.

For automatic configuration selection, use the filename `omnicaliber.json` in
the root directory of your project.
[Configuration](/omnicaliber/docs/reference/configuration/) gives the rules for file
selection and the two em dash rules.
