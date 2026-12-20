# Rules that compare files

This plugin has two worker rules. Each one reads a set of files and compares them once,
however many files you name:

- `project/one-action-version` reports each GitHub Action whose version differs from the
  most common one in `workflows/`.
- `project/flag-has-entry` reports each flag that `src/` checks and `flags.json` doesn't list.

OmniCaliber checks its own workflows with the first rule, from
[`omnicaliber.json5`](../../omnicaliber.json5).

`rules.py` needs Python 3.10 or later on `PATH`. Run these commands from this directory:

```sh
omnicaliber check workflows/build.yml
```

```text
workflows/release.yml:7:15: error: project/one-action-version: actions/checkout is at v4 here and at v5 elsewhere
  "actions/checkout@v4"
  workflows/build.yml:7:15: "actions/checkout@v5"
```

The command names one file, and the finding is in another. The command also reports on
standard error that it skipped `project/flag-has-entry`, because the workflow isn't in its sets.
To run both rules, name the directory:

```sh
omnicaliber check .
```

`project.json` names each set and the input that the rule reads. `omnicaliber.json` gives
the files. If a file can't be read, OmniCaliber withholds the findings that it could change,
names the file, and exits 2. The [specification](../../docs/requirements/rules.md#rules-over-file-sets)
has the details.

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
The first command exits 1 because both example rules find a problem.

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

Both rules call `declare_dependencies({})` during collection and comparison.
They read only the inputs the host supplies. Omitting the declaration leaves
the repair uncertain. If a rule reads an external input, declare its revision.

## Test both rules in one suite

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

Each `files` entry supplies a path relative to the configuration and its text.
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
