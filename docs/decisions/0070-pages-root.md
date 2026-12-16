---
status: accepted
date: 2026-12-15
visibility: public
---

# 0070: Serve the documentation at the GitHub Pages root

## Context

[ADR 0039](0039-starlight-documentation-site.md) gave the playground the
site root. A visitor who follows the project website link loads the browser
application even when they want installation instructions or a rule reference.

## Options

Keeping the playground at the root preserves existing links and puts the
editor one click closer. Serving the documentation there gives visitors a
choice of the browser, CLI and SDK guides before they load the editor.

## Decision

Serve the Starlight overview at the project root and the browser application
under `playground/`. This supersedes the path choice in ADR 0039. Keep both
applications in the same Pages deployment so that a release of the site
updates navigation in both directions together.

## Consequences

The CLI and editors must link to `reference/rules/` under the site root.
Existing bookmarks and links emitted by older binaries under `docs/` can
break. Update external domain forwarding to the project root when the new
site goes live. The configuration schema keeps its URL under `schemas/`.
