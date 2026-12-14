---
documentation-type: how-to
title: Write a rule in Python
description: Write a project rule as a Python worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to
install it.
Rust and Python 3.15 or later are also necessary.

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

2. Run the rule on your files. Give the path of each file. This command does
   not find the files in a directory.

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

## Check the name or the source of a file

A rule can also read the path and the full source of a file. Add `source` to
`requires` in the manifest to get the source. The rule then finds text that is not
prose, such as code blocks and frontmatter.

This example contains two rules. One rule compares the `name` field of a skill with
its directory. The other rule gives an error for an empty file:

```python
from pathlib import PurePosixPath
import re

from omnicaliber_worker import DocumentRule, Worker


def skill_name(document, _options):
    if document.path is None:  # The text came from standard input.
        return
    directory = PurePosixPath(document.path).parent.name
    name = re.search(r"^name: (.+)$", document.source, re.M)
    if name is None:
        yield document.file_finding("The skill has no name.")
    elif name[1] != directory:
        yield document.source_finding(*name.span(1), f"Use the name {directory}.")


def not_empty(document, _options):
    if not document.source.strip():
        yield document.file_finding("The file is empty.")


rules = {"skill-name": DocumentRule(skill_name), "not-empty": DocumentRule(not_empty)}
Worker("project", "1.0.0", rules).serve()
```

Use the method that agrees with the location of the error:

- `document.prose_finding` is for text in the prose.
- `document.source_finding` is for text in the source.
- `document.file_finding` is for the full file.

The start and end are string positions. The package converts them to byte offsets.

A rule must give the same findings for a document each time. Do not keep results from
one document for the next document.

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
