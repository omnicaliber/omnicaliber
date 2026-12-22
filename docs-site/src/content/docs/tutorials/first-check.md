---
documentation-type: tutorial
title: Add OmniCaliber to your first project
description: Make a project rule, correct a finding in release notes and check each commit.
---

You will make a small Git repository for release notes.
A rule will stop a commit if the notes contain an em dash in prose.

You need Git, [pre-commit](https://pre-commit.com/) and a terminal.
[Install the CLI](/how-to/install/) and run `omnicaliber --version`.
Use version 0.12.0 or later. You need no API key or coding agent.

## Check the example

1. Start in a directory outside your other projects.

   ```sh
   mkdir release-notes
   cd release-notes
   git init
   ```

2. Save this text in `README.md`.

   ```markdown
   # Release notes

   Version 2 is ready &mdash; download it today.
   ```

3. Save this configuration in `omnicaliber.json` beside `README.md`.

   ```json
   { "rules": { "omnicaliber/no-em-dash": {} } }
   ```

4. Run the check.

   ```sh
   omnicaliber check README.md
   ```

The CLI reports a warning from `omnicaliber/no-em-dash`.
Markdown converts `&mdash;` to an em dash.
The warning shows the source text that you can change.

## Make the warning an error

1. Change `omnicaliber.json` to set the severity.

   ```json
   {
     "rules": {
       "omnicaliber/no-em-dash": { "severity": "error" }
     }
   }
   ```

2. Run `omnicaliber check README.md` again.

The CLI finds the configuration automatically.
The same finding now has severity `error`. The command fails.

## Check the result

1. Save this hook in `.pre-commit-config.yaml`.

   ```yaml
   repos:
     - repo: local
       hooks:
         - id: omnicaliber
           name: OmniCaliber
           entry: omnicaliber check
           language: system
           files: '\.md$'
   ```

2. Install the hook and test it on the file.

   ```sh
   pre-commit install
   git add README.md omnicaliber.json .pre-commit-config.yaml
   pre-commit run omnicaliber
   ```

   The hook fails with the same error.

3. Replace the sentence in `README.md` with `Download version 2 today.`

4. Stage the correction and repeat the test.

   ```sh
   git add README.md
   pre-commit run omnicaliber
   ```

The hook shows `Passed`. Git now runs the check before each commit with staged Markdown files.
In an existing project, [add the hook](/how-to/pre-commit/) to your current configuration.

To teach a coding agent a project rule, [install the skills](/how-to/agent-skills/).
In the [next tutorial](/tutorials/review-comment/), you will use
`$omnicaliber-policy` to turn a review comment into a check.
