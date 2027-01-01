---
documentation-type: navigation
title: OmniCaliber
description: Let AI agents turn recurring review comments into lint rules that use models when a check requires judgment.
---

**Let AI reviewers write the checks they keep repeating.**

AI agents can review every revision of a pull request before you merge it.
When they have to trace the same dependencies across files and recheck
routine details, they can miss subtle changes in behavior.

Ask your agent to turn recurring review comments into lint rules.
With OmniCaliber, your coding agent can run those rules after each edit,
fix problems, and check again. Your AI reviewer can then look for risks
that no rule covers yet.

[Try the playground](/playground/) for a browser demo without installation or an API key. <!-- omnicaliber-disable-line omnicaliber/references-exist: Pages copies the playground from a separate build. -->

[Get started in your project](/tutorials/first-check/) with a local check before each commit.

[Add skills to your coding agent](/how-to/agent-skills/)
to find corrections in Git, write rules or check that rules agree.

[How OmniCaliber uses OmniCaliber](/explanation/using-omnicaliber/)
shows the rules we use for code, workflows and documentation.

[Give feedback](/how-to/give-feedback/) about a check you kept or a step that stopped you.

## Why a new linter?

A focused check can be much faster and cheaper than a full AI review.
That makes it practical to give an agent feedback while it works.

OmniCaliber rules can compare code, configuration, documentation, and images.
A rule can check exact values locally and ask a small decision model
a specific question when the answer requires judgment.

[Key concepts](/explanation/key-concepts/) explains how
a rule can find an obsolete decision even when the link still works.

### Keep related files in sync

A rule can compare values across files, even when the files use different
formats. For example, [link a Python constant to a deployment setting](/how-to/sync-values/).
If the code specifies a timeout of 30 seconds and the deployment file
specifies 60, OmniCaliber reports the mismatch.

Even if the timeouts agree, could a retry after a timeout charge a customer
twice? That is a question for the reviewer.

### Check meaning across text and images

Multimodal rules can ask a decision model whether text agrees with an image
in context. For example, the
[alt text rule](/reference/rules/#omnicaliberimage-alt-decision-model)
can flag a description of expenses when the chart on a captured web page
shows revenue.

For prose, the Rust library can ask a large language model (LLM)
to suggest a correction for you to review.

### Control the time and cost of model checks

The command-line interface (CLI) sends requests asynchronously so other checks
can continue. It caches decisions to avoid repeat requests.

[Estimate costs and set a budget](/reference/command-line/#cost-estimate)
before you send a request. The limit depends on estimates. Actual charges
can exceed it. The report identifies checks that could not finish within
the budget.

### Give your agent examples to test

Give your agent a review comment, a failing example, and the correction.
Ask it to write a rule and tests in
[Python](/how-to/python-rule/) or
[JavaScript](/how-to/javascript-rule/).
The agent can use your existing libraries. You can review and test the
rule with your usual tools without learning a special rule language.

### Limit what third-party rules can access

A worker runs with your permissions. Use only workers you trust.
With CLI 0.6.0, you can [install a sandboxed WebAssembly plugin](/how-to/sandboxed-plugin/).
The plugin receives the inputs you permit. It has no direct access to files,
the network or environment variables.

## Tutorials

- [Add OmniCaliber to your first project](/tutorials/first-check/)
- [Turn a review comment into a lint rule](/tutorials/review-comment/)
- [Keep documentation and code in sync](/tutorials/sync-docs/)

## How-to guides

- [Install the CLI](/how-to/install/)
- [Add skills to your coding agent](/how-to/agent-skills/)
- [Build the CLI from source](/how-to/build-cli/)
- [Check a local file](/how-to/check-local-files/)
- [Select rules for a file](/how-to/configure-rules/)
- [Check the links in a project](/how-to/project-links/)
- [Configure OmniCaliber for spec-driven development](/how-to/spec-driven-development/)
- [Keep a value the same in two files](/how-to/sync-values/)
- [Find TODO comments that you can do now](/how-to/todo-conditions/)
- [Use OmniCaliber in a Python or JavaScript project](/how-to/python-javascript-projects/)
- [Check files before each commit](/how-to/pre-commit/)
- [Check pull requests in GitHub Actions](/how-to/github-pull-requests/)
- [Reuse model decisions in GitHub Actions](/how-to/github-cache/)
- [Check prose and images with Pangram](/how-to/pangram/)
- [Install a sandboxed plugin](/how-to/sandboxed-plugin/)
- [Write a rule in Python](/how-to/python-rule/)
- [Write a rule in JavaScript](/how-to/javascript-rule/)
- [Run OmniCaliber from Python or JavaScript](/how-to/run-from-code/)

## Reference

- [Command line](/reference/command-line/)
- [Configuration](/reference/configuration/)
- [Rules](/reference/rules/)
- [Integrations](/reference/integrations/)
- [Terms](/reference/terms/)
- [Project documents](/reference/project-documents/)

## Explanation

[Design choices and prior art](/explanation/design-choices/)
explains architectural choices, alternatives, and lessons from other tools.

[Check results and their limits](/explanation/check-results/)
explains the difference between a finding, a failed check, and an incomplete check.

[Terms in other tools](/explanation/terms-in-other-tools/)
compares our terms with the terms of other linters.

## Project status

OmniCaliber is alpha software. Changes to commands, configuration, APIs,
or plugin protocols can break existing integrations.

These instructions are for the `main` branch. See the
[changelog on GitHub Releases](https://github.com/omnicaliber/omnicaliber/releases).
