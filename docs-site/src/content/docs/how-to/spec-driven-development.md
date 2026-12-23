---
documentation-type: how-to
title: Configure OmniCaliber for spec-driven development
description: Check the status of specifications and decision records, and the references between them.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

Version 0.8.0 supports the optional `guidance` field in worker manifests.
Version 0.7.0 rejects the manifest if it contains this field.
Before you add it, update every pinned CLI to 0.8.0 or later, including local hooks and CI.

With 0.8.0, omit `check` after `omnicaliber`.

In spec-driven development, a project keeps its specifications and architecture
decision records (ADRs) with its code. This configuration checks these
conditions:

| Condition                                                                               | Rule                              |
| --------------------------------------------------------------------------------------- | --------------------------------- |
| Each ADR has a permitted status and a date, and a superseded ADR gives its replacement. | `omnicaliber/front-matter-schema` |
| Each specification has a permitted status, and a draft gives its issue number.          | `omnicaliber/front-matter-schema` |
| Each link to a file and each ADR number has a target.                                   | `omnicaliber/references-exist`    |
| A document that is not in `docs/adr` does not refer to a superseded ADR.                | `omnicaliber/stale-adr-reference` |

The rules read the structure of the documents and the references. They do not show
that the code agrees with a specification or obeys a decision. The rules do not
call a model or use the network.

## Make the configuration

You can do these steps in an empty directory. To check your own project, put the
two JSON files in its root directory.

1. Make `project.json`. This project inputs file tells the CLI how to find the
   ADRs and the references to them:

   <!-- example: examples/docs/spec-driven/project.json -->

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

   In an ADR, the value of `superseded_by` must have quotation marks, for example
   `"0002"`. The schema in step 2 accepts only a string. [Check references to decision records](/how-to/project-links/#check-references-to-decision-records)
   gives the meaning of each field.

2. Make `omnicaliber.json`. Each item in `overrides` applies to one type of
   document. The `schema` option is a JSON Schema for the frontmatter:

   <!-- example: examples/docs/spec-driven/omnicaliber.json -->

   ```json
   {
     "project": "project.json",
     "rules": {
       "omnicaliber/references-exist": { "enabled": true },
       "omnicaliber/stale-adr-reference": { "enabled": true }
     },
     "overrides": [
       {
         "files": ["docs/adr/*.md"],
         "rules": {
           "omnicaliber/stale-adr-reference": { "enabled": false }
         }
       },
       {
         "files": ["docs/adr/[0-9][0-9][0-9][0-9]-*.md"],
         "rules": {
           "omnicaliber/front-matter-schema": {
             "options": {
               "schema": {
                 "type": "object",
                 "required": ["status", "date"],
                 "properties": {
                   "status": { "enum": ["proposed", "accepted", "superseded"] },
                   "date": {
                     "type": "string",
                     "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"
                   },
                   "superseded_by": { "type": "string", "pattern": "^[0-9]{4}$" }
                 },
                 "if": {
                   "required": ["status"],
                   "properties": { "status": { "const": "superseded" } }
                 },
                 "then": { "required": ["superseded_by"] },
                 "else": { "properties": { "superseded_by": false } }
               }
             }
           }
         }
       },
       {
         "files": ["docs/specs/**/*.md"],
         "rules": {
           "omnicaliber/front-matter-schema": {
             "options": {
               "schema": {
                 "type": "object",
                 "required": ["status"],
                 "properties": {
                   "status": { "enum": ["current", "draft"] },
                   "issue": { "type": "integer", "minimum": 1 }
                 },
                 "if": {
                   "required": ["status"],
                   "properties": { "status": { "const": "draft" } }
                 },
                 "then": { "required": ["issue"] }
               }
             }
           }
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

The pattern for the status policy contains four digits. Thus the policy does not
apply to other files in `docs/adr`, such as `template.md`. The configuration
disables `omnicaliber/stale-adr-reference` for all the files in `docs/adr`,
because an index of ADRs refers to superseded records.

If your project uses different directories, change these paths:

- In `project.json`, change the directory in `definitions`.
- In `omnicaliber.json`, change `files` in each item of `overrides`.
- In `omnicaliber.json`, change `paths` in `facets`.

A path that does not agree with your files gives no error. The CLI then does not
do the related check, and the exit code can be 0. To make sure that the paths are
correct, put an error in one ADR and one specification. Also add a reference to a
superseded ADR. Then make sure that the CLI gives each finding.

## Add the documents

These documents contain four errors. If you use your own documents, go to
[Check the documents](#check-the-documents).

1. Make two ADRs. Put this text in `docs/adr/0001-text-file.md`:

   <!-- example: examples/docs/spec-driven/docs/adr/0001-text-file.md -->

   ```markdown
   ---
   status: superseded
   date: 2026-01-12
   superseded_by: "0002"
   ---

   # Keep the data in a text file
   ```

   Put this text in `docs/adr/0002-database.md`:

   <!-- example: examples/docs/spec-driven/docs/adr/0002-database.md -->

   ```markdown
   ---
   status: approved
   date: 2026-03-02
   ---

   # Keep the data in a database

   This record replaces ADR-0001.
   ```

2. Make two specifications. Put this text in `docs/specs/backup.md`:

   <!-- example: examples/docs/spec-driven/docs/specs/backup.md -->

   ```markdown
   ---
   status: draft
   ---

   # Backup

   Each day, the program shall make a copy of the data.
   ADR-0003 gives the reason for this schedule.
   ```

   Put this text in `docs/specs/storage.md`:

   <!-- example: examples/docs/spec-driven/docs/specs/storage.md -->

   ```markdown
   ---
   status: current
   ---

   # Storage

   When a user saves a note, the program shall write the note to the data file.
   ADR-0001 gives the reason for this format.
   ```

## Check the documents

1. Check the directory that contains the ADRs and specifications:

   ```sh
   omnicaliber check docs
   ```

   For the example documents, the command gives these errors and exit code 1:

   <!-- example: examples/docs/spec-driven/output.txt -->

   ```text
   docs/adr/0002-database.md:2:9: error: omnicaliber/front-matter-schema: /status: "approved" is not one of "proposed", "accepted" or "superseded"
     "approved"
   docs/specs/backup.md:2:1: error: omnicaliber/front-matter-schema: /: "issue" is a required property
   docs/specs/backup.md:8:1: error: omnicaliber/references-exist: reference target does not exist: local:adr:0003
     "ADR-0003"
   docs/specs/storage.md:8:1: error: omnicaliber/stale-adr-reference: reference to superseded docs/adr/0001-text-file.md; current is docs/adr/0002-database.md
     "ADR-0001"
     related file docs/adr/0001-text-file.md
     related file docs/adr/0002-database.md
   ```

   The missing `issue` has no text to highlight, so the finding points to the
   start of the mapping. If you add `"additionalProperties": false` to a
   schema, the CLI highlights a single unexpected key. If one error lists several keys,
   the finding points to the start of the mapping.

2. Correct the errors in the example documents:

   - In `docs/adr/0002-database.md`, change `approved` to `accepted`.
   - In `docs/specs/backup.md`, add the line `issue: 12` below `status: draft`.
   - In `docs/specs/backup.md`, remove the line that contains `ADR-0003`.
   - In `docs/specs/storage.md`, change `ADR-0001` to `ADR-0002`.

3. Run the command again.

   The command gives no findings and exit code 0.

Exit code 2 shows that a check did not complete. It is not a pass.
[Exit codes](/reference/command-line/#exit-codes) gives
the meaning of each code.

## Change the policy

Change the schemas in `omnicaliber.json` to agree with the policy of your project:

- **Status values.** Change the `enum` list. If you change `superseded` or
  `draft`, also change the `const` value in the same schema.
- **Necessary fields.** Add the name of the field to `required`. For example, add
  `owner` to make each specification give its owner.

If many of your documents have findings, you can accept the findings in a baseline:

1. Write the baseline:

   ```sh
   omnicaliber check --write-baseline baseline.json docs
   ```

   If a check does not complete, the CLI does not write the file.

2. Use the baseline in each subsequent run:

   ```sh
   omnicaliber check --baseline baseline.json docs
   ```

   The command gives only the findings that are not in the baseline.

## Read the status of an ADR from its text

The built-in rule `omnicaliber/stale-adr-reference` reads only the frontmatter. Some
projects give the status of an ADR in a line of text:

```markdown
- **Status:** Superseded by ADR-0002
```

To use this status, add a project rule that reads the line. Python 3.10 or later is
necessary. These steps continue the example, after you correct its errors.

1. Write the rule in `adr_status.py`. The rule reads the ADRs in `docs/adr`. Then
   it finds the references to superseded ADRs in the document:

   <!-- example: examples/docs/spec-driven-text-status/adr_status.py -->

   ```python
   """Report each reference to an ADR that its Status line says is superseded."""

   import json
   import re
   import sys
   from pathlib import Path

   RECORDS = Path(__file__).parent / "docs/adr"
   STATUS = re.compile(r"^(?:- \*\*Status:\*\*|status:)[ \t]*(.+)$", re.M)
   SUPERSEDED = "superseded by"
   REPLACED = re.compile(r"Superseded by ADR-([0-9]{4})\.?")
   REFERENCE = re.compile(r"\bADR-([0-9]{4})\b")


   def replacements():
       """Map the number of each superseded ADR to the number that replaces it."""
       files = sorted(RECORDS.glob("[0-9]" * 4 + "-*.md"))
       paths = {path.name[:4]: path for path in files}
       if not files or len(paths) != len(files):
           raise ValueError("docs/adr has no ADRs, or two ADRs with one number")
       result = {}
       for number, path in paths.items():
           status = STATUS.search(path.read_text(encoding="utf-8"))
           if status is None:
               raise ValueError(f"{path.name} has no Status line")
           value = status[1].strip()
           if not value.lower().startswith(SUPERSEDED):
               continue
           replaced = REPLACED.fullmatch(value)
           if replaced is None or replaced[1] not in paths:
               raise ValueError(f"{path.name} has a status that is not clear: {value}")
           result[number] = replaced[1]
       return result


   def findings(text):
       """Give the UTF-8 byte location of each reference to a superseded ADR."""
       replaced_by = replacements()
       for match in REFERENCE.finditer(text):
           if match[1] in replaced_by:
               start = len(text[: match.start()].encode())
               span = {"start": start, "end": start + len(match[0])}
               yield {
                   "location": {"kind": "prose", "span": span},
                   "message": f"Superseded by ADR-{replaced_by[match[1]]}.",
               }


   # Each line of standard input is a request that contains one document.
   for line in sys.stdin:
       request = json.loads(line)
       for check in request["checks"]:
           response = {
               "protocol": 2,
               "request": request["request"],
               "export": check["export"],
               "id": "adr",
               "version": "1.0.0",
           }
           try:
               text = request["prose"]["text"]
               response["result"] = {"findings": list(findings(text))}
           except (OSError, ValueError) as error:
               response["error"] = str(error)
           print(json.dumps(response), flush=True)
   ```

2. Write the manifest in `adr-status.json`. The manifest gives the command that
   starts the rule:

   <!-- example: examples/docs/spec-driven-text-status/adr-status.json -->

   ```json
   {
     "protocol": 2,
     "id": "adr",
     "version": "1.0.0",
     "command": ["python3", "./adr_status.py"],
     "rules": {
       "superseded-status": {
         "guidance": "Check the Status line of each cited decision and follow it to the replacement record.",
         "requires": ["prose"],
         "options_schema": {
           "type": "object",
           "additionalProperties": false
         }
       }
     }
   }
   ```

3. Replace the text in `omnicaliber.json`. This configuration adds the project rule
   and keeps the built-in rules. The status policy for ADRs now applies only to an
   ADR that has frontmatter:

   <!-- example: examples/docs/spec-driven-text-status/omnicaliber.json -->

   ```json
   {
     "project": "project.json",
     "plugins": [
       {
         "manifest": "adr-status.json",
         "version": "1.0.0"
       }
     ],
     "rules": {
       "omnicaliber/references-exist": { "enabled": true },
       "omnicaliber/stale-adr-reference": { "enabled": true },
       "adr/superseded-status": {}
     },
     "overrides": [
       {
         "files": ["docs/adr/*.md"],
         "rules": {
           "omnicaliber/stale-adr-reference": { "enabled": false },
           "adr/superseded-status": { "enabled": false }
         }
       },
       {
         "files": ["docs/adr/[0-9][0-9][0-9][0-9]-*.md"],
         "rules": {
           "omnicaliber/front-matter-schema": {
             "options": {
               "schema": {
                 "if": { "minProperties": 1 },
                 "then": {
                   "type": "object",
                   "required": ["status", "date"],
                   "properties": {
                     "status": { "enum": ["proposed", "accepted", "superseded"] },
                     "date": {
                       "type": "string",
                       "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"
                     },
                     "superseded_by": { "type": "string", "pattern": "^[0-9]{4}$" }
                   },
                   "if": {
                     "required": ["status"],
                     "properties": { "status": { "const": "superseded" } }
                   },
                   "then": { "required": ["superseded_by"] },
                   "else": { "properties": { "superseded_by": false } }
                 }
               }
             }
           }
         }
       },
       {
         "files": ["docs/specs/**/*.md"],
         "rules": {
           "omnicaliber/front-matter-schema": {
             "options": {
               "schema": {
                 "type": "object",
                 "required": ["status"],
                 "properties": {
                   "status": { "enum": ["current", "draft"] },
                   "issue": { "type": "integer", "minimum": 1 }
                 },
                 "if": {
                   "required": ["status"],
                   "properties": { "status": { "const": "draft" } }
                 },
                 "then": { "required": ["issue"] }
               }
             }
           }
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

4. Replace the text in `docs/adr/0001-text-file.md`:

   <!-- example: examples/docs/spec-driven-text-status/docs/adr/0001-text-file.md -->

   ```markdown
   # Keep the data in a text file

   - **Status:** Superseded by ADR-0002
   ```

5. In `docs/specs/storage.md`, change `ADR-0002` to `ADR-0001`. Then run
   `omnicaliber check docs`.

   The command gives this error and exit code 1:

   <!-- example: examples/docs/spec-driven-text-status/output.txt -->

   ```text
   docs/specs/storage.md:8:1: error: adr/superseded-status: Superseded by ADR-0002.
     "ADR-0001"
   ```

6. In `docs/specs/storage.md`, change `ADR-0001` to `ADR-0002` again. Then run the command again.

   The command gives no findings and exit code 0.

A project can contain the two types of ADR. The project rule accepts a `status`
field in the frontmatter as a status line. The built-in rule finds the references to
an ADR that has the `superseded_by` field.

To agree with your ADRs, change these values in `adr_status.py`:

- `RECORDS` is the directory that contains the ADRs.
- `STATUS` is a regular expression for the status line. The rule uses the first
  line that agrees with it.
- `SUPERSEDED` is the start of the status of a superseded ADR, in lowercase letters.
- `REPLACED` is a regular expression for the full status of a superseded ADR. The
  group gives the number of the replacement.

If the rule cannot read a status, the result is an execution failure with exit code 2.
These conditions cause the failure:

- An ADR has no status line.
- A status starts with "Superseded by" in uppercase or lowercase letters, but does not
  agree with `REPLACED`. An example is `Superseded by ADR-0002 and ADR-0004`.
- The directory does not contain the replacement.
- Two ADRs have the same number, or the directory contains no ADRs.

The rule has these limits. In each condition, the exit code can be 0:

- A status that does not start with "Superseded by" does not identify a superseded
  ADR. An example is `Superseded in part by ADR-0002`.
- The rule also reads status lines in code blocks, comments, and frontmatter. If an
  earlier line gives a different status, the rule ignores the subsequent lines.
- The rule finds text such as `ADR-0001`. It does not find a reference in code. It
  also does not find a link with different text, such as
  `[the old format](docs/adr/0001-text-file.md)`.
- The rule reads the ADRs only when you check a document that is not in `docs/adr`.

[Write a rule in Python](/how-to/python-rule/) gives more
information about project rules.

## Conditions that the configuration does not check

The configuration does not check these conditions:

- An ADR or specification contains all the [required sections](#require-section-headings).
- The number in the filename of an ADR agrees with its title.
- An index contains each ADR.
- No number is missing from the sequence of ADR numbers.

## Require section headings

Use CLI 0.13.0 or later for `omnicaliber/required-sections`.

In this example, you moved two ADRs. Each old file contains a link to the new location.
The other numbered ADRs must have `## Context`, `## Decision` and `## Consequences`.

In a test project, put this policy in `omnicaliber.json`.

<!-- example: examples/docs/adr-sections/omnicaliber.json -->

```json
{
  "rules": {
    "omnicaliber/required-sections": {
      "enabled": false,
      "severity": "error",
      "options": {
        "names": ["Context", "Decision", "Consequences"],
        "level": 2
      }
    }
  },
  "overrides": [
    {
      "files": ["docs/adr/[0-9][0-9][0-9][0-9]-*.md"],
      "rules": {
        "omnicaliber/required-sections": { "enabled": true }
      }
    },
    {
      "files": ["docs/adr/0003-cache.md", "docs/adr/0004-index.md"],
      "rules": {
        "omnicaliber/required-sections": { "enabled": false }
      }
    }
  ]
}
```

The base rule sets the names and level but disables the check.
The first override enables it for numbered ADRs.
The last override disables it for the two files that contain links to the new locations.
When you add these settings to your policy, keep the overrides in this sequence.

The CLI checks each override with the base rules only, even when the override disables a rule.
If you put the options only in the first override, the last override has no names or level.
The CLI rejects the configuration.

Run `omnicaliber check docs/adr`.
The CLI reports each missing section.
For example, `### Decision` has the wrong level and `## decision` has the wrong case.
A heading in a list or quotation does not count.
The sections can be empty or in any order.

Add `"require_body": true` beside `"level": 2` to flag each empty Markdown
or MDX section. A comment or a subheading alone leaves the section empty.
Text under a subheading counts. Reviewers decide whether the text explains the decision.

<!-- TODO(release:0.17.0): Verify that the empty list check shipped. -->

**Unreleased.** To check empty list items, [build the CLI from `main`](/how-to/build-cli/).

A list marker such as `-` alone leaves the section empty.

For different headings in specifications, add the rule to the override for `docs/specs/**/*.md`.
The [example configuration](https://github.com/omnicaliber/omnicaliber/blob/main/examples/required-sections.json) uses `Behavior` and `Out of scope`.

Try **Markdown · Misplaced and missing ADR sections** in the playground.
Only one heading matches the name when you ignore case. The finding points to `### Decision`.
If both `### Decision` and `## decision` occur, the finding points to the start of the file.
The same applies if neither heading occurs and the required section is missing.

The baseline distinguishes missing sections by heading level and name.
If two findings point to the start of the file, accepting one leaves the other open.

## Check ADR numbers and locations

When a citation has two possible targets, `omnicaliber/references-exist` reports the ambiguity.
Use `omnicaliber/unique-values` to find duplicate numbers before a document cites them.

Make one JSON record for each file, for example `{"path":"docs/adr/0001-storage.md","number":1}`.
Put each record on a separate line. Use `$.path` for `structured.record_id` and `$.number` for `options.unique.key`.
Include every ADR in the input. A partial list can hide a duplicate.

In the source repository, the [inventory script](https://github.com/omnicaliber/omnicaliber/blob/main/scripts/adr_inventory.py)
and the [numbering configuration](https://github.com/omnicaliber/omnicaliber/blob/main/examples/adr-numbering.json)
give an example.

The `definitions` expression in `project.json` limits the paths that define ADR numbers.
It cannot find an uncited ADR outside that directory.

Write a [Python rule](/how-to/python-rule/) or a [JavaScript rule](/how-to/javascript-rule/).
Select all Markdown files with an ADR field in the frontmatter.
Check the directory. Compare the number in each filename with the first heading.
Use a file set to check that the index includes each record.

To find a citation that opens the wrong record,
[check identifiers in link text](/how-to/project-links/#check-identifiers-in-link-text).
This check also applies to requirement identifiers.

## Add related checks

Before you use the reference rules in continuous integration, or CI, read their
[limits](/how-to/project-links/#limits).

- To find a path to a code file that does not exist,
  [check file paths in inline code](/how-to/project-links/#check-file-paths-in-inline-code).
- To make a value in a specification agree with the code,
  [keep a value the same in two files](/how-to/sync-values/).
- To find work that a closed issue no longer prevents,
  [find TODO comments that you can do now](/how-to/todo-conditions/).
- To run the checks for each change,
  [use the rules in CI](/how-to/project-links/#use-the-rules-in-ci)
  or [check files before each commit](/how-to/pre-commit/).
