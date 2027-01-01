# Local plugin examples

Run these commands from the repository root. Python examples require Python 3.10
or later on `PATH`; the Rust example uses the project's Rust toolchain. They
make no network calls and need no published packages.

Plugins communicate with the host through the
[Plugin Communication Protocol](../../schemas/worker-protocol/README.md), currently
version 2. Its requests select an `adapt`, `check`, or `report` operation;
workers return a result or an error. A worker process answers many requests. The `protocol` field identifies the contract
version separately from the plugin package version.

These are the **trusted** tier ([ADR 0008](../../docs/decisions/0008-worker-plugins.md)):
workers run as local processes with the host's permissions and environment. For
an **untrusted** plugin, the capability-sandboxed WebAssembly tier in
[`wasm-sandbox`](../../wasm-sandbox/README.md) ([ADR 0010](../../docs/decisions/0010-sandboxed-plugin-tier.md))
runs the same phrase rule and `.notes` adapter as a Wasm component with no
filesystem, network, or environment access.

```sh
cargo build --locked -p omnicaliber-cli && cargo build --locked --example plugin_rule
target/debug/omnicaliber check --config examples/plugins/policy.json \
  examples/plugins/sample.md examples/plugins/sample.html examples/plugins/sample.notes
```

The JSON reporter receives three findings and the process exits 1. Each finding
matches `Café & tea`. Markdown and HTML decode `&amp;` and join text across
emphasis; their evidence retains the entity spelling and separate source
fragments. The `.notes` adapter exposes only lines beginning with `text:` followed by a space.

If a worker returns an invalid finding, such as one with an empty span, the host
reports a failure that gives the finding's index and message. It keeps the other
findings and exits 2.

Use `--output-format text` for the built-in text reporter, `omnicaliber describe`
to see plugin versions and effective rule options, or `--plan` to report selected
work. Estimates run adapters, deterministic rules and input planning. Trust
the commands as you would for a check. The host skips model callbacks and
the reporter. Planning needs a
`--budget` file, even when no rule calls a model.

```sh
target/debug/omnicaliber check --config examples/plugins/policy.json \
  --output-format text examples/plugins/sample.html
target/debug/omnicaliber describe --config examples/plugins/policy.json \
  examples/plugins/sample.notes
target/debug/omnicaliber check --config examples/plugins/policy.json \
  --plan --budget examples/budget.json5 examples/plugins/sample.md
target/debug/omnicaliber check --config examples/plugins/policy.json \
  examples/plugins/clean.md
target/debug/omnicaliber check --config examples/plugins/rust-policy.json \
  examples/plugins/sample.md examples/plugins/sample.html examples/plugins/sample.notes
```

The Rust policy uses the compiled `examples/plugin_rule.rs` worker. It implements
the same phrase check as `rule.py`, and reuses the same adapter and reporter.
Its executable path assumes Cargo's default `target` directory; update the
manifest if you set `CARGO_TARGET_DIR`. A missing file beside a valid input
produces a partial report, retains the valid input's findings, and exits 2.

[`examples/file-sets`](../file-sets/README.md) has rules that compare files with each other.

`rule.mjs` is the same phrase check in plain JavaScript, run by `node` through
`js-policy.json`. It uses the worker SDK's `documentRule`, with native string
matching. It needs Node.js 24.12 or later on `PATH` and no installed
packages.

```sh
target/debug/omnicaliber check --config examples/plugins/js-policy.json \
  examples/plugins/sample.md examples/plugins/sample.html examples/plugins/sample.notes
```

For an application of prose workers to requirement identity, lifecycle, and
acceptance links, see the [spec-driven example](../spec-driven/README.md).

TypeScript authors can use the [worker SDK and runnable examples](../../javascript/README.md)
to declare scalar inputs, collect findings and inconclusive outcomes, and request
host-managed decisions. The deployment example shares the Python release fixture;
the prose comparison uses separately captured statement and reference inputs.

## Document rules

A rule that requires any of `prose`, `source`, `front_matter`, and `data` receives a `Document`. Python rules
use `DocumentRule` from `omnicaliber_worker`, and JavaScript rules use `documentRule`
from `omnicaliber-javascript/worker`. [rule.py](rule.py) and [rule.mjs](rule.mjs) are
the same rule in both languages.

| Python                                     | JavaScript                                | Meaning                                                                                                       |
| ------------------------------------------ | ----------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `document.path`                            | `document.path`                           | The path relative to the configuration's directory. Absent for standard input.                                |
| `document.root`                            | `document.root`                           | The directory of the configuration.                                                                           |
| `document.prose`                           | `document.prose`                          | Decoded prose, for a rule that requires `prose`.                                                              |
| `document.source`                          | `document.source`                         | The exact text, for a rule that requires `source`.                                                            |
| `document.data`                            | `document.data`                           | The decoded YAML or JSON file, for a rule that requires `data`.                                               |
| `document.key_finding("/name", ...)`       | `document.keyFinding("/name", ...)`       | A finding at the key of a mapping entry.                                                                      |
| `document.front_matter`                    | `document.frontMatter`                    | The decoded YAML fields, for a rule that requires `front_matter`. Absent for a document without front matter. |
| `document.prose_finding(start, end, ...)`  | `document.proseFinding(start, end, ...)`  | A finding at that prose.                                                                                      |
| `document.source_finding(start, end, ...)` | `document.sourceFinding(start, end, ...)` | A finding at that source, such as a path in a code block.                                                     |
| `document.field_finding("/name", ...)`     | `document.fieldFinding("/name", ...)`     | A finding at a field value, by its JSON Pointer.                                                              |
| `document.field_range("/name")`            | `document.fieldRange("/name")`            | The start and end of that value in `source`, for a fix. The rule must also require `source`.                  |
| `document.file_finding(...)`               | `document.fileFinding(...)`               | A finding about the whole file, such as an empty file or a wrong name.                                        |

Positions are string indexes, and the SDK converts them to bytes. The same process
checks many files, so don't let one document change the findings of the next. Caching
something that doesn't depend on the document, such as a compiled pattern, is fine.

Only Markdown and MDX files have front matter, so a rule that requires it skips other
files. YAML dates arrive as strings. If the YAML is malformed, the host reports that
the rule failed and doesn't run it.

Anything that a rule prints goes to standard error, because standard output carries
the protocol. If a TypeScript rule starts another program, don't pass
`stdio: 'inherit'`. That program would write to the protocol, and the rule would fail.

Messages are lines of JSON. For rules that read large documents, add
`"encoding": "msgpack"` to the manifest. Document requests then take about a tenth of
the time to parse, and the rule stays the same. The worker needs the `msgpack` package
in Python or `@msgpack/msgpack` in JavaScript. JavaScript rules that read many facts
are faster with JSON.

A baseline recognizes a whole-file finding by its message. Leave out details that
change with each edit, such as a line count.

### Skip quoted Markdown

Set `"requires": ["source", "markdown_tree@1"]` on a document rule or on
one set of a file-set rule. This Python callback reports literal occurrences
of `Graham` in text, including list items and table cells. It skips block
quotes, fenced and indented code, and inline code. Each parent appears
before its children, so one pass suffices.

```python
def check(document, options):
    excluded = []
    for node in document.markdown_tree:
        inside = node.parent is not None and excluded[node.parent]
        excluded.append(
            inside or node.kind in {"block_quote", "fenced_code", "indented_code"}
        )
        if excluded[-1] or node.kind != "text":
            continue
        start = document.source.find("Graham", node.start, node.end)
        while start != -1:
            end = start + len("Graham")
            yield document.source_finding(start, end, "Use the role instead of a name.")
            start = document.source.find("Graham", end, node.end)
```

```markdown
# Review

> Ask
Graham for help.

- Ask `Graham` about the example.
- Ask Graham for help.
```

Only the last item produces a finding. The line after `> Ask` continues the
quote. Inline code has kind `inline_code`. For a table, follow `parent` to
`table_cell` and then `table_head` or `table_row`. Track
[heading ancestry](../../docs/requirements/rules.md#markdown-tree-input)
separately. This check matches exact spelling within one text node.
It misses names split by emphasis or written with character references.

### Find a retired Markdown destination

With the same requirements, replace the callback with this one. The parser
handles escapes, code and reference labels. The worker compares the decoded
destination with a known retired path without opening any files.

```python
def check(document, options):
    for node in document.markdown_tree:
        if node.destination == "gone.md":
            yield document.source_finding(node.start, node.end, "Use current.md.")
```

```markdown
🐝 \`[bad](gone.md)\`

    [sample](gone.md)

`![sample](gone.md)`
```

Only `[bad](gone.md)` produces a finding. For a use like `[bad][old]`,
`node.definition_span` gives the character indexes of the winning definition.
A file-set collector can yield
`member.source_fact(node.start, node.end, node.destination)` for each link.

### Skip comments when scanning source

A rule can flag `Vendor` in a string or JSX text and allow it in a comment on
the same line. Set `"requires": ["source", "comment_spans"]` in the manifest.
For `const label = "Vendor"; // Vendor`, this Python rule reports the first match.

```python
import re


def vendor(document, options):
    comments = iter(document.comment_spans or ())
    comment = next(comments, None)
    for match in re.finditer(r"\bVendor\b", document.source):
        while comment and comment.end <= match.start():
            comment = next(comments, None)
        if comment and comment.start <= match.start() < comment.end:
            continue
        yield document.source_finding(*match.span(), "Remove the vendor name")
```

The host parses comments. Each range includes the delimiters. Use
`document.source[comment.start:comment.end]` to read it. TypeScript rules use
`document.commentSpans` and `document.source.slice(comment.start, comment.end)`.
A documentation comment has `documentation` set to true. If present, `context`
gives the start and end of nearby code. Check `context_complete` (`contextComplete`
in TypeScript) before relying on the full text.

For JSON and YAML the default host returns `None` (`undefined` in TypeScript).
The example scans all text in those files, including YAML comments. To check
only decoded values, use a separate `data` rule. A successful parse without
comments returns an empty sequence. On a partial parse the host reports
`document.comment_errors` (`document.commentErrors`) and keeps findings from
the ranges the parser recovered.

### Read the code near a comment

These examples use the same `["source", "comment_spans"]` requirements.
The context range points into the file, so a rule can read the code without
asking the worker to parse it again.

#### A documentation comment above a TypeScript method

```ts
class Menu {
  /** Label for the save button. */
  label() { return "Save"; }
}
```

In a TypeScript worker, use the two ranges to read the comment and method.

```ts
for (const comment of document.commentSpans ?? []) {
  if (!comment.documentation || !comment.context || !comment.contextComplete) {
    continue;
  }
  const text = document.source.slice(comment.start, comment.end);
  const code = document.source.slice(...comment.context);
  console.error({ text, code });
}
```

Here `text` is `/** Label for the save button. */` and `code` is
`label() { return "Save"; }`. The method name appears in the source.
The parser doesn't supply a qualified symbol such as `Menu.label`.

#### An inline comment in a Python function

```python
def label():
    return "Save"  # Button text
```

This Python worker reads the enclosing function. The function includes the
comment, so a check that searches the context can encounter the comment again.

```python
for comment in document.comment_spans or ():
    text = document.source[comment.start : comment.end]
    if comment.context is None or not comment.context_complete:
        continue
    start, end = comment.context
    code = document.source[start:end]
    print(text, code)
```

Here `text` is `# Button text` and `code` starts at `def label():`.
The documentation flag is false. A file containing only `// File note` in
TypeScript has no context. A long function can have a truncated context.
Both loops skip those cases. A rule that checks only the comment can still
use its full range.

### Check YAML and JSON keys and values

[Python](owner.py) and [TypeScript](../../javascript/examples/owner.ts) check
ownership fields. Both manifests request `data`. Run either suite from the repository
root with Python 3.10 or later or Node.js 24.12 or later.

```sh
target/debug/omnicaliber plugin test-suite examples/plugins/python-owner.cases.json
target/debug/omnicaliber plugin test-suite examples/plugins/typescript-owner.cases.json
```

Both workers flag the key in `owner: Platform`. For `{"owner": ""}`, they also
flag the empty string. The YAML block scalar case shows why it matters to check
the parsed value. A shell command containing `owner:` has no such key.
The Python example also reports an empty mapping (`{}`) on the whole file.

## Native string ranges

For a source location, search the original source and build one `LocatedText`
for that string. For a prose location, use the decoded prose for both steps.
The worker packages need no native parser for either conversion.

```python
import re

from omnicaliber_worker import LocatedText

source = "Résumé skill"
located = LocatedText(source)
match = re.search(r"skill", source)
assert match is not None
span = located.byte_span(*match.span())
assert span == {"start": 9, "end": 14}
assert source.encode()[span["start"] : span["end"]].decode() == match.group()
```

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

Both methods convert the half-open range `[start, end)` to UTF-8 byte offsets.
Python counts Unicode code points and JavaScript counts UTF-16 code units.
Reuse the index for constant-time lookups. Empty matches give equal offsets,
even at the end of the string. Use `span(start, end)` to reject empty matches.

Reversed, fractional, negative or out-of-bounds indexes raise `ValueError` in
Python and `RangeError` in JavaScript. Python also rejects boolean indexes.
JavaScript rejects boundaries inside surrogate pairs and unpaired surrogates.
Python raises `UnicodeEncodeError` for surrogate code points in the input.

The phrase examples reject empty phrases and advance to each match's end, so
matches don't overlap. The Python example uses the same converted span for a
finding and its replacement. The host maps these decoded ranges to original
source evidence and checks edit safety. A range across inline markup can have
several source fragments; it must not become a contiguous replacement.

## Test a rule

`plugin test-suite` runs a rule-test suite: a sidecar JSON case table that drives a
worker's `check` through the real adapter and asserts its findings
([ADR 0012](../../docs/decisions/0012-rule-testing-harness.md)). A suite names a
`config` and lists `cases`. Each case names its qualified `rule` and supplies a
`fixture` path, inline `text` with a `format` or `path`, or a list of `files`.
List every finding in `expect` by its `finding` id. Choose a nonempty `substring`
for a span or `"whole_file": true` for the file itself. For example,
`{"finding": "python-owner/check", "whole_file": true}` fails if the rule
highlights the braces in `{}`. In a `files` case, include the primary `path`
in each expectation. Related files don't count.
Give each rule at least one case with an empty `expect` to check for false positives.
An unknown field in an expectation causes exit code 2.
The error gives the field name, file, line and column.

The [phrase suite](phrases.cases.json) sets `"reuse_workers": ["phrases"]`
beside `config` so Python imports the SDK once. The rule reads the phrase
from each request. Leave a plugin out if it remembers earlier documents
or options. See [worker isolation](../../docs/requirements/rules.md#worker-isolation-between-cases).

For a prose match, use the original spellings from the primary source spans.
Write `"substring": "later phase"` for `// later` followed by `// phase`.
The harness keeps the space between lines and omits the comment prefixes.
Inline markup within a word adds no space.

To check which warning fired on that text, add a [finding code](../../schemas/worker-protocol/README.md#finding-codes).
The [Rust suite](rust-phrases.cases.json) requires `"code": "avoid-phrase"`
in its Markdown case. A different or missing code fails even if the message
matches. For a text-only validator, `"message": "Avoid this phrase"` checks
the exact wording. Omit `message` for model output or other variable text.

**Upgrading from 0.5.0?** Keep `config` at the root of the suite. Copy the
root `rule` into every case, including cases with `"expect": []`, then remove
`rule` from the root. Leave the suite in place so relative paths to the config
and fixtures still resolve. The [0.6.0 release notes](https://github.com/omnicaliber/omnicaliber/releases/tag/v0.6.0)
show the same suite before and after the change.

For a file-set rule, supply the whole set as `files` and include the primary
`path` in each expectation. The [two-rule suite](../file-sets/rules.cases.json)
shows how to test workflows and a flag registry under one configuration.
The [walkthrough](../file-sets/README.md#test-the-rules-in-one-suite) explains
which workflow gets the finding.

The same case table runs against the Python, Rust, and JavaScript workers,
because the harness drives the process `check` seam rather than any one
language's test runner. Build the Rust worker first; the Python and JavaScript
suites need only `python3` and `node`.

```sh
cargo build --locked -p omnicaliber-cli && cargo build --locked --example plugin_rule
target/debug/omnicaliber plugin test-suite examples/plugins/phrases.cases.json
target/debug/omnicaliber plugin test-suite examples/plugins/rust-phrases.cases.json
target/debug/omnicaliber plugin test-suite examples/plugins/js-phrases.cases.json
```

Each case prints `ok` or `FAIL` with the rule and case name; a failure reports
the missing and unexpected findings, and the command exits non-zero when any
case fails. The harness tests a rule in isolation; the host-side contract tests
in [`tests/plugins.rs`](../../omnicaliber-cli/tests/plugins.rs) remain the integration backstop.

A configuration can enable a rule only for certain paths, and a rule can read its
document's path. Give such a case a `path`, relative to the configuration's
directory:

```json
{
  "rule": "skills/name",
  "name": "silent when the name matches the directory",
  "path": "skills/a/SKILL.md",
  "text": "---\nname: a\n---\n",
  "expect": []
}
```

The harness checks the content in memory as if it were that file, so the file needn't
exist and is never written. Path overrides apply, and the case fails if they leave
the rule off. The extension selects the format, so `format` is optional. `path` also
works beside a `fixture`, which lets a broken example stay in a test directory. The
rule can read real files beside the path, but must get its own content from `source`.

A case may also carry a `fixed` field: the expected source after the rule's fixes
reach a fixed point (ADR 0019). The harness applies the rule's fixes and fails the
case unless the result equals `fixed`, the loop converged, and no finding survives
on the fixed source. `phrases-fix.cases.json` configures the phrase rule with a
`replacement` and asserts the fixed output:

```sh
target/debug/omnicaliber plugin test-suite examples/plugins/phrases-fix.cases.json
```

## Fix findings

`--fix` applies worker-declared fixes and rewrites changed files in place;
`--fix-dry-run` prints a diff and writes nothing (ADR 0019). Only the `safe` tier
is applied by default; `--unsafe-fixes` adds the `unsafe` tier, and `display`-tier
fixes are never applied. `fix-policy.json` enables the phrase rule with a
`replacement`, so the finding carries a safe fix:

```sh
echo 'Please utilise the tool.' > /tmp/draft.md
target/debug/omnicaliber check --config examples/plugins/fix-policy.json \
  --fix-dry-run /tmp/draft.md
target/debug/omnicaliber check --config examples/plugins/fix-policy.json \
  --fix /tmp/draft.md
```

The dry run prints a unified-style diff; the write rewrites the file and re-checks
it. A fixed finding does not fail the run, so a `--fix` run that resolves every
finding exits 0; findings that survive still exit 1.

## Code comments

The engine extracts Rust and JS/TS comments with linked grammars, retains nearby
syntax, and supplies evidence to built-in prose checks and semantic workers. The
[code-comments plugin](../../plugins/code-comments/README.md) adds semantic comment
rules. The `code-comments` example reuses ADR,
file-reference, and URL checks on comment bodies. See its guide for runnable
policies, dogfood results, and current limitations.

## Author a plugin

A manifest declares `protocol: 2`, `id`, `version` as `MAJOR.MINOR.PATCH`, and a
nonempty `command` array. It exports any combination of `rules`, `adapters`, and
`reporters`. See `phrases.json`, `notes.json`, and `reports.json`. Export names
and plugin IDs use ASCII letters, digits, dots, underscores, or hyphens. A
qualified identity is `plugin-id/export-name`.

Document rules declare `options_schema` and list their inputs in `requires`.
Choose from `prose`, `source`, `front_matter`, and `data`. With `source` you can
also request [`comment_spans`](#skip-comments-when-scanning-source) or
[`markdown_tree@1`](#skip-quoted-markdown). Adapters declare
`provides: ["prose"]` and `options_schema`. Reporter entries are option schemas.
Schemas use the host's JSON Schema validator; external references are not
fetched. Unknown manifest fields and invalid schemas fail during loading.

For a worker with several rules, list each rule's modules and data files in
`implementation_files` relative to the manifest. Include shared dependencies
in every rule that uses them. A rule without a list depends on all files
declared by the plugin. The host cannot discover undeclared imports.
Use `omnicaliber check --dependency-report deps.json post.md` to see which
files the host associates with each check. Choose a new report path.

For `run-diff`, a document rule can also report inputs that vary between
runs. For example, a rule that checks the copyright year can return
`"dependencies": {"values": {"year": "2026"}}` alongside `findings`.
In Python, call `document.declare_dependencies({"year": str(year)})` once
per check, including when the year is correct. Use an empty mapping if
the document and configured inputs suffice. Omit the declaration if you
cannot account for every input. The host trusts the values and saves them
in reports, so keep credentials out.

Manifest paths resolve relative to the configuration file. Executable paths containing
a slash resolve relative to the manifest directory; bare names use `PATH`.
Arguments beginning with `./` also resolve relative to the manifest directory.
Other arguments are literal, without shell expansion. Workers inherit the host
working directory. Use explicit arguments rather than assuming the manifest
directory is the working directory.

For an installed package, set `manifest` to its installed manifest path, for
example `node_modules/team-policy/plugin.json`, and pin its declared version.
The host does not install dependencies, search packages, or resolve version
ranges. Commit the package manager's lockfile and install dependencies before
running lint. A version pin checks metadata; it is not a signature or content
checksum.

### Report which targets you checked

Choose the unit your rule tests and document it beside the selector.
A rule that checks every link examines zero targets on a page without
links. A rule that asks whether the page has a link examines one page
and can report a missing link. Comparing two empty lists also counts as
one comparison if the rule tested the lists as a whole.

In Python, call `document.report_targets(count)` once per check. See
[the model example](model_observation.py) for a file-wide check that
counts a cached answer. On the wire, return `targets_examined` alongside
`findings` in the result for each export. For example, a link rule can
return either of these results.

| Result                                 | Meaning                       |
| -------------------------------------- | ----------------------------- |
| `{"targets_examined":0,"findings":[]}` | The selector found no links.  |
| `{"targets_examined":3,"findings":[]}` | The rule checked three links. |

Omit the count when unknown. If a read or evaluation failed, report
`errors` and keep any reliable count and independent findings. Never infer
a count from requests, charges or findings. A refused request can leave a
selected target unevaluated. Discovery and input selection examine no targets.
See [how workers count targets](../../docs/requirements/rules.md#how-workers-count-targets).

Allow empty selections by default. To require a document check on each
page and at least one link across the run, use both options below.
Replace `team/links` with the rule ID in your policy.

```sh
omnicaliber check --config policy.json --require-complete team/links --min-worker-targets team/links=1 docs/
```

One page with links can meet the minimum for the entire directory. If
every page must contain links, enforce that condition inside the worker.
Use a file-set comparison when the rule needs facts from several files
together. See [coverage requirements](../../docs/requirements/cli.md#require-rule-coverage).

Test a valid empty selection, a populated clean check, a violation and a
failed input. Check `worker_targets` with `--rule-coverage`. The host
reports completed document worker coverage as `unknown` because it cannot
verify the count. An empty `expect` in `plugin test-suite` checks findings.
A [project policy test](../../docs/requirements/rules.md#project-policy-tests)
with `lines: []` also requires a positive count for that file.

## Select rules

`policy.json` shows the complete convention. `plugins` lists manifest paths and
exact versions. Worker rules sit in `rules` beside built-in ones, with the same
`enabled`, `severity`, and `options` settings. Rules that you don't list are
disabled, and loading a new plugin version never enables one.

`formats` maps lowercase extensions to adapter IDs and options. The main command
uses these adapters too, so built-in prose rules can check your format. Document
and data formats with built-in readers, such as `md` and `json`, can't be replaced.
Source-code extensions and `toml` can. `adapters` maps a code capability to the
adapter that supplies it. `reporter` selects a reporter with options; omitting it
selects text output. `--text` overrides only reporter selection.

`overrides` applies in array order to paths relative to the configuration's
directory. Omitted settings keep their earlier values, and a supplied `options`
object replaces the earlier one. `"enabled": false` disables a rule. All
settings, including unmatched overrides, are validated before any artifact is
read. `--rule` restricts the enabled rules; it cannot enable a disabled or
unknown rule. `omnicaliber describe FILE...` shows each file's final
selection without reading the file or starting workers. With no files, it shows
the base rules, formats, adapters, sources, and reporter. Overrides can change
the base options for a path.

## Wire messages

The SDKs handle these messages. [The schema guide](../../schemas/worker-protocol/README.md#messages)
shows them in full for other languages, and `plugin_rule.rs` is a worker without an SDK.

The host writes one request to a line of stdin. The worker writes each response to a
line of stdout and flushes it, then reads the next line. It ends when stdin closes.
A worker that waits for stdin to close before it answers will run out of time. Logs
belong on stderr. Every request contains `protocol`, `request`, and `operation`. Every
response repeats `protocol` and `request`, and contains the `export`, the plugin's
`id` and `version`, and either a `result` or an `error`. The host checks them against
the request and the pinned manifest.

A `check` request lists the rules to run in `checks: [{export, options}]`, and the
worker writes one response for each, in order. Other requests have one `export` and
its `options`.

| Operation | Request data                                                                                                                            | Result                                                       |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| `check`   | `root`, `path?`, `snapshot`, `prose?: {text, words}`, `source?`, `comment_spans?`, `markdown_tree?`, `front_matter?`, `data?`, `checks` | `findings: [{location, message, code?, fix?}]`               |
| `adapt`   | original UTF-8 `source`, `snapshot`                                                                                                     | echoed `snapshot`, `fragments: [{text, span: {start, end}}]` |
| `report`  | completed `report`                                                                                                                      | `text` string                                                |

A `location` is `{"kind": "prose", "span": {start, end}}`, the same with `"source"`,
or `{"kind": "file"}`. Spans are nonempty, half-open UTF-8 byte ranges. Python
string indices count Unicode code points, so the example searches encoded
bytes. Rust string indices already count UTF-8 bytes. The host rejects ranges
that split a code point, exceed the text, or have no source evidence.

A finding may also carry an optional `fix: {safety, edits}` (ADR 0019): a
`safety` of `safe`, `unsafe`, or `display`, and `edits` of `{span, replacement}`
whose spans are ranges in the same text as the finding's own. An edit for a
whole-file finding is a range of the source. The host remaps each prose
edit to a contiguous original-source span and drops the fix, keeping the finding,
when an edit cannot be mapped. `rule.py` emits one when a `replacement` option is
configured; see the next section.

Adapter spans address the original source. Every text fragment must have a
nonempty, valid source span; a `null` fragment inserts an unmapped block
separator. Transformed fragments map as a whole; literal fragments map byte for
byte. The host checks the echoed snapshot and builds the existing `ProseView`.
This validates coordinates and provenance, not the adapter's interpretation of
the format. Adapters are trusted to choose eligible text honestly. An adapter
result carries only fragments; edits and extra adapter fields are rejected, and an
adapter's source mapping never authorizes an autofix. Fixes come from rules, not
adapters (see the `check` result above).

The library report includes `version`, `artifacts`, `completion`, and `gate`. Artifacts
retain their path, original snapshot, selected and completed rule IDs, findings,
and failures. Findings contain original fragments with typed evidence, excerpts,
and locations. Completion is `complete`, `planned`, or `partial`; the gate is
`clean`, `findings`, `not_evaluated`, or `error`. A failed rule can leave findings
from other rules or files. Planning has no original snapshot or completed rules.
A reporter must display the supplied state rather than infer success from an
empty findings list. See `src/execution/run_results.rs` for every field.

Reports from the CLI's `check` also include `command`. Its `outcome` is `succeeded`
or `failed`, and `notifications` gives conditions that belong to no file, such as
an override that matches nothing. A command can fail when the gate is `clean`, so
a reporter must display a failed outcome and its notifications too.

Exit statuses are 0 for clean or planned, 1 for findings, and 2 for errors.
Planning's `not_evaluated` gate distinguishes it from a clean evaluation.
Reporter failures return 2 and fall back to text. Reporters cannot alter the
host's gate through their response.

## Lifecycle, trust, and compatibility

Each `plugins` entry takes `timeout_seconds`, which defaults to 30 and allows 1
through 86,400. Each answer has
its own deadline, including pipe I/O. When a process crashes, runs out of time, or
writes something that isn't a response, the host stops it, fails the rule that was
running on that file, and starts a new process for the rest. Ctrl-C cancels pending checks and returns
partial results. Library callers can use `Cancellation` for the same behavior.
The host kills the direct worker process; detached descendants are outside this
guarantee. Report rendering has a separate deadline so cancellation does not
prevent completed findings from being printed. Ctrl-C during rendering cancels
the reporter and falls back to the captured text report with status 2.

Workers run with the user's filesystem, environment, and network permissions.
Only load code you trust. No provider credentials are injected by the host,
but workers can read inherited environment variables. The host accounts for
calls through its decision service, but cannot account for network calls made by
workers themselves.

The protocol number is the host compatibility declaration. Breaking message or
completion semantics require a new number, author migration instructions, and
updated contract tests and examples. Release versions identify plugin changes;
the configuration must explicitly accept a new version.

## Structural facts

To check a spec, enable `"facts/required-sections": {}` in the Markdown
override of [facts-policy.json](facts-policy.json). The worker reads only
`omnicaliber/headings@1`. It looks for top-level H2 headings named Behavior
and Out of scope. A heading like `## **Behavior**` supplies the text
`Behavior`. Each omission cites the first heading as context. With no headings
the worker returns an error because it has no fact to cite. Use the
[built-in rule](../required-sections.json) for file findings on empty outlines.

[facts.py](facts.py) implements omnicaliber/heading-increment and omnicaliber/date-interval using host
facts. It requires only Python's standard library and never reads the artifact.
Run both consumers with the same policy:

```sh
target/debug/omnicaliber check --config examples/plugins/facts-policy.json \
  --output-format text examples/plugins/headings.html examples/plugins/dates.json
```

Each fixture produces one finding with both original witnesses; the command
exits 1. Use `omnicaliber describe` to see the plugin's version and options.
The policy enables heading checks for Markdown/HTML and date checks for JSON/YAML.

Fixed structural exports declare `"requires": ["omnicaliber/fact-inputs@1"]` and an
`inputs` map. The heading example names its input `document` with capability
`omnicaliber/headings@1`. The date example uses the same input name with
`omnicaliber/structured-fields@1` and a `fields` map such as
`{"lower": "$.lower", "upper": "$.upper"}`. A rule can read the email addresses in
Markdown, MDX, and HTML with `omnicaliber/email-addresses@1`. Field IDs are local to their input.
Selectors may address nested scalar values within the single root record and
are validated when loading the manifest. Predicate options do not change extraction.

All structural exports receive `operation: "check-inputs@1"`. Every input carries
`identity`, `capability`, `snapshot`, and `complete: true`. Heading facts contain
ordered `headings`; scalar facts contain named `fields`. Scalar values distinguish
`string`, `boolean`, `decimal`, `null`, and `missing`. Decimals travel as exact
strings. Dates remain strings until the rule validates their format and calendar
value. Missing fields have no source location; the date example treats missing
and null operands as errors.

Return an `inputs` map echoing every supplied input's `identity`, `capability`,
and `snapshot`, even for a clean result. Each finding has an optional `code`, a `message` and `facts`
references with `input`, `identity`, and `fact`. The first reference is primary;
others provide related evidence. The host validates each reference against its
supplied projection and resolves original locations. Do not return byte offsets
or fixes.

The host rejects unknown capabilities and unsupported adapters before extraction. Malformed
input, ambiguous selectors, and unavailable exact numeric spelling fail extraction.
Worker errors, stale snapshots, and invalid evidence make the run incomplete and
exit 2. Independent findings remain reportable, including valid siblings of an
invalid finding when the response identity is valid. The example's date rule matches
the native default missing/null error behavior and inclusive bounds; it also
supports `allow_equal: false`. It does not implement the native skip options.

The host shares identical requested projections within a source evaluation and
recomputes them after source changes. Prose exports use a separate `check` callback. See the [generated schemas and bindings](../../schemas/worker-protocol/README.md)
and [golden contract](../../docs/requirements/rules.md#structural-worker-capabilities)
for supported formats, completeness, and compatibility rules.

## Sale price comparison

A storefront should not advertise a sale price equal to or greater than the
regular price. `facts/sale-price` checks that condition using two named projections
from one product record. Both projections call their local field `value`; the
input names `regular` and `sale` keep their evidence separate.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/sale-price-policy.json examples/plugins/product.json
```

The fixture has a regular price of 24.99 USD and a sale price of 29.99 USD. The
finding points to the sale price with the regular price as related evidence.
Changing the sale price to 19.99 makes the rule pass. The worker compares Python
`Decimal` values without float rounding. Missing, null, negative, or nonnumeric
prices fail evaluation. The example assumes both prices use the product's single
currency and that both include the same taxes; it does not convert currencies.
Select this rule for products with an active sale and both prices present.

The manifest in [facts.json](facts.json) declares the inputs. The `sale_price`
function in [facts.py](facts.py) contains the comparison. Authors can use ordinary
functions and combinators there. There is no predicate DSL in the manifest.

### Image and caption relevance

A publishing rule could ask whether a figure's caption describes its image. That
rule belongs with these composition examples once workers can receive captured
image content and validated image evidence. Its inputs would be `image` and
`caption`; its code would submit both to a visual judgment provider and report
the caption with the image as related evidence.

This is a future example, not a runnable worker feature. A scalar image URL only
supplies a string; it does not supply pixels or prove that the image was captured.
The host would need to bind the caption to the intended captured image, preserve
both evidence identities, and report capture or judgment failures as incomplete
checks. External image fetching would also cross this increment's single-source
boundary. The decision callback accepts text evidence; it has no image payload
capability.

## Reuse a date check across record layouts

[configured-dates-policy.json](configured-dates-policy.json) uses the installed
`facts/date-interval` export for a campaign's start/end dates and a subscription's
effective/expiry dates. No worker code or manifest edits are needed per layout.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/configured-dates-policy.json \
  examples/plugins/campaign.json examples/plugins/subscription.yaml
```

Both fixtures have reversed dates, so the command reports two findings with exit
status 1. The manifest allows selector overrides for `document` through
`configurable_inputs`. The rule's `projections` supplies its `lower` and `upper`
selectors. A file override selects the subscription layout. Aliases must match
the manifest defaults exactly; `allow_equal` remains a predicate option.
Use this mechanism when only field locations change.

## Gate a production release on deployment attestations

A release may pass tests in one environment while another still has results for
an earlier build. An approval may also expire before the planned deployment.
`planning/release-readiness` checks both conditions across the environments named
in its options.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/release-readiness-policy.json \
  examples/plugins/release.json
```

The US environment passes. The EU environment tested `sha256:candidate41`, while
the release names `sha256:candidate42`; its approval also expires the day before
deployment. The command exits 1 with two findings that point to the attestation
fields and related release fields. Set the EU tested build to
`sha256:candidate42` and its expiry to `2026-12-12` to pass.

The policy names environments, and the Python planner derives their fact
requests. Adding a target changes the required dependencies without duplicating
field paths in policy or changing the installed manifest. The evaluator compares
build identity, approval status, and dates in ordinary Python. This example
checks a captured deployment record; signature verification and live approval
retrieval are outside its scope. A missing attestation is an execution failure,
not a passing release.

## Protect marketplace contribution margins

A product can have a healthy list price and still lose its required margin in
one market after marketplace fees and fulfillment costs. `planning/marketplace-margin`
checks each configured market against its own margin floor.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/marketplace-margin-policy.json \
  examples/plugins/marketplace.json
```

The US offer contributes 27 on a price of 100, above its 20% floor. The EU offer
contributes 12 after a 20% marketplace fee, a unit cost of 50, and fulfillment of
18\. It misses its 25% floor. The command exits 1 with a finding referencing all
four operands. Raising the EU price to 150 makes the example pass.

The planner derives four scalar requests per configured market. The evaluator
uses exact rational arithmetic over the decimal input spellings and compares
contribution against `price * minimum_margin`. All money within a market must use
the same currency and tax basis. This example assumes per-unit costs and fees;
returns, advertising, fixed overhead, and currency conversion are excluded.

## Planning contract

Both domain checks live in [planning.py](planning.py), with schemas in
[planning.json](planning.json). Their variable dependency sets need code-driven
planning beyond fixed selector overrides. The manifest opts into
`omnicaliber/plan-inputs@1`. The host calls `plan-inputs@1` once with validated
options, capability descriptions and availability, the captured snapshot, and
request limits. The planner returns named capability requests. It receives no
artifact contents and cannot inspect facts to request another round.

The host validates every request before extracting any facts. Evaluation then
uses `check-inputs@1`, with a `plan` digest that the result must echo as well as
all input identities. Unknown versions, unsupported adapters, duplicate names,
malformed selectors, and excessive requests fail the rule. Missing required
operands, extraction errors, timeouts, and cancellation remain errors, with exit
2\. Independent successful rules retain their findings.

Each plan allows 32 inputs and 128 total scalar selectors, with 16384 selector
bytes and 64 bytes per name. Source captures use `source_memory_mib`; each request
and each answer is limited to 8 MiB. Workers are trusted local programs, not
sandboxed plugins. `omnicaliber describe` leaves dynamic requirements
unresolved. Use `--plan` to exercise input planning. See the
[golden contract](../../docs/requirements/rules.md#bounded-worker-planning).

## Code-first business checks

The Python worker SDK keeps request construction and predicates in ordinary code.
The host owns extraction, caching, and evidence validation. See the
comparison research for the design
and its limits. The package `omnicaliber_worker` ships with the Python
library and can also run directly from this checkout without building its native
extension. From the repository root:

```sh
export PYTHONPATH="$PWD/python${PYTHONPATH:+:$PYTHONPATH}"
```

[`code_first.py`](code_first.py) registers six functions as three pairs of rules.
Each pair shares an input-declaration function. The manifest declares the planning
capability and validates business options; it contains no selectors or predicates.
For example:

```python
from omnicaliber_worker import Facts, Rule, Scalars


def inputs(options: dict) -> dict[str, Scalars]:
    return {
        market: Scalars({"fee": f"$.markets.{market}.fee_rate"})
        for market in options["markets"]
    }


def check(facts: Facts, options: dict) -> None:
    for market in options["markets"]:
        with facts.results.independent(market, catch=(ValueError, ArithmeticError)):
            fee = facts.field(market, "fee")
            if fee.decimal() > 0:
                facts.results.add(facts.finding(f"{market}: expected no fee", fee))


rule = Rule(inputs, check)
```

The input function must be deterministic and depend only on options. It runs once
to plan extraction and again to validate supplied facts before evaluation. The
SDK handles protocol JSON and identity echoes. The host validates all evidence
references, including those produced by custom workers that bypass the SDK.

`facts.results.add()` validates and retains each finding immediately. Invalid
evidence records an error while valid siblings remain reportable. Checks can
return `None` after collecting results, or return/yield findings for the same
validation. A local list cannot preserve findings if the function raises before
returning it.

Use `facts.results.independent(name, catch=(ValueError,))` only when the next target can
be evaluated without the failed target. List the expected exception types
explicitly. A handled exception skips the rest of that block, records the target
name in an error message, and lets the loop continue. An unexpected exception
propagates; the boundary does not silently treat arbitrary errors as target
failures. Scalar names are diagnostic labels, not registered protocol targets.
Any error leaves the rule incomplete and makes the host gate an error, even when
findings survive. The collector does not infer which targets remain unvisited.

Validate shared prerequisites before entering independent blocks. For example,
parse the deployment date before checking environment approvals. Keep dependent
work in the same block so it stops when its prerequisite fails. The
[multi-artifact example](multi_artifact.py) collects SKU and currency mismatches
before parsing the effective period; a parsing failure preserves those findings
and prevents price comparisons. Even a successfully parsed but unsuitable
reference prevents price comparisons by returning `False` from
`validate_reference`.

### Date conversion

SDK rules use `Field.date()` to convert strict `YYYY-MM-DD` strings into
`datetime.date` values. Dates must be valid Gregorian dates in years 0001 through 9999.
Conversion errors name the input and field alias; the original field remains
available for findings. Rules own comparisons, expiry policy, and evidence.

`facts.py` and `planning.py` demonstrate the raw wire protocol with local
transport. They share a local strict date parser with the same tested contract
as the SDK. The omnicaliber/date-interval and release-readiness predicates remain explicit.

### Deployment readiness

A release must deploy the tested build and have approval valid on its deployment
date. Two rules use the same release and environment facts. In the fixture, the
EU environment tested an older build and its approval expires too early.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/code-first-deployment-policy.json \
  examples/plugins/release.json
```

Expected: two findings, exit 1. Set the EU tested build to `sha256:candidate42`
and approval expiry to `2027-01-01` for a clean result. Six projection requests
across two rules require three extractions within this source evaluation.

### Marketplace profitability

A marketplace's advertised price can hide an unprofitable order after regional
fees and fulfillment costs. One rule computes exact contribution against the
margin floor; another checks the negotiated fee ceiling. Both use the same
market facts. The EU fixture violates both constraints.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/code-first-commerce-policy.json \
  examples/plugins/marketplace.json
```

Expected: two findings, exit 1. Set the EU price to `150` and fee rate to `0.15`
for a clean result. Four projection requests require two extractions. All amounts
must already use the same currency; this check performs no currency conversion.

### Supplier compliance before delivery

A purchase order needs adequate insurance through delivery and a passing audit
that remains valid. The southern supplier's insurance is insufficient and expires
too early; its audit also expires before delivery. Independent rules reuse the
order and supplier facts.

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/code-first-supplier-policy.json \
  examples/plugins/suppliers.json
```

Expected: two findings, exit 1. Copy the northern supplier's fields to the southern
supplier for a clean result. Six requests require three extractions. If coverage
is missing or null, insurance evaluation fails while the audit finding survives.
An invalid non-scalar field instead fails extraction for both dependent rules.

These are checks over captured records, not verification of their authenticity.
The examples make no live requests. The operation counts demonstrate extraction
reuse, not a wall-clock speedup: each rule still starts two worker processes.

## Offer checks across separate files

`multi_artifact.py` supplies two deterministic rules. `price-floor` compares an
[offer](offer.json) with an [approved catalog record](approved-catalog.json).
`margin-floor` compares that offer with [costs and fees](approved-costs.json),
using exact rational arithmetic for the margin threshold. Both verify SKU,
currency, and the reference record's effective dates before comparing amounts.
Missing operands and invalid types are errors. Neither rule calls Jev or another
provider.

The [policy](multi-artifact-policy.json) binds `catalog` and `costs` to separate
local files. `Scalars(..., source="catalog")` declares a dependency; ordinary
Python implements the predicate. The host preserves evidence in each original
file, and JSON results retain dependencies even when a check passes.

```sh
export PYTHONPATH="$PWD/python${PYTHONPATH:+:$PYTHONPATH}"
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/multi-artifact-policy.json \
  examples/plugins/offer.json
```

The supplied offer fails both checks. Changing `unit_price` from 80 to 120 passes
both. Reference dates are checked against `effective_on`, not the machine clock;
the example does not authenticate the reference records.

`--jobs` defaults to four concurrent artifacts (range 1–16). Source buffers
are shared within the active evaluations and released as work finishes. Individual
sources share a configurable `source_memory_mib` budget (default 256), independent
of the smaller fact-payload limits. A 3 MB JSON or JSON-LD file can supply small
scalar projections; large sources may reduce concurrency. The budget limits
active buffers, not total project bytes. JSON-LD uses JSON selectors without
remote context expansion. See
[ADR 0036](../../docs/decisions/0036-multi-artifact-worker-sources.md) for memory
accounting, alternatives, and why a hash alone cannot preserve evidence.

## Mixed built-in and custom checks

`mixed-policy.json` combines native JSON Schema validation with the Python
price-floor worker. Both use one report and baseline:

```sh
PYTHONPATH=python cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/mixed-policy.json --output-format json \
  --write-baseline accepted.json examples/plugins/offer.json
PYTHONPATH=python cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/mixed-policy.json --output-format json \
  --baseline accepted.json examples/plugins/offer.json
```

Built-in IDs use `omnicaliber/`; worker IDs use their manifest's identity. A baseline
accepts findings, never failed checks. JSON retains accepted findings and the
complete execution coverage; text hides accepted findings. External tools can
pair this output with Git SHAs to manage history.

## Sales promises against approved capabilities

For a multi-target policy with numbers, dates, contextual terms, and explicit
authority, use the [document consistency workflow](document-consistency.md).

`proposal-policy.json` combines a JSON schema check with a semantic check of a
sales promise against a product's approved capabilities. The proposal and catalog
must identify the same product and plan. A contradiction produces a finding with
both sources; unsupported or ambiguous promises leave the check incomplete.

Preview selected coverage without credentials or paid calls:

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- check \
  --config examples/plugins/proposal-policy.json --plan \
  --budget examples/plugins/proposal-budget.json5 examples/plugins/proposal-contradiction.json
```

To evaluate, configure the workspace decision model and `OPENROUTER_API_KEY`.
Replace the synthetic prices in `proposal-budget.json5` with your provider's
prices before running this paid command:

```sh
PYTHONPATH=python cargo run --locked -p omnicaliber-cli -- check \
  --config examples/plugins/proposal-policy.json \
  --budget examples/plugins/proposal-budget.json5 \
  --accounting-report /tmp/proposal-accounting.json --output-format json \
  examples/plugins/proposal-contradiction.json \
  examples/plugins/proposal-supported.json \
  examples/plugins/proposal-unknown.json
```

The example uses the configured decision model, two yes/no questions, and
provisional thresholds. No live model evaluation has established its accuracy.
The offline regression suite exercises support, contradiction, uncertainty,
shared admission, reuse, retries, cancellation, and deadlines:

```sh
cargo test --locked -p omnicaliber-core --test worker_models
```

Worker manifests declare `services: ["omnicaliber/decisions@1"]`. Python rules
call `facts.decide(text, questions)`; TypeScript workers can use `WorkerDecisions`
with their transport. Credentials stay out of messages. The host owns
attribution and the shared budget, but trusted workers still have ambient network
and environment access. Only host-managed calls appear in this account.

## Ask about a whole text file

A tutorial may show the expected output only in a code fence.
The [Python rule](../../scripts/project_checks/tutorial_outcome.py) checks
the command and its result together. Its [manifest](../../scripts/project_checks/plugin.json)
declares `omnicaliber/fact-inputs@1`, the `omnicaliber/decisions@1` service
and a `tutorial` input with capability `omnicaliber/source-text@1`.
Register the function with `InputRule`.

The capability also accepts code and data files. Enable this rule only in
a [path override](../../tutorial-checks.json) for Markdown tutorials.
A neighboring CSV file then incurs no charge for this rule.

```python
def tutorial(invocation, options):
    text = invocation.source_text("tutorial")
    if not text.strip():
        raise ValueError("Expected tutorial text")
    scores = invocation.decide(text, {"missing": QUESTION})
    invocation.report_targets(1)
    if scores["missing"] >= options.get("threshold", 0.85):
        yield invocation.finding(
            "Describe the expected result.",
            invocation.evidence("tutorial", "document"),
        )
```

Run the [cases](../../scripts/project_checks/cases.json) from the repository
root with a local provider. This command makes no paid calls.

```sh
cargo build --locked -p omnicaliber-cli --bin omnicaliber
npm --prefix docs-site ci
export PYTHONPATH="$PWD/python:$PWD/scripts"
uv run --locked --only-group dev python scripts/project_checks/test_rules.py
```

Look for `PASS valid outcome (tutorial.md)`. The provider checks the exact
text, including the frontmatter, link and fence.
[Run on real tutorials](../../scripts/project_checks/README.md#check-tutorial-outcomes)
only if the provider may see all that content. The host checks the budget
and reuses cached answers. The same input works for other text files,
including code. It cannot send a screenshot to a vision model.

## Reuse a model observation

Prefer the host decision service when it can answer your question. The CLI
can reuse [matching decisions](../../docs/requirements/decisions.md#persistent-decision-cache)
across checks and account for spending. A trusted command worker that calls
a provider directly must enforce its own request, time and spending limits.

For a provider with a custom response, see [model_observation.py](model_observation.py).
This Python document rule asks an offline fake for an urgency score. The fake
accepts up to 32 calls per process. The rule caps each request at 64 KiB.
A real worker also needs a budget that survives process restarts.

Grant [local worker storage](../../docs/requirements/rules.md#local-worker-cache)
with `--worker-cache DIR --worker-cache-scope LABEL`. Without a grant the
rule still runs. The host separates grants. Within a grant, hash the exact
request, including model revision, prompt, options and a nonsecret visibility
label. Keep credentials out of the request used for hashing. Change the
revision when the provider or response contract changes.

The rule validates both fresh and cached scores. It applies today's threshold
on every check, so changing that threshold costs no extra call. An expired
entry triggers a new call. Set `refresh` to true to skip the read even if
invalidation fails. A failed write leaves the finding in the report alongside
the error. A failed provider call leaves no new entry.

Skip reads and writes when retention is forbidden, permissions could differ
under the same key, or the check needs live evidence. A hash cannot protect a
sensitive response. A storage grant gives no permission to send data away.

Run the [offline tests](../../python/tests/test_model_observation.py) from the
repository root with a matching CLI and Python worker. The native test launches
a fresh process for each check and counts calls across grants.

```sh
OMNICALIBER_CLI="$(command -v omnicaliber)" PYTHONPATH=python \
  python3 -m unittest discover -s python/tests -p test_model_observation.py -v
```

## Shared services for prose, graph, and comment checks

`compare_prose.py`, `coverage.py`, and
[`comment_rules.py`](../../plugins/code-comments/comment_rules.py) use `InputRule`
and `Invocation` for fixed manifest inputs. Before running `compare_prose.py` or
`coverage.py`, install the Python package or set `PYTHONPATH=python` from the
repository root. `comment_rules.py` finds the SDK in this repository itself.
`proposal.py` uses scalar `Facts`; both APIs call the same `Decisions` client.

Rules yield `invocation.finding(message, *evidence)` or
`invocation.outcome(input_name, target, reason)`. Obtain evidence with
`invocation.evidence(input_name, fact_id)`. The SDK validates ownership, echoes
input identities, and retains valid results alongside evaluation failures.
`invocation.inputs` exposes captured projections for ordinary traversal and
comparison. Changing that dictionary cannot change the echoed identities.

Suppose [the coverage rule](coverage.py) finds one approved reviewer and
requires two. If `absence_complete` is true, the rule reports a finding.
Otherwise, the input could omit a second reviewer. The rule yields
`invocation.outcome("coverage", requirement.id, reason)`, which defaults to
`inconclusive`. Pass `status="failed"` if the check failed to run.
Both statuses leave the rule incomplete. The host records the same status
in the target outcome and the corresponding rule failure.

Comment policies distinguish syntax completeness from factual sufficiency.
Prose comparisons retain incomplete extraction and uncertain judgments.
The example code defines the prompts and thresholds.

`facts.py` and `planning.py` deliberately retain explicit protocol messages to
illustrate fixed-input and planning exchanges for authors implementing another
language's SDK. They are low-level protocol examples. Adapters and reporters also
retain their own protocol handling; this invocation API is for named-input rules.

## Read a tab-separated glossary

[The policy](glossary-policy.json) binds `"glossary": {"view": "catalog"}`
to the `reference` role of `terms/read`. The [manifest](glossary.json)
declares string facts for `omnicaliber/glossary@1`. Each row in
[glossary.txt](glossary.txt) pairs a term with guidance.
[The worker](glossary.py) keeps the exception for vendor names and points
each definition back to its row. A malformed row fails the lookup.

Run these plans from the repository root after building the CLI. Each plan
checks the same tutorial. The first reads the project's adopted glossary.
The second selects one section of the terms page. The third starts the
Python worker. None calls a model.

```sh
for policy in examples/ubiquitous-language.json \
  examples/docs/glossary/section.json examples/plugins/glossary-policy.json
do
  PYTHONPATH="$PWD/python" target/debug/omnicaliber check --no-env-file \
    --config "$policy" --budget examples/budget.json5 --plan \
    docs-site/src/content/docs/tutorials/first-check.md
done
```

Review the selected text and the example prices before removing `--plan`.
A live check sends definitions and reviewed prose to the configured model.

## Check commands inside a runbook

[The command rule](commands.py) checks lines that start with `run:` followed
by a JSON string. It searches each decoded string for the first literal
`--force`, even inside another word. It never runs a shell.

```sh
cargo build --locked -p omnicaliber-cli
target/debug/omnicaliber check --config examples/plugins/commands-policy.json \
  --output-format sarif examples/plugins/commands.md
```

Expect exit 1. Try `text` and `json` too. Open [the runbook](commands.md)
at the reported location. The match covers `--fo\u0072ce`, including the
entire escape. The message identifies the decoder revision, the SHA-256
of the decoded UTF-8 command and its zero-based character offset.
The worker offers no edit. Replacing arbitrary JSON bytes could break quoting.

Add `--worker-cache target/commands --worker-cache-scope demo` and repeat
after moving the line or spelling the flag as `--force`. The worker can
reuse the decoded match for five minutes. It always maps it against the
current source. After 512 commands it searches locally so each check stays
within the host's limit of 1,024 cache callbacks.

Remove all command lines to see a whole-file finding. A malformed command
instead makes the check incomplete (exit 2). Other commands can still
produce findings. See the [mapping limits](../../docs/requirements/evidence.md#commands-inside-a-source-file).
