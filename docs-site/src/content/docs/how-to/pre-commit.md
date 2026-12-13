---
documentation-type: how-to
title: Check files before each commit
description: Use the pre-commit hook to check the changed files in a Git commit.
---

[pre-commit](https://pre-commit.com/) is a program that runs checks before each
Git commit. OmniCaliber supplies a hook for it.

pre-commit and the OmniCaliber command-line interface, or CLI, are necessary.
The hook does not install the CLI.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

## Add the hook

1. Add this entry to `.pre-commit-config.yaml` in the root directory of your
   project:

   ```yaml
   repos:
     - repo: https://github.com/omnicaliber/omnicaliber
       rev: COMMIT
       hooks:
         - id: omnicaliber
   ```

2. Replace `COMMIT` with the full hash of a commit that contains
   `.pre-commit-hooks.yaml`. The hash selects the version of the hook. It does
   not select the version of the CLI.

3. Install the Git hook:

   ```sh
   pre-commit install
   ```

4. Check all files one time:

   ```sh
   pre-commit run omnicaliber --all-files
   ```

## Read the result

The hook stops the commit if there is an error finding or if a check fails.
Warning and info findings do not stop the commit. pre-commit does not show them
unless you set `verbose: true` for the hook.

The hook uses the configuration file in the root directory. It does not check
files that the `exclude` array in that file contains. If the array contains all
the changed files, the hook passes.

## Change the files that the hook checks

The hook checks Markdown, MDX, HTML, JSON, JSONL, YAML, CSV, SVG, and EML files. It
does not check PDF, DOCX, image, and audio files, because these files can
require more programs.

The hook also ignores hidden files, such as the files in `.vscode`. To check
them, set `exclude: '^$'` for the hook.

JSON files must not contain comments. Each YAML file must contain only one
document. The hook stops the commit if the CLI cannot read a file.

To ignore more files, add patterns to the `exclude` array.
[Configuration](/omnicaliber/docs/reference/configuration/) gives the pattern rules.

To check more types of files, set `files` for the hook. Your pattern replaces
the pattern of the hook. Include only file extensions that OmniCaliber supports.
The CLI checks the comments in Rust, JavaScript, TypeScript, and Python files.
The CLI fails on a file with an unknown extension.
