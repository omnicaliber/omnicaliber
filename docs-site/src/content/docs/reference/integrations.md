---
documentation-type: reference
title: Integrations
description: Available interfaces and their limits.
---

This page lists the available integrations and their access requirements.

## Browser playground

The [playground](/playground/) accepts UTF-8 text, Markdown, MDX, <!-- omnicaliber-disable-line omnicaliber/references-exist: Pages copies the playground from a separate build. -->
code, structured records, and TOML, as well as images, audio, PDF, and DOCX files. It
accepts a maximum of 10 files. Each text file can contain a maximum of 256 KiB.

Deterministic checks run in a Web Worker. Model checks use Chrome's on-device model or
OpenRouter with a session-only API key. OpenRouter checks send selected content
to the provider.

The GitHub issue rule for TODOs sends each referenced issue's
owner, repository, and number to `api.github.com`, without credentials. It sends
no file content. Audio and image checks download pinned model files from
Hugging Face. They send no file content.

## Obsidian

The Obsidian plugin checks the current note. A user can select a finding to see
its source location.

## Python and JavaScript

Python and JavaScript projects use the CLI to check their documents. Workers in
Python or JavaScript add project rules to the CLI. The native software
development kits, or SDKs, give document snapshots and source locations to
programs. They support synchronous custom rules. See
[Use OmniCaliber in a Python or JavaScript project](/how-to/python-javascript-projects/).

## pre-commit

The `omnicaliber` hook for pre-commit checks the changed files in each commit. It
installs the CLI. A second hook uses the CLI on your `PATH`. See
[Check files before each commit](/how-to/pre-commit/).

## GitHub Actions

The reporting action shows the findings of a SARIF report from the CLI. It writes
review comments on the lines that a pull request adds, or annotations on the
workflow run. The job summary also gives the findings.
Install the CLI separately before the workflow runs the check.
Use [`github/setup-cache`](/how-to/github-cache/) to reuse model decisions across runs.

<!-- TODO(release:0.13.0): Verify availability of the setup action. -->

**Unreleased.** The separate [`github/setup` action](/how-to/github-pull-requests/) installs the CLI version that you specify.

## Agent and editor protocols

The Model Context Protocol, or MCP, server gives checks for agents.
The Language Server Protocol, or LSP, server gives diagnostics for editors.

## Source documentation

These documents are in the source repository:

- [Obsidian installation](https://github.com/omnicaliber/omnicaliber/blob/main/obsidian/README.md)
- [GitHub action](https://github.com/omnicaliber/omnicaliber/blob/main/github/README.md)
- [SDK specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/bindings.md)
- [MCP specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/mcp.md)
- [LSP specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/lsp.md)
