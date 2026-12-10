---
documentation-type: reference
title: Integrations
description: Available interfaces and their limits.
---

This page lists the available integrations and their access requirements.

## Browser playground

The [playground](/omnicaliber/) accepts UTF-8 text and Markdown. It accepts a
maximum of 10 files. Each file can contain a maximum of 256 KiB.

Local rules run in a Web Worker. Model checks use OpenRouter and a session-only
API key. They send selected content to the provider.

## Obsidian

The Obsidian plugin checks the current note. A user can select a finding to see
its source location.

## Python and JavaScript

Python and JavaScript projects use the CLI to check their documents. Workers in
Python or JavaScript add project rules to the CLI. The native software
development kits, or SDKs, give document snapshots and source locations to
programs. They support synchronous custom rules. See
[Use OmniCaliber in a Python or JavaScript project](/omnicaliber/docs/how-to/python-javascript-projects/).

## Agent and editor protocols

The Model Context Protocol, or MCP, server gives checks for agents.
The Language Server Protocol, or LSP, server gives diagnostics for editors.

## Source documentation

These documents are in the source repository:

- [Obsidian installation](https://github.com/omnicaliber/omnicaliber/blob/main/obsidian/README.md)
- [SDK specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/bindings.md)
- [MCP specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/mcp.md)
- [LSP specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/lsp.md)
