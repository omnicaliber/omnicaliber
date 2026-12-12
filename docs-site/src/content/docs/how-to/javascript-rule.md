---
documentation-type: how-to
title: Write a rule in JavaScript
description: Write a project rule as a JavaScript worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Use OmniCaliber in a Python or JavaScript project](/omnicaliber/docs/how-to/python-javascript-projects/)
shows how to install the CLI.
Rust and Node 24.12 or later are also necessary.

A worker is a program that the CLI starts to check a document. The CLI sends
a JSON request on standard input. The worker writes its findings as JSON on
standard output. This example rule finds each `TODO` in the prose of a
document.

## Write the rule

1. Build the JavaScript package in your clone of the repository. Then install
   it in your project:

   ```sh
   npm --prefix /path/to/omnicaliber/javascript ci
   npm --prefix /path/to/omnicaliber/javascript run build
   npm install /path/to/omnicaliber/javascript
   ```

   The package is TypeScript source. Node removes the types when it loads a
   file, but not in `node_modules`. npm makes a link to the directory of your
   clone, so Node loads the files from that directory. Do not copy the package
   into `node_modules`.

2. Write the worker in `no-todo.mjs`. Findings use UTF-8 byte offsets.
   `LocatedText` converts JavaScript string positions to byte offsets.

   <!-- example: examples/docs/javascript-worker/no-todo.mjs -->

   ```js
   // Report each TODO in a document's prose.
   import { text as readStdin } from 'node:stream/consumers';
   import { LocatedText } from 'omnicaliber-javascript/worker';

   const request = JSON.parse(await readStdin(process.stdin));
   const text = request.prose.text;
   const located = new LocatedText(text);
   const findings = [];
   let start = text.indexOf('TODO');
   while (start >= 0) {
     const span = located.span(start, start + 'TODO'.length);
     findings.push({ span, message: 'Resolve the TODO.' });
     start = text.indexOf('TODO', start + 1);
   }

   const response = {
     protocol: 1,
     id: 'project',
     version: '1.0.0',
     result: { findings },
   };
   process.stdout.write(JSON.stringify(response));
   ```

3. Write the manifest in `project.json`. The manifest gives the command that
   starts the worker and the rules that the worker supplies. The `prose`
   requirement tells the CLI to send the prose of the document.

   <!-- example: examples/docs/javascript-worker/project.json -->

   ```json
   {
     "protocol": 1,
     "id": "project",
     "version": "1.0.0",
     "command": ["node", "./no-todo.mjs"],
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

4. Write the configuration in `policy.json`. The configuration selects the
   manifest and the rule:

   <!-- example: examples/docs/javascript-worker/policy.json -->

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

   <!-- example: examples/docs/javascript-worker/notes.md -->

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

   <!-- example: examples/docs/javascript-worker/output.txt -->

   ```text
   notes.md:3:8: error: project/no-todo: Resolve the TODO.
     "TODO"
   ```

   The exit code is 1 when there are error findings. The exit code is 2 when
   the worker or another part of the check fails.

The [plugin examples](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md)
show rule options, fixes, and rules over structured data.
