---
documentation-type: navigation
title: OmniCaliber
description: Check documents with deterministic checks and model checks.
---

OmniCaliber checks documents against rules. It gives findings with locations
in the source. A finding is a problem that a rule identifies.

OmniCaliber is alpha software. Some features are not hardened yet, and
commands, configuration, APIs, and plugin protocols can change in breaking ways
between revisions.

These instructions are for the `main` branch. See the
[changelog on GitHub Releases](https://github.com/omnicaliber/omnicaliber/releases).

## Tutorials

[Check your first document](/omnicaliber/docs/tutorials/first-check/) in the
browser. No installation or API key is necessary for this lesson.

## How-to guides

- [Install the CLI](/omnicaliber/docs/how-to/install/)
- [Build the CLI from source](/omnicaliber/docs/how-to/build-cli/)
- [Check a local file](/omnicaliber/docs/how-to/check-local-files/)
- [Select rules for a file](/omnicaliber/docs/how-to/configure-rules/)
- [Check the links in a project](/omnicaliber/docs/how-to/project-links/)
- [Configure OmniCaliber for spec-driven development](/omnicaliber/docs/how-to/spec-driven-development/)
- [Keep a value the same in two files](/omnicaliber/docs/how-to/sync-values/)
- [Find TODO comments that you can do now](/omnicaliber/docs/how-to/todo-conditions/)
- [Use OmniCaliber in a Python or JavaScript project](/omnicaliber/docs/how-to/python-javascript-projects/)
- [Check files before each commit](/omnicaliber/docs/how-to/pre-commit/)
- [Check pull requests in GitHub Actions](/omnicaliber/docs/how-to/github-pull-requests/)
- [Write a rule in Python](/omnicaliber/docs/how-to/python-rule/)
- [Write a rule in JavaScript](/omnicaliber/docs/how-to/javascript-rule/)
- [Run OmniCaliber from Python or JavaScript](/omnicaliber/docs/how-to/run-from-code/)

## Reference

- [Command line](/omnicaliber/docs/reference/command-line/)
- [Configuration](/omnicaliber/docs/reference/configuration/)
- [Integrations](/omnicaliber/docs/reference/integrations/)
- [Terms](/omnicaliber/docs/reference/terms/)
- [Project documents](/omnicaliber/docs/reference/project-documents/)

## Explanation

[Design choices and prior art](/omnicaliber/docs/explanation/design-choices/)
explains architectural choices, alternatives, and lessons from other tools.

[Check results and their limits](/omnicaliber/docs/explanation/check-results/)
explains the difference between a finding, a failed check, and an incomplete check.

[Terms in other tools](/omnicaliber/docs/explanation/terms-in-other-tools/)
compares our terms with the terms of other linters.
