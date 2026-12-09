# Documentation site

Astro Starlight builds the public documentation at
`https://omnicaliber.github.io/omnicaliber/docs/`.
[ADR 0039](../docs/decisions/0039-starlight-documentation-site.md) records the
choice and deployment layout.

## Write content

Follow the documentation specification
and [author guide](WRITING.md). The site uses Diátaxis and ASD-STE100 Issue 9.
The specification records the project-specific exceptions.

## Develop

Use Node 24.12 or later and npm. From the repository root:

```sh
npm --prefix docs-site ci
npm --prefix docs-site run dev
```

Open `http://localhost:4321/omnicaliber/docs/`. Add Markdown pages under
`src/content/docs/` with `title` and `description` frontmatter. Starlight renders
the page title, so start body headings at level two. Add pages to the sidebar in
`astro.config.mjs`. Internal absolute links must include `/omnicaliber/docs/`.

The source repository is private and the built site is public. Keep contributor
contracts in `docs/requirements/` and decisions in `docs/decisions/`; link to them
rather than copying them into the site. While the repository is private, note
that those links need repository access.

## Check and build

```sh
just docs-site-check
npm --prefix docs-site run preview
```

After installing the playground dependencies and Playwright Chromium, run
`npm --prefix playground run test:docs` to check navigation and search in a
browser at the production subpath.

The build writes `docs-site/dist/` and includes a Pagefind search index.
`just browser-check` also runs the site check and build. The repository's Markdown hooks
and prose checks also cover site content.

Commit `package-lock.json` with dependency changes. Dependabot applies a seven-day
cooldown; direct npm updates require checking release age during lockfile review.

## Deploy

The public repository hosts the site. Its Documentation and browser demo
workflow builds both applications and copies `docs-site/dist/` into
`playground/dist/docs/` before uploading a single Pages artifact. The playground
remains at `/omnicaliber/`. Documentation lives at
`/omnicaliber/docs/`, including its scripts, styles, and search index.

Only `main` pushes in the public repository deploy. PRs and forks build the site
without publishing it. GitHub Pages must use GitHub Actions as its build source.
