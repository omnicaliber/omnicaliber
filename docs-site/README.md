# Documentation site

Astro Starlight builds the public documentation at
`https://www.omnicaliber.com/`.
[ADR 0039](../docs/decisions/0039-starlight-documentation-site.md) records the
choice of Starlight.

## Write content

Follow the documentation specification
and author guide. The site uses Diátaxis and ASD-STE100 Issue 9.
The specification records the project-specific exceptions.

The site follows the public mirror's `main`. Write examples in the feature PR.
Check availability against the published CLI, including alpha releases.
A tag or draft alone does not establish availability.

For a new command, put this note below its heading and above the example.
For a new flag or default, put it beside that change only.

```markdown
<!-- TODO(release:0.12.0): Verify that the command shipped. -->
**Unreleased.** This notice applies before publication.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If your release lacks this command, [build the CLI from `main`](/how-to/build-cli/).
```

Replace `0.12.0` with the expected CLI version. Start a new paragraph for
the label immediately after the comment. The version stays out of the
rendered page. Keep the release link in the same paragraph as the label.
Link to the release list because the target version can change.

In the ordinary release PR, test each due feature with the release build.
Remove its comment and notice if it works. Give a delayed feature a new
review version. Update the installation examples together and run
`python3 scripts/check_release_docs.py v0.24.0` with the target tag.
Pages keeps the previous site until the release notes confirm verification
of the CLI, worker and hook. For corrections to older guides, check the
[release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
Keep source build instructions for development and for platforms without binaries.

## Develop

Use Node 24.12 or later and npm. From the repository root:

```sh
npm --prefix docs-site ci
npm --prefix docs-site run dev
```

Open `http://localhost:4321/`. Add Markdown pages under
`src/content/docs/` with `title` and `description` frontmatter. Starlight renders
the page title, so start body headings at level two. Add pages to the sidebar in
`astro.config.mjs`. Start internal links at the site root, as in `/how-to/install/`.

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
workflow builds both applications and copies `playground/dist/` into
`docs-site/dist/playground/`. It uploads `docs-site/dist/` as one Pages
artifact. The site root serves the documentation. The playground runs at
`/playground/`.

Only `main` pushes in the public repository deploy. PRs and forks build the site
without publishing it. GitHub Pages must use GitHub Actions as its build source.
