---
status: accepted
date: 2026-12-05
visibility: public
---

# 0039: Publish documentation with Astro Starlight

## Context

OmniCaliber needs searchable user documentation across its CLI, browser,
SDKs, and editor integrations. The README and golden specifications currently
carry most of that information. The existing GitHub Pages deployment hosts
the playground at `/omnicaliber/`.

The agent-browser-shield project already uses Astro Starlight and GitHub Pages.
Using the same generator lets contributors reuse their knowledge of its content
format and configuration.

## Options

[Starlight](https://starlight.astro.build/) supplies navigation, search, and a
Markdown documentation theme on Astro. It also supports custom components when
an example needs interaction.

[VitePress](https://vitepress.dev/guide/what-is-vitepress) offers a Markdown site
with Vue components. We have no docs-specific Vue requirement that outweighs
reuse of Starlight experience.

[Docusaurus](https://docusaurus.io/docs) offers React components and built-in
versioned documentation. Maintaining release-specific copies is unnecessary
while this project is experimental.

[mdBook](https://rust-lang.github.io/mdBook/) fits a Rust handbook and can test
Rust examples. Our documentation spans several runtimes and independently
navigable integration guides, so we prefer Starlight's site structure.

## Decision

Use Astro Starlight in `docs-site/`, with Markdown content in
`docs-site/src/content/docs/`. Keep the existing golden specifications and ADRs
in `docs/` as the authoritative contracts and decision history. User guides
link to those sources instead of copying them.

Organize the site with Diátaxis. Use ASD-STE100 Issue 9 for technical prose.
The documentation specification defines
the requirements, terminology policy, review evidence, and project exceptions.

Publish the site at `/omnicaliber/docs/` through the existing GitHub Pages
workflow. Assemble the documentation and playground into one artifact so a
successful deployment includes both. The playground keeps its root URL.

Use npm and a committed lockfile, matching this repository's other web packages.
Use Starlight's default layout and search. Publish one current documentation
version while the project remains experimental; revisit versioning when stable
releases need distinct documentation.

## Consequences

Contributors maintain an additional Node package. The local gate and PR workflow
must type-check and build it, and Dependabot must cover its dependencies.

The site is public even though the source repository is private. Publish only
intended user guidance. Links to specifications and ADRs require repository
access; the site must identify that restriction.

A failed documentation build prevents deployment of the combined artifact.
The deployment workflow retains its playground smoke test. Site checks must
exercise the documentation subpath and search assets.

See the documentation contract,
[site guide](../../docs-site/README.md),
[configuration](../../docs-site/astro.config.mjs), and
deployment workflow.
