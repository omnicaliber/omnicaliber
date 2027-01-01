---
documentation-type: explanation
title: How OmniCaliber uses OmniCaliber
description: See which rules we use for code, workflows, and documentation, when we use a model, and how to read the cache report.
---

When we add a linked-file sample to the playground, a rule looks for its name in the browser tests.
When we write a tutorial, a different rule looks for a result that the reader can see.
Both checks can find an omission. They need different evidence.

## What we check without a model

A deterministic rule uses a fixed test.
For example, we can compare two lists of names even when they come from files in different languages.

The [repository configuration](https://github.com/omnicaliber/omnicaliber/blob/main/omnicaliber.json5)
selects rules by file and directory. These are examples of the checks we use during development.

| Area                 | What the rule checks                                                                                                                                           |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Playground           | `omnicaliber/name-sets` compares the names of linked-file samples with the names in the browser tests. A missing test or an obsolete name causes a difference. |
| Build tools          | `omnicaliber/workflow-pins` compares Node.js and Bun versions in workflows with the versions in `ci-versions.txt`.                                             |
| Documentation        | Rules check page metadata, heading levels, links and preferred terms. We also flag links to obsolete decisions, even when the links still work.                |
| Code comments        | We check Rust comments for repeated sentences and references to symbols that no longer exist.                                                                  |
| Web pages and images | We check the playground page for missing alternative text and site graphics for duplicate identifiers.                                                         |

The [CLI and site checks](https://github.com/omnicaliber/omnicaliber/tree/main/scripts/project_checks)
run on public pull requests and on `main`.
They compare command-line interface (CLI) examples with the parser and check help text and option names.
They validate configuration examples and check navigation and links to headings in the built site.
The runner lists shell expressions and JSON5 examples that it skips.

## Where we use a decision model

A decision model can examine the meaning of a name or sentence in context.
We give it a specific question and the text it needs for that question.

- **Names in code.** The [member name policy](https://github.com/omnicaliber/omnicaliber/blob/main/lint-member-names.json)
  applies to public Rust members and Boolean options in the generated schema.
  For example, does a method name describe its action?
  A finding from [the member name rule](/reference/rules/#omnicalibermember-names) fails the naming check.
- **Terms and style.** On selected pages, we compare the meaning of a term with the
  [project glossary](/reference/terms/). For example, an execution failure can prevent a check from running. A finding identifies a possible problem in the input.
  We also use a [prose policy](https://github.com/omnicaliber/omnicaliber/blob/main/examples/unslop-jev.json)
  to find claims that overstate what a feature can do.
- **Tutorials.** Does the tutorial give readers a way to tell if the procedure worked?
  The model can find an expected result in a paragraph or in example output.

The prose findings are advisory. We run the naming and prose checks separately from the public tutorial check.
The public workflow
runs the tutorial model on pushes to `main` with a budget of $0.10.
Pull requests run the tutorial test cases with a local provider that supplies fixed answers.

## How we found a missing CLI option

The CLI accepted `--unsafe-fixes`, but the command reference did not describe it.
This option lets the CLI make changes that need review.
How could a reader examine those changes first?

The [project policy](https://github.com/omnicaliber/omnicaliber/blob/main/scripts/project_checks/policy.json)
makes a finding from `project-checks/option-reference` an error.
The [rule](https://github.com/omnicaliber/omnicaliber/blob/main/scripts/project_checks/option_reference.py)
compares public long options from the CLI parser with exact option names in the reference.

The [rule reference](/reference/rules/) mentioned `unsafe-fixes`.
The check looks for `--unsafe-fixes` in the command reference. A mention on another page cannot satisfy it.
The check gave us this finding.

```text
Document --unsafe-fixes in the command reference.
```

We added `--unsafe-fixes` to the [command reference](/reference/command-line/#file-checks).
The entry tells readers to use `--fix-dry-run` to examine the changes before they use `--fix`.
The rule can find a missing name. A reviewer must still make sure that the description is correct.

## How we check the result of a tutorial

In the [first tutorial](/tutorials/first-check/), the command is `omnicaliber check README.md`.
The parser accepts the command. But the command alone gives the reader no result to look for.
The next paragraph identifies the warning from `omnicaliber/no-em-dash`.

The [tutorial rule](https://github.com/omnicaliber/omnicaliber/blob/main/scripts/project_checks/tutorial_outcome.py)
gives Jev the full Markdown file. A code block can contain the only example of the expected output.
If the score for a missing result is 0.85 or higher, the rule gives a warning.
The model can miss a problem. It cannot run the procedure.

A warning lets the build continue.
A skipped tutorial or an incomplete decision fails the check.
If a tutorial was skipped, look for the reason beside the rule in the coverage report.

## How to read the savings report

In the [first public run](https://github.com/omnicaliber/omnicaliber/actions/runs/53163861884),
the worker reported three completed tutorial checks. The CLI reported three cache misses.
The provider reported a cost of $0.00012524. Estimated savings were $0.

GitHub Actions keeps the cache files between builds.
OmniCaliber looks for a matching decision for each request.
If the tutorial text, question or model changes, the previous answer no longer applies.

Look at the coverage and the cache counts together.

| Report                                          | Meaning                                                      |
| ----------------------------------------------- | ------------------------------------------------------------ |
| Three completed checks, three hits, no requests | The CLI used a stored answer for each tutorial.              |
| Three completed checks, three misses            | The CLI needed new answers, even if GitHub restored a cache. |
| Three skips, no requests                        | The rule examined no tutorials.                              |

Estimated savings give the approximate cost of the requests you avoided.
A zero request count alone cannot tell you whether the check ran.

## Use the tutorial rule in your project

<!-- TODO(release:0.25.0): Verify the whole-file tutorial rule with the released CLI and Python worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
Use the CLI and Python worker from the same source checkout.

The [rule cases](https://github.com/omnicaliber/omnicaliber/blob/main/scripts/project_checks/cases.json)
include a tutorial that says only "Run the check."
With the [project setup](https://github.com/omnicaliber/omnicaliber/tree/main/scripts/project_checks),
run this case from the repository root.

```sh
export PYTHONPATH="$PWD/python:$PWD/scripts"
uv run --locked --only-group dev python scripts/project_checks/test_rules.py --case "invalid outcome"
```

`PASS invalid outcome` means the rule gave the expected warning.
The local test provider supplies a fixed answer. This test makes no paid requests.

To adapt the rule, register the tutorial function in your [Python worker](/how-to/python-rule/#ask-a-model-about-a-whole-file).
[Limit the rule to your tutorial paths](/how-to/configure-rules/#limit-model-calls-to-markdown-tutorials).
The project uses `tutorial-checks.json` to select Markdown files in the tutorials directory.
Before you send text to a provider, compare the rules for a tutorial and this page.

```sh
target/debug/omnicaliber describe --config tutorial-checks.json --output-format text docs-site/src/content/docs/tutorials/first-check.md
target/debug/omnicaliber describe --config tutorial-checks.json --output-format text docs-site/src/content/docs/explanation/using-omnicaliber.md
```

Only the first report should list `project-checks/tutorial-outcome`.
Use the same test with your configuration and two paths in your project.
