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
`npm/dependencies@1`. The host calls `collect_tools` once per manifest in [rules.py](rules.py). It reads direct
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
`project/catalog` and its `inventory` to `{"files":["tools.pins"]}`.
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

### Rerun one comparison

From this directory, run

```sh
omnicaliber plugin test-suite --list rules.cases.json
omnicaliber plugin test-suite rules.cases.json --case "missing action version"
omnicaliber plugin test-suite rules.cases.json --case "changed label"
omnicaliber plugin preview-declarations actions.ts
```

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
