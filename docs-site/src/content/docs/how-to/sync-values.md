---
documentation-type: how-to
title: Keep a value the same in two files
description: Link a constant to a setting in another file and check that the values agree.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`. Both files must be in one
repository.

The rule reads links in Rust, JavaScript, TypeScript, TSX, Python, JSON, YAML,
TOML, Markdown, and MDX files. In MDX, write a directive as `{/* omnicaliber-sync: path#name */}`. JSON has no comments, so a JSON key can only be a target.

In TypeScript, the CLI reads `.d.ts`, `.d.mts` and `.d.cts` as declaration files.
For example, `const limit: number` can omit its value there.
The same declaration in a regular `.ts` file causes a parse error.
If the parser gives a location, use the line and byte column to find the error.
The check is incomplete even if the parser found some declarations.

## Link the two values

1. Find the constant or setting that must agree with a value in another file.
   This example uses a Python constant and a TOML setting.

2. Put an `omnicaliber-sync` comment on the line above the constant. Write the
   path of the other file and the name of the value after `#`.

   ```python
   # worker/settings.py
   # omnicaliber-sync: /deploy/worker.toml#worker.timeout_seconds
   TIMEOUT_SECONDS = 30
   ```

   A path that starts with `/` starts at the repository root. Other paths start
   at the directory of the file that contains the comment. For a JSON, YAML, or
   TOML key, write its dotted key path, for example `worker.timeout_seconds`.

3. To check the link from the other file too, put a comment above that value:

   ```toml
   # deploy/worker.toml
   [worker]
   # omnicaliber-sync: /worker/settings.py#TIMEOUT_SECONDS
   timeout_seconds = 60
   ```

## Check the values

1. Make `sync-rules.json` with this configuration:

   ```json
   {
     "rules": {
       "omnicaliber/sync": { "enabled": true }
     }
   }
   ```

2. Run this command from the repository root:

   ```sh
   omnicaliber check --config sync-rules.json .
   ```

   The command checks the links in all the files of the repository that the rule can
   read. This includes hidden files, such as the workflows in `.github`. Ignore patterns also apply to tracked files. To check only some files, write their names
   in the command.

   The command fails if it cannot read a file that can contain links. An example is
   a YAML file with more than one document. Add these files to the `exclude` array in
   `sync-rules.json`.

3. Read the findings. A value that is different gives an error, for example:

   ```text
   worker/settings.py:2:3: error: omnicaliber/sync: `TIMEOUT_SECONDS` is 30 here but 60 in `deploy/worker.toml#worker.timeout_seconds`
     "omnicaliber-sync: /deploy/worker.toml#worker.timeout_seconds"
     worker/settings.py:3:19: "30"
     related file deploy/worker.toml
   ```

4. Change one of the values so that the two values agree. Then run the command
   again.

The command shows no `omnicaliber/sync` findings. The rule compares values by
their meaning, so `10_000_000` in Python and `1e7` in TOML agree. A target file
or name that does not exist gives a finding. A value that the rule cannot read,
for example an expression, gives a `not-literal` finding. These findings do not
show that the values agree.

## Compare lists and object entries

Use CLI 0.13.0 or later.

By default, a TypeScript array must have the same items in the same order as a Python list or tuple.
Use `unordered` if the order can change. Each item must still occur the same number of times.

```typescript
// omnicaliber-sync: unordered settings.py#CHANNELS
const CHANNELS = ["a", "b"] as const;

// omnicaliber-sync: .version -> settings.py#REST_FRAMEWORK.DEFAULT_VERSION
const API = { version: "v1" };
```

The second link compares one object entry with one dictionary entry.
Both links agree with this file.

```python
# settings.py
CHANNELS = ("b", "a")
REST_FRAMEWORK = {"DEFAULT_VERSION": "v1"}
```

In the Python example, change `("b", "a")` to `("b", "a", "a")`.
Run the check again. The extra `"a"` causes a finding.

The message gives the count of `"a"` in each file before showing both lists.
TypeScript has one copy and Python has two. Each list keeps its original order.

## Compare a list with a set

```typescript
const TIMEOUT = 408;
// omnicaliber-sync: settings.py#RETRY
const RETRY = new Set([TIMEOUT, 425, 429]);
```

In `settings.py`, write `RETRY = [429, 408, 425]`.
Order can vary when either side is a set. Repeated set entries count once.
Adding another `408` to the list causes a mismatch.

Use an earlier TypeScript `const` with a scalar literal in the same file.
Another binding or assignment to that name or `Set` can prevent comparison.
Python set literals also work. Calls such as `frozenset(...)` and imported names remain unknown.

## Compare the names in two files

Use `omnicaliber/name-sets` to compare a registry with its documentation.
Try the [example with a quickstart and an option reference](https://github.com/omnicaliber/omnicaliber/blob/main/examples/name-sets/README.md).
The quickstart uses `--quiet`, which the reference omits.

With CLI 0.18.0 or later, check either file to find the missing option.
The report cites the quickstart entry. You can also give a reason for each exemption.

You can compare a JSON registry with a Markdown list.
For example, use `"pattern": "(alpha|beta)"` on each side of an `equal` comparison.
If the registry contains `["alpha", "beta"]` and the list contains only `alpha`,
checking either file reports the missing `beta`. The pattern reads the raw text, including values.

Names match exactly by default. Set `"case_sensitive": false` beside
`"relation": "equal"` to match `GET` with `get`. This ignores ASCII case
in every tuple component. See the [side-by-side comparisons](https://github.com/omnicaliber/omnicaliber/blob/main/examples/name-sets/README.md#choose-case-sensitivity-per-comparison)
for examples.

<!-- TODO(release:0.25.0): Verify per-capture case settings and digit prefixes. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
Use `"case_sensitive": [false, true]` for a method followed by a case-sensitive path.
Give one Boolean per capture. Both sides and their exceptions use the same order.

Use `"file": "adr/[0-9]*.md"` to skip the index. Each `[0-9]` requires one leading digit.

When several checks need the same parser, [publish a semantic view](/how-to/python-rule/#share-a-semantic-view).
Check whether a built-in rule already accepts that view before writing a consumer.
For example, the [glossary plugin](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/glossary-policy.json) supplies `omnicaliber/glossary@1` to the built-in terminology rule.
The name rule reads files directly. Use a file-set worker to compare [parsed operations](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#share-route-evidence-across-languages).

The quickstart's `allow_extra` list gives a reason for `--demo`.
Run this command from the repository root to see the reason.

```sh
omnicaliber rule explain omnicaliber/name-sets --config examples/name-sets/omnicaliber.json --for examples/name-sets/quick.md
```

After a rename, neither configured path may appear in a check of changed files.
Use the [comparison audit](/reference/command-line/#fail-on-discovery-warnings) to catch missing files even when the check skips both paths.

Use `"select": {"keys_at": "/scripts"}` to compare only the script names in `package.json`.
Use `"select": {"items_at": "/hooks"}` for a YAML list of hook names.
To compare routes, capture the method and path in one pattern.
Use `"file": "specs/*.md"` to include all matching documents.

## Check for changes after initialization

OmniCaliber checks declarations and selected writes at module scope.
It does not run your code or trace arbitrary changes to a collection.

Put fixed keys in the original dictionary or object.
If your program builds a registry in stages, test its keys after setup.
A passing comparison can miss keys that the program adds later.

For example, this Python registry can pass a comparison against a list containing only `home`.

```python
RULES = {"home": True}
alias, other = RULES, {}
alias["extra"] = True
```

Tuple unpacking hides the link between `alias` and `RULES` from the linter.
Replace the second line with `alias = RULES`.
The linter follows this simple alias at module scope and reports an incomplete comparison.
In JavaScript, TypeScript and TSX, destructuring like `const [alias] = [RULES]` has the same limitation.

A JavaScript or TypeScript `const` can also refer to an object whose properties change.
For example, this TypeScript registry gains a key when `update()` runs.

```ts
const RULES: Record<string, boolean> = { home: true };
function update() {
  RULES.extra = true;
}
update();
```

The linter skips function bodies in all four languages, even when the same file calls the function directly.
It cannot follow changes through a chain of calls.
Here, `name-sets` can see only `home`.
For a plain JavaScript file, the key comparison can be incomplete even for the original object literal.

## Check only the changed setting

Use CLI 0.12.0 or later.

Keep the Python comment and remove the optional comment in the TOML file.
Change only `timeout_seconds` to 60, leaving `TIMEOUT_SECONDS` at 30.
Run this command from the repository root.

```sh
omnicaliber check --config sync-rules.json deploy/worker.toml
```

The finding points to the unchanged Python comment.
Set `timeout_seconds` to 30 and repeat the command to check the repair.

If the mismatch does not appear, repeat the check with `--no-ignore`.

```sh
omnicaliber check --no-ignore --config sync-rules.json deploy/worker.toml
```

CLI 0.13.0 stops reading parent Git exclusions at the nearest checkout boundary.
For example, an outer repository can ignore `*.py` without hiding `worker/settings.py` in a nested Git repository.
The inner repository's exclusions, parent `.ignore` files and global Git patterns still apply.

The [rules reference](/reference/rules/) describes
blocks of lines that must change together and the `--base` option.
