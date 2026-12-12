---
documentation-type: how-to
title: Write a rule in Python
description: Write a project rule as a Python worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Use OmniCaliber in a Python or JavaScript project](/omnicaliber/docs/how-to/python-javascript-projects/)
shows how to install the CLI.
Rust and Python 3.15 or later are also necessary.

A worker is a program that the CLI starts to check a document. The CLI sends
a JSON request on standard input. The worker writes its findings as JSON on
standard output. This example rule finds each `TODO` in the prose of a
document.

## Write the rule

1. Install the worker package in the virtual environment of your project.
   Use the path of your clone of the repository. The command also builds the
   Python SDK from Rust source:

   ```sh
   pip install /path/to/omnicaliber
   ```

2. Write the worker in `no_todo.py`. Findings use UTF-8 byte offsets.
   `LocatedText` converts Python string positions to byte offsets.

   <!-- example: examples/docs/python-worker/no_todo.py -->

   ```python
   """Report each TODO in a document's prose."""

   import json
   import sys

   from omnicaliber_worker.prose import LocatedText

   request = json.load(sys.stdin)
   text = request["prose"]["text"]
   located = LocatedText(text)
   findings = []
   start = text.find("TODO")
   while start >= 0:
       span = located.span(start, start + len("TODO"))
       findings.append({"span": span, "message": "Resolve the TODO."})
       start = text.find("TODO", start + 1)

   response = {
       "protocol": 1,
       "id": "project",
       "version": "1.0.0",
       "result": {"findings": findings},
   }
   print(json.dumps(response))
   ```

3. Write the manifest in `project.json`. The manifest gives the command that
   starts the worker and the rules that the worker supplies. The `prose`
   requirement tells the CLI to send the prose of the document.

   <!-- example: examples/docs/python-worker/project.json -->

   ```json
   {
     "protocol": 1,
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

The [plugin examples](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md)
show rule options, fixes, and rules over structured data.
