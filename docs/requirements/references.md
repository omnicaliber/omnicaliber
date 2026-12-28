---
visibility: public
---

# Cross-artifact references

## Scope

The Rust reference service checks whether local file references and configured
symbolic references resolve to unique targets in a declared project inventory.
The CLI can build inventories from local project roots. Rules can reuse the
index or supply a custom resolver through `ReferenceResolver`.

Markdown parsing only resolves reference labels to destinations. It does not
check whether those destinations exist. `omnicaliber/references-exist` is an
ordinary, opt-in rule that checks them against the inventory, including targets
outside the files selected for linting.

## Inventory and resolution

- An inventory shall declare named project scopes and whether each scope is
  complete. Targets shall carry a project, a canonical project-relative path,
  and a nonempty revision supplied by the caller. Revisions record provenance;
  the service shall not verify revision labels against Git or content hashes.
- Building an index shall reject duplicate project names, reference type names,
  and paths within a project, undeclared target projects, noncanonical paths,
  and invalid reference type regexes. Each regex shall contain a named `id` capture.
- Definitions shall map identifiers to targets. Duplicate identifiers shall
  remain visible as multiple candidates, in project-relative path order.
- Resolution shall distinguish `Resolved`, `Directory`, `Missing`,
  `MissingFragment`, `Ambiguous`, and `Unavailable`. `Resolved` carries a file's
  target. `Directory` carries a project and path, because a directory has no content
  or revision of its own. Only a complete scope can establish absence or uniqueness.
  Missing or incomplete projects shall produce `Unavailable`, even when an
  indexed candidate exists.
- Bare symbolic references shall use the referring target's project. An
  explicit project qualification shall select only that project. Resolution
  shall not search unrelated projects as a fallback.
- The index shall perform no filesystem or network access. Callers shall build
  a new index when their inventory changes. It shall not silently refresh
  targets while checks run.
- A host may supply a `TargetSource`, which the index asks for the content of a
  file only when a link names a fragment in it. The index shall keep what it
  learns from that content for its lifetime. The index shall also tell the source
  each path that a result depends on, including a missing one or one through a symlink, so a host such as
  [watch mode](cli.md#watch-mode) knows when to check again.

## Rule-defined reference types

A reference type shall contain a unique name and a regex for reference occurrences.
The `inline_code` and `code_blocks` flags say which code the regex reads. The type
shall also set exactly one of two fields, which says what
its captures mean:

- `definitions`, a regex over target paths, makes each capture an identifier.
- `paths_from` makes each capture a [file path](#file-paths-in-code).

Every pattern shall capture `id`; the reference pattern may capture `project`.
Identifiers shall compare exactly, including case and leading zeros.
Occurrences or definitions with no nonempty identifier are not usable;
index construction shall reject such matched definitions, and extraction shall
skip such reference matches.

The engine shall provide no built-in symbolic naming conventions. ADRs,
requirements, tickets, and other identifier schemes belong to rules or project
configuration. The [example configuration](../../examples/reference-types.json)
defines this project's ADR convention explicitly; no ADR regex or filename
layout shall be embedded in production Rust code.

`ReferencePattern::new(name, pattern, code)` shall compile a rule-defined
reference type independently of any inventory or definition strategy. Its
`extract` method shall return typed occurrences with original source spans.
Rules may resolve those occurrences using any `ReferenceResolver`, including
resolvers that do not use file paths. `ReferencePattern::paths` shall do the same
for a pattern that captures file paths. `ReferenceType` shall configure the two
strategies that `ReferenceIndex` resolves.

An optional `documents` array shall limit a reference type to the referring
documents whose project-relative path matches one of its globs. The globs have the
[syntax of `overrides`](rules.md#path-scoped-overrides). An empty array, an invalid
glob, or a glob that starts with `!` shall fail index construction. A glob that
matches no file is not an error. A document's paths through [symlinks](#symlinks)
shall count like its own path, so `CLAUDE.md` selects the file that it links to. A
project past the symlink path limit shall fail index construction when a reference
type sets `documents`. The array limits only its own reference type. Links and other
reference types in the document are still checked, which disabling the rule with an
override would not allow.

Extraction shall inspect literal source spelling in Markdown text nodes and,
when configured, inline code and [code blocks](#code-blocks). It shall exclude
raw HTML and link destinations from symbolic matching. It shall not join
matches across Markdown nodes or decode entities before symbolic matching.
Each occurrence shall retain its original half-open UTF-8 byte span. Link
labels may contain symbolic references independently of their destinations.

## Identifiers in local link text

`omnicaliber/link-text-matches-destination` is off by default. Its
[example configuration](../../examples/docs/spec-driven/link-rules.json)
checks decisions and requirements. Each entry in the nonempty `options.patterns`
array shall have a unique, nonblank `name` and two regular expressions,
`label` and `destination`. Both require a named `id` capture. Use the same
destination expression as the symbolic type's `definitions` when the two
policies cover the same paths. Separate settings let a project check link
text without treating every mention in prose as a local citation.

For each Markdown or MDX link node, use its own decoded text and inline code
in document order. Keep text inside emphasis. Use a space for a line break or an embedded
image so text on either side cannot form a new ID. Skip the image description.
Exclude the title and the reference key in `[ADR-0001][storage]`. Inline and
reference-style links use the same parsed destination. Skip images, raw HTML
links, external destinations and email links.

Each pair shall check every distinct nonempty ID in the label. A label
without an ID makes no claim. Resolve the local file through the project
resolver without the fragment. Apply the shared definition matcher to the
resolved project path. Compare strings exactly, including case and leading
zeros. For each disagreement, report the link span, the pair name as
`reference_type`, the claimed ID and the related file when available.

- A link that names `ADR-0001` and opens `docs/adr/0002-api.md` gives
  `id-mismatch` with both IDs.
- If the link opens `docs/specs/0001-api.md`, it gives `wrong-destination` despite
  the matching number. A directory also fails. Skipping unmatched paths would accept
  a citation to a different kind of record.
- A matching definition without a usable ID, an ambiguous file resolution
  or unavailable inputs shall give an execution failure. Keep other findings.
  A missing file leaves no target to compare. Enable `omnicaliber/references-exist`
  to report missing files, invalid fragments and missing or ambiguous symbolic
  IDs independently. A path match cannot establish symbolic uniqueness.

An archive can use a number absent from the local project.

```markdown
[ADR-9998](https://example.org/archive)
```

The external URL supplies no local identity. Symbolic extraction still reads the label. Limit that type's
`documents` to current sources or use a distinct archive prefix outside the
pattern. Exclude local historical reports with a rule override. Reuse of an
ID can make both sides agree today. Check the original revision in that case.

### Comparison with other link checks

[Rustdoc's redundant explicit links lint](https://doc.rust-lang.org/rustdoc/lints.html#redundant_explicit_links)
compares an explicit target with the one inferred from link text. We use that
comparison to find disagreement. We keep explicit destinations because Markdown
readers need them. [Markdownlint MD051](https://github.com/DavidAnson/markdownlint/blob/main/doc/md051.md)
checks fragments. Keep that separate so a broken anchor cannot hide a wrong file.

[Sphinx](https://www.sphinx-doc.org/en/master/usage/referencing.html) and
[JetBrains Writerside](https://www.jetbrains.com/help/writerside/semantic-markup-reference.html)
can derive captions from targets and allow custom text. Writerside also checks
target availability. Preserve descriptive captions because a writer may cite
one section of a record. Generating titles would change the author's words.

[Research on hyperlink descriptions](https://www.sciencedirect.com/science/article/abs/pii/S1071581908001468)
uses navigation data to identify confusing menu labels. An exact ID comparison
needs no traffic history. It cannot assess general clarity. These sources give
no estimate of false positives for renumbered historical citations.

## Matches for file-set workers

A [file-set rule](rules.md#collecting) can ask for `references` on a set of Markdown
or MDX files. For example, a checkout and an installed command can both name
`skills/example/SKILL.md`. Resolving that file says nothing about whether an
installer creates a link under `$HOME`. The [worker](../../examples/file-sets/README.md#check-installation-paths)
can tell which command the author wrote.

The host shall select all configured types that apply to the member's inventory
path. The usual `documents`, `inline_code` and `code_blocks` settings apply.
Ordinary links and images have no configured type and shall contribute no match
of their own. The host shall use the Markdown parser on the captured file or the
MDX parser for MDX, including [comments](#comments-in-mdx). Enabling
`omnicaliber/references-exist` is independent of this input.

- `origin` shall identify the referring file by project, path and revision.
  The request's `path` is still relative to the configuration directory.
- Each entry in `matches` shall give the configured `reference_type`, `spelling`,
  `span` and `resolution`. The span runs from the first byte of the **whole regex
  match** to just past its last byte, starting at zero in the request's UTF-8
  snapshot. Spelling is that exact slice, including any prefix outside `id`.
  A worker can therefore see `$HOME/.agents/` even when only the remaining path
  goes to the resolver. Built-in path findings still cover just `id`.
- Each match shall also give the exact text of the named capture in `id` and
  its half-open UTF-8 byte range in `id_span`. Both spans start counting at the
  beginning of the file, including for matches inside MDX comments. Slicing
  the file at `id_span` shall recover `id`, even when resolution fails.
  If the group didn't participate or captured an empty string, skip that match.
  A pattern without a named `id` group still fails index construction.
- Sort by start, then end, then declaration order. Keep repetitions and
  overlaps across types, even for the same target. An empty array means no
  applicable pattern matched.
- `resolution.kind` shall distinguish `resolved` with its `target`, `directory`
  with `project` and `path`, `ambiguous` with ordered `candidates`, and `missing`
  or `unavailable` with a `reason`. Configured paths treat fragment markers
  literally. Only Markdown destinations can have missing fragments.

A missing or ambiguous target is a result the worker can judge. An unavailable
resolution, an inventory gap or a span the host can't map shall fail the member
and keep usable matches and facts. Without an inventory, an inventoried origin
or a readable document, collection for that member shall fail. The host shall
never substitute a successful empty collection for a failed extraction.

### Preview configured references

From the repository root, inspect the [sample](../../examples/rule-cycle/sample.md).

```sh
omnicaliber reference preview --config examples/rule-cycle/policy.json examples/rule-cycle/sample.md
```

Require the action before the source path. The CLI audit
found that `--no-cache describe` tried to open a file named `describe`.
[Ruff 0.5.0](https://github.com/astral-sh/ruff/releases/tag/0.5.0) removed
`ruff PATH` in favor of `ruff check PATH`. Apply that boundary inside
[`reference`](cli.md#preview-configured-references). Reject `reference FILE`
even when the file exists so a mistyped action cannot select a file.

Use the file-set worker collector above, including its document filters,
resolution, size limit and error handling. Return `origin`, `matches` and
an array of `errors`. Add one-based `line` and byte `column` for the start
of each full match. Only configured patterns participate. A successful
preview says nothing about which rules ran or what they would report.

The pattern captures `.env` at line 3, column 6 and resolves `sample.md`
to the source file. It captures `posts/${slug}.md` literally on line 4.
The target is missing. The author decides whether to exclude dynamic paths.
The anchored pattern skips `sample.mdx`.

[Semgrep Playground](https://semgrep.dev/blog/2022/new-playground/) lets
authors try a pattern against sample code. Keep that immediate comparison
on local files so Astro authors can see the same inventory as a check.
[IntelliJ IDEA](https://www.jetbrains.com/help/idea/tutorial-finding-and-replacing-text-using-regular-expressions.html)
highlights regex matches. Keep the full spelling and add capture offsets
and resolution because highlighting alone cannot distinguish a wrong
capture from a missing file. Neither example establishes which dynamic
expressions a site will expand.

[RegViz](https://assets.empirical-software.engineering/pdf/icse14-regviz.pdf)
shows the substring for each group inside a match. Adapt that distinction
to the named identifier. Omit the regex diagram because the author needs
to compare the capture with a project path. The paper does not evaluate
project resolution.

### Capture offsets across languages

Match `@(?<id>x)(?<suffix>y)?` against `😀@x` (use `(?P<name>...)` in Python).
All three engines distinguish the full match `@x` from the named group `x`.
We keep both so a worker can inspect the prefix and underline the ID.

- Rust [`Captures::name`](https://docs.rs/regex/latest/regex/struct.Captures.html#method.name)
  returns a [`Match`](https://docs.rs/regex/latest/regex/struct.Match.html)
  with byte range `5..6` for `id` and returns `None` for `suffix`. We use
  these byte offsets because workers can slice the same UTF-8 snapshot directly.
- Python [`re.Match.span`](https://docs.python.org/3/library/re.html#re.Match.span)
  on a string gives `(2, 3)` in Unicode code points. For `suffix`, `group`
  gives `None` and `span` gives `(-1, -1)`.
- JavaScript [RegExp indices](https://tc39.es/ecma262/multipage/text-processing.html#sec-makematchindicesindexpairarray)
  with the `d` flag give `[3, 4]` in UTF-16 code units at `indices.groups.id`.
  Both `groups.suffix` and `indices.groups.suffix` are `undefined`.

We reject character and UTF-16 offsets because converting either to bytes
requires the preceding text, which a worker may never receive. We omit matches
without a usable ID because they name no target. A sentinel range or an absent
field would leave workers with a reference they can't locate.

### How other tools share references

[JetBrains' IntelliJ IDEA plugin API](https://plugins.jetbrains.com/docs/intellij/references-and-resolve.html)
lets an extension inspect a use separately from the declaration it resolves to.
We keep that distinction. The basic `resolve()` call can return `null`. That
answer alone would leave a worker guessing whether the file is missing or the
host couldn't check the project.

The open-source [typescript-eslint parser services](https://typescript-eslint.io/developers/custom-rules/)
let a rule ask for the symbol at a syntax node. We share the host's work too.
Calling back for every match would add a round trip per use across the worker
process boundary. Sending all matches costs more bytes when a rule wants only
one type, but keeps collection to one request per member and set.

[Basten et al.'s M³ model](https://homepages.cwi.nl/~jurgenv/papers/SWAN2015.pdf)
relates physical use sites to logical names. We keep both ends of that relation.
A pair of locations alone would force a worker to fetch the source to see the
installation prefix. Copying the spelling lets the worker check the command
without reading the rest of the file.

## File references

- Markdown links and images, including effective reference-style links, shall
  supply decoded destinations. Diagnostics shall anchor to the full link or
  image source envelope.
- Paths shall resolve relative to the referring file. A leading `/` shall mean
  the project root. `.` and `..` shall normalize lexically; escaping the root
  shall produce a missing-target finding. Backslashes are unsupported.
- A path that names no file shall resolve to a directory when the inventory holds a
  file or symlink below it. The project root is such a directory. The directory
  needs no README or index file. Any other directory shall be missing, because
  Git records no empty directories. That covers a directory that holds only ignored
  files when the project sets `"gitignore": true`, and a submodule that isn't
  checked out.
- An image that resolves to a directory shall produce a finding with the code
  `missing`, because a directory has no image to show.
- A trailing slash shall not change the result, so `target.md/` resolves to the
  file `target.md`.
- Directory and trailing-slash results follow repository browsing. They don't show
  that a published site serves the same URL.
- Percent escapes shall decode as UTF-8. Invalid escapes or invalid UTF-8 shall
  produce `Unavailable`. Queries shall not change the target file.
- External URL schemes and protocol-relative URLs shall be outside extraction.
  There shall be no network request or external URL availability claim.
- Email autolinks such as `<support@example.com>` shall be outside extraction. The
  link syntax decides this, not an `@` in the destination, so an inline link to
  `notes@example.md` is still a file reference.
- A missing target shall produce `Missing`, also when the link has a fragment.
  Empty destinations shall refer to the source file, and an empty fragment shall
  require only file existence. Other fragments follow
  [the target project's options](#link-fragments).

### Published site routes

A site can serve `/omnicaliber/how-to/install/` from
`docs-site/src/content/docs/how-to/install.md`. To check those links, save
this project input at the repository root and pass it to `--project` with
`omnicaliber/references-exist` enabled.

```json
{
  "projects": [
    {
      "name": "local",
      "root": ".",
      "revision": "working-tree",
      "gitignore": true,
      "heading_anchors": "gfm",
      "site_routes": [
        {
          "prefix": "/omnicaliber/",
          "source": "docs-site/src/content/docs"
        }
      ]
    }
  ]
}
```

Each project defaults to an empty `site_routes` list. A prefix is `/` or a
decoded absolute path with a trailing slash. Index construction shall reject
duplicate prefixes, queries or fragments in prefixes, and noncanonical path
components. A source is a canonical project-relative directory or `.` for the
project root.

For a root-relative link or image, decode and normalize the path before
matching. The longest case-sensitive prefix wins at a segment boundary.
A trailing slash makes no difference, including at the prefix itself.
Relative links, paths captured by reference types, paths outside the prefixes
and paths whose final component below the prefix contains a dot keep their
ordinary file semantics. This leaves links to assets and explicit source files
alone. External URLs stay outside the check.

- `extensions` defaults to `["md"]`. Require a nonempty list of distinct
  ASCII alphanumeric suffixes without dots. Try each suffix for both
  `how-to/install.md` and `how-to/install/index.md` under the source directory.
  At the prefix itself, try only index files unless `landing_page` names
  a canonical project-relative file. In that case check only that file.
  Record every lookup for watch mode, even after a failure.
  A directory alone cannot supply a page. There is no fallback to a repository
  path or a shorter prefix.
- Follow the project's symlink rules. Two distinct files mean `Ambiguous`,
  even if only one has the heading. An incomplete scope or a candidate that
  can't be checked means `Unavailable`. With no matching file, report `Missing`
  for the route. Generated pages and redirects without Markdown sources can
  therefore produce findings.
- For one file, apply the same [fragment checks](#link-fragments) and query
  handling as a direct link to it. A missing heading produces `MissingFragment`.
  Findings keep the referring link's span. The check cannot verify what a
  deployed server returns or which anchors a different renderer adds.

#### Route sources

[Astro pages](https://docs.astro.build/en/basics/astro-pages/) can mix MDX
and Markdown. A project can also use an Astro page to list posts from a
collection. We follow that layout with `"extensions": ["md", "mdx"]` and
`"landing_page": "src/pages/posts.astro"`. We check that the file exists.
We cannot infer its generated routes or anchors from the extension.

[Mintlify validation](https://www.mintlify.com/docs/cli/commands) warns
about URL collisions. We report ambiguity because choosing by extension
order could hide a broken link. Like [MkDocs](https://www.mkdocs.org/user-guide/configuration/),
we distinguish source paths from site URLs. We defer package root inference.
Nested packages can each contain a README and neither source establishes
which root a relative link should use. We also defer following moved ADRs
in source comments. A move can preserve the same decision. Treating it as
a replacement would wrongly mark citations stale. Use explicit path checks
for old locations until the project supplies a move map.

#### Comparison of route and anchor checks

[Mintlify's authoring rules](https://www.mintlify.com/library/mintlify-agent-skill)
use root-relative links without the source extension. Its
[link checker](https://www.mintlify.com/library/documentation-linting)
reports internal links before deployment. We follow both conventions for
published pages. Applying them throughout the repository would change the
meaning of existing file links. Mintlify's description doesn't establish how
it checks individual fragments, so we require an explicit heading style.

[JetBrains Writerside](https://www.jetbrains.com/help/writerside/semantic-markup-reference.html)
lets authors name an anchor in a target topic and mark a link as nullable
when the topic is absent. We likewise check anchors within the selected
document. Silently dropping a link to an absent topic would hide a broken
route in an already authored Markdown file, so we report it.

[MkDocs](https://www.mkdocs.org/user-guide/configuration/) shows how a page
and a directory index can produce the same directory URL. It also distinguishes
a missing target from a missing anchor. We keep that distinction and check
both possible sources. MkDocs can warn about a directory URL in Markdown and
suggest the source path. Here the URL is intentional, so we accept it when
the source is unique. Checking source headings costs less than building the
site but misses anchors that plugins generate.

A search for academic work on static HTML link checking, fragment validation
and site generation found [Fernández et al. on Strudel](https://www.cs.du.edu/~leut/4423/papers/strudel.pdf).
Strudel separates site structure from source data and generates HTML from a
site graph. We keep the separation. A prefix and a list of candidate paths suffice for
this layout, so we avoid requiring a graph query and HTML generation. The
paper describes forward generation. We found no direct evaluation of mapping
published routes back to Markdown headings.

### Link fragments

Two options of the target's project enable fragment checks. Each describes one
behavior of the site where people read the files, and not the site itself, because
sites can share one behavior and differ in the other.

- `heading_anchors` names the style that turns headings into anchors. `gfm`, the
  style of GitHub's file view, is the only value.
- `line_links` says whether fragments such as `#L10` name lines. It defaults to
  false.

A nonempty fragment that needs an option which the project doesn't set shall
produce `Unavailable`.

#### Headings

With `heading_anchors`, a fragment in a `.md` or `.markdown` file shall resolve when
it names one of these:

- A heading's anchor. The `gfm` style takes the heading's text, lowercases it,
  removes everything except letters, marks, digits, connectors, joiners, hyphens,
  and spaces, and replaces each space with a hyphen. A repeated anchor gets the first
  free suffix, as in `#setup-1`. Inline markup doesn't count, image descriptions
  are left out, and raw HTML headings count.
- An explicit `id` or `name` attribute in raw HTML, outside code and comments, on an
  element where GitHub keeps it. GitHub removes these attributes from some elements,
  such as `button` and `form`.
- The top of the page: `#top`, or `#readme` in a README.

Fragments shall be percent-decoded. They shall match an anchor exactly or after
lowercasing, with or without the `user-content-` prefix, because GitHub's page
accepts all of these. Frontmatter isn't part of the body. A document's links to
itself shall use the content being checked, not the stored file.

#### Lines

With `line_links`, a line fragment, such as `#L10`, `#L10-L20`, or `#L10C5-L12C3`,
shall resolve in a file that GitHub shows as source when the file has those lines.
Columns are not checked. GitHub ignores line fragments in rendered Markdown. When
`heading_anchors` is also set, they are missing anchors there, and the message
suggests `?plain=1`. With
`?plain=1`, GitHub shows any file as source, and line fragments are checked.

#### Results

A fragment that names nothing shall produce `MissingFragment`. These shall
produce `Unavailable`:

- a fragment on a directory;
- any fragment other than a line fragment in a file that isn't rendered Markdown.
  MDX counts as such a file;
- a line fragment in another format that GitHub renders, such as CSV, SVG,
  reStructuredText, or a notebook, without `?plain=1`;
- a text fragment, such as `#:~:text=word`;
- a footnote fragment, such as `#fn-1`, in a file with footnotes, because GitHub
  adds a suffix to these anchors in some views; and
- a fragment in a file whose content is unavailable, isn't UTF-8, or has invalid
  frontmatter.

We took the anchor rules from the output of GitHub's Markdown API, and the
matching rules from github.com in a browser, on 2026-12-13. Three differences remain.
A link to an explicit anchor with capital letters may pass although it doesn't
work: GitHub's page did not scroll to the one example that we tried. A heading that
contains a bare URL with emphasis characters, such as `https://example.com/_a_/b`,
gets a different anchor, because GitHub reads the URL as a link. So does a heading
that contains an unescaped block tag, such as `## The <p> tag`, because GitHub ends
the heading there.

## File paths in code

A path in inline code, such as `` `src/config.py` ``, shall be a reference only when a
reference type with `paths_from` matches it. There shall be no built-in path pattern.
The pattern matches source text including the backticks, so `^` and `$` can require
that the whole code span is a path. With such a pattern, commands, package names,
placeholders, and globs aren't references.

- `"paths_from": "project"` shall resolve a path from the project root.
  `"paths_from": "document"` shall resolve it from the referring document's
  directory, as for a link. With either value, a leading `/` means the project root.
- `.`, `..`, directories, symlinks, and a path that escapes the root shall have the
  same results as in [file references](#file-references). Names compare exactly,
  including case, on every operating system.
- The captured text is a literal path, not a URL. `%20`, `?`, `#`, and `:42` in the
  capture are part of the file name. A pattern can match a suffix outside the `id`
  capture, as `(?::[0-9]+)?` does for `:42`. Then the file is checked and the line is
  not. A pattern that matches neither form leaves the code span unchecked.
- A captured path that contains a backslash shall be `Unavailable`.
- A `project` capture shall select that project with `"paths_from": "project"`. With
  `document`, index construction shall reject it.
- The occurrence's span shall be the `id` capture, without the backticks, spaces,
  project, or suffix that the pattern also matches. Our regular expressions have no
  lookbehind, so a pattern often has to match the character before a path. For an
  identifier, the span shall be the whole match, because `0001` alone is a poor
  excerpt of `ADR-0001`.
- A path in a link label or image description shall not be a reference. The
  destination says which file is meant, and it can be in another repository.

`omnicaliber/stale-adr-reference` shall treat a path that resolves to a record like
a link to that record.

The [path example](../../examples/docs/path-references/project.json) has a pattern
for Python files. The how-to guide documents it, and CLI tests run it.

## Code blocks

`"code_blocks": true` shall let a reference type match inside fenced and indented
code blocks. The default is false. The option works with `definitions` and with
`paths_from`, and it is independent of `inline_code`.

- The pattern shall see one line of content at a time, without its line ending. `^`
  and `$` match the ends of that line. A match can't span two lines, so a path that a
  shell command splits with `\` isn't found.

- The line shall not include the indentation or quote markers that belong to the
  block's container. The fences and the info string are not content, so
  ```` ```js title="src/app.js" ```` is no reference.

- A finding shall cover the exact source bytes of the path, or of the whole match for
  an identifier, also in a block inside a list, a block quote, or an MDX component.

- The option applies to every language. The pattern decides what is a path, and
  `documents` limits the files.

- Each rule that reads configured references shall see these matches. That includes
  `omnicaliber/stale-adr-reference`. A project that doesn't want an ADR pattern to
  match in examples leaves `code_blocks` off for that type.

- A comment inside a code block is content, not a directive. A region directive
  around the block suppresses findings in it. `omnicaliber-disable-next-line` before
  the block covers only the opening fence.

  ````markdown
  <!-- omnicaliber-disable omnicaliber/references-exist -->

  ```sh
  sh scripts/example.sh
  ```

  <!-- omnicaliber-enable omnicaliber/references-exist -->
  ````

### Code blocks in comparable tools

We checked these on 2026-12-13 by running the named releases on small files and
reading the source that each row links. We only read the Docusaurus source.

| Tool                                                                                                                                                                                                                                                                                                                                                               | Where we align                                                                                                                                                 | Where we differ, and why                                                                                                                                                                                                                                                   |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [lychee 0.24.2](https://github.com/lycheeverse/lychee/blob/lychee-v0.24.2/lychee-lib/src/extract/markdown.rs)                                                                                                                                                                                                                                                      | Code is left out unless the user opts in with a Boolean, `--include-verbatim`. It has no language filter.                                                      | Its option covers inline code and blocks together. Ours are separate, because a path alone in backticks and a path inside a command need different patterns. Its option finds only URLs in code, and we look for paths.                                                    |
| [remark-validate-links 13.1.0](https://github.com/remarkjs/remark-validate-links/blob/13.1.0/lib/index.js), [markdown-link-check 3.15.0](https://github.com/tcort/markdown-link-check/blob/v3.15.0/index.js), and [Docusaurus 3.10.2](https://github.com/facebook/docusaurus/blob/v3.10.2/packages/docusaurus-mdx-loader/src/remark/resolveMarkdownLinks/index.ts) | Link syntax inside a code block is never a link. `code_blocks` doesn't change that.                                                                            | They have no way to check a path in code. Commands in runbooks then go stale without a report.                                                                                                                                                                             |
| [YawLabs ctxlint 0.31.0](https://github.com/YawLabs/ctxlint/blob/v0.31.0/src/core/parser.ts)                                                                                                                                                                                                                                                                       | It reads fenced and indented blocks, one line at a time.                                                                                                       | It reads them by default, and skips a fixed list of 24 languages that users can't change. We leave blocks out by default, because sample code often names files that don't exist. The project decides with its pattern and `documents`.                                    |
| [agentslint 0.1.0](https://github.com/jyablonski/agentslint/blob/v0.1.0/src/agentslint/markdown.py)                                                                                                                                                                                                                                                                | It reads commands in shell and indented blocks.                                                                                                                | It knows certain commands, so it checks `python x.py` and not `cat x`. A built-in list hides what isn't checked. A pattern shows it. It also joins lines that end in `\`, which needs shell syntax. Our pattern reads any language, so it gets single lines.               |
| [@ctxlint/ctxlint 1.1.3](https://github.com/ctxlint/Ctxlint/blob/0a6e86a4e4256816ce417b952063382e0dc45c60/src/rules/stale-file-ref.js)                                                                                                                                                                                                                             | It leaves out fenced blocks to avoid reports about example paths. Our default does the same.                                                                   | It has no option to read them, and it does read indented blocks. We treat both kinds of block alike.                                                                                                                                                                       |
| [markdownlint 0.42.2](https://github.com/DavidAnson/markdownlint/blob/v0.42.2/doc/md010.md)                                                                                                                                                                                                                                                                        | The option name, `code_blocks`, and its type. `disable-next-line` before a block covers only the fence, and a disabled region covers the block.                | The default is true in MD010, MD013, and MD044. Those rules check characters and spelling, which matter in all code. MD010 can ignore a list of languages. We have no such list yet. A directive also works inside a block, where readers see it as part of the example.   |
| [Vale 3.31.0](https://docs.vale.sh/topics/scopes)                                                                                                                                                                                                                                                                                                                  | Prose checks leave code out. Inline code and blocks have separate settings. A comment inside a block has no effect, and a region around it does.               | Its `raw` scope reads the whole file, and a match can span lines and include the fence. We give the pattern only content.                                                                                                                                                  |
| [textlint 16.1.4](https://github.com/textlint/textlint/blob/v16.1.4/docs/txtnode.md)                                                                                                                                                                                                                                                                               | Inline code and blocks are separate. Each rule opts in to reading them.                                                                                        | A rule gets the whole block as one string. Our pattern gets a line, so that `^` and `$` are useful and a match can't join two commands.                                                                                                                                    |
| [CSpell 10.7.0](https://github.com/streetsidesoftware/cspell/blob/v10.7.0/website/docs/Configuration/patterns.md)                                                                                                                                                                                                                                                  | A region around a block suppresses findings in it.                                                                                                             | It reads all code by default, and users exclude blocks with a regex. That suits spelling, but would report example paths here.                                                                                                                                             |
| [@eslint/markdown 9.0.0](https://github.com/eslint/markdown/blob/v9.0.0/docs/processors/markdown.md)                                                                                                                                                                                                                                                               | Reading code blocks is opt-in.                                                                                                                                 | It parses each block as a file of its language, and skips indented blocks and blocks with no language. We match text, so these are read too. A disable comment before a block covers the whole block. Ours always cover lines, so one directive means the same everywhere. |
| [eslint-plugin-mdx 3.10.2](https://github.com/mdx-js/eslint-mdx/blob/eslint-plugin-mdx@3.10.2/packages/eslint-plugin-mdx/src/processors/remark.ts)                                                                                                                                                                                                                 | It reads the JavaScript of an MDX page whether or not its code block option is on. [Our comment check](#comments-in-mdx) is also independent of `code_blocks`. | It lints all of that JavaScript. We read only its comments, because other tools already check imports.                                                                                                                                                                     |

No tool that we checked has a user option to look for repository paths in code blocks.

We have no language filter. lychee has none, and the path checkers have none that a
user can set. A pattern such as `sh (?P<id>...)` already selects commands. If projects need a filter, MD010's list of languages is
the model to consider.

## Comments in MDX

`omnicaliber/references-exist` shall check the JavaScript comments in an MDX file's
expressions and in its import and export blocks, as it checks the comments in a
`.js` file. Each comment is read as Markdown, so its links, configured references,
and code count. `{/* See ADR-0001 */}` is a reference to that record.

- The JavaScript itself holds no references. `import Tabs from './tabs'` isn't checked,
  with or without `code_blocks`. A bundler or type checker already reports a missing
  import, and it knows the aliases and extensions that a pattern doesn't.
- Comments in component props aren't read, because the MDX tree has no
  positions for props.
- A relative link in a `/** */` comment starts from the MDX file. In a source file such
  a link [needs a resolver](rules.md#code-comment-extraction), because a
  documentation generator publishes the comment somewhere else. Nothing does that for
  the exports of an MDX page.
- A suppression shall be an MDX comment in the document, such as
  `{/* omnicaliber-disable omnicaliber/references-exist */}`. A directive inside an
  import or export block, or beside other code in an expression, has no effect on
  these findings. They stay in the report. A `.js` file differs, because each of its
  comments can hold its own `<!-- -->` directive.
- The indentation that the lines of a block comment share is not part of its text.
  Markdown would otherwise read a comment in nested JSX as indented code.
- `omnicaliber/stale-adr-reference` shall leave these comments out, because it doesn't
  check comments in source files. An HTML comment in Markdown remains
  [raw HTML](#rule-defined-reference-types), so its text isn't read.

## Findings and completeness

`check_references` shall accept the calling rule's stable ID, extracted
occurrences, and any `ReferenceResolver`. Findings and suppressions shall use
that rule ID. `omnicaliber/references-exist`, defined in `rules-standard`, shall
apply it to the [reference overlay](#reference-overlay) with the host's
resolver. Missing and ambiguous references shall produce findings,
with finding codes `missing` and `ambiguous`. A fragment that names nothing in an
existing file shall produce a finding with the code `missing-fragment`. Ambiguous
diagnostics shall list all candidate paths and revisions. References to a file, and
links to a directory, shall produce no finding.

Unavailable resolution and invalid source spans shall produce execution failures.
Other completed findings shall remain reportable. Inline suppressions shall
apply to findings, but shall not turn unavailable resolution into a clean
check. The CLI shall support baselines for these findings through its existing
finding-management pipeline.

For [saved comparisons](finding-management.md#when-a-broken-link-disappears),
retain the local links and images from direct Markdown extraction, including
an explicit empty list. Bind the list to the source snapshot and inventory
identity. Record each source span, decoded destination, image flag and the
answer used during evaluation. Preserve the target identity for a resolved
file. Only a complete inventory and a completed rule can supply this evidence.
Never repeat a lookup during comparison.

### Reference types in findings

For a configured path or identifier, each finding shall carry the matching
pattern's exact name in `reference_type`. If two patterns match the same bytes
and both report a missing target, each shall produce its own finding with
`finding_code` set to `missing`. A Markdown link or image has no configured
type. See the [JSON example](cli.md#reference-findings-in-json).

### How other tools record the source of a match

[JetBrains Qodana](https://www.jetbrains.com/help/qodana/qodana-inspection-output.html)
reports the rule, location and inspection properties separately in SARIF.
We keep one rule ID so a single suppression still covers all reference types.
A named field lets consumers filter by type without searching a list of tags.

The open-source link checker lychee records the element, attribute and span on
a [request](https://docs.rs/lychee-lib/0.24.2/lychee_lib/struct.Request.html).
Its [response](https://docs.rs/lychee-lib/0.24.2/lychee_lib/struct.ResponseBody.html)
includes the span and status but leaves out the element and attribute. We also
capture the source when extracting a reference. We keep the type in the report
because even the path and span together can match two patterns.

The [OSSMETER researchers' M3 model](https://homepages.cwi.nl/~jurgenv/papers/D3.2ReportonSourceCodeActivityMetrics.pdf#page=13)
distinguishes physical source locations from logical names such as Java class
and method names. We keep the source span separate too. Encoding the type in
a target name would lose it when resolution finds no target or several.

## CLI project inputs

`--project FILE.json` shall load the project inputs that supply the inventory.
It does not select a rule. The configuration enables
`omnicaliber/references-exist` like any other rule, and `--rule` narrows the
enabled rules. The project input file shall reject unknown fields. Example:

```json
{
  "projects": [
    { "name": "local", "root": ".", "revision": "working-tree" },
    { "name": "platform", "root": "../platform", "revision": "commit-abc" }
  ]
}
```

A project may map [published site routes](#published-site-routes) with `site_routes`.
It may set [`heading_anchors` and `line_links`](#link-fragments) to check
link fragments. The CLI and the MCP server read a target file when a link names a
fragment in it.

Roots shall resolve relative to the project input file. The caller supplies
revision labels and is responsible for their accuracy. Each root shall be a
directory. The loader shall inventory all regular files recursively, except
entries named `.git`. Git ignore rules shall not filter targets unless the
project sets `"gitignore": true`. Then paths ignored by `.gitignore` files inside
the root are left out of the inventory. Ignore files in parent directories, global
excludes, and `.git/info/exclude` shall not apply, so every checkout of the same
tree has the same inventory.

The loader shall continue past an entry that it can't inventory: an unreadable
directory or entry, a nonregular file other than a symlink, or a path that is not
UTF-8 or contains a backslash. With `"gitignore": true`, a `.gitignore` file that
can't be read as UTF-8 is also such an entry, because its rules are unknown. So is
one that is a symlink to a file, because Git doesn't apply its rules. With
a [supersession declaration](#project-relationships),
a Markdown file that can't be read as UTF-8 is also such an entry. A single one
leaves the inventory unable to support a conclusion, so each selected rule that
reads project relationships shall report an execution failure and no finding. The
failure names the first entry in path order and counts the others. Other rules
shall run and report their findings. The exit code is 2 when a rule failed this
way, and the report in every output format shall contain the failure. The MCP
server behaves the same.

An invalid project inputs file shall fail the whole run with exit code 2. That
covers malformed JSON, unknown fields, an invalid reference type or supersession
declaration, overlapping roots, and a root that is missing or not a directory.

A symlink is not such an entry. It follows the [symlink policy](#symlinks).

The loader records observed filesystem membership; it does
not provide an atomic filesystem snapshot or prevent concurrent file changes.

An optional `reference_types` array shall register explicit reference types.
An omitted or empty array shall retain only file-reference checking. Each type shall
use the fields `name` and `references`, one of `definitions` and `paths_from`, and the
optional fields `documents`, `inline_code`, and `code_blocks`. `inline_code` defaults
to true, and `code_blocks` to false.

Named input files shall belong to one declared project. `--project` shall
reject stdin. A selected `omnicaliber/references-exist` shall report an
execution failure for stdin or another input outside the projects. Targets need not themselves
be selected for linting. The CLI shall build the index once, then merge
reference findings with other findings in source-offset and rule-ID order.
Exit codes shall remain 0 for clean checks, 1 for findings, and 2 for incomplete
execution or invalid inputs. Baseline generation shall not succeed when a
reference check is incomplete.

### Symlinks

The loader shall record each symlink as another path to its target, with the same
policy whether or not the project sets `gitignore`. It shall not walk through a
directory symlink, so every file is in the inventory once, under its real path.
A symlink that `.gitignore` leaves out is not recorded.

- A file reference shall follow symlinks in every part of its path, after `.` and
  `..` normalize. Links to `alias.md` and to `linked-dir/file.md` resolve to the real
  file. A path that is absent below a followed directory symlink is missing.
- A symlink shall be followed only to a path that the inventory contains. A
  reference to any other symlink, or to a path below it, shall be `Unavailable`
  and never `Missing`. The reason names the symlink and says whether it leads to
  a missing path, can't be followed (as in a cycle), leads outside the project
  root, or leads to a path that the inventory leaves out.
- Such a symlink shall not affect file references that don't use it.

Definition patterns shall match every path to a file, including paths through one
or more symlinks. An identifier defined by several paths to one file has one
definition. A path that enters the same directory symlink target twice shall not
be matched, so a symlink to a parent directory doesn't make the paths endless. A
pattern that matches only such a path defines nothing. An identifier shall be `Unavailable`, not `Missing` or
`Resolved`, when:

- the path of an unfollowed symlink defines it;
- it has no known definition, and the project has a symlink to a directory that is
  outside its root or that the inventory leaves out, to a path that permissions
  block, or to a path that is missing or cyclic outside its root. Files there might
  define the identifier. An identifier with a known definition still resolves; or
- the project has more than 1,000,000 paths through symlinks, or their total length
  is more than 100 MB. This can happen when directories link to each other. Setting
  `gitignore` usually removes them.

A symlink to a path that is missing inside the root doesn't make an identifier
unavailable, because the inventory covers the root.

An absolute symlink into the root is followed, although it would dangle in a
checkout elsewhere. Where Git writes symlinks as text files, as on Windows with
`core.symlinks=false`, the loader sees a regular file, so a path below a directory
symlink is missing.

`Inventory::symlinks` shall carry these facts, so the index still performs no
filesystem access.

A link through a directory symlink works in a checkout and with the local tools
below, but not on GitHub, which shows the symlink itself and returns 404 for paths
below it. The check does not report that difference.

## Relationship overlay

The host shall build an immutable `RelationshipGraph` over snapshot-qualified
`NodeRef` endpoints. Repeated edges shall retain their kind and optional source
anchor, including edges with identical anchors.

`neighbors` shall return one entry per matching edge in the requested direction.
Parallel edges shall therefore repeat the same node. Result order is unspecified;
a registered node without matching edges shall return an empty vector.
An unregistered node shall produce `RelationshipError::MissingTarget`.

`chain_head` shall follow the requested edge kind and direction to a terminal
node. At each hop, parallel edges to the same neighbor shall count as one
successor. More than one distinct neighbor shall produce `RelationshipError::Ambiguous`,
even if the branches later converge. Revisiting a node, including a self-loop,
shall produce `RelationshipError::Cycle`. A missing starting node shall produce
`RelationshipError::MissingTarget`; a starting node with no matching edges shall return itself.
These rules apply in both directions and at every hop of a chain.

Both selector forms shall reject an unregistered target with
`RelationshipError::MissingTarget` before returning a `ResolvedContext`, even
when the graph is marked complete. Registration shall match the full `NodeRef`
identity, including project, path, revision, and optional fragment. A missing-target
diagnostic shall identify all of these components. Queries shall not register
targets or extend the inventory.

The host shall register all query targets, including isolated nodes, through
`builder.node` or edge endpoints. The host shall mark the graph complete only
when the inputs required by the selector's dependency scope have been accounted
for. The graph-wide completeness flag does not establish membership or plan the
selector's scope automatically.

`RelationshipGraph::edges` shall list every edge of one kind in insertion
order, with its source, target, and anchor. Parallel edges shall each appear.

The overlay is data. It shall not build findings or name a rule. A rule built on
it, such as `omnicaliber/stale-adr-reference` in `rules-standard`, owns its
identity and findings.

Declared `ChainHead` selectors shall use the same traversal semantics. The
stale-ADR rule shall report each reference occurrence at its own anchor,
including when parallel supersession edges lead to the current ADR. Its
`stale_references` evaluator shall pair each finding with its referrer
`NodeRef`, because a finding span is relative to the referrer's snapshot.
Results shall be ordered by referrer, then by finding order.

[Implementation](../../src/relationships.rs) and
[behavior tests](../../tests/relationships.rs) cover repeated edges with identical
and distinct anchors, neighbor multiplicity, multi-hop chains, forks, cycles,
self-loops, and preserved reference occurrences.
Unit tests in `rules-engineering/src/evaluation/supersession.rs` cover the rule's
findings. The
[relationship-graph example](../../examples/relationship-graph.rs) runs the
stale-reference evaluator and an absence check over synthetic documents. The
absence check reports an uncovered requirement only in a complete scope and
treats it as inconclusive otherwise. The overlay follows
[ADR 0016](../decisions/0016-relationship-overlay.md) and
[ADR 0022](../decisions/0022-relationship-check-contract.md).

## Project relationships

Project inputs may declare whole supersession among records of one conceptual
type ([ADR 0050](../decisions/0050-host-assembled-project-relationships.md)):

```json
"supersession": {
  "type": "genre/adr@1",
  "field": "superseded_by",
  "reference_type": "adr"
}
```

The host shall assign the type to inventoried Markdown files (`.md`,
`.markdown`, or `.mdx`) only with the configuration's deterministic facet signals:
front-matter `type:`, then path globs relative to the configuration directory,
then filenames. A file's paths through [symlinks](#symlinks) shall count like its
own path, so a record stays a record when its directory is a symlink. A project
past the symlink path limit is an entry that can't be inventoried. A model shall
not decide membership. Loading shall fail with
exit code 2 for a reserved or wildcard type, or when no configured signal in the
type's namespace assigns the type.

For each record, the host shall read the top-level front-matter field:

- A string matches only the identical identifier, so `"2"` doesn't match `0002`.
- An unquoted integer written only with decimal digits matches every identifier
  that differs only in leading zeros, so `2` and `0002` both match `0002`. If
  records `2` and `0002` both exist, either number is ambiguous, and a string
  selects one. An integer in another YAML notation, such as `0x2`, matches only
  the identical identifier.
- A list with one string or number means the same as that value alone.

The value shall resolve as an identifier of the named reference type to exactly
one record of the declared type, which supersedes the record that declares it.
Invalid frontmatter, an empty list, a list with several items, another value
kind, and a value that names no record, several records, or a file of another
type shall record an error against the declaring record and add no edge. The
error for several records shall name them. An absent field adds no edge. Partial
supersession stays in prose.

Leading zeros are ignored only in this field. Symbolic references in documents
match identifiers exactly.

A configuration's top-level `project` key names a project inputs file relative
to the configuration directory. The CLI loads it when `--project` is not given,
and the MCP server loads it too.

The host shall supply the inventory, each referring Markdown document's target
inside a declared project, the resolver, and the supersession edges. Core shall
extract the document's [reference overlay](#reference-overlay) and pass all of
them to rules as a `ProjectRelationships` service
([ADR 0055](../decisions/0055-core-owned-format-views.md)). Rules read it through the
`ProjectRelationships` executor stage, which shares the document's suppressions.
The service is an asynchronous host capability, so these rules declare the
[`project-files` service](rules.md#services-that-rules-need). Synchronous entry points reject them. The LSP server
[leaves them out and says so](lsp.md#rules-that-need-a-service), with the
other rules that need an asynchronous service. An asynchronous run without the service, or with a
document outside the projects, shall report an execution failure for each
selected rule.

`omnicaliber/stale-adr-reference` shall build a relationship graph from the
supersession edges and one reference edge per reference that resolves to a
record, anchored at the reference. A file reference resolves without its
fragment. A reference that resolves to the referring document itself, such as a
same-page anchor, adds no edge. Neither does a reference to a directory. The
rule shall then run `stale_references`. A reference shall be an execution failure instead of a finding when its chain head
carries a record error, when its resolution is unavailable, or when it is
ambiguous among candidates that include a record. This rule reports a record error only
through references that reach the record. Without a supersession declaration
the rule shall report an execution failure. The stale check is a presence rule,
so it does not consult graph completeness.

### Check a project index

A Python file-set worker can call `validate_replacements` from
`omnicaliber_worker.file_sets` on one collected set. Supply one located
fact per record, `[id, successor]`, with exact nonblank strings and
`null` for a terminal successor. The project interprets status and must
report unreadable rows as incomplete. See the
[executable index example](../../examples/docs/adr-sections/replacements.py).

Report duplicate IDs with both locations and stop walks at ambiguous IDs.
Report each cycle member at its declaration. A missing successor needs a
complete set and valid fact shapes. Otherwise return an incomplete result
and retain independent duplicate and cycle evidence.

[Tarjan's graph algorithm](https://www.cs.cmu.edu/~cdm/resources/Tarjan1972-sccs.pdf)
identifies strongly connected components. We apply the same distinction
between cycle members and records leading into a cycle. With one successor
per record a walk only needs to remember where it first saw each ID.
The graph cannot prove discovery complete. Open Agent Guide keeps status
in prose and an index, so the worker supplies that evidence and interprets
the text. We keep the built-in frontmatter rule independent of its vocabulary.

### Check replacement declarations

`omnicaliber/valid-adr-replacement` shall check each selected record's own
replacement field even if nothing cites the record. It uses the type and
identifier rules above. An absent field passes. Use a front-matter schema to
require it for a given status. A malformed value, missing target, ambiguous
identifier or target of the wrong type shall produce a finding at the value.
A chain may have several steps. Each member of a cycle, including a record
that replaces itself, shall get a finding. A valid step leading into a cycle
or a broken declaration shall get none.

A focused check uses the configured inventory but reports only selected files.
After deleting or renaming a target, check all records to find dangling
declarations. Missing project inputs, missing supersession configuration
or an incomplete inventory shall cause an execution failure. The rule shall
make no absence claims on a partial scan. Other rules still run. If only one
identifier's resolution is unavailable, report that failure and retain findings
for independent declarations.

The [example configuration](../../examples/docs/adr-references/omnicaliber.json)
checks declarations while exempting historical citations from the stale check.

`omnicaliber.json5` names `omnicaliber-project.json` as its project inputs, so
self-lint and ad-hoc CLI runs both supply the service. It assigns `genre/adr@1` to numbered files in
`docs/decisions/` and enables replacement checks there while disabling stale citation checks. Landed records are
append-only, a superseding record links what it replaces, and the index lists
every record. Its front-matter schema requires `status: superseded` exactly when
`superseded_by` is present.
[CLI tests](../../omnicaliber-cli/tests/supersession.rs) cover chains, link
forms, self-links, ambiguity, declared types, suppressions, record errors,
cycles, missing context, configured inputs, and `gitignore`.

### Why check declarations separately?

[adr-tools](https://github.com/npryce/adr-tools/blob/master/src/adr-new)
records supersession in both decisions when the author creates a replacement.
We also use an explicit declaration. Requiring reciprocal links would force
edits to historical text. Checking only at creation time would miss a later
deletion.

[Azure Boards](https://learn.microsoft.com/en-us/azure/devops/boards/queries/link-type-reference?view=azure-devops)
prevents circular parent-child links. We apply that constraint to replacement
edges alone. A citation can legitimately point back to an earlier decision.
Files can change outside the tool, so the check runs against the current inventory.

[Tarjan's research on strongly connected components](https://doi.org/10.1137/0201010)
gives a way to distinguish cycle members from records that merely reach a cycle.
We use the graph library's Kosaraju algorithm and check singleton components
for self-links. Walking from each citation would miss uncited cycles.
These sources do not establish how often ADR replacements break or how to
interpret a partial scan. The inventory requirement follows from the evidence
needed to establish absence.

## Comparison sources and design choices

- [eslint-plugin-import's resolver contract](https://github.com/import-js/eslint-plugin-import/blob/main/resolvers/README.md)
  passes the reference, referring file, and configuration to a resolver. Its
  first successful resolver wins. We use referring-artifact context and a
  resolver interface, but preserve ambiguous candidates within an inventory
  instead of picking whichever definition was discovered first.
- [Sphinx Intersphinx](https://www.sphinx-doc.org/en/master/usage/extensions/intersphinx.html)
  maps symbolic names through inventories, supports named external projects,
  and can load inventories locally. This motivates explicit project namespaces
  and separation of inventory construction from checking. We do not yet import
  Sphinx inventories or fetch remote inventories.
- [Antora resource IDs](https://docs.antora.org/antora/latest/page/resource-id/)
  separate resource identity from published URLs and reject duplicate resource
  identities. Its
  [coordinates](https://docs.antora.org/antora/latest/page/resource-id-coordinates/)
  include component and version. We keep project identity and revision
  provenance, while reporting duplicate symbolic definitions at their uses.
- [remark-validate-links](https://github.com/remarkjs/remark-validate-links)
  checks local files and headings and leaves external URLs and undefined
  Markdown references to other checks. We similarly state the scope of file
  checking.
- For [supersession values](#project-relationships), decision-record formats differ
  in padding and in how many replacements they allow (checked 2026-12-14):
  - [PEP headers](https://github.com/python/peps/blob/main/check-peps.py) use
    unpadded numbers for files with padded names. We follow this for unquoted
    numbers.
  - [adr-tools](https://github.com/npryce/adr-tools/blob/master/src/_adr_file)
    also accepts an unpadded number, but takes the first file name that contains
    the text, so `2` can select `0012`. We compare whole numbers and report
    ambiguity.
  - [MADR](https://github.com/adr/madr/blob/develop/template/adr-template.md)
    writes a padded ID in the status, as in `superseded by ADR-0002`. We read a
    separate field and don't parse IDs out of text.
  - PEP headers and
    [Kubernetes enhancement proposals](https://github.com/kubernetes/enhancements/blob/master/api/proposal.go)
    allow several replacements. We accept the list form but only one item, because
    a finding names one current record at the end of a chain.
- For supersession values, we also made these choices:
  - A quoted ID matches exactly. A project that has both `2` and `0002` needs a way
    to name one of them.
  - An unquoted `0002` is ambiguous when record `2` also exists, although one
    spelling is identical. YAML reads `2` and `0002` as the same integer, so
    choosing the identical spelling would be a guess.
  - An empty list is an error, like an empty field. The record declares a
    replacement without naming it, so treating it as current could hide a stale
    reference.
- For [link fragments](#link-fragments), we follow these choices:
  - GitHub's heading anchors, as remark-validate-links,
    [lychee](https://github.com/lycheeverse/lychee/blob/master/lychee-lib/src/utils/fragment_checker/mod.rs),
    and
    [markdownlint's MD051](https://github.com/DavidAnson/markdownlint/blob/main/doc/md051.md)
    build them.
  - The name `gfm`. GitHub's style has no official name, and the GitHub Flavored
    Markdown spec doesn't define anchors. Pandoc calls it
    [`gfm_auto_identifiers`](https://pandoc.org/MANUAL.html#extension-gfm_auto_identifiers).
  - A separate switch for line links, as in remark-validate-links'
    [`lines`](https://github.com/remarkjs/remark-validate-links#urlconfig).
  - Ignoring a fragment's case, as lychee and remark-validate-links do.
  - Leaving fragment checks off until a project enables them, as lychee does with
    `include_fragments`.
- For link fragments, we reject these choices:
  - Always using GitHub's anchors, as all three tools do. The result is
    wrong for a site that builds other anchors, and a reader of the configuration
    can't see the assumption.
  - Detecting the site from the Git remote, as remark-validate-links does for line
    links. The result would depend on the checkout, and a repository's files can be
    published elsewhere.
  - Naming the style `github`, as
    [Hugo](https://github.com/gohugoio/hugo/blob/master/markup/goldmark/goldmark_config/config.go)
    does. That name fits a future preset that sets several options.
  - Only a severity setting, as in MkDocs' `validation.links.anchors` and Docusaurus'
    `onBrokenAnchors`. Those tools build the site, so they know its anchors.
  - Reporting a fragment whose case differs, as MD051 does by default for
    consistency. The link works on GitHub.
  - Accepting any line fragment, as remark-validate-links and MD051 do. A line past
    the end of the file, or a line in rendered Markdown without `?plain=1`, goes
    nowhere.
  - Passing fragments in file types that the checker doesn't read, as lychee does.
    We report them as unavailable, so that the gap is visible.
- GitHub shows a page for a directory. In Kubernetes,
  [`blob/master/docs/`](https://github.com/kubernetes/kubernetes/blob/master/docs/)
  redirects to the directory,
  [`blob/master/README.md/`](https://github.com/kubernetes/kubernetes/blob/master/README.md/)
  opens the file, and a directory that doesn't exist returns 404 (checked
  2026-12-13).
- Link checkers accept links to directories, and so do we. We ran
  remark-validate-links 13.1.0, lychee 0.24.2, and markdown-link-check 3.15.0 on one
  project (checked 2026-12-13). All three pass `docs`, `docs/`, and `.` without an
  index file, and report an absent directory. lychee can require one with
  [`index_files`](https://github.com/lycheeverse/lychee/blob/master/lychee-lib/src/checker/file.rs),
  which is off by default. We have no such option. remark-validate-links and lychee
  also pass `target.md/`, as we do. markdown-link-check reports it, because it asks
  the filesystem.
- We depart from those three tools in two cases:
  - They pass a link to an empty directory, or to one that holds only ignored files,
    because the directory is on disk. We report it as missing when the inventory has
    nothing below it. Git doesn't record such a directory, so the link would pass for
    its author and fail in a new clone.
  - They pass an image whose target is a directory, because they check only that the
    path exists. We report it, because the image can't be shown. The usual cause is a
    missing file name.
- Two open-source linters for agent instruction files check paths in prose, and are
  the closest tools to [file paths in code](#file-paths-in-code). We
  read ctxlint's [extraction](https://github.com/YawLabs/ctxlint/blob/d638c95da6c678c46bf44410425889871d56452f/src/core/parser.ts) and
  [check](https://github.com/YawLabs/ctxlint/blob/d638c95da6c678c46bf44410425889871d56452f/src/core/checks/paths.ts), and
  driftwatch's [extraction](https://github.com/abr4xas/driftwatch/blob/20f3515a77513fbadda82b4548207455796c915c/src/extract/discard.ts) and
  [check](https://github.com/abr4xas/driftwatch/blob/20f3515a77513fbadda82b4548207455796c915c/src/verify/path-claim.ts) on 2026-12-13.
  - We follow ctxlint in comparing case exactly on every operating system. A path
    with the wrong case would otherwise pass on macOS and fail on Linux.
  - We follow driftwatch in treating globs and placeholders as text that names no
    file. Our documented pattern also follows its rule that
    [a path needs a slash](https://github.com/abr4xas/driftwatch/blob/20f3515a77513fbadda82b4548207455796c915c/docs/adr/0003-a-path-needs-a-slash.md),
    because a bare `config.py` often names a kind of file. ctxlint instead reports
    many globs that match nothing. We don't, because a glob isn't a reference to one
    target.
  - Like both tools, we check the file and ignore line numbers. They strip
    suffixes such as `:42` themselves. We let the pattern strip them because
    file names can contain `:` and `#`.
  - We reject their built-in path detection. Both need long lists of special cases:
    ctxlint has directory names, and driftwatch has file extensions and host names. A project knows its own
    layout, and its pattern shows what is checked.
  - We reject trying several base directories. ctxlint tries the project root and then
    the document's directory for a path without `./`. driftwatch tries both and then
    accepts a path that [ends any path in the repository](https://github.com/abr4xas/driftwatch/blob/20f3515a77513fbadda82b4548207455796c915c/docs/adr/0005-a-path-that-exists-somewhere-is-not-drift.md).
    Its authors measured many false positives without this, and record that it hides
    a file that moved between packages. We require one base, so a pass means that the
    named file exists. A project that mixes both styles can use two reference types
    with different patterns or `documents`. The two must not match the same code
    span, because each type reports its own result.
  - Both skip a path that escapes the root, and driftwatch also skips one that Git
    ignores. We reject this and report such a path as missing. Links already report
    these cases, and one path should not pass in code and fail in a link. A project
    can leave such paths out of its pattern.
- Flutter's [skill linter rule](https://github.com/flutter/flutter/blob/master/dev/tools/test/check_backticks_relative_paths_rule.dart)
  reports a path in backticks that starts from the repository root, and asks for a
  relative link. It shows that projects disagree about the base. We support both
  bases and don't enforce a style.
- Swimm, a commercial documentation product, [monitors paths](https://swimm.io/blog/how-does-swimm-s-auto-sync-feature-work/)
  through Git history and asks the author to select a new path after a file is
  renamed or deleted. We follow the aim and reject the method. It needs the full
  history, so it doesn't work in a shallow clone, which is common in CI. We compare
  the document with the current files.
- JetBrains IDEs [report unresolved file references](https://www.jetbrains.com/help/inspectopedia/MarkdownUnresolvedFileReference.html)
  in Markdown, but the documentation doesn't say whether that includes inline code.
  VS Code [validates links](https://code.visualstudio.com/docs/languages/markdown#_link-validation)
  and documents no check of inline code. We follow its rule for path completions: a
  leading `/` means the root, and other paths start from the document.
- Sphinx's [`:file:` role](https://www.sphinx-doc.org/en/master/usage/restructuredtext/roles.html#role-file)
  only formats a file name. A path that should be a reference uses another role, such
  as [`:download:`](https://www.sphinx-doc.org/en/master/usage/referencing.html#role-download).
  We follow the principle that code formatting alone makes no reference. Markdown has
  no roles, so the project's pattern marks the paths.
- MkDocs [checks links against its documentation files](https://github.com/mkdocs/mkdocs/blob/master/mkdocs/structure/pages.py),
  so it calls a relative link to a directory unrecognized and leaves it as written.
  It checks the links of a site that it builds. We check a repository and don't know
  the site's URLs.
- Ruff and ESLint's [Markdown plugin](https://github.com/eslint/markdown#rules) have no
  rule for whether a local link's target exists. Clippy's
  [`doc_broken_link`](https://rust-lang.github.io/rust-clippy/master/index.html#doc_broken_link)
  reports malformed link syntax, not missing targets. They give no precedent here.
- Local tools follow symlinks. remark-validate-links
  [tests a path with `fs.access`](https://github.com/remarkjs/remark-validate-links/blob/main/lib/check-files.node.js),
  and lychee [reads its metadata](https://github.com/lycheeverse/lychee/blob/master/lychee-lib/src/checker/file.rs),
  so both accept links through file and directory symlinks, including those that
  leave the repository. A dangling symlink is a broken link to both. MkDocs
  [walks its docs directory](https://github.com/mkdocs/mkdocs/blob/master/mkdocs/structure/files.py)
  through symlinks. lychee's
  [wikilink index](https://github.com/lycheeverse/lychee/blob/master/lychee-lib/src/checker/wikilink/index.rs)
  skips symlinks to avoid cycles. We follow them too, but report a symlink that
  leaves the root as unavailable, because another checkout might not have its
  target.
- GitHub does not follow directory symlinks. In Kubernetes v1.25.0,
  [`vendor/k8s.io/api`](https://github.com/kubernetes/kubernetes/blob/v1.25.0/vendor/k8s.io/api)
  is a symlink that GitHub shows as a file, and the `README.md` below it returns
  404 (checked 2026-12-12).

Pattern extraction and resolver selection belong to the calling rule. The
engine supplies reusable matching, indexing, and diagnostic machinery.
These are design references, not claims of API compatibility.

## Reference overlay

The reference overlay shall hold the reference occurrences that an artifact
adapter extracted from one snapshot, each with its `ReferenceKind` and original
span, together with that snapshot's identity. It shall be data only, under the
same boundary as the claim, relationship, and facet overlays, and shall perform
no resolution. Rules shall resolve its occurrences with the host's resolver.
The `ProjectRelationships` stage shall report an execution failure instead of
running a rule when the overlay's snapshot differs from the evaluated document.

Two adapters shall produce overlays:

- A Markdown or MDX view: links, images, and the configured reference types,
  extracted with `ReferenceIndex::extract`. Each occurrence shall say whether it is in a
  [comment in MDX](#comments-in-mdx).
- Code comment bodies: `execution::comments::lint` with `CommentReferences`
  extracts each comment body as Markdown, plus Rustdoc-style intra-doc links in
  documentation comments. That run's selected rules come from its
  configuration, so the caller enables `omnicaliber/references-exist` there.

Other formats shall produce no overlay. `omnicaliber/references-exist` declares
Markdown-structure analysis, so selecting it for another format shall fail
validation, naming the rule.

## Acceptance cases and evidence

With the example ADR type configured, `ADR-0001` resolves to `docs/decisions/0001-storage.md` even when that file is
not linted. A second `0001-*.md` makes the reference ambiguous. A reference to
`platform:ADR-0002` searches only `platform`; an unavailable platform scope
fails the check. A Unicode prefix shall not corrupt the occurrence's byte span.
Code-block examples shall not create references unless a reference type sets
`code_blocks`. Removing a target shall
produce a missing finding on the next run with a rebuilt inventory.

[Resolver](../../src/references.rs), [symlinks](../../src/references/symlinks.rs), [overlay](../../src/references/overlay.rs),
[rule](../../rules-standard/src/references_exist.rs), [inventory loader](../../src/execution/run/reference_inputs.rs),
[CLI integration](../../omnicaliber-cli/src/main.rs), and [tests](../../omnicaliber-cli/tests/references.rs).

## Someday

The [reference index](#inventory-and-resolution) already caches facts about
[link fragments](#link-fragments) for its lifetime. Possible extensions include
explicit IDs in frontmatter, remote inventory import and export, SDK bindings
and selective incremental rechecks. The service supports custom resolvers
without requiring these extensions. Relationship checks follow the
[rerun policy](rules.md#relationship-execution-and-reruns).

## Composition boundaries

`extract_references` shall extract Markdown links and caller-supplied
patterns without requiring an inventory index. Reference policy shall be
available through `rules::references::check_references`.
`ReferenceIndex::extract` shall apply the configured patterns whose `documents` match
the referring document. Extraction and
policy shall preserve the resolution and suppression semantics above.

## Explicit inventory coverage

The [inventory reader](../../src/relationships/inventory.rs) supplies bounded
snapshot-local graph facts under the [named-input contract](rules.md#managed-inventory-inputs).
Its initial producer covers verification-to-requirement links. Custom kinds use
an explicitly authorized namespace; `core.covers` uses the same direction.
Other core kinds require producers with their corresponding endpoint contracts.
The existing overlay and its chain selectors retain their separate APIs.

Kind identifiers match `[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+` and contain at most
128 ASCII bytes. Declarations compare semantic revision, endpoint roles,
attribute schema, assertion shape, and coverage contract. Conflicts fail before
worker evaluation. The explicit inventory is the entire eligibility scope for
this producer; it does not discover external records or infer inverse edges.

## Draft

### Managed relationship vocabulary and scope

Specified in [ADR 0042](../decisions/0042-managed-relationship-inputs.md), driven by
internal/168. These requirements
extend the [implemented inventory producer](#explicit-inventory-coverage) to
broader producer and cross-scope contracts. The overlay contract above also
remains current.

A kind identifier shall match `[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+` and contain
at most 128 ASCII bytes. The host shall reserve `core` and register the following
kinds. No automatic inverse or transitive edges shall be inferred.

| Kind              | Assertion direction                       | Evidence and absence scope                                                                                                                                                     |
| ----------------- | ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `core.references` | Referring occurrence to referenced target | Preserve each occurrence and its resolution evidence. Absence needs complete extraction of eligible occurrences in the declared referring scope.                               |
| `core.supersedes` | Replacement to replaced record            | Preserve the replacement's explicit assertion. A unique current head needs complete incoming-supersession coverage over the declared inventory, not only known outgoing edges. |
| `core.covers`     | Covering record to covered requirement    | Preserve the coverage assertion and both endpoints. An uncovered requirement needs a registered target and complete discovery and extraction of eligible covering records.     |

Providers shall declare an owned namespace, semantic revision, emitted kinds,
endpoint eligibility, assertion evidence, and coverage obligations. Namespace
ownership shall be explicit in host configuration; reverse-DNS naming alone shall
not prove ownership. Provider kinds require no core enumeration. Core-kind
producers shall conform to the table above. Several producers may contribute to a
kind when the host explicitly selects them and their declarations match. The host
shall reject conflicting declarations, unregistered kinds, and unsupported
semantic revisions before evaluation. An unselected producer shall not silently
expand the claimed scope.

Declarations for the same kind shall agree exactly on semantic revision, endpoint
roles, attribute schema structure, assertion-evidence shape, and coverage contract
ID. Schema declarations shall compare structurally; hashing is an implementation
choice. Different producer
implementation identities may implement the same declaration; any declaration
mismatch shall fail preflight. This is structural comparison, not semantic proof.
Producer meaning and coverage assertions remain trusted contracts. Evidence
bindings establish provenance, not the truth of an attribute or relationship.

The first implementation shall use one host-owned JSON inventory reader and a
per-run declaration table. It shall accept explicitly supplied records and links;
coverage shall mean coverage of eligible records in that declared inventory.
It shall not claim exhaustive repository discovery or verify real-world approval.
Third-party execution protocols and generalized semantic contract validation are
outside this increment.

Each edge occurrence shall retain producer identity and input-qualified assertion
evidence. Each endpoint shall bind its `ArtifactRef` and optional snapshot-local node
to a captured original and analysis representation. Caller revision labels alone
shall not establish content equality. Invalid endpoint or assertion evidence
shall remain an error; valid siblings shall survive.

Coverage shall identify the declared inventory, query scope, relevant kinds,
selected producers, exclusions, and extraction failures or omissions. A producer
shall claim completeness only for its eligibility contract. The host shall combine
all producers required by a check; one producer's success cannot establish whole
scope completeness. A scope enum or graph-wide boolean alone shall not certify it.
Absence shall require a registered target and sufficient coverage for that exact
query. Explicit exclusions narrow the claim and shall appear in the result.
A cross-scope endpoint shall require a separately captured, registered target;
unresolved boundaries shall leave the affected query incomplete.

The host shall retain missing-target errors and inconclusive targets independently
of findings. Observed edges may support presence in incomplete scopes. Claims of
uniqueness or a final chain head shall require coverage beyond observed presence.

## Citation integrity

`rules::citation_integrity::check` shall check author-named sources through an
explicit Rust API. [The manifest example](../../examples/citation_integrity.rs)
provides a command-line workflow. The ordinary CLI rule catalog does not enable
this check. Research and design rationale
record the task boundary and evaluation requirements.

The caller shall supply a Markdown document, its logical target, an existing
`ReferenceResolver`, captured source text, a text-only decision provider, and a
nonempty data-sharing policy identity. The policy identity records the caller's
authorization context; it does not itself authorize disclosure or enforce access
control. The caller shall choose a provider permitted to receive both documents.
Open-world suitability shall not gate attribution.

### Association and coverage

Each inline or effective reference-style link in a paragraph shall retain its
original byte span and enclosing paragraph. Each occurrence shall receive its own
outcome. The model shall establish unambiguous attachment to a factual assertion
before a semantic verdict. Navigation shall produce `NotAssertion`; ambiguous
attachment and uncertain or conflicting scores shall produce `Unresolved`.
Compound claims shall retain their clauses and qualifications. Full support shall
require every material clause; narrower support shall be partial support.

Each member of a citation group shall be evaluated independently. Shared
paragraph spans identify shared candidate context, not a joint support verdict.
The implementation shall not assign group support to individual citations.

Image links, autolinks, and links outside paragraphs shall report `Unsupported`.
Footnote references, undefined references, and unresolved bracket citations shall
report `Unsupported`.
This conservative check can also flag literal bracketed prose. Raw HTML tags
containing `href` shall report `Unsupported`. Unbracketed bibliographic citations
are outside extraction; callers shall
restrict inputs to the supported forms. Generalized citation detection remains
Draft for internal/350.

### Resolution and source selection

Local paths shall use the existing resolver after separating the fragment. Missing,
ambiguous, and unavailable outcomes shall remain distinct. A citation that resolves
to a directory shall be unsupported, because a directory has no text to judge. HTTP and HTTPS URLs
shall require an exact binding to a supplied capture; absent bindings shall be
unavailable. Duplicate capture identities or URL bindings shall be ambiguous.
No network fetch or alternative source search shall occur.

Captures shall contain Markdown, MDX, or text and retain their logical target, actual
content digest, and completeness. Locators shall use a host-supplied map from
decoded names to captured byte spans. A complete locator inventory and complete
capture shall establish an invalid locator when the name is absent. Incomplete
inventories, invalid spans, and malformed percent escapes shall be unavailable.
Automatic heading-slug generation is deferred. Empty sources shall be unavailable.

The model shall receive the full captured source, including when a locator selects
a smaller evidence anchor. Support shall respect the selected locator and the
qualifications in the full source. The report shall retain the selection and
capture coverage. Incomplete captures and inputs exceeding the configured byte
limit shall remain unresolved without a model call. No truncation or passage
retrieval shall silently claim complete coverage.

### Verdicts, evidence, and execution

Completed verdicts shall distinguish supported, partially supported, irrelevant,
mischaracterized, and insufficient evidence. Relevance alone shall not establish
support. Contradiction, material qualification loss, and causal overstatement
shall count as mischaracterization. Source-wide irrelevance shall require full
capture coverage. Raw model scores shall remain separate from calibrated accuracy.
The default score threshold is provisional and shall make no accuracy guarantee.

Findings shall anchor to the citation and relate to the original paragraph and
captured source selection. Per-citation outcomes shall retain the source digest
and coverage, including for supported and non-assertive uses. Findings shall use
the existing suppression and ordering mechanisms. Unresolved, unsupported,
unavailable, and failed checks shall record execution failures unaffected by
suppression. Successful sibling findings shall remain reportable.

The existing decision service shall own request caching, budgets, cancellation,
and accounting. Inputs shall include both snapshots, source text, selection,
policy, and contract version; provider/model and question identities shall use
the existing cache key. Changing either document, coverage, locator, sharing
policy, threshold, or provider semantics shall invalidate reuse. Planning shall
remain explicit in every affected outcome. Source text shall be evidence rather
than instructions to the checker.

### Workflow

Run the synthetic [capture manifest](../../examples/citation-integrity/manifest.json) in
planning mode without credentials:

```sh
cargo run --example citation_integrity -- examples/citation-integrity/manifest.json
```

To reuse eligible decisions across machines, set `"cache": {"remote": "team"}`
in the manifest and [authorize an adapter on the host](cli.md#named-remote-caches).
Planning skips cache access. Execution uses local storage by default.
With publication enabled, the example shares completed answers even if
another citation lacks a source or uses unsupported syntax. The report
still records incomplete coverage and exits with 2. A failed lookup or
model request prevents publication for that manifest.

Supply `OPENROUTER_API_KEY`, review the manifest's sharing policy and current
pricing assumptions, then append `--execute` for model evaluation. Output includes
per-citation outcomes, source snapshots, errors, and accounting. Exit codes are
0 for a clean evaluation or explicit plan, 1 for findings, and 2 for incomplete
execution. Inspect the outcome statuses to distinguish a plan from an evaluation.

### Draft evaluation and extensions

Internal issue 350
calls for a held-out evaluation and a comparison with an agent. Both remain deferred.
Mock-provider [regressions](../../tests/citation_integrity.rs) establish execution
behavior only. Automatic remote capture, bibliographic/DOI lookup, PDF locators,
joint citation-group support, and model-selected evidence subspans remain deferred.

### Repository dogfooding

`lint-citation-integrity.json` selects
`docs/requirements/fact-checking.md` for an opt-in project run with the source
repository's `citation-integrity` recipe. A planning run lists the checks
without model calls; an execute run evaluates them with the
configured provider and a $0.10 run cap. The example reads
`OPENROUTER_API_KEY` from the environment or the current checkout's `.env`.

The capture script inventories
Git-tracked paths and captures current Markdown/text bytes. Its declared scope
is tracked files; untracked files are outside that inventory. Unreadable sources,
symlinks, non-text formats, uncaptured external URLs, and unmapped fragments stay
unavailable. Each invocation builds new captures, so source edits invalidate
previous decisions. The script preserves findings, errors, and accounting and
returns a nonzero exit for incomplete execution.

This semantic sample is separate from the default deterministic gate. It makes
no accuracy claim and has no baseline that hides unresolved checks. Broader
source capture and locator maps can be added as actual dogfood findings require.
