---
documentation-type: how-to
title: Write a rule in Python
description: Write a project rule as a Python worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/omnicaliber/how-to/install/) shows how to
install it.
Rust and Python 3.14 or later are also necessary.

Rust is necessary because the worker package is not published. You build the
package from source. A rule can also use only the standard library of Python 3.10 or later.
[Read the status of an ADR from its text](/omnicaliber/how-to/spec-driven-development/#read-the-status-of-an-adr-from-its-text)
shows a rule that does not use the package.

A worker is a program that contains your rules. The CLI starts the worker and
sends each document to it. One worker process can check many documents. The worker
package reads the requests and writes the findings. This example rule finds each
`TODO` in the prose of a document.

## Write the rule

1. Install the worker package in the virtual environment of your project.
   Use the path of your clone of the repository. The command also builds the
   Python SDK from Rust source:

   ```sh
   pip install /path/to/omnicaliber
   ```

2. Write the worker in `no_todo.py`. A rule is a function that gives
   findings. `prose_finding` uses the start and end of the text in `document.prose`.

   <!-- example: examples/docs/python-worker/no_todo.py -->

   ```python
   """Report each TODO in a document's prose."""

   from omnicaliber_worker import DocumentRule, Worker


   def no_todo(document, _options):
       start = document.prose.find("TODO")
       while start >= 0:
           end = start + len("TODO")
           yield document.prose_finding(start, end, "Resolve the TODO.")
           start = document.prose.find("TODO", end)


   Worker("project", "1.0.0", {"no-todo": DocumentRule(no_todo)}).serve()
   ```

3. Write the manifest in `project.json`. The manifest gives the command that
   starts the worker and the rules that the worker supplies. The `prose`
   requirement tells the CLI to send the prose of the document.

   <!-- example: examples/docs/python-worker/project.json -->

   ```json
   {
     "protocol": 2,
     "id": "project",
     "version": "1.0.0",
     "command": ["python3", "./no_todo.py"],
     "rules": {
       "no-todo": {
         "requires": ["prose"],
         "options_schema": {
           "type": "object",
           "additionalProperties": false
         }
       }
     }
   }
   ```

   An argument that starts with `./` is relative to the directory of the manifest.
   The CLI does not change other arguments. Without `./`, the worker looks for
   `no_todo.py` in the current directory. If you run the CLI from a different
   directory, the worker does not start.

   The path of the program is also relative to the directory of the manifest if it
   contains a slash.

   The command must start a Python that has the worker package. If you use a
   virtual environment, replace `python3` with its Python, for example
   `.venv/bin/python`.

4. Write the configuration in `policy.json`. The configuration selects the
   manifest and the rule:

   <!-- example: examples/docs/python-worker/policy.json -->

   ```json
   {
     "plugins": [
       {
         "manifest": "project.json",
         "version": "1.0.0"
       }
     ],
     "rules": {
       "project/no-todo": {}
     }
   }
   ```

## Run the rule

1. Put a document in `notes.md`. This example file has a `TODO` on line 3:

   <!-- example: examples/docs/python-worker/notes.md -->

   ```markdown
   # Notes

   Café. TODO: add the release date.
   ```

2. Run the rule on your files. Give the path of a file or a directory. In a
   directory, the CLI finds the documents and code files that Git does not ignore. It
   also obeys the [`exclude` array](/omnicaliber/reference/configuration/#excluded-files).
   If the rule cannot check a type of file, the CLI reports the skip.

   ```sh
   omnicaliber --config policy.json notes.md
   ```

3. Read the findings. The CLI writes each finding, followed by the text that caused it.
   Columns count UTF-8 bytes. The finding for the example file is:

   <!-- example: examples/docs/python-worker/output.txt -->

   ```text
   notes.md:3:8: error: project/no-todo: Resolve the TODO.
     "TODO"
   ```

   The exit code is 1 when there are error findings. The exit code is 2 when
   the worker or another part of the check fails.

   If the start and end of a finding contain no text, the rule fails for that file.
   The CLI then shows no findings from that rule for the file.

   If the worker fails, the message includes the text that the worker wrote to
   standard error. This text can come from a different rule in the same worker.

## Check the name, the source, or the frontmatter

A rule can also read the path, the full source, and the frontmatter of a file. Add
the names of the inputs to `requires` in the manifest:

- `source` gives the full text, which includes code blocks and comments.
- `front_matter` gives the values of the YAML fields. The CLI does not run this rule
  on files that are not Markdown or MDX.

This example contains two rules. The `skill-name` rule requires `front_matter`. It
compares the `name` field of a skill with its directory. The `not-empty` rule requires
`source`. It gives an error for an empty file:

```python
from pathlib import PurePosixPath

from omnicaliber_worker import DocumentRule, Worker


def skill_name(document, _options):
    if document.path is None:  # The text came from standard input.
        return
    directory = PurePosixPath(document.path).parent.name
    fields = document.front_matter or {}
    if "name" not in fields:
        yield document.file_finding("The skill has no name.")
    elif fields["name"] != directory:
        yield document.field_finding("/name", f"Use the name {directory}.")


def not_empty(document, _options):
    if not document.source.strip():
        yield document.file_finding("The file is empty.")


rules = {"skill-name": DocumentRule(skill_name), "not-empty": DocumentRule(not_empty)}
Worker("project", "1.0.0", rules).serve()
```

Use the method that agrees with the location of the error:

- `document.prose_finding` is for text in the prose.
- `document.source_finding` is for text in the source.
- `document.field_finding` is for a field in the frontmatter.
- `document.file_finding` is for the full file.

The start and end are string positions. The package converts them to byte offsets.

A field path starts with `/`, for example `/name` or `/tags/0`. If the frontmatter is
not correct YAML, the CLI does not run the rule and the exit code is 2.

A rule must give the same findings for a document each time. Do not keep results from
one document for the next document.

## Check a YAML or JSON file

Set `"requires": ["data"]` in the manifest. The CLI decodes the file and keeps
the location of each key and value. For example, in `{"owner": ""}`, this rule
reports the key and the empty string separately.

```python
def check(document, _options):
    data = document.data
    if isinstance(data, dict) and "owner" in data:
        yield document.key_finding("/owner", "Rename owner to team.")
        if data["owner"] == "":
            yield document.field_finding("/owner", "Give the team name.")
```

The path is a JSON Pointer. Use `/teams/0` for the first item in `teams` and
`""` for the root. The CLI reports a skip for other formats. Invalid YAML or
JSON fails the rule.

## Compare files

A rule can also compare files with each other. For example, all workflows must use the
same version of an action. Such a rule has two functions. The first function collects
facts from each file. The second function runs one time and compares all the facts.

1. In the manifest, replace `requires` with `sets`. Give each set a name and the inputs
   that the rule reads:

   ```json
   {
     "rules": {
       "one-action-version": {
         "sets": { "workflows": { "requires": ["data"] } },
         "options_schema": { "type": "object", "additionalProperties": false }
       }
     }
   }
   ```

2. In the configuration, give the files of each set. The patterns are relative to the
   directory of the configuration:

   ```json
   {
     "rules": {
       "project/one-action-version": {
         "sets": { "workflows": { "files": [".github/workflows/*.yml"] } }
       }
     }
   }
   ```

3. Read the steps of each job. The rule ignores `uses:` inside a
   `run` string because it is part of a shell command.

   ```python
   from omnicaliber_worker import FileSetRule, Incomplete, Worker


   def collect(workflow, _options):
       for name, job in workflow.data["jobs"].items():
           for index, step in enumerate(job.get("steps", [])):
               if "uses" not in step:
                   continue
               action, _, version = step["uses"].partition("@")
               if not version:
                   yield Incomplete(f"{action} has no version")
               else:
                   path = f"/jobs/{name}/steps/{index}/uses"
                   yield workflow.field_fact(path, [action, version])


   def compare(sets, _options):
       first = {}
       for use in sets["workflows"].facts:
           action, version = use.value
           example = first.setdefault(action, use)
           if version != example.value[1]:
               message = (
                   f"{action} is at {version} here and at {example.value[1]} elsewhere."
               )
               yield use.finding(message, related=[example])


   rules = {"one-action-version": FileSetRule(collect, compare)}
   Worker("project", "1.0.0", rules).serve()
   ```

The CLI runs this rule if you give it a minimum of one file from a set. It always reads
all the files in the sets. Thus it can show findings in files that you did not name.

A file is incomplete if the CLI cannot read it, or if the rule gives `Incomplete` for
it. The CLI does not show findings that this file can change. The exit code is 2. To name the
sets that a finding needs, use `requires_complete`.

Do not keep data from `collect` for `compare`. The CLI can run them in different
processes.

The [file-set example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md)
also has a rule with two sets.

## Read shared data one time

Some rules compare each document with the same data, such as a list of decision
records. A worker process can check many documents, and it stops when the run ends.
Thus a rule can read the data one time and keep it in memory:

```python
from functools import cache
from pathlib import Path


@cache
def decision_records():
    files = sorted(Path(__file__).parent.glob("docs/adr/*.md"))
    if not files:
        raise ValueError("docs/adr has no decision records")
    return {path.name: path.read_text(encoding="utf-8") for path in files}
```

The CLI can start one process for each file that it checks at the same time. The
default maximum is eight files. Each process reads the data. Thus this method helps
most when a run contains many files. To change the maximum, use `--jobs`.

The data does not stay in memory for the next run:

- With `--fix`, the CLI starts new processes after it writes fixes. The rule then
  reads the data again.
- With `--watch`, each cycle is a new run. A change to an input, the configuration,
  the manifest, or the worker file starts a cycle. The CLI does not know
  which other files a rule reads. Thus it also starts a cycle after 30 seconds without
  a change. To change this time, use `--watch-refresh-seconds`.

## Test a rule

`omnicaliber plugins test` runs a rule on example documents and compares the findings
with the findings that you expect.

Use a [CLI built from main](/omnicaliber/how-to/build-cli/) for this example.
Each case selects its own `rule`. Version 0.5.0 requires one `rule` for the full suite.

1. Write the test cases in `no-todo.cases.json`. Give each rule at least
   one case that expects no findings.

   ```json
   {
     "config": "policy.json",
     "cases": [
       {
         "rule": "project/no-todo",
         "name": "no TODO",
         "path": "docs/release.md",
         "text": "The release date is 1 May.\n",
         "expect": []
       },
       {
         "rule": "project/no-todo",
         "name": "one TODO",
         "path": "docs/release.md",
         "text": "TODO: add the release date.\n",
         "expect": [{ "finding": "project/no-todo", "substring": "TODO" }]
       }
     ]
   }
   ```

   `path` is relative to the directory of the configuration. The rule and the
   `overrides` in the configuration use this path. The file does not have to exist,
   and the command does not write it. To test a rule that reads the path, such as
   `skill-name`, use a path such as `skills/a/SKILL.md`.

2. Run the tests:

   ```sh
   omnicaliber plugins test no-todo.cases.json
   ```

The exit code is 1 when a case fails. A case also fails when the configuration does not
enable the rule for its path.

An unknown field such as `message` in `expect` gives exit code 2.
For a rule that compares files, supply a `files` array of objects with `path` and `text`.
Include the primary file's `path` in each expected finding.
See the [example with two rules](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/rules.cases.json).

The [test reference](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md#test-a-rule)
shows how to use files as examples and how to test fixes.

## Read large documents faster

The CLI and the worker exchange JSON by default. With MessagePack, a worker reads a
large document in less time. The rule does not change.

1. Install the worker package with its `msgpack` extra:

   ```sh
   pip install '/path/to/omnicaliber[msgpack]'
   ```

2. Add `encoding` to the manifest in `project.json`:

   <!-- example: examples/docs/python-worker/project-msgpack.json -->

   ```json
   {
     "protocol": 2,
     "id": "project",
     "version": "1.0.0",
     "encoding": "msgpack",
     "command": ["python3", "./no_todo.py"],
     "rules": {
       "no-todo": {
         "requires": ["prose"],
         "options_schema": {
           "type": "object",
           "additionalProperties": false
         }
       }
     }
   }
   ```

Rules that read many facts are also faster with MessagePack.

The [plugin examples](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md)
show rule options, fixes, and rules over structured data.
