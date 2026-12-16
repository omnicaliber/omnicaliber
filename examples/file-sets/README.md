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
omnicaliber workflows/build.yml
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
omnicaliber .
```

`project.json` names each set and the input that the rule reads. `omnicaliber.json` gives
the files. If a file can't be read, OmniCaliber withholds the findings that it could change,
names the file, and exits 2. The [specification](../../docs/requirements/rules.md#rules-over-file-sets)
has the details.

## Test both rules in one suite

Run `omnicaliber plugins test rules.cases.json` here. In [the suite](rules.cases.json),
each case names its own `rule`. The first two cases check workflow versions.
The third checks a feature flag against its registry. Each rule needs a case
with an empty `expect`.

The second case gives the rule two workflows. In a tie, the first path in
alphabetical order sets the version, so the finding belongs to `workflows/b.yml`.
Change the expected `path` to `workflows/a.yml` to see both the missing finding
and the unexpected one.

Each `files` entry supplies a path relative to the configuration and its text.
Only those files can join the sets. The workflows on disk stay out of the test.
Read the member data the host sends you. Opening a path yourself reads the
filesystem, where the file may have different content or be missing.
