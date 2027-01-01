# Compare names in documentation and code

Run this from the repository root with a build from source.

```sh
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets
```

The command reports four differences. Try each comparison separately
in the playground or edit these files and run the command again.

Add `--rule-coverage` to see how many distinct names each side selected.
Checking both files runs the same comparison, so look for one pair of
counts. The CLI counts paths outside the comparison patterns separately.
To catch a pattern that loses every name, set `"require_match": true`
beside `"file"` on that side. Leave it unset for a list that can be empty.

## Supported rules

- `ads-hide`
- `cookie-banner`
- `popup-block`

## Check one file at a time

Run these commands from the repository root.

```sh
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets/reference.md
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets/quick.md
```

Both commands exit 1 because only `quick.md` contains `--quiet`.
Both point to `--quiet` in `quick.md`. The first command reads that file
for the comparison and counts only `reference.md` as checked. Checking
both paths reports the missing option once.

## Try the fixes

1. Replace `popup-block` above with `tracking-pixel` to match the TypeScript
   registry. Names in this section are outside the selected list.
2. Add `--quiet` to the reference. The quickstart may include `--demo`
   as an explicit exception, and the reference may list extra options.
3. Add `tracking-pixel` to the Python dictionary. Order doesn't matter.

## Choose case sensitivity per comparison

In an empty directory, save this policy as `omnicaliber.json`. Use a build
from source. The first comparison checks exact spelling by default.

```json
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "comparisons": [
          {
            "left": {"file": "guide.md", "select": {"pattern": "([A-Za-z]+)"}},
            "relation": "equal",
            "right": {"file": "methods.md", "select": {"pattern": "([A-Za-z]+)"}}
          },
          {
            "left": {"file": "guide.md", "select": {"pattern": "([A-Za-z]+)"}},
            "relation": "equal",
            "case_sensitive": false,
            "right": {"file": "methods.md", "select": {"pattern": "([A-Za-z]+)"}}
          }
        ]
      }
    }
  }
}
```

```sh
echo GET > guide.md
echo get > methods.md
omnicaliber check guide.md methods.md
```

Only the first comparison reports differences. Replace `get` with `PUT`
and both comparisons fail. The second ignores ASCII case in every
component and in `allow_extra`. It leaves selectors and filenames alone.
For a case-sensitive path paired with a lowercase method, use
`"case_sensitive": [false, true]` with the method first.

## Test one comparison

Run this in an empty directory outside Git with a build from source.

```sh
cat > omnicaliber.json <<'JSON'
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "comparisons": [
          {
            "id": "routes",
            "relation": "equal",
            "case_sensitive": [false, true],
            "left": {"file": "index.md", "select": {"pattern": "(GET|PUT) (/[A-Za-z]+)"}, "require_match": true},
            "right": {"file": "server.md", "select": {"pattern": "(get|put) (/[A-Za-z]+)"}, "require_match": true}
          },
          {
            "id": "decisions",
            "relation": "equal",
            "left": {"file": "index.md", "select": {"pattern": "ADR-([0-9]+)"}},
            "right": {"file": "[0-9]*.md", "select": {"pattern": "ADR-([0-9]+)"}, "require_match": true}
          }
        ]
      }
    }
  }
}
JSON
cat > suite.json <<'JSON'
{
  "config": "omnicaliber.json",
  "cases": [{
    "name": "preserve path case",
    "rules": ["omnicaliber/name-sets"],
    "comparison": "routes",
    "check": ["index.md", "server.md"],
    "files": [
      {"path": "index.md", "text": "GET /Users"},
      {"path": "server.md", "text": "get /Users"}
    ],
    "expect": [
      {"path": "index.md", "rule": "omnicaliber/name-sets", "lines": []},
      {"path": "server.md", "rule": "omnicaliber/name-sets", "lines": []}
    ]
  }]
}
JSON
omnicaliber test suite.json
```

The case passes without a decision file. Change the server path to
`/users` and both lines fail. Removing `comparison` makes the missing
decision file an error. Omit `rules` too for a whole-policy case.

Try the full check with files on disk. The digit prefix keeps the index
out of the decision inventory. Each `[0-9]` matches one ASCII digit.
The star matches the rest of the stem in that directory.

```sh
printf 'GET /Users\nADR-01\n' > index.md
echo 'get /Users' > server.md
echo ADR-01 > 01-first.md
omnicaliber check --error-on unstarted-comparison --rule-coverage .
echo ADR-02 > 02-next.md
omnicaliber check 02-next.md
```

The last command reports the new decision missing from the index.

## Compare hooks and routes

With a build from source, put these entries in
`rules["omnicaliber/name-sets"].options.comparisons` in a separate checkout.

```json
[
  {
    "left": {"file": "package.json", "select": {"keys_at": "/scripts"}},
    "relation": "subset",
    "right": {"file": "ci.yaml", "select": {"items_at": "/jobs/docs/hooks"}}
  },
  {
    "left": {"file": "server.ts", "select": {"pattern": "(GET|PUT) (/[a-z]+)"}, "require_match": true},
    "relation": "equal",
    "right": {"file": "specs/*.md", "select": {"pattern": "(GET|PUT) (/[a-z]+)"}}
  }
]
```

With scripts `alpha` and `beta`, the following workflow lacks the `beta` hook.

```yaml
title: beta
jobs:
  docs:
    hooks: [alpha]
```

Run `omnicaliber check ci.yaml server.ts`. If the server lists
`GET /projects` and the only spec lists `PUT /projects`, both operations
appear in the report. Add `GET /projects` to another file in `specs/`.
Only the stale PUT remains. These patterns assume uppercase methods and
simple paths. For a parser that flags malformed lines and shares results
across rules, see the [worker examples](../file-sets/README.md).

## Compare environment keys

In a fresh checkout, save this as `omnicaliber.json`. Use a build from
source. Commit the sample with dummy values and keep local secrets out of it.

```json
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "comparisons": [
          {
            "left": {
              "file": ".env.example",
              "select": {"pattern": "(?m)^([A-Z][A-Z0-9_]*)="},
              "require_match": true
            },
            "relation": "equal",
            "right": {"file": "config.ts", "select": {"keys": "CONFIG"}}
          }
        ]
      }
    }
  }
}
```

```sh
echo 'const CONFIG = {HOST: true, PORT: true};' > config.ts
printf '%s\n' HOST=localhost PORT=80 > .env.example
omnicaliber check config.ts .env.example
printf '%s\n' HOST=localhost OLD_PORT=80 > .env.example
omnicaliber check config.ts
```

The first check passes. The second reports the missing `PORT` and obsolete
`OLD_PORT`. Naming the sample leaves `.env` out of discovery. For a list
with one key per line, replace the left side with
`{"file":"INVENTORY","select":{"pattern":"(?m)^([A-Z][A-Z0-9_]*)$"}}`.

## Compare Node versions

With a CLI built from `main`, save this rule in `omnicaliber.json` in a
new checkout. The directory walk needs both files. To check just one
staged member against its peer, run `omnicaliber check .nvmrc`.

```json
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "comparisons": [
          {
            "left": {
              "file": ".nvmrc",
              "select": { "pattern": "([0-9]+)" },
              "require_match": true
            },
            "relation": "equal",
            "right": {
              "file": ".tool-versions",
              "select": { "pattern": "nodejs ([0-9]+)" },
              "require_match": true
            }
          }
        ]
      }
    }
  }
}
```

```sh
printf '%s\n' 24 > .nvmrc
printf '%s\n' 'nodejs 25' > .tool-versions
omnicaliber check --rule-coverage .
```

The check reports both differences. Set both files to the same major
version and run the check again to see a completed comparison.
Delete either file and the directory check exits 2. In CI, use
`omnicaliber check --error-on unstarted-comparison .` to catch a pair
that the walk skipped, even when both files exist.

With the CLI on PATH, add this step after checkout and installation
in a GitHub Actions job that runs on every pull request.

```yaml
- name: Check every declared comparison
  run: omnicaliber check --error-on unstarted-comparison --rule-coverage .
```

Try the step locally with the files above. Matching versions exit 0,
24 against 25 exits 1, and renaming `.nvmrc` exits 2. Restore the file
and replace its contents with `latest`. The comparison starts but selects
zero digits, so the command exits 2 again. Keep the gate off staged
checks. A commit that only deletes a file can skip the hook entirely.

## Check each workflow runtime

A pattern that captures digits can miss a quoted version. To check each
Bun setup step, put `bun 1.3.14` in `.tool-versions` and save this policy
in `omnicaliber.json`.

```json
{
  "rules": {
    "omnicaliber/workflow-pins": {
      "enabled": true,
      "options": {
        "pins": [
          {
            "action": "oven-sh/setup-bun",
            "input": "bun-version",
            "file": ".tool-versions",
            "tool": "bun"
          }
        ]
      }
    }
  }
}
```

For a file that contains only `1.3.14`, set `file` to its path and omit
`tool`. Save this example as `ci.yml` and run `omnicaliber check ci.yml`.

```yaml
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: oven-sh/setup-bun@v2
        with:
          # omnicaliber-disable-next-line omnicaliber/workflow-pins: Exercise the older runtime
          bun-version: "1.1.38"
      - uses: oven-sh/setup-bun@v2
        with:
          bun-version: '1.2.0'
```

With a CLI built from `main`, every Bun setup step needs `bun-version`.
The action must appear at least once across the YAML files you check.
For staged checks that can omit Bun, set `"require_match": false` on the pin.

Keep the pins on separate lines. A next-line directive covers every pin
for that rule on the following line. The second step still reports a
mismatch. Change both inputs to
`1.3.14` and remove the unused directive. A matrix expression leaves
the check incomplete even if you suppress every mismatch.

## Check the project lock

For a project that pins `omnicaliber-worker` in `pyproject.toml`, put
`uv.lock` in the same group. Use this configuration with a build from source.

```json
{
  "rules": {
    "omnicaliber/version-pins": {
      "options": {"groups": [["pyproject.toml", "uv.lock"]]}
    }
  }
}
```

Run `omnicaliber check uv.lock`. The rule compares the resolved worker
version with the declaration. Multiple worker entries leave the check
incomplete. A script lock such as `rules.py.lock` can join the same group.

## Compare a registry with 48 workflows

With a build from source, save this as `omnicaliber.json` in a fresh
checkout. The registry lists every job key across the workflow directory.

```json
{
  "rules": {
    "omnicaliber/name-sets": {
      "options": {
        "max_files": 64,
        "comparisons": [
          {
            "left": {"file": "rules.ts", "select": {"keys": "RULES"}},
            "relation": "equal",
            "right": {"file": ".github/workflows/*.yml", "select": {"keys_at": "/jobs"}}
          }
        ]
      }
    }
  }
}
```

```sh
mkdir -p .github/workflows
echo 'const RULES = {build: true, deploy: true};' > rules.ts
for i in $(seq 1 47); do echo 'jobs: {build: {}}' > ".github/workflows/$i.yml"; done
echo 'jobs: {deploy: {}}' > .github/workflows/48.yml
omnicaliber check rules.ts
echo 'jobs: {publish: {}}' > .github/workflows/48.yml
omnicaliber check .github/workflows/1.yml
```

The first check passes. The second reports both `deploy` and `publish`.
Removing `max_files` restores the default of 32 and the check fails
before it can establish which jobs are missing. Choose an integer from
1 to 64 that covers each group and all distinct peers a checked file needs.
