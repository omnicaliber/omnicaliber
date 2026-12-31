# Rules that compare files

Each worker rule reads a set of files and compares them once,
however many files you name:

- `project/one-action-version` reports each GitHub Action whose version differs from the
  most common one in `workflows/`.
- `project/flag-has-entry` reports each flag that `src/` checks and `flags.json` doesn't list.
- `project/action-parity` checks that the strings in `ACTIONS` agree in order across
  `actions.ts` and `actions.py`.
- `project/pin-browser-tools` checks for stable TypeScript and Playwright pins.
- `project/align-browser-tools` compares the pins across package manifests.

OmniCaliber checks its workflows and browser tools with these rules in
[`omnicaliber.json5`](../../omnicaliber.json5).

To include release workflows only when present, set `workflows` to
`{"files": ["workflows/*.yml"], "optional_files": ["release/*.yml"]}`.
The first pattern must match. A new release workflow joins the comparison
as soon as it appears. A file that cannot be read still fails the check.

`rules.py` needs Python 3.10 or later on `PATH`. Run these commands from this directory:

```sh
omnicaliber check workflows/build.yml
```

```text
workflows/release.yml:7:15: error: project/one-action-version: actions/checkout is at v4 here and at v5 elsewhere
  "actions/checkout@v4"
  workflows/build.yml:7:15: "actions/checkout@v5"
```

The command names one file, and the finding is in another.
Use `--verbose` to see which rules skipped the workflow because it isn't in their sets.
Name the directory to run the rules with fixtures on disk. The
[browser tool rules](#share-a-dependency-collector) use virtual manifests
in the test suite and skip this directory.

```sh
omnicaliber check .
```

`project.json` names each set and the input that the rule reads. `omnicaliber.json` gives
the files. If a file can't be read, OmniCaliber withholds the findings that it could change,
names the file, and exits 2. The [specification](../../docs/requirements/rules.md#rules-over-file-sets)
has the details.

## Share a dependency collector

Use the CLI and worker SDK from this checkout. From the repository root, run

```sh
target/debug/omnicaliber plugin test-suite examples/file-sets/rules.cases.json
target/debug/omnicaliber check --rule project/pin-browser-tools --rule project/align-browser-tools playground/package.json
```

The suite supplies virtual files under `packages/*/package.json`. The second
command checks the real JavaScript, Obsidian and playground manifests.
They upgrade TypeScript together. The docs site and the dependency plugin
have different compiler requirements.

The project binds `tools` to `project/dependencies` and supplies the
release families and inventory once. Both consumers request
`npm/dependencies@1`. On a miss the host calls [`collect_tools`](rules.py) once per manifest. It reads direct
`dependencies` and `devDependencies` and points each fact at the version
string. For example, given

```json
{ "devDependencies": { "@playwright/test": "1.2.4" } }
```

the collector returns this value at `/devDependencies/@playwright~1test`.

```json
{
  "ecosystem": "npm",
  "package": "@playwright/test",
  "section": "devDependencies",
  "family": "Playwright",
  "constraint": "1.2.4",
  "version": "1.2.4",
  "pin_kind": "stable"
}
```

The pin check accepts this value. If another manifest pins `playwright`
to `1.2.3`, the alignment check reports the difference and cites both
declarations. With `^1.2.4`, the first rule reports the range and the
second reports an incomplete comparison. Neither rule requires every
package to be present or reads a lockfile. Only stable numeric pins have a parsed version.
Inspect `collection.semantic_view` under each member with
`--output-format json` to see who collected it and which rule reused it.

To try a different parser, change the example's `tools.provider` to
`project/catalog` and its `roles.manifests` to `{"files":["tools.pins"]}`.
Save the following as `tools.pins` beside the configuration.

```text
typescript ^7
playwright 1.2.3
@playwright/test 1.2.4
```

Run `omnicaliber check tools.pins` there. The same consumers report the
range and the Playwright mismatch. The catalog parser reads source
directly and locates each constraint. A malformed line makes the result
incomplete.

### Check reuse across processes

From the repository root, use a new cache for the browser tool rules.
Each call to this shell function starts a separate CLI process.

```sh
cache=$(mktemp -d target/views.XXXXXXXX)
check_tools() {
  target/debug/omnicaliber check --verbose --cache-dir "$cache" \
    --rule project/pin-browser-tools --rule project/align-browser-tools \
    "$@" playground/package.json
}
check_tools
check_tools
check_tools --no-cache
```

The first check reports three misses, one per manifest. The second reports
three hits. Both rules still compare the current declarations. The last
check reads and writes no cache entries. It prints no view cache summary.
The `reused` field above tells you that two consumers shared a collection
in one process. Use `--verbose` or the `semantic_view` events in
`--cache-diagnostics` to check reuse across processes.

In [rules.py](rules.py), `collect_tools` calls `member.declare_dependencies({})`.
The [TypeScript route collector](../../javascript/examples/consistency.ts)
calls `declareDependencies({})`. Both read only the supplied inputs.
List helper files under the provider's `implementation_files`.
If your collector reads a registry, declare its revision instead.
The CLI has to call the collector again to learn the current revision.
You don't need a worker cache grant for either example.

### Change one route

Use Node.js and Python from the checkout's development environment.
Run these commands from the repository root in a shell that continues
after a finding. Keep the temporary directory under `target` so the
relative paths to both SDKs resolve.

```sh
demo=$(mktemp -d target/routes.XXXXXXXX)
cp examples/file-sets/mixed-consistency.json examples/file-sets/typescript-project.json \
  examples/file-sets/inventory.json examples/file-sets/inventory.py "$demo/"
mkdir "$demo/specs"
printf 'route GET /api/projects\n' > "$demo/server.txt"
printf 'route PUT /api/projects\n' > "$demo/specs/projects.md"
check_routes() {
  target/debug/omnicaliber check --config "$demo/mixed-consistency.json" \
    --rule project/routes --verbose --cache-dir "$demo/cache" "$demo/server.txt"
}
check_routes
check_routes
printf 'route GET /api/projects\n' > "$demo/specs/projects.md"
check_routes
printf 'route dynamic\n' >> "$demo/server.txt"
check_routes
check_routes
```

| Input                  | Expected result                                                                                                        |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| Different methods      | Both checks exit 1 with the missing GET and PUT. The second check has two hits.                                        |
| Corrected spec         | The check exits 0 with one hit and one miss. The unchanged server now agrees with the spec.                            |
| Malformed server route | Both checks exit 2. Each reuses the spec and retries the server. The host skips storage for the incomplete collection. |

## Compare an array and a tuple

Use the CLI and Python SDK from this checkout. Both sets in
`project/action-parity` request `"requires": ["declarations"]`. The host
decodes the TypeScript escape in `"S\u0061ve"` and the Python string
`"Save"` to the same value. Change the Python string to `"Open"` and run
either command from this directory.

```sh
omnicaliber check actions.py
omnicaliber check --force-exclude --pre-commit -- actions.ts
```

Each run reports one mismatch on the original TypeScript string and
quotes the Python string too. Restore `"Save"` to make both checks pass.

In [rules.py](rules.py), `collect_labels` reads `member.declarations` and
calls `member.declaration_fact(part.evidence, value)`. TypeScript workers
use `member.declarationFact(part.evidence, value)`. The host resolves the
location, so neither worker needs the source or a second parser.

## Try the hook with an extensionless file

Use the CLI and system hook from this checkout. In a scratch copy of this
example, rename `src/search.ts` to `src/search` and change the `usages`
pattern in `omnicaliber.json` to `src/search`. The example rule looks for
`isEnabled` in source text, so it needs no parser for the new name.

```sh
omnicaliber check --force-exclude --pre-commit -- src/search
```

The missing flag still fails the check. Add the flag to `flags.json` and
repeat the command. The workflow mismatch doesn't block this check because
the staged name belongs only to the flag rule. Leave the hook's filename
filter unset when you add a set.

## Verify a repair from one changed file

Run these commands from this directory with the CLI built from this checkout.
The first command exits 1 because the workflow and flag rules find a problem.

```sh
omnicaliber check --save-run before.run .
```

Change `actions/checkout@v4` to `actions/checkout@v5` in `workflows/release.yml`.
Then check just that workflow.

```sh
omnicaliber check --save-run after.run workflows/release.yml
omnicaliber run-diff before.run after.run
```

Expect `1 resolved` and `1 uncertain`. The worker compared every workflow again.
It skipped the flag registry, so the missing flag stays uncertain.
To try the other rule, add `"fuzzy-search": "Search similar words."` to
`flags.json` and rerun the last two commands with `flags.json` as the check target.
This time the flag finding counts as resolved and the workflow finding stays uncertain.

The rules call `declare_dependencies({})` during collection and comparison.
They read only the inputs the host supplies. Omitting the declaration leaves
the repair uncertain. If a rule reads an external input, declare its revision.

## Test the rules in one suite

Use the CLI and Python worker from this checkout.
CLI 0.16.0 cannot read the shared `fixture` entries in this suite.
Run `omnicaliber plugin test-suite rules.cases.json` here. In [the suite](rules.cases.json),
each case names its own `rule`. Each rule needs a case that completes with
an empty `expect`. Use CLI 0.12.0 or later for `severity` and `stop`.

The second case gives the rule two workflows. In a tie, the first path in
alphabetical order sets the version, so the finding belongs to `workflows/b.yml`.
Change the expected `path` to `workflows/a.yml` to see both the missing finding
and the unexpected one.

The version mismatch must have severity `error`. Change the expected level to
`warning` to see the case fail.

In `missing action version`, the worker cannot compare an action without a version.
The case passes only if the worker reports the expected interruption for
`workflows/b.yml`. Replace `broken` with `checkout@v5` and the case fails because
the comparison now completes.

In `keep a mismatch beside a version range`, both manifests load.
The worker finds different Playwright versions but cannot compare the
TypeScript range. The case omits `set` and `member` from `stop` to require
an error from comparison. Replace `^7.0.1` with `7.0.1` and only the
finding remains. CLI 0.19.0 cannot load this form of `stop`.

### Rerun one comparison

From this directory, run

```sh
omnicaliber plugin test-suite --list rules.cases.json
omnicaliber plugin test-suite rules.cases.json --case "missing action version"
omnicaliber plugin test-suite rules.cases.json --case @1.7::rules.cases.json::project/action-parity::changed%20label
omnicaliber plugin preview-declarations actions.ts
```

Use a unique name or copy a whole line from `--list` into `--case`.
The second selector picks the seventh case in the first suite.
Keep the suite paths in the same order and leave `%20` in place.

Listing the cases does not read `actions.ts`. If the file is missing,
the list still appears, but the `changed label` case fails with exit code 1.

The first focused run prints `expected stop`. The second checks the exact
TypeScript spelling of the changed string. It shares
`{"path": "actions.ts", "fixture": "actions.ts"}` with `decoded labels`.
Both cases read the fixture beside the suite. Each supplies its own
`actions.py` in memory. Move the source to `fixtures/menu.txt` and change
only `fixture` to keep checking it as TypeScript.

In the preview, find `ACTIONS` under `facts.declarations`. Look up each
part's `id` in `locations` for its byte range. In Python, `root.children`
gives the two strings in order. For an object such as `{"ads-hide": true}`,
use the key's evidence to quote the flag in a finding. This collector
reports uncertainty for entries whose names it can't determine.

```python
def collect_flags(member, options):
    for declaration in member.declarations.declarations:
        if declaration.name != "FLAGS":
            continue
        if not declaration.parts or declaration.parts[0].kind != "object":
            yield Incomplete("expected a FLAGS object")
            continue
        for part in declaration.parts[0].children:
            if part.key_evidence is None:
                yield Incomplete("unknown flag name")
            else:
                yield member.declaration_fact(part.key_evidence, part.key)
```

Each `files` entry supplies a path relative to the configuration and either
`text` or a suite-relative `fixture`.
Only those files can join the sets. The workflows on disk stay out of the test.
Read the member data the host sends you. Opening a path yourself reads the
filesystem, where the file may have different content or be missing.

## Check installation paths

Suppose the installer links skills only inside the checkout. A guide tells
readers to run `cat $HOME/.agents/skills/example/SKILL.md`. The skill exists,
but the installer never created that link.

Give the guide set `"requires": ["references"]` in the worker manifest.
Pass a project inventory with `--project` and put these entries in its
`reference_types` array. Both patterns resolve the same captured path.

```json
[
  {
    "name": "checkout",
    "references": "\\./(?P<id>skills/[\\w-]+/SKILL\\.md)",
    "paths_from": "project",
    "code_blocks": true
  },
  {
    "name": "installed",
    "references": "\\$HOME/\\.agents/(?P<id>skills/[\\w-]+/SKILL\\.md)",
    "paths_from": "project",
    "code_blocks": true
  }
]
```

For `$HOME/.agents/skills/example/SKILL.md`, the worker gets the entire
command argument in `spelling` and `skills/example/SKILL.md` in `id`.
To underline just `example`, count UTF-8 bytes from the start of `id_span`.
The worker needs no access to the rest of the file.

```python
def collect(member, options):
    member.declare_dependencies({})
    for match in member.references["matches"]:
        if match["reference_type"] == "installed":
            _, name, _ = match["id"].split("/")
            start = match["id_span"]["start"] + len(b"skills/")
            span = {"start": start, "end": start + len(name.encode("utf-8"))}
            yield member.reference_fact(match, name, span=span)
```

To underline the captured path, pass `span=match["id_span"]` in Python or
call `member.referenceFact(match, match.id, match.id_span)` in TypeScript.
Omit the span to underline the whole match. Both helpers take absolute byte
offsets and reject empty ranges and ranges outside the match.

## Check routes and CI hooks

The [Python worker](rules.py) and the
[TypeScript worker](../../javascript/examples/consistency.ts) implement the
same rules. Choose [the Python policy](consistency.json) or
[the Node.js policy](typescript-consistency.json). Each binds the same
rule IDs to the same files. The TypeScript example runs directly on
Node.js 24.12 or later with the checkout's JavaScript SDK.

Run the [isolated cases](consistency.cases.json) from the checkout root.
The CLI uses Python. The Rust harness runs the same fixtures with both
workers when Node.js is on your path.

```sh
target/debug/omnicaliber plugin test-suite examples/file-sets/consistency.cases.json
cargo test -p omnicaliber-core --test harness -- file_set_consistency_examples_pass javascript_and_typescript_suites_pass_every_case
```

To try the route rule on disk, run these commands in a clean copy of
`examples/file-sets` in the checkout. Use new fixture paths.

```sh
mkdir specs
echo 'route GET /api/projects' > server.txt
echo 'route PUT /api/projects' > specs/projects.md
../../target/debug/omnicaliber check --config consistency.json --rule project/routes --dependency-report inputs.json server.txt
```

For TypeScript, replace `consistency.json` with `typescript-consistency.json`
and choose a fresh report path. Both commands report the same mismatch.

The server lacks PUT. The docs lack GET. Each finding cites the other
method at the same path. Replace PUT with GET and recheck with a new
report filename. A route in any direct `specs/*.md` member suffices.
After deleting or moving a spec, check `server.txt` again. The new path
alone can fall outside the rule.

A line starting with `route` and a space must give an uppercase method
and a slash path separated by spaces. Paths exclude whitespace and
control characters. The worker treats other lines as prose.
Adapt the [Python collector](inventory.py) or the TypeScript `operations` collector
to your server's syntax. Pass character offsets to `source_fact` in
Python and UTF-16 offsets to `sourceFact` in TypeScript. Each SDK maps
those offsets to UTF-8 bytes.
Report dynamic registrations you can't resolve as incomplete.

The other rule, `project/hook-scripts`, compares the list at
`jobs.docs.hooks` in `ci.yml` with the keys under `scripts` in
`package.json`. This sample CI format requires every script in that job.
A different job can't supply a missing hook. Empty lists and objects
are valid. Missing sections and invalid entries make the run incomplete.

### Normalize framework methods

The [Python collector](inventory.py) reads endpoint annotations in the
[three-role policy](roles.json). Try these inputs from this directory.

```sh
printf '// endpoint get /Projects\n' > client.ts
printf '# endpoint put /users\n' > server.py
printf 'endpoint GET /Projects\nendpoint PUT /users\n' > api.md
../../target/debug/omnicaliber check --config roles.json --rule inventory/document-routes api.md
```

The check passes. Change `/Projects` in the client to `/projects` and
the rule flags that path. Restore the path and swap `get` and `put`
in the code. Both pairs now lack documentation.

For TypeScript and Python annotations, `inventory/operations` accepts ASCII
letters in either case and publishes `(method.upper(), path)` with the
original span. The guide still requires uppercase methods. To read
framework calls directly, replace the annotation parser with one for
your framework. The `inventory/document-routes` consumer checks each code
pair against the guide. It allows extra entries in the guide.

When several rules need the same extraction, bind them to the same
semantic view and role as in the mixed policy below.

### Share route evidence across languages

The [mixed policy](mixed-consistency.json) uses Python to collect operations
and check duplicate server registrations. TypeScript checks documentation
coverage. Both consumers request the `server` role of `operations`. The documentation
rule also requests its `specs` role. The [provider manifest](inventory.json)
and [TypeScript manifest](typescript-project.json) agree on the
`api/operation@1` schema. For example, Python sends the host a located
`{"method":"GET","path":"/api/projects"}` occurrence. The SDK wraps it
with the member snapshot. TypeScript gets the validated occurrence and
can cite the original line.

Try this in a fresh copy of the example directory with both runtimes
available. Keep both rules enabled to see reuse.

```sh
mkdir specs
printf '%s\n' 'route GET /api/projects' 'route GET /api/projects' 'route dynamic' > server.txt
printf '%s\n' 'route GET /api/projects' 'route POST /users' > specs/api.md
../../target/debug/omnicaliber check --config mixed-consistency.json --output-format json server.txt
```

The command exits 2. The second GET duplicates the first even if the
dynamic route adds another method. The unknown route could implement
POST, so the host withholds that finding. Both rules report the collection
error. Compare `file_sets[].sets.server.members[0].collection.semantic_view`
across the two results. Look for matching bindings and spans, with
`reused` true on one result. Replace the second GET and the dynamic line
with a single `route POST /users` and run again. The host reads the new
snapshot and both checks pass.

## Inspect a collector before writing a comparison

From the repository root, try the collector that checks our own browser tools.

```sh
target/debug/omnicaliber plugin preview-view tools manifests
```

For a smaller fixture, run these commands in `examples/file-sets`.
The [route manifest](inventory.json) declares `api/operation@1` once under
`view_schemas`. The provider names it in `provides`. Four consumer sets
name it in `view`, one for duplicate registrations and three for documentation.

Previously each consumer set copied the provider's capability and
the entire occurrence schema.
Each inventory needed a separate binding like this one.

```json
{
  "python": {
    "provider": "inventory/operations",
    "options": { "marker": "endpoint" },
    "inventory": { "files": ["server.py"] }
  }
}
```

Now [roles.json](roles.json) puts the inventories under one binding.

```json
{
  "api": {
    "provider": "inventory/operations",
    "options": { "marker": "endpoint" },
    "roles": {
      "typescript": { "files": ["client.ts"] },
      "python": { "files": ["server.py"] },
      "markdown": { "files": ["api.md"] }
    }
  }
}
```

Each set selects `"view": "api"`. Its name selects the role.
Preview needs only the plugin pin and the binding. You can empty
`rules` while developing the collector.

```sh
printf '// endpoint GET /users\n' > client.ts
printf '# endpoint PUT /users\n' > server.py
printf 'endpoint GET /users\n' > api.md
../../target/debug/omnicaliber plugin preview-view api python --config roles.json
../../target/debug/omnicaliber check --config roles.json --rule inventory/document-routes api.md
```

The preview returns `PUT /users` at byte range `[11, 21)`.
The comparison reports the missing PUT in the guide. Append a malformed
line and check that the preview keeps the valid occurrence.

```sh
printf 'endpoint dynamic\n' >> api.md
../../target/debug/omnicaliber plugin preview-view api markdown --config roles.json > preview.json
test "$?" -eq 2
jq -e '.complete == false and .members[0].occurrences[0].value.method == "GET" and (.members[0].errors | length > 0)' preview.json
```

An empty `api.md` gives an empty occurrence list and exit 0. A missing
`api.md` fails because the binding requires that file.
