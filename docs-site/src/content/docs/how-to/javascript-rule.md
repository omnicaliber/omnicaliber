---
documentation-type: how-to
title: Write a rule in JavaScript
description: Write a project rule as a JavaScript worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to
install it.
Rust and Node 24.12 or later are also necessary.

A worker is a program that contains your rules. The CLI starts the worker and
sends each document to it. One worker process can check many documents. The worker
package reads the requests and writes the findings. This example rule finds each
`TODO` in the prose of a document.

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

2. Write the worker in `no-todo.mjs`. A rule is a function that gives
   findings. `proseFinding` uses the start and end of the text in `document.prose`.

   <!-- example: examples/docs/javascript-worker/no-todo.mjs -->

   ```js
   // Report each TODO in a document's prose.
   import { documentRule, Worker } from 'omnicaliber-javascript/worker';

   function* noTodo(document) {
     let start = document.prose.indexOf('TODO');
     while (start >= 0) {
       const end = start + 'TODO'.length;
       yield document.proseFinding(start, end, 'Resolve the TODO.');
       start = document.prose.indexOf('TODO', end);
     }
   }

   const rule = documentRule({ options: (value) => value, check: noTodo });
   await new Worker('project', '1.0.0', { 'no-todo': rule }).serve();
   ```

3. Write the manifest in `project.json`. The manifest gives the command that
   starts the worker and the rules that the worker supplies. The `prose`
   requirement tells the CLI to send the prose of the document.

   <!-- example: examples/docs/javascript-worker/project.json -->

   ```json
   {
     "protocol": 2,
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

## Check the name or the source of a file

A rule can also read the path and the full source of a file. Add `source` to
`requires` in the manifest to get the source. The rule then finds text that is not
prose, such as code blocks and frontmatter.

This example contains two rules. One rule compares the `name` field of a skill with
its directory. The other rule gives an error for an empty file:

```js
import { documentRule, Worker } from 'omnicaliber-javascript/worker';

function* skillName(document) {
  // Text from standard input has no path.
  if (document.path === undefined) return;
  const directory = document.path.split('/').at(-2);
  const name = /^name: (.+)$/mu.exec(document.source);
  if (!name) {
    yield document.fileFinding('The skill has no name.');
  } else if (name[1] !== directory) {
    const start = name.index + 'name: '.length;
    const end = start + name[1].length;
    yield document.sourceFinding(start, end, `Use the name ${directory}.`);
  }
}

function* notEmpty(document) {
  if (!document.source.trim()) {
    yield document.fileFinding('The file is empty.');
  }
}

const options = (value) => value;
await new Worker('project', '1.0.0', {
  'skill-name': documentRule({ options, check: skillName }),
  'not-empty': documentRule({ options, check: notEmpty }),
}).serve();
```

Use the method that agrees with the location of the error:

- `document.proseFinding` is for text in the prose.
- `document.sourceFinding` is for text in the source.
- `document.fileFinding` is for the full file.

The start and end are string positions. The package converts them to byte offsets.

A rule must give the same findings for a document each time. Do not keep results from
one document for the next document.

## Read large documents faster

The CLI and the worker exchange JSON by default. With MessagePack, a worker reads a
large document in less time. The rule does not change.

The package already includes the MessagePack library. Add `encoding` to the manifest
in `project.json`:

<!-- example: examples/docs/javascript-worker/project-msgpack.json -->

```json
{
  "protocol": 2,
  "id": "project",
  "version": "1.0.0",
  "encoding": "msgpack",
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

Rules that read many facts are faster with JSON.

The [plugin examples](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md)
show rule options, fixes, and rules over structured data.
