---
documentation-type: how-to
title: Use OmniCaliber in a Python or JavaScript project
description: Check a project's documents and add project rules in Python or JavaScript.
---

Use the OmniCaliber command-line interface (CLI) to check the documents in your project.
You need a language package only for custom rules or checks in your program.

## Check the project's documents

1. [Install the CLI](/how-to/install/). If there
   is no release for your computer,
   [build the CLI from source](/how-to/build-cli/).

2. Put an `omnicaliber.json` file in the root directory of your project.
   [Select rules for a file](/how-to/configure-rules/) shows
   an example.

3. Run the CLI from the root directory of your project. Give the files and
   directories to check:

   ```sh
   omnicaliber check README.md docs
   ```

   The CLI checks all supported files in a directory. It does not check files
   that `.gitignore` excludes.

4. Add the same command to your continuous integration, or CI, workflow. You
   can also add it to a `package.json` script or a `Makefile`. For a pre-commit
   hook, see [Check files before each commit](/how-to/pre-commit/).

## Read the result

The CLI writes the findings and errors. The [exit code](/reference/command-line/#exit-codes)
tells CI the result. Error findings give exit code 1. Warnings alone do not.

If the exit code is 2, correct the cause before you use the result.

## Add rules and run checks from code

For [Python rules](/how-to/python-rule/), use Python 3.14 or later.
Install the version of `omnicaliber-worker` from PyPI that matches the CLI.
Build the native Python package and the JavaScript package from source
if you [check text in a program](/how-to/run-from-code/).

- [Write a rule in Python](/how-to/python-rule/)
- [Write a rule in JavaScript](/how-to/javascript-rule/)
- [Run OmniCaliber from Python or JavaScript](/how-to/run-from-code/)
