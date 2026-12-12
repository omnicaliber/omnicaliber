---
documentation-type: how-to
title: Use OmniCaliber in a Python or JavaScript project
description: Check a project's documents and add project rules in Python or JavaScript.
---

OmniCaliber is a command-line interface, or CLI. Python and JavaScript
projects use the same CLI as other projects. Python and JavaScript code can add
rules for a project, and can check text in a program.

There are no PyPI or npm packages yet. Build the Python and JavaScript parts from
a clone of the repository.

## Check the project's documents

1. [Install the CLI](/omnicaliber/docs/how-to/install/). To build it
   instead, run this command in the repository directory:

   ```sh
   cargo install --locked --path omnicaliber-cli
   ```

   The command puts the `omnicaliber` program in `~/.cargo/bin`. Make sure
   that this directory is on your `PATH`.
   [Check a local file](/omnicaliber/docs/how-to/check-local-files/) gives the
   necessary tools.

2. Put an `omnicaliber.json` file in the root directory of your project.
   [Select rules for a file](/omnicaliber/docs/how-to/configure-rules/) shows
   an example.

3. Run the CLI from the root directory of your project. Give the files and
   directories to check:

   ```sh
   omnicaliber README.md docs
   ```

   The CLI checks all supported files in a directory. It does not check files
   that `.gitignore` excludes.

4. Add the same command to your continuous integration, or CI, workflow. You
   can also add it to a `package.json` script or a `Makefile`. For a pre-commit
   hook, see [Check files before each commit](/omnicaliber/docs/how-to/pre-commit/).

## Read the result

The CLI writes the findings and errors. The exit code tells CI the result:

- 0: There are no findings, or only warning and info findings.
- 1: There are one or more error findings.
- 2: An input, configuration, rule, or provider failed.

If a check fails, correct the cause before you use its result.

## Add rules and run checks from code

- [Write a rule in Python](/omnicaliber/docs/how-to/python-rule/)
- [Write a rule in JavaScript](/omnicaliber/docs/how-to/javascript-rule/)
- [Run OmniCaliber from Python or JavaScript](/omnicaliber/docs/how-to/run-from-code/)
