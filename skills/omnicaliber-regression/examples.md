# Regression tests to try

Run the blocks in order in a fresh shell from an OmniCaliber source checkout.
Put its matching CLI on `PATH` and use Python 3.10 or later. Review the
example worker first. Keep going after the expected findings and failures.
All writes go to a new temporary directory.

## Match a whole word

The example policy asks writers to replace "via" with "through" as a word.
The same letters in "viable" are fine.

```sh
root=$PWD
trial=$(mktemp -d) || exit 1
cd "$trial" || exit 1
cp "$root/examples/preferred-terms.json" omnicaliber.json
printf '# Delivery\n\nSend via mail.\n' > guide.md
omnicaliber --version
omnicaliber describe guide.md
omnicaliber check --rule-coverage guide.md
omnicaliber check --rule-coverage --rule omnicaliber/preferred-terms guide.md
```

Both checks should underline `via`. Drop the heading and surrounding words.
Change only the right boundary of the word.

```sh
cat > terms.cases.json <<'JSON'
{
  "config": "omnicaliber.json",
  "cases": [
    {
      "name": "standalone preposition",
      "rule": "omnicaliber/preferred-terms",
      "path": "guide.md",
      "text": "via",
      "expect": [{"finding": "omnicaliber/preferred-terms", "substring": "via"}]
    },
    {
      "name": "prefix of an adjective",
      "rule": "omnicaliber/preferred-terms",
      "path": "guide.md",
      "text": "viable",
      "expect": []
    }
  ]
}
JSON
omnicaliber plugin test-suite terms.cases.json
```

Both cases should pass. Now simulate a policy edit that permits substring
matching. Run the identical suite in a separate directory.

```sh
mkdir defect
cp terms.cases.json defect/
sed 's/"whole_words": true/"whole_words": false/' omnicaliber.json > defect/omnicaliber.json
omnicaliber plugin test-suite defect/terms.cases.json
omnicaliber plugin test-suite terms.cases.json
```

Expect exit 1 for the copy. The adjective case gets an unexpected `via`.
The original should still exit 0. Neither case depends on diagnostic wording.

## Keep the registry in the test

The example worker requires every flag used in source to have a registry
entry. Copy its SDK and example together so its import still works.

```sh
mkdir examples python
cp -R "$root/python/omnicaliber_worker" python/
cp -R "$root/examples/file-sets" examples/
cd examples/file-sets || exit 1
cat src/search.ts flags.json
omnicaliber check src/search.ts
omnicaliber check --rule project/flag-has-entry src/search.ts
```

Both runs should underline `fuzzy-search` in this function. The registry
contains only `half-price`.

```ts
export function search(query: string): string {
  return isEnabled('fuzzy-search') ? `~${query}` : query;
}
```

Remove the unrelated checkout function and its flag, then the wrapper
around the call. Keep an empty registry. Removing the registry itself
leaves the required pattern without a match, so the comparison fails
before it can establish that the flag is absent.

```sh
cat > search.cases.json <<'JSON'
{
  "config": "omnicaliber.json",
  "cases": [
    {
      "name": "search flag absent",
      "rule": "project/flag-has-entry",
      "files": [
        {"path": "flags.json", "text": "{}"},
        {"path": "src/search.ts", "text": "isEnabled('fuzzy-search')"}
      ],
      "expect": [
        {"finding": "project/flag-has-entry", "path": "src/search.ts", "substring": "fuzzy-search"}
      ]
    },
    {
      "name": "search flag registered",
      "rule": "project/flag-has-entry",
      "files": [
        {"path": "flags.json", "text": "{\"fuzzy-search\": true}"},
        {"path": "src/search.ts", "text": "isEnabled('fuzzy-search')"}
      ],
      "expect": []
    }
  ]
}
JSON
omnicaliber plugin test-suite search.cases.json
sed '/"path": "flags.json"/d' search.cases.json > incomplete.cases.json
omnicaliber plugin test-suite incomplete.cases.json
omnicaliber plugin test-suite rules.cases.json search.cases.json
```

Expect both search cases to pass, the incomplete suite to fail on registry
discovery and the combined suites to pass. Keep only the complete pair.
Discard the temporary directory after inspecting the results.

## Keep the server and README together

A real README test started reporting unrelated names after a server edit.
Here is a reduced version with synthetic settings. The review required
the README and server to list the same settings. Keep the README override
and the server path. Drop the rest of the server and all but one shared
setting. Removing that last setting would leave the allowed case without
a name to check.

Run this example separately with a CLI that lists `test --fresh-trials`.
The commands use local rules only.

```sh
trial=$(mktemp -d) || exit 1
cd "$trial" || exit 1
cat > policy.json <<'JSON'
{
  "overrides": [{
    "files": ["README.md"],
    "rules": {"omnicaliber/name-sets": {"options": {"comparisons": [{
      "relation": "equal",
      "left": {"file": "README.md", "select": {"pattern": "(APP_[A-Z]+)"}},
      "right": {"file": "apps/server/src/config.ts", "select": {"pattern": "(APP_[A-Z]+)"}}
    }]}}}
  }]
}
JSON
cat > suite.json <<'JSON'
{
  "config": "policy.json",
  "cases": [
    {
      "name": "document every server setting",
      "path": "README.md",
      "files": [
        {"path": "README.md", "text": "APP_PORT"},
        {"path": "apps/server/src/config.ts", "text": "env.APP_PORT; env.APP_HOST;"}
      ],
      "expect": [{"rule": "omnicaliber/name-sets", "lines": [1]}]
    },
    {
      "name": "allow exactly the documented settings",
      "path": "README.md",
      "files": [
        {"path": "README.md", "text": "APP_PORT"},
        {"path": "apps/server/src/config.ts", "text": "env.APP_PORT;"}
      ],
      "expect": [{"rule": "omnicaliber/name-sets", "lines": []}]
    }
  ]
}
JSON
omnicaliber test suite.json
sed 's/"equal"/"subset"/' policy.json > faulty.json
sed 's/policy.json/faulty.json/' suite.json > challenge.json
omnicaliber test challenge.json
omnicaliber test suite.json
```

Expect both cases to pass under equality. The missing `APP_HOST` anchors on
README line 1 with evidence at the server read. Inspect the message by
temporarily expecting silence in a copy. The faulty policy checks only
whether the server has every documented name. It misses `APP_HOST`, so
only the first case should fail. If the reviewer allows private settings,
ask which names qualify before adding an exception.
