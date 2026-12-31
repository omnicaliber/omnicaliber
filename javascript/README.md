# JavaScript and TypeScript rule authoring

## Install a process worker

Use Node.js 24.12.0 or later and npm. Check `omnicaliber --version`.
For a release that lists the worker archive, install it from GitHub.

```sh
version=$(omnicaliber --version | cut -d' ' -f2)
npm install "https://github.com/omnicaliber/omnicaliber/releases/download/v$version/omnicaliber-worker-$version.tgz"
```

To test a worker, save these files from the matching tag in your project directory.

- Save [owner.ts](examples/owner.ts) as `owner.mts` for TypeScript module support.
  Replace `'../src/worker.ts'` with `'omnicaliber-worker'` in its import.
- In [typescript-owner.json](../examples/plugins/typescript-owner.json),
  set `command` to `["node", "./owner.mts"]`.
- Keep the filenames of [typescript-owner-policy.json](../examples/plugins/typescript-owner-policy.json)
  and [typescript-owner.cases.json](../examples/plugins/typescript-owner.cases.json).

```sh
omnicaliber plugin test-suite typescript-owner.cases.json
```

The CLI sends YAML and JSON documents to the worker. Check for an `ok` line
for each case. If a method is missing, compare `npm ls omnicaliber-worker`
with `omnicaliber --version`. Install the archive from the same release.
Older releases may lack this asset.

For Python 3.14 or later, use the [standalone Python package](../python/README.worker.md).
Check `python -m pip show omnicaliber-worker` in the worker environment.
For a uv script, align its dependency and run `uv lock --script worker.py`.

## Work from source

Use `src/index.ts` for synchronous rules over a native Markdown `Document`.
Use `src/worker.ts` for process workers over a document's path, source, and prose, or
over host-extracted facts. The worker
entry point also exports `LocatedText` and does not load the native addon.
JavaScript callers use the same objects and functions without type annotations.

`listRules()` lists the composed first-party definitions, including option schemas
and availability, without evaluating a document or requesting credentials.
`run()` accepts first-party IDs only with their matching SDK-owned handles.
Custom callbacks use their own qualified IDs, such as `project/terminology`.

```typescript
import { listRules } from './src/index.ts';

const preferred = listRules().find(rule => rule.id === 'omnicaliber/preferred-terms');
console.log(preferred?.options_schema);
```

`checkFile()` checks one file's bytes, including PDF, DOCX, audio, and images, with
the configuration the CLI reads. Extractors such as `pdftotext` run as
subprocesses, and `configDir` anchors their commands and override globs:

```typescript
import { readFileSync } from 'node:fs';
import { checkFile } from './src/index.ts';

// Run from the javascript/ directory.
const result = checkFile(readFileSync('../examples/pdf/release-draft.pdf'), {
  config: { rules: { 'omnicaliber/pdf-title-required': {} } },
  configDir: '..',
  path: 'examples/pdf/release-draft.pdf',
});
console.log(result.report.gate);
```

A configuration can name its own extractor program with `command`. That runs only
when you pass `allowConfigCommands: true`, because it executes with your
process's permissions. Without it, rules that need the program fail by name.

## Deployment readiness

[`examples/deployment.ts`](examples/deployment.ts) implements the tested-build
and deployment-approval rules from
[`code_first.py`](../examples/plugins/code_first.py). Both rules share one input
declaration. The host reuses equivalent scalar extractions within an evaluation.

From the repository root, with Node.js 24.12 or later:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/plugins/typescript-deployment-policy.json \
  examples/plugins/release.json
```

The fixture produces two findings and exits 1. Set the EU tested build to
`sha256:candidate42` and its approval expiry to `2027-01-01` for a clean result.
No provider calls or native JavaScript addon are needed.

For rules over a file's path, source, or prose, see
[document rules](../examples/plugins/README.md#document-rules).

A scalar rule has an options decoder, a pure input declaration, and a check:

```typescript
import { Scalars, scalarRule } from './src/worker.ts';

const approved = scalarRule({
  options: () => ({}),
  inputs: () => ({ release: new Scalars({ approved: '$.approved' }) }),
  *check(facts) {
    const approval = facts.field('release', 'approved');
    if (!approval.boolean()) {
      yield facts.finding('Release needs approval', approval);
    }
  },
});
```

Register rules with `new Worker(id, version, rules)` and call `await worker.serve()`.
The manifest supplies the command, option schema, capabilities, and services.
`Worker.handle()` accepts a request directly for tests. Planning invokes the
options decoder and input declaration without executing the check. Both must be
deterministic because planning and checking can run in different processes. A decoder
can use ordinary validation or an application's existing schema library; its
return type determines the options type in both callbacks.

`Field.text()` and `Field.boolean()` reject incompatible values. Missing and null
remain distinct through `field.kind`; a missing field cannot anchor a finding.
`Field.date()` returns a validated `YYYY-MM-DD` calendar-date string in years
0001 through 9999. These strings compare chronologically with `<` and `>` and
have no timezone. `Field.decimal()` returns the exact decimal spelling for use
with your decimal library. Converting it to `Number` can lose precision.

Checks can return arrays, yield from generators, use async generators, or call
`facts.results.add()` and return nothing. Both findings and explicit outcomes
use the same collector. Creating a finding or outcome does not report it:
return, yield, or add it. Results collected before a later exception survive;
the exception makes the evaluation incomplete.

For independent targets, await `results.independent(label, action, catches)`.
The predicate `catches(error)` names the failures that allow the next target to
run. Unexpected failures propagate with the nested target label. Validate shared
prerequisites before entering these blocks. The deployment example validates the
release date once before checking each environment's approval.

## Compare a statement with approved prose

[`examples/compare-prose.ts`](examples/compare-prose.ts) implements the comparison
from [`compare_prose.py`](../examples/plugins/compare_prose.py). It uses a fixed
input rule, typed prose access, an async generator, and host-managed decisions.

Preview the selection without making model calls:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/plugins/typescript-compare-prose-policy.json --plan \
  examples/plugins/typescript-statement.txt
```

The fixture claims offline support; the reference explicitly excludes it. To
run the semantic check, configure the decision model and `OPENROUTER_API_KEY`,
replace the synthetic prices in `examples/plugins/proposal-budget.json5` with
provider prices, and run:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/plugins/typescript-compare-prose-policy.json \
  --budget examples/plugins/proposal-budget.json5 \
  examples/plugins/typescript-statement.txt
```

A clear contradiction produces a finding backed by both operands. Ambiguous or
unsupported claims produce an inconclusive outcome. Model failures remain
errors. The thresholds demonstrate control flow; they have not been calibrated.
Offline tests inject `WorkerDecisions` replies and make no paid calls.

Use `inputRule({ options, check })` when the manifest declares fixed inputs.
`invocation.prose(name)`, `.relationships(name)`, and `.comments(name)` check the
capability and return views that pair projected values with evidence. Pass
`segment.evidence`, `comment.evidence`, or `node.evidence` directly to
`invocation.finding()`. A comment's optional `context` has its own `text` and
`evidence`. `invocation.records(name)` returns rows whose `fields` map aliases to
scalar `Field` objects.
Evidence and outcomes belong to one invocation; reusing a previous invocation's
handles records an error. The host remains responsible for original-source
mapping and evidence validation. Incomplete projections and extraction errors
remain visible alongside findings. Relationship absence still requires the
node's `absence_complete` evidence; projection completeness alone is insufficient.

`invocation.decide(state, questions)` uses the worker's JSON-lines channel.
The manifest must declare `omnicaliber/decisions@1`. Calls are serialized even
when invoked concurrently. The host owns budgeting and cancellation. Rule code
must await its work before returning, including independent blocks and decisions.

## SDK parity

| Affordance                                   | Python                                 | TypeScript                                 |
| -------------------------------------------- | -------------------------------------- | ------------------------------------------ |
| Native Markdown rules and prose measurements | Protocols and generators               | Interfaces, objects, and generators        |
| Document path, source, and prose             | `DocumentRule` and `Document`          | `documentRule` and `Document`              |
| YAML and JSON keys and values                | `data`, `key_finding`, `field_finding` | `data`, `keyFinding`, `fieldFinding`       |
| Compare files in a set                       | `FileSetRule`                          | `fileSetRule`                              |
| Planned scalar inputs                        | `Rule` and `Scalars`                   | `scalarRule` and `Scalars`                 |
| Fixed prose, graph, and comment inputs       | `InputRule` and `Invocation`           | `inputRule` and typed invocation accessors |
| Exact decimal access                         | `decimal.Decimal`                      | Exact string for a decimal library         |
| Calendar-date access                         | `datetime.date`                        | Validated sortable calendar-date string    |
| Findings and inconclusive outcomes           | Yield, return, or `results.add()`      | Yield, return, or `results.add()`          |
| Independent work                             | Context manager with exception classes | Awaited callback with an error predicate   |
| Host decisions                               | Synchronous `decide()`                 | Awaited `decide()`                         |
| Worker transport                             | `Worker.serve()`                       | `await Worker.serve()`                     |

Both native Markdown APIs still require authors to construct diagnostic locations
from occurrence fragments. Ordinary findings expose one location, while frequency
findings have a separate list of supporting locations. Improving that shared
model would make multi-fragment matches easier to report. Native run reports also
need stronger public types: Python returns dictionaries and TypeScript leaves
several evidence and revision fields as `unknown`.

## Verify the examples

These worker tests need no native addon or provider credentials:

```sh
node --test javascript/tests/worker-sdk.test.ts javascript/tests/worker-views.test.ts javascript/tests/worker.test.ts
```

The deployment test checks a mismatched build alongside a malformed independent
field. The prose tests cover supported, contradicted, ambiguous, and failed
judgments. Subprocess tests exercise planning and the decision conversation.
