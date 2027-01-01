---
documentation-type: how-to
title: Write a rule in JavaScript
description: Write a project rule as a JavaScript worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/how-to/install/) shows how to
install it.
Use Node.js 24.12 or later and npm. Only the source build needs Rust.

Version 0.8.0 supports the optional `guidance` field in worker manifests.
Version 0.7.0 rejects the manifest if it contains this field.
Before you add it, update every pinned CLI to 0.8.0 or later, including local hooks and CI.

With 0.8.0, omit `check` after `omnicaliber`.
Use `omnicaliber plugins test` in place of `omnicaliber plugin test-suite` with 0.8.0.

A worker is a program that contains your rules. The CLI starts the worker and
sends each document to it. One worker process can check many documents. The worker
package reads the requests and writes the findings. This example rule finds each
`TODO` in the prose of a document.

You can also [create a TypeScript plugin with Cookiecutter](/how-to/plugin-template/).

## Install the worker without a clone

From your project directory, install the archive for the installed CLI.

```sh
version=$(omnicaliber --version | cut -d' ' -f2)
npm install "https://github.com/omnicaliber/omnicaliber/releases/download/v$version/omnicaliber-worker-$version.tgz"
npm ls omnicaliber-worker
```

Compare the installed version with `omnicaliber --version`.
Skip step 1 below. In each example, replace `'omnicaliber-javascript/worker'` with `'omnicaliber-worker'`.
For example, start `no-todo.mjs` with this import.

```js
import { documentRule, Worker } from 'omnicaliber-worker';
```

The CLI starts Node with the manifest command.
[Run the rule](#run-the-rule) through the CLI so the worker receives a document.
For a TypeScript example, [test the owner rule](https://github.com/omnicaliber/omnicaliber/blob/main/javascript/README.md#install-a-process-worker).

## Write the rule

1. In your clone, select the tag that matches the installed CLI.
   Build the JavaScript package. Then install it in your project:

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
         "guidance": "Resolve unfinished work and remove the TODO marker from prose.",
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
   `no-todo.mjs` in the current directory. If you run the CLI from a different
   directory, the worker does not start.

   The path of the program is also relative to the directory of the manifest if it
   contains a slash.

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

The optional `guidance` field tells an agent how to prepare the file before
it runs the check. See [When to write custom guidance](/how-to/configure-rules/#when-to-write-custom-guidance).

## Run the rule

1. Put a document in `notes.md`. This example file has a `TODO` on line 3:

   <!-- example: examples/docs/javascript-worker/notes.md -->

   ```markdown
   # Notes

   Café. TODO: add the release date.
   ```

2. Run the rule on your files. Give the path of a file or a directory. In a
   directory, the CLI finds the documents and code files that Git does not ignore. It
   also obeys the [`exclude` array](/reference/configuration/#excluded-files).
   Use `--verbose` to see which files the rule skipped.

   ```sh
   omnicaliber check --config policy.json notes.md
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

   If the start and end of a finding contain no text, the rule fails for that file.
   The CLI then shows no findings from that rule for the file.

   If the worker fails, the message includes the text that the worker wrote to
   standard error. This text can come from a different rule in the same worker.

## Check that the rule ran

Remove the `TODO` from `notes.md`. Check the file again.

```sh
omnicaliber check --config policy.json --rule project/no-todo --rule-coverage notes.md
```

Expect one completed check and no findings. The command exits 2 if no input qualifies for `--rule`.
The JavaScript `documentRule` helper does not report target counts.
The CLI shows `unknown` because it cannot verify which targets the worker examined.

<!-- TODO(release:0.25.0): Verify the completion requirement for JavaScript rules. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If necessary, [build the CLI from `main`](/how-to/build-cli/).

To require completion on each selected document, run this command.

```sh
omnicaliber check --config policy.json --require-complete project/no-todo notes.md
```

A skipped document now causes exit 2.
A [minimum worker target count](/reference/command-line/#require-coverage-in-ci) would fail even on a clean file because this worker supplies no count.

## Check the name, the source, or the frontmatter

A rule can also read the path, the full source, and the frontmatter of a file. Add
the names of the inputs to `requires` in the manifest:

- `source` gives the full text, which includes code blocks and comments.
- `front_matter` gives the values of the YAML fields. The CLI does not run this rule
  on files that are not Markdown or MDX.

The `skill-name` rule requires `front_matter`. It compares the `name` field of a
skill with its directory. The `not-empty` rule requires `source`. It gives an error
for an empty file:

```js
import { documentRule, Worker } from 'omnicaliber-javascript/worker';

function* skillName(document) {
  // Text from standard input has no path.
  if (document.path === undefined) return;
  const directory = document.path.split('/').at(-2);
  const fields = document.frontMatter ?? {};
  if (!('name' in fields)) {
    yield document.fileFinding('The skill has no name.');
  } else if (fields.name !== directory) {
    yield document.fieldFinding('/name', `Use the name ${directory}.`);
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
- `document.fieldFinding` is for a field in the frontmatter.
- `document.fileFinding` is for the full file.

The start and end are string positions. The package converts them to byte offsets.

A field path starts with `/`, for example `/name` or `/tags/0`. If the frontmatter is
not correct YAML, the CLI does not run the rule and the exit code is 2.

A rule must give the same findings for a document each time. Do not keep results from
one document for the next document.

### Skip comments in source code

To skip comments, set `"requires": ["source", "comment_spans"]` in the rule manifest.
Read `document.commentSpans` for the comment ranges in `document.source`.
Each range includes the comment delimiters. Count positions in UTF-16 code units and exclude the end position.
A value of `undefined` means the parser does not support the format.
Check `document.commentErrors` before you assume the parser found every comment.

### Check Markdown headings

Set `"requires": ["source", "markdown_tree@1"]` in the rule manifest.
Replace `noTodo` in the first example with this function.
It reports the first `TODO` in each heading directly under the document root.

```js
function* noTodo(document) {
  for (const node of document.markdownTree) {
    if (node.kind !== 'heading' || node.parent !== 0) continue;
    const heading = document.source.slice(node.start, node.end);
    const offset = heading.indexOf('TODO');
    if (offset >= 0) {
      const start = node.start + offset;
      yield document.sourceFinding(start, start + 4, 'Resolve the TODO.');
    }
  }
}
```

The first node in `document.markdownTree` is the document root.
Each other node has a `parent` index into the same sequence.
For example, `# TODO` has parent index zero.
The heading in `> # TODO` has a block quote as its parent, so the rule skips it.

The range starts at `start` and excludes `end`.
Both positions count UTF-16 code units in `document.source`.
For a file-set rule, put the same requirements on the set.
Read `member.markdownTree` when you collect facts.

### Read Markdown destinations

<!-- TODO(release:0.25.0): Breaking change. Verify Markdown node fields in the JavaScript worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.

For links and images, read `node.destination` and `node.linkKind` in the same loop.
For example, `[page](a&amp;b)` gives `a&b` and `inline`.
Use `start` and `end` for the whole use.
References also supply `node.definitionSpan`, a pair of UTF-16 code units offsets covering the first matching definition.
The parser never checks whether the target exists.

Collapsed references like `[page][]` now include the trailing `[]` in the range.
Remove any adjustment that added those two characters.
If you construct Markdown nodes yourself, supply the new fields alongside the existing location and parent.
Update strict message validators from the protocol schema.
Check that `[page]` followed by a blank line and `[page]: a` yields destination `a`.

## Convert a regex match to bytes

If you build a protocol message yourself, use `LocatedText` on the exact string
you searched. Each `é` in `Résumé` takes two UTF-8 bytes, so `skill` starts at
string index 7 and byte 9.

```js
import assert from 'node:assert/strict';
import { LocatedText } from 'omnicaliber-javascript/worker';

const source = 'Résumé skill';
const located = new LocatedText(source);
const match = /skill/u.exec(source);
assert.ok(match);
const span = located.byteSpan(match.index, match.index + match[0].length);
assert.deepEqual(span, { start: 9, end: 14 });
assert.equal(Buffer.from(source).subarray(span.start, span.end).toString(), match[0]);
```

Reuse one `LocatedText` for all matches in that string. Pass `byteSpan` the
start and exclusive end in UTF-16 code units. An empty match gives two equal
byte offsets. Use `span` when a finding requires a nonempty match.
Document finding methods already convert string indexes for you.

## Check a YAML or JSON file

Set `"requires": ["data"]` in the manifest. The CLI decodes the file and keeps
the location of each key and value. For example, in `{"owner": ""}`, this rule
reports the key and the empty string separately.

```js
function* check(document) {
  const data = document.data;
  if (data && Object.hasOwn(data, 'owner')) {
    yield document.keyFinding('/owner', 'Rename owner to team.');
    if (data.owner === '') {
      yield document.fieldFinding('/owner', 'Give the team name.');
    }
  }
}
```

The path is a JSON Pointer. Use `/teams/0` for the first item in `teams` and
`""` for the root. The CLI reports a skip for other formats. Invalid YAML or
JSON fails the rule.

## Scope a model decision to Markdown

<!-- TODO(release:0.25.0): Verify sourceText in the TypeScript worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
Use the CLI and worker from the same checkout.

A TypeScript worker can read any supported text format through `omnicaliber/source-text@1`.
Use a [configuration override](/how-to/configure-rules/#limit-model-calls-to-markdown-tutorials)
to enable a tutorial rule only for `docs/tutorials/*.md`.
That keeps nearby data files out of the model request.

For a named input called `tutorial`, pass the original Markdown to the host.

```ts
const text = invocation.sourceText('tutorial');
const scores = await invocation.decide(text, {
  missing: 'Does this tutorial omit an expected result?',
});
```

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
         "guidance": "Use the same version of each GitHub Action across workflows.",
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

   ```js
   import { fileSetRule, Incomplete, Worker } from 'omnicaliber-javascript/worker';

   function* collect(workflow) {
     for (const [name, job] of Object.entries(workflow.data.jobs)) {
       for (const [index, step] of (job.steps ?? []).entries()) {
         if (!Object.hasOwn(step, 'uses')) continue;
         const [action, version] = step.uses.split('@');
         if (!version) {
           yield new Incomplete(`${action} has no version`);
         } else {
           const path = `/jobs/${name}/steps/${index}/uses`;
           yield workflow.fieldFact(path, [action, version]);
         }
       }
     }
   }

   function* compare({ workflows }) {
     const first = new Map();
     for (const use of workflows.facts) {
       const [action, version] = use.value;
       const example = first.get(action) ?? use;
       first.set(action, example);
       if (version !== example.value[1]) {
         const message = `${action} is at ${version} here and at ${example.value[1]} elsewhere.`;
         yield use.finding(message, { related: [example] });
       }
     }
   }

   const options = (value) => value;
   await new Worker('project', '1.0.0', {
     'one-action-version': fileSetRule({ options, collect, compare }),
   }).serve();
   ```

The CLI runs this rule if you give it a minimum of one file from a set. It always reads
all the files in the sets. Thus it can show findings in files that you did not name.

A file is incomplete if the CLI cannot read it, or if the rule gives `Incomplete` for
it. The CLI does not show findings that this file can change. The exit code is 2. To name the
sets that a finding needs, use `requiresComplete`.

Do not keep data from `collect` for `compare`. The CLI can run them in different
processes.

The [file-set example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md)
also has a rule with two sets.

To check how a guide spells a path, set `"requires": ["references"]` on the Markdown or MDX set.
Pass `--project` a project file with `reference_types`. Each match includes
the full spelling, its UTF-8 byte range, the configured type and the result
of resolving the target. The [installation path example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#check-installation-paths)
shows how two commands can name the same file through different paths.

### Share a semantic view

The [browser tool example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#share-a-dependency-collector)
checks exact pins and compares versions across manifests.
The CLI reads each dependency once for both rules.

Publish occurrences with `fileSetRule({options, collect})`.
Return facts from `collect` with locations such as `member.sourceFact(start, end, value)`.
Consume the view with `fileSetRule({options, compare})`.

The third argument to each callback is `declareDependencies`.
Call `declareDependencies({})` if the step reads no external inputs.
Otherwise pass a map of names to revisions. Use `null` for an unknown revision.

Declare the occurrence schema once under `view_schemas["npm/dependencies@1"]` in each manifest.
Use `"provides": "npm/dependencies@1"` on the collector.
Each consumer requests `"sets": {"manifests": {"view": "npm/dependencies@1"}}`.

In your configuration, bind `semantic_views.tools` to the qualified provider and its options.
Set `roles.manifests.files` to the package files you want to read.
Each rule selects `"sets": {"manifests": {"view": "tools"}}`.
Run `omnicaliber plugin preview-view tools manifests` to inspect dependency values and byte ranges before writing a comparison.
See the [three-role example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#inspect-a-collector-before-writing-a-comparison) for different file lists.

To use the same collection in a later check, call `declareDependencies({})` in the collector.
Do this only if the collector reads no external inputs.
Include helper files in `implementation_files` for the provider.
If the collector reads a registry, give its revision instead.
The CLI calls the collector again for each check in that case.
See [semantic view cache results](/reference/command-line/#semantic-view-cache-results).

### Compare values in declarations

Use CLI 0.24.0 and the matching worker package.
Set `"requires": ["declarations"]` on each file set that needs declarations.
Read `member.declarations` during `collect`.
Use `member.declarationFact(part.evidence, value)` to attach the location of a literal to a fact.

The [array and tuple example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#compare-an-array-and-a-tuple)
compares TypeScript and Python labels.
Change only the Python label. The finding points to the TypeScript label and quotes the Python label.

### Check for changes to a collection

Read all declarations for the name in source order.
In JavaScript, TypeScript and TSX, this module gives you two declarations for `MENU`.

```js
const MENU = ["Home"];
const menu = MENU;
menu.push("News");
```

In TypeScript and TSX, the initializer gives you `"Home"` as a literal part.
In plain JavaScript, the array is `not-evaluable` and has no literal parts.

In all three languages, the second value is `not-evaluable` with reason `possible mutating call`.
Keep findings from the initializer and report an incomplete check if you need the final menu.
A copy such as `const menu = [...MENU]` breaks the link.

Replace the second line with `const [menu] = [MENU]`.
The reader misses the alias and gives you only the initializer for `MENU`.
It also skips writes inside functions, even when the module calls them directly.

A passing check can miss entries the program adds later.
Test the assembled menu after setup if you need every entry.
See [changes after initialization](/how-to/sync-values/#check-for-changes-after-initialization) for registry examples.

## Read shared data one time

Some rules compare each document with the same data, such as a list of decision
records. A worker process can check many documents, and it stops when the run ends.
Thus a rule can read the data one time and keep it in memory:

```js
import { readdirSync, readFileSync } from 'node:fs';

const directory = new URL('./docs/adr/', import.meta.url);
let records;

function decisionRecords() {
  if (records) return records;
  const files = readdirSync(directory).filter((name) => name.endsWith('.md'));
  if (files.length === 0) throw new Error('docs/adr has no decision records');
  records = new Map(
    files.map((name) => [name, readFileSync(new URL(name, directory), 'utf8')]),
  );
  return records;
}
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

`omnicaliber plugin test-suite` runs a rule on example documents and compares the findings
with the findings that you expect.

In CLI 0.6.0 and later, each case selects its own `rule`. To update a 0.5.0
suite, move `rule` from the top level into every case.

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
   omnicaliber plugin test-suite no-todo.cases.json
   ```

The exit code is 1 when a case fails. A case also fails when the configuration does not
enable the rule for its path.

The suite runner does not load `.env`. Use `--no-cache` to bypass its network cache.

For a rule that compares files, supply a `files` array of objects with `path` and `text`.
Include the primary file's `path` in each expected finding.
See the [example with two rules](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/rules.cases.json).

The [test reference](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md#test-a-rule)
shows how to use files as examples and how to test fixes.

For independent requests, you can [reuse workers between test cases](/reference/command-line/#reuse-workers-between-test-cases).

### Assert the location and reason

Each expected finding needs either a nonempty `substring` or `"whole_file": true`.
For example, `{"finding": "project/validate", "whole_file": true}` checks that
the rule reports the file itself. A span covering every character fails this test.

In 0.10.0, use `"substring": "later phase"` for a prose match across two comment lines.
Omit the comment prefixes. Inline formatting inside a word adds no space.

To distinguish two warnings on the same text, append `.withCode('unresolved')` to the call to `proseFinding`.
Add `"code": "unresolved"` to the expected finding. The test will still pass
when you reword the warning.

For a validator that returns only fixed text,
use `"message": "Resolve the TODO."` to check the whole message instead.
Both comparisons are case-sensitive. If you supply both fields, they must
match the same finding. An unknown field in `expect` gives exit code 2.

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
      "guidance": "Resolve unfinished work and remove the TODO marker from prose.",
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
