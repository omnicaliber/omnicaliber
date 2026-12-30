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
Checking `reference.md` cites the option in `quick.md`. Checking both paths
reports the missing option once.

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
For a case-sensitive path paired with a lowercase method, use the
[Python worker](../file-sets/README.md#normalize-framework-methods).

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
