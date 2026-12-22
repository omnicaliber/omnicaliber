---
documentation-type: how-to
title: Run OmniCaliber from Python or JavaScript
description: Run the CLI from a program and read its JSON result, or check text in-process with the SDK.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/how-to/install/) shows how to
install it.

There are two methods:

- Run the CLI. The CLI uses the project's `omnicaliber.json` file and all of
  its rules. Use this method to check the project's files.
- Use the software development kit, or SDK. The SDK checks text in your
  program. It does not read `omnicaliber.json` and does not include the CLI's
  rules. Use this method to check text that is not in a file, with your own
  rules.

## Run the CLI

1. Save this configuration in `omnicaliber.json` beside `notes.md`.

   <!-- example: examples/docs/run/omnicaliber.json -->

   ```json
   { "rules": { "omnicaliber/no-em-dash": {} } }
   ```

2. Run the CLI with `--output-format json`. Read the JSON document on standard
   output.

3. Examine the [exit code](/reference/command-line/#exit-codes)
   before you read the findings. If it is 2, do not use the result as a complete
   check.

4. Make sure that `completion` is `complete`. Each artifact gives its path and
   its findings. Each finding gives its rule, its message, and its locations.

In Python:

<!-- example: examples/docs/run/run_cli.py -->

```python
"""Run the CLI with the project's configuration and read its JSON result."""

import json
import subprocess
import sys

result = subprocess.run(
    ["omnicaliber", "check", "--output-format", "json", "notes.md"],
    capture_output=True,
    text=True,
    check=False,
)
if result.returncode == 2:
    sys.exit(f"The check failed:\n{result.stderr}")

report = json.loads(result.stdout)
if report["completion"] != "complete":
    sys.exit("The check did not complete.")
for artifact in report["artifacts"]:
    for finding in artifact["findings"]:
        fragment = finding["fragments"][0]
        print(
            f"{artifact['path']}:{fragment['line']}:{fragment['column']}",
            finding["rule_id"],
            finding["message"],
        )
```

In JavaScript:

<!-- example: examples/docs/run/run-cli.mjs -->

```js
// Run the CLI with the project's configuration and read its JSON result.
import { spawnSync } from 'node:child_process';

const cliArguments = ['check', '--output-format', 'json', 'notes.md'];
const result = spawnSync('omnicaliber', cliArguments, { encoding: 'utf8' });
if (result.error || result.status === 2) {
  throw new Error(`The check failed:\n${result.error ?? result.stderr}`);
}

const report = JSON.parse(result.stdout);
if (report.completion !== 'complete') {
  throw new Error('The check did not complete.');
}
for (const artifact of report.artifacts) {
  for (const finding of artifact.findings) {
    const [fragment] = finding.fragments;
    console.log(
      `${artifact.path}:${fragment.line}:${fragment.column}`,
      finding.rule_id,
      finding.message,
    );
  }
}
```

For this `notes.md` file:

<!-- example: examples/docs/run/notes.md -->

```markdown
# Notes

Café — TODO: add the release date.
```

Both programs write:

<!-- example: examples/docs/run/cli-output.txt -->

```text
notes.md:3:7 omnicaliber/no-em-dash Avoid em dashes in prose; use a comma, colon, or parentheses.
```

## Use the SDK

1. Install the SDK.

   - Python: run `pip install /path/to/omnicaliber` in the virtual
     environment of your project. Rust and Python 3.14 or later are necessary.
   - JavaScript: do step 1 of
     [Write a rule in JavaScript](/how-to/javascript-rule/).

2. Make a `Document` from the text. Give `run` the document, the rules, and a
   path for the report. The rules are a map from rule ID to rule. A rule is an
   object with a `check(document)` method. This method gives the findings. The
   SDK includes some rules, for example `NoEmDash`.

3. Locations use UTF-8 byte offsets. Convert string positions before you call
   `document.location`.

In Python:

<!-- example: examples/docs/run/sdk.py -->

```python
"""Check text in-process with a built-in rule and a project rule."""

import sys

from omnicaliber import Document, Finding, NoEmDash, run


class NoTodo:
    def check(self, document):
        source = document.source.encode()
        start = source.find(b"TODO")
        while start >= 0:
            location = document.location(start, start + len(b"TODO"))
            yield Finding("project/no-todo", "Resolve the TODO.", location)
            start = source.find(b"TODO", start + 1)


document = Document("Café — TODO: add the release date.\n")
rules = {"omnicaliber/no-em-dash": NoEmDash(), "project/no-todo": NoTodo()}
report = run(document, rules, path="notes.md")["report"]
if report["completion"] != "complete":
    sys.exit("The check did not complete.")
for artifact in report["artifacts"]:
    for finding in artifact["findings"]:
        fragment = finding["fragments"][0]
        print(
            f"{artifact['path']}:{fragment['line']}:{fragment['column']}",
            finding["rule_id"],
            finding["message"],
        )
```

In JavaScript:

<!-- example: examples/docs/run/sdk.mjs -->

```js
// Check text in-process with a built-in rule and a project rule.
import { Document, NoEmDash, run } from 'omnicaliber-javascript';

// Locations use UTF-8 byte offsets, not JavaScript string indexes.
const bytes = (text) => new TextEncoder().encode(text).length;

const noTodo = {
  *check(document) {
    const source = document.source;
    let start = source.indexOf('TODO');
    while (start >= 0) {
      const byteStart = bytes(source.slice(0, start));
      yield {
        ruleId: 'project/no-todo',
        message: 'Resolve the TODO.',
        location: document.location(byteStart, byteStart + bytes('TODO')),
      };
      start = source.indexOf('TODO', start + 1);
    }
  },
};

const document = new Document('Café — TODO: add the release date.\n');
const rules = {
  'omnicaliber/no-em-dash': new NoEmDash(),
  'project/no-todo': noTodo,
};
const { report } = run(document, rules, { path: 'notes.md' });
if (report.completion !== 'complete') {
  throw new Error('The check did not complete.');
}
for (const artifact of report.artifacts) {
  for (const finding of artifact.findings) {
    const [fragment] = finding.fragments;
    console.log(
      `${artifact.path}:${fragment.line}:${fragment.column}`,
      finding.rule_id,
      finding.message,
    );
  }
}
```

`run` gives the same report as the CLI. Both programs write:

<!-- example: examples/docs/run/sdk-output.txt -->

```text
notes.md:1:7 omnicaliber/no-em-dash Avoid em dashes in prose; use a comma, colon, or parentheses.
notes.md:1:11 project/no-todo Resolve the TODO.
```

The [SDK specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/bindings.md)
gives the complete interface, including baselines.
