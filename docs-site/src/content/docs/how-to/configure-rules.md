---
documentation-type: how-to
title: Select rules for a file
description: Make a configuration file and use it to check a file.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

## Make the configuration file

1. Make `my-rules.json` in the directory that contains your file.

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

1. Replace `document.md` with the path to your file. Then run this command
   in the same directory.

   ```sh
   omnicaliber --config my-rules.json document.md
   ```

2. Read the findings and errors.

For automatic configuration selection, use the filename `omnicaliber.json` in
the root directory of your project.
[Configuration](/omnicaliber/docs/reference/configuration/) gives the rules for file
selection and the two em dash rules.
