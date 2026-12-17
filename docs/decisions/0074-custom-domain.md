---
status: accepted
date: 2026-12-17
visibility: public
---

# 0074: Serve documentation from the root of www.omnicaliber.com

## Context

GitHub Pages serves the homepage at `https://www.omnicaliber.com/`. The build
still added the repository name to asset paths. Browsers requested stylesheets
and scripts under `/omnicaliber/_astro/`, but Pages served them under `/_astro/`.
The page loaded without styles and search failed.

## Options

We could put the build in an `omnicaliber/` directory and redirect visitors
there. That would keep the repository name in every guide and asset URL.
Building at the domain root lets local previews exercise the same paths
as the deployed site.

## Decision

Use `https://www.omnicaliber.com/` as the canonical site URL. Build at `/`
in both repositories. The export keeps site paths unchanged. This supersedes
the host and base path rewrite in
the original hosting decision. The public repository still
deploys the documentation and playground together on GitHub Pages.
[ADR 0070](0070-pages-root.md) still places the playground at `/playground/`.

## Consequences

The [Astro configuration](../../docs-site/astro.config.mjs), CLI, editors
and package metadata must agree on the site URL. Links in older binaries
can still point to the previous host. The
[browser tests](../../playground/docs-tests/site.spec.js) check the canonical
URL, navigation and search at the root. The
hosting specification
defines the deployment checks.
