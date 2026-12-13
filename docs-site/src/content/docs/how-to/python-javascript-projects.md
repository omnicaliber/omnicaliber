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

1. [Install the CLI](/omnicaliber/docs/how-to/install/). If there
   is no release for your computer,
   [build the CLI from source](/omnicaliber/docs/how-to/build-cli/).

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

The CLI writes the findings and errors. The [exit code](/omnicaliber/docs/reference/command-line/#exit-codes)
tells CI the result. Error findings give exit code 1. Warnings alone do not.

If the exit code is 2, correct the cause before you use the result.

## Add rules and run checks from code

- [Write a rule in Python](/omnicaliber/docs/how-to/python-rule/)
- [Write a rule in JavaScript](/omnicaliber/docs/how-to/javascript-rule/)
- [Run OmniCaliber from Python or JavaScript](/omnicaliber/docs/how-to/run-from-code/)
