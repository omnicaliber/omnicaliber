---
documentation-type: how-to
title: Check the links in a project
description: Find links, decision record references, and file paths that have no target, and find references to superseded records.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

Two rules compare the references in a file with the files in your project:

- `omnicaliber/references-exist` finds a link to a file that does not exist. It can
  also find other references, such as file paths in inline code.
- `omnicaliber/stale-adr-reference` finds a reference to a superseded
  architecture decision record (ADR).

The two rules read Markdown files. Only `omnicaliber/references-exist` also reads
code comments. The rules do not call a model or use the network. Before you use them in continuous integration, or CI,
read [Limits](#limits).

## Check the links

You can do these steps in an empty directory. To check your own project, put the
two JSON files in its root directory.

1. Make `project.json`. This file is the project inputs file. It tells the CLI
   which directory contains the files of your project:

   <!-- example: examples/docs/project-links/project.json -->

   ```json
   {
     "projects": [
       {
         "name": "local",
         "root": ".",
         "revision": "working-tree",
         "gitignore": true
       }
     ]
   }
   ```

2. Make `omnicaliber.json`. This configuration file gives the name of the
   project inputs file and enables the rule:

   <!-- example: examples/docs/project-links/omnicaliber.json -->

   ```json
   {
     "project": "project.json",
     "rules": {
       "omnicaliber/references-exist": { "enabled": true }
     }
   }
   ```

3. Make `README.md` with a link to a file that does not exist:

   <!-- example: examples/docs/project-links/README.md -->

   ```markdown
   # My project

   Read the [installation guide](install.md).
   ```

4. Check the file:

   ```sh
   omnicaliber check README.md
   ```

   The command gives this error and exit code 1:

   <!-- example: examples/docs/project-links/output.txt -->

   ```text
   README.md:3:10: error: omnicaliber/references-exist: reference target does not exist: local:install.md
     "[installation guide](install.md)"
   ```

5. Make `install.md` with this text. Then run the command again:

   <!-- example: examples/docs/project-links/corrected/install.md -->

   ```markdown
   # Install
   ```

   The command gives no findings and exit code 0.

To check all the files in the directory, use `omnicaliber check .`. The CLI then shows a
message that the rule does not apply to the JSON files. This command also checks
the comments in code files. It does not check files that Git ignores.

## Check links to headings

A link can contain a fragment, such as `#linux` in `install.md#linux`. Sites make
different anchors for headings. Thus you must tell the rule which style to use.
`gfm` is the style of GitHub, and it is the only permitted value.

1. Add `heading_anchors` to the project in `project.json`:

   <!-- example: examples/docs/heading-links/project.json -->

   ```json
   {
     "projects": [
       {
         "name": "local",
         "root": ".",
         "revision": "working-tree",
         "gitignore": true,
         "heading_anchors": "gfm"
       }
     ]
   }
   ```

2. Put this text in `install.md`:

   <!-- example: examples/docs/heading-links/install.md -->

   ```markdown
   # Install

   ## Linux

   Use the package manager.
   ```

3. Put this text in `README.md`:

   <!-- example: examples/docs/heading-links/README.md -->

   ```markdown
   # My project

   Read how to install on [Linux](install.md#linux) and [Windows](install.md#windows).
   ```

4. Check the file:

   ```sh
   omnicaliber check README.md
   ```

   The command gives this error and exit code 1:

   <!-- example: examples/docs/heading-links/output.txt -->

   ```text
   README.md:3:54: error: omnicaliber/references-exist: reference fragment does not exist: local:install.md has no heading or anchor "windows"
     "[Windows](install.md#windows)"
   ```

5. Add a `## Windows` heading to `install.md`. Then run the command again.

   The command gives no findings and exit code 0.

The rule also finds explicit anchors, such as `<a id="linux"></a>`.

A link can also go to a line of code, such as `main.py#L10`. To check these links,
add `"line_links": true` to the project. Then the rule makes sure that the file
has that line.

## Check links to published pages

Suppose your site serves `/guide/install/` from `docs/install.md`.
Check the link against the Markdown source before you publish.

1. Add `site_routes` to the `local` project in `project.json`. The project
   object now looks like this.

   ```json
   {
     "name": "local",
     "root": ".",
     "revision": "working-tree",
     "gitignore": true,
     "site_routes": [{ "prefix": "/guide/", "source": "docs" }]
   }
   ```

2. Create `docs/install.md` and change the link in `README.md` to
   `[installation guide](/guide/install/)`. Run `omnicaliber check README.md`.

The link passes if exactly one of `docs/install.md` and
`docs/install/index.md` exists. If both exist, the target is ambiguous.
The link `/guide/` itself needs `docs/index.md`.

The longest matching prefix wins. Use a leading and trailing slash in the
prefix. A link can omit the trailing slash. Relative links still use the ordinary file
lookup. So do paths with a dot in the last component, such as `/guide/logo.svg`.

<!-- TODO(release:0.16.0): Verify that the options shipped. -->

**Unreleased.** To try these options, [build the CLI from `main`](/how-to/build-cli/).

If your site mixes Markdown and MDX posts, use this route in `site_routes`.

```json
{
  "prefix": "/posts/",
  "source": "posts",
  "extensions": ["md", "mdx"],
  "landing_page": "index.astro"
}
```

Create `index.astro` at the project root and `posts/first.mdx`.
Put `[Index](/posts/) [Post](/posts/first/)` in `README.md`.
Run `omnicaliber check README.md`. Both links should pass.
Add `posts/first.md` and run the check again to see the ambiguous link.

## Select the files that can be targets

The CLI makes a list of the files below `root`. A link is correct if its target
is in this list. The target does not have to be in the command.

You can also link to a directory, such as `docs/`. The link is correct if the
directory contains a file or a symbolic link that is in the list. GitHub shows a
page for the directory. A published site can give an error for the same link. An
image that has a directory as its target always gives an error.

With `"gitignore": true`, the list does not contain the files that your
`.gitignore` files exclude. These are usually build output and installed
packages. Thus a link to an ignored file gives an error, although the file is on
your computer. A new clone usually does not have that file. The CLI reads the
patterns only. Thus a link to a file that is in Git, but agrees with a pattern,
also gives an error.

The CLI uses only the `.gitignore` files below `root`. It does not use the
`.gitignore` files in parent directories, your global Git settings, or
`.git/info/exclude`. The list never contains the `.git` directory.

Without this setting, the list also contains the ignored files.

## Check references to decision records

Text such as `ADR-0001` can also be a reference. The project inputs file tells
the CLI how to find these references and the records that they identify.

1. Make two records in `docs/adr`. The first record is superseded. Its
   frontmatter gives the number of the record that replaces it. Put this text in
   `docs/adr/0001-text-file.md`:

   <!-- example: examples/docs/adr-references/docs/adr/0001-text-file.md -->

   ```markdown
   ---
   superseded_by: "0002"
   ---

   # Keep the data in a text file
   ```

   Put this text in `docs/adr/0002-database.md`:

   <!-- example: examples/docs/adr-references/docs/adr/0002-database.md -->

   ```markdown
   # Keep the data in a database

   This record replaces ADR-0001.
   ```

2. Replace the text in `project.json`:

   <!-- example: examples/docs/adr-references/project.json -->

   ```json
   {
     "projects": [
       {
         "name": "local",
         "root": ".",
         "revision": "working-tree",
         "gitignore": true
       }
     ],
     "reference_types": [
       {
         "name": "adr",
         "references": "\\bADR-(?P<id>[0-9]{4})\\b",
         "definitions": "^docs/adr/(?P<id>[0-9]{4})-[^/]+\\.md$"
       }
     ],
     "supersession": {
       "type": "genre/adr@1",
       "field": "superseded_by",
       "reference_type": "adr"
     }
   }
   ```

   In `reference_types`, `references` is a regular expression for the text of a
   reference. `definitions` is a regular expression for the path of a record.
   The two `id` groups must agree. In `supersession`, `field` is the name of the
   frontmatter field. The value of that field must be only the `id`. These values
   are correct:

   - `"0002"` identifies the record with the `id` `0002`.
   - `0002` and `2` identify the record with that number.
   - `["0002"]`, `[0002]`, and `[2]` have the same result as the value without the
     brackets.

   Without quotation marks, zeros at the start do not change the number. With
   quotation marks, the value must be the same as the `id`. Thus `"2"` does not
   identify the record `0002`. If the project contains the records `2` and
   `0002`, use quotation marks to identify one of them.

   A list must contain only one value. If the value does not identify one record,
   each reference to the superseded record is an execution failure. The exit code
   is 2.

3. Replace the text in `omnicaliber.json`. The `facets` section tells the CLI
   which files are records. The `overrides` section disables
   `omnicaliber/stale-adr-reference` for the records, because a new record usually
   refers to the record that it replaces:

   CLI 0.13.0 adds `omnicaliber/valid-adr-replacement`.
   With an earlier CLI, omit that rule.

   <!-- example: examples/docs/adr-references/omnicaliber.json -->

   ```json
   {
     "project": "project.json",
     "rules": {
       "omnicaliber/references-exist": { "enabled": true },
       "omnicaliber/stale-adr-reference": { "enabled": true },
       "omnicaliber/valid-adr-replacement": { "enabled": true }
     },
     "overrides": [
       {
         "files": ["docs/adr/*.md"],
         "rules": {
           "omnicaliber/stale-adr-reference": { "enabled": false }
         }
       }
     ],
     "facets": {
       "genre": {
         "signals": [
           {
             "type": "genre/adr@1",
             "paths": ["docs/adr/[0-9][0-9][0-9][0-9]-*.md"]
           }
         ]
       }
     }
   }
   ```

   Run `omnicaliber check docs/adr` to check the replacement declarations.
   The historical reference in the second record passes.
   Change the first record's `superseded_by` value to `"9999"` and repeat the check.
   The replacement rule reports the missing record even before you create `design.md`.
   Restore `"0002"` before continuing.

4. Make `design.md`:

   <!-- example: examples/docs/adr-references/design.md -->

   ```markdown
   # Design

   ADR-0001 gives the storage format.
   ADR-0003 gives the backup schedule.
   ```

5. Check the file:

   ```sh
   omnicaliber check design.md
   ```

   The command gives these errors and exit code 1:

   <!-- example: examples/docs/adr-references/output.txt -->

   ```text
   design.md:3:1: error: omnicaliber/stale-adr-reference: reference to superseded docs/adr/0001-text-file.md; current is docs/adr/0002-database.md
     "ADR-0001"
     related file docs/adr/0001-text-file.md
     related file docs/adr/0002-database.md
   design.md:4:1: error: omnicaliber/references-exist: reference target does not exist: local:adr:0003
     "ADR-0003"
   ```

   Run `omnicaliber check --output-format json design.md`. The finding for `ADR-0003`
   has `"reference_type": "adr"` and `"finding_code": "missing"`.
   Use the first field to identify the pattern and the second to group failures
   by cause. Ordinary Markdown links and images omit `reference_type`.

6. Change `ADR-0001` to `ADR-0002`. Remove the line that contains `ADR-0003`.
   Then run the command again.

   The command gives no findings and exit code 0.

## Check identifiers in link text

Use CLI 0.12.0 or later.

Two records can exist even when a link names one record and opens the other.
Use the [spec-driven example](/how-to/spec-driven-development/#make-the-configuration) with its `project.json`.
Save this configuration as `link-rules.json` beside it.

<!-- example: examples/docs/spec-driven/link-rules.json -->

```json
{
  "project": "project.json",
  "rules": {
    "omnicaliber/references-exist": {},
    "omnicaliber/link-text-matches-destination": {
      "options": {
        "patterns": [
          {
            "name": "adr",
            "label": "\\bADR-(?<id>[0-9]{4})\\b",
            "destination": "^docs/adr/(?<id>[0-9]{4})-[^/]+\\.md$"
          },
          {
            "name": "requirement",
            "label": "\\bREQ-(?<id>[A-Za-z][0-9]+)\\b",
            "destination": "^docs/specs/(?<id>[A-Za-z][0-9]+)-[^/]+\\.md$"
          }
        ]
      }
    }
  },
  "facets": {
    "genre": {
      "signals": [
        {
          "type": "genre/adr@1",
          "paths": ["docs/adr/[0-9][0-9][0-9][0-9]-*.md"]
        }
      ]
    }
  }
}
```

Each pair has a unique name. The `label` expression selects identifiers in the link text.
The `destination` expression checks the path from the project root.
Use the same `id` group in both expressions. Case and initial zeros must agree.

Put `[ADR-0001](adr/0002-database.md)` in `docs/guide.md`.
Run this command from the project root.

```sh
omnicaliber check --config link-rules.json docs/guide.md
```

The rule reports `id-mismatch`. Change the text to `ADR-0002` and run the command again.
The finding goes away. A link to a file outside the specified path gives `wrong-destination`.

The rule checks each identifier in the text of a local link.
It skips external links and text without an identifier.
The separate rule `omnicaliber/references-exist` can still check an identifier in an external link.
For historical reports, limit the symbolic reference type to current files with `documents`.
Check the original revision if the project used the same number for a different decision.

## Check file paths in inline code

A guide for contributors often gives the name of a file in inline code, such as
`` `src/settings.py` ``. The CLI does not check these paths until you add a
reference type for them.

1. Use the `omnicaliber.json` file from [Check the links](#check-the-links).
   Replace the text in `project.json`:

   <!-- example: examples/docs/path-references/project.json -->

   ```json
   {
     "projects": [
       {
         "name": "local",
         "root": ".",
         "revision": "working-tree",
         "gitignore": true
       }
     ],
     "reference_types": [
       {
         "name": "python-file",
         "references": "^`(?P<id>(?:[A-Za-z0-9_.-]+/)+[A-Za-z0-9_.-]+\\.py)(?::[0-9]+)?`$",
         "paths_from": "project",
         "documents": ["CONTRIBUTING.md", "docs/**/*.md"]
       }
     ]
   }
   ```

   In `references`, the `id` group is the path. `paths_from` gives the directory
   from which a path starts:

   - `project` is the `root` directory of the project.
   - `document` is the directory that contains the document.

   For the two values, a path that starts with `/` starts from the `root` directory.

   `documents` gives the documents in which the CLI looks for the paths. Remove
   `documents` to look in all documents.

2. Make `CONTRIBUTING.md`:

   <!-- example: examples/docs/path-references/CONTRIBUTING.md -->

   ```markdown
   # Contribute

   The settings are in `./src/settings.py`.
   The start procedure is in `src/start.py`.
   To do the tests, use `python src/test.py --all`.
   ```

3. Make `src/settings.py` with this text:

   <!-- example: examples/docs/path-references/src/settings.py -->

   ```python
   TIMEOUT_SECONDS = 30
   ```

4. Check the file:

   ```sh
   omnicaliber check CONTRIBUTING.md
   ```

   The command gives this error and exit code 1:

   <!-- example: examples/docs/path-references/output.txt -->

   ```text
   CONTRIBUTING.md:4:28: error: omnicaliber/references-exist: reference target does not exist: local:src/start.py
     "src/start.py"
   ```

5. Make the file `src/start.py`. Then run the command again.

   The command gives no findings and exit code 0.

The regular expression selects the code that is a path. The expression in this
example agrees only with code that is one path to a Python file. The path must
contain a `/`. Thus the CLI does not check these examples:

- A command, such as `` `python src/test.py --all` ``
- A file name without a directory, such as `` `settings.py` ``
- A pattern, such as `` `src/*.py` ``
- A path that contains a placeholder, such as `` `src/<name>.py` ``
- A path that starts with `/`, such as `` `/usr/lib/site.py` ``. In a guide, this is
  frequently a path on a computer and not in the project.

To check other types of files, change `py` in the expression. For example, use
`(?:py|toml)`.

A path in inline code can have a suffix:

- **Line number.** For `` `src/settings.py:42` ``, the CLI makes sure that the file
  exists. It does not check the line.
- **Range or column.** The expression does not agree with `` `src/settings.py:42-50` ``
  or `` `src/settings.py:42:7` ``. Thus the CLI does not check the file.
- **Fragment.** The expression does not agree with `` `src/settings.py#L42` ``. Thus
  the CLI does not check the file.

If the `id` group contains a suffix, the suffix is part of the file name.

## Check file paths in code blocks

A runbook frequently contains commands in code blocks. The CLI does not check the
paths in them until you set `code_blocks` in a reference type.

1. Add this object to `reference_types` in `project.json`:

   ```json
   {
     "name": "script",
     "references": "(?:^|[\\s\"'=])(?:\\./)?(?P<id>scripts/[A-Za-z0-9_./-]+\\.sh)\\b",
     "paths_from": "project",
     "inline_code": false,
     "code_blocks": true
   }
   ```

2. Check a document that contains this code block:

   ````markdown
   ```sh
   sh scripts/missing.sh --all
   ```
   ````

   If `scripts/missing.sh` does not exist, the command gives an error and exit code 1.

The regular expression examines one line at a time. It does not examine the language
name after the opening fence. The CLI examines code blocks of all languages. If an
example names a file that does not exist, put these comments around the code block:

```markdown
<!-- omnicaliber-disable omnicaliber/references-exist: the reader makes this script later -->

<!-- omnicaliber-enable omnicaliber/references-exist -->
```

In an MDX file, use `{/* */}` and not `<!-- -->`. A comment in the code block has no
effect.

## Show the rules for a file

If the CLI does not give a finding that you expect, make sure that the rule
applies to the file. This command shows the rules and does not check the file:

```sh
omnicaliber describe --output-format text design.md
```

The result must contain the two rules. If a rule cannot check that type of file,
the command shows that the rule is skipped.

## Limits

Make sure that these limits are acceptable for your project before you use the
rules in CI:

- **Symbolic links.** The rules follow a symbolic link to a file or directory in
  the project. They cannot follow a link that is broken, or that goes to an ignored
  path or out of the project. A reference to such a link is an execution failure
  with exit code 2. If such a link goes to a directory, an unknown ADR number is
  also an execution failure. A symbolic link that `.gitignore` excludes does not
  cause these failures.
- **Links with fragments.** Without `heading_anchors`, a link to a heading, such as
  `install.md#linux` or `#linux`, is an execution failure with exit code 2. This
  occurs although the heading exists. Without `line_links`, a link to a line has the
  same result. The rule checks headings only in `.md` and `.markdown` files. It
  does not check lines in formats that GitHub shows as a page, such as CSV.
- **Superseded records.** The CLI reads only the frontmatter field. If a record
  gives its status only in its text, the rule does not give a finding. This also
  occurs if the record uses a different field name. The CLI does not tell you that
  the field is absent. To read the status from the text,
  [add a project rule](/how-to/spec-driven-development/#read-the-status-of-an-adr-from-its-text).
- **Ignored files.** A directory in the command does not give files that Git
  ignores, `.txt` files, or files of an unknown type. The CLI does not tell you
  about these files.

An execution failure is not a pass. The other findings in the result stay
correct, but the check is not complete.

## Use the rules in CI

1. Install an exact version of the CLI. [Select a version](/how-to/install/#select-a-version)
   explains the version numbers.

2. Run `omnicaliber check .` from the directory that contains `omnicaliber.json`.

3. Make the job fail if the exit code is not 0.
   [Exit codes](/reference/command-line/#exit-codes)
   gives the meaning of each code.

The rules reference gives more limits for
[`omnicaliber/references-exist`](/reference/rules/#omnicaliberreferences-exist)
and
[`omnicaliber/stale-adr-reference`](/reference/rules/#omnicaliberstale-adr-reference).
