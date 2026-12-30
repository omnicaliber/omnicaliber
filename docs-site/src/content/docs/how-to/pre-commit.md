---
documentation-type: how-to
title: Check files before each commit
description: Use the pre-commit hook to check the changed files in a Git commit.
---

[pre-commit](https://pre-commit.com/) is a program that runs checks before each
Git commit. OmniCaliber supplies a hook for it in the
[omnicaliber-pre-commit](https://github.com/omnicaliber/omnicaliber-pre-commit)
repository. The hook installs the OmniCaliber command-line interface, or CLI.

pre-commit and Python 3.10 or later are necessary. The hook operates on the
computers that have a [release archive](/how-to/install/).
If your computer does not have one, [use your own CLI](#use-your-own-cli).

The examples can use an earlier version.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
For ordinary releases, use the verified installer and worker versions together.
Keep the previous pair while verification is pending.
Release candidates have no installer tag. Keep the previous verified hook for those builds.

## Add the hook

1. Add this entry to `.pre-commit-config.yaml` in the root directory of your
   project:

   ```yaml
   repos:
     - repo: https://github.com/omnicaliber/omnicaliber-pre-commit
       rev: v0.21.0
       hooks:
         - id: omnicaliber
   ```

2. For a different CLI version, select a tag from the
   [list of tags](https://github.com/omnicaliber/omnicaliber-pre-commit/tags). Set
   `rev` to that tag. Keep the `v`.

3. Install the Git hook:

   ```sh
   pre-commit install
   ```

4. Check all files one time:

   ```sh
   pre-commit run omnicaliber --all-files
   ```

The first run downloads the CLI and compares it with a SHA-256 hash. Subsequent
runs use the same copy. They do not use an `omnicaliber` program on your `PATH`.

To change the version of the CLI, change `rev`.

## Run maintenance commands with the hook version

Compare your shell's CLI with the version installed by the tag in
`rev`. For example, if the first command prints `omnicaliber 0.12.0` and
the second prints `omnicaliber 0.21.0`, your standalone CLI is older.
Use the same tagged installer for maintenance commands such as `describe`.

```sh
omnicaliber --version
installer=git+https://github.com/omnicaliber/omnicaliber-pre-commit@v0.21.0
uvx --isolated --from "$installer" omnicaliber --version
uvx --isolated --from "$installer" omnicaliber describe README.md
```

Wait until the release notes confirm verification.
Then change `rev`, the installer above and the script dependency together. After editing the script, run
`uv lock --script rule.py` with your script's path.

If Python reports that `Member` has no attribute `declaration_fact`, the
worker might be older than the rule expects. A dependency line only tells
you what the script requests. To see what it loaded, temporarily print the
version on standard error inside the worker and rerun the failing command.

```python
import sys
from importlib.metadata import version

print(version("omnicaliber-worker"), file=sys.stderr)
```

Keep standard output free for the worker protocol. If the versions match,
check which module Python imported and whether that release includes the
method.

## Check the hook and worker versions together

Suppose the hook above uses `v0.21.0`. Your `pyproject.toml` still has this dependency.

```toml
[project]
dependencies = ["omnicaliber-worker==0.13.0"]
```

Add this entry to `rules` in `omnicaliber.json5`.

```json5
"omnicaliber/version-pins": {
  enabled: true,
  options: { groups: [[".pre-commit-config.yaml", "pyproject.toml"]] },
},
```

Check the changed file with CLI 0.21.0.

```sh
omnicaliber check .pre-commit-config.yaml
```

The finding shows both versions and the location in `pyproject.toml`.
Change the dependency to `omnicaliber-worker==0.21.0` and update your lock file.
Run `omnicaliber check pyproject.toml` to check the pair again.

For an inline Python dependency, replace `pyproject.toml` with the script path.

An exact pin can include extras, as in `omnicaliber-worker[msgpack]==0.21.0`.
The rule compares the version. It skips the `project.optional-dependencies` table.
A version range or a condition on the requirement makes the check incomplete.

For a worker in `additional_dependencies` only, omit `options`.
Use a separate group for each independent environment.

If `rev` is a commit hash, keep the hash.
Verify the release for that commit.
In `options.revisions`, use the full lowercase hash as the key and `"0.21.0"` as the value for that release.
Without this information, the check is incomplete.

### Check development dependencies and a script lock

Use CLI 0.18.0 or later.
Suppose your hook, development tools and script share a release.
List the files in the rule's `options`.

```json
{
  "groups": [[".pre-commit-config.yaml", "pyproject.toml", "rules.py", "rules.py.lock"]]
}
```

The rule reads every dependency group in `pyproject.toml`, including `dependency-groups.dev`.
An included group contributes each pin once, where you wrote it.
A missing group or an include cycle makes the check incomplete.

The pin rule reads the resolved worker version offline. It never writes the lock.
If you do not lock the script, omit `rules.py.lock` from the group.

### Keep the lock unchanged during a worker check

When the same check starts a worker, `uv run --script` can update a stale lock before the rule reads it.
Use `--locked` so uv stops if the lock needs an update.

Use the [Python rule example](/how-to/python-rule/#run-a-single-file-with-uv) with the script name `rules.py`.
Add its plugin and rule to the configuration above.
Set this `command` in the worker manifest, `project.json`.

```json
["uv", "run", "--locked", "--script", "./rules.py"]
```

To test a stale lock, start with a script that requires `omnicaliber-worker==0.17.0`.
Run `uv lock --script rules.py` once.
Change the script to `omnicaliber-worker==0.21.0` to match the hook and development dependency.
Leave the lock at 0.17.0.

Use a clean Markdown file to start the worker and include the lock to check the pins.
Run these commands in an interactive shell.

```sh
before=$(mktemp)
cp rules.py.lock "$before"
omnicaliber check README.md rules.py.lock
echo "$?"
cmp "$before" rules.py.lock
rm "$before"
```

Expect a pin mismatch and a worker error because uv refused to update the lock.
The CLI prints both versions and exits with code 2 because the worker check is incomplete.
`cmp` prints nothing if every byte stayed the same.
With only `omnicaliber check rules.py.lock`, the mismatch gives exit code 1.

If you want 0.21.0, refresh the lock separately and repeat the combined check.
Expect exit code 0.

```sh
uv lock --script rules.py
omnicaliber check README.md rules.py.lock
```

## Update a custom hook

Change a custom pre-commit entry from `entry: omnicaliber --no-env-file`
to `entry: omnicaliber check --no-env-file`. Keep any other check options after `check`.

The `omnicaliber-pre-commit` hook runs `omnicaliber check --force-exclude --pre-commit`.
Use the default `entry` and put `--no-env-file` before `--` in `args`.
If a rule imports
`omnicaliber_worker` with the hook's Python interpreter, install the worker in the hook environment.

```yaml
repos:
  - repo: https://github.com/omnicaliber/omnicaliber-pre-commit
    rev: v0.21.0
    hooks:
      - id: omnicaliber
        args: ["--no-env-file", "--"]
        language_version: python3.14
        additional_dependencies: ["omnicaliber-worker==0.21.0"]
```

Omit `language_version` and `additional_dependencies` if the hook's Python environment does not need the worker.

## Run a Python rule

The hook installs the CLI. For a rule that uses the Python worker package,
use the version that matches the CLI.
For CLI 0.21.0, use Python 3.14 or later with `omnicaliber-worker==0.21.0`.
[Add the dependency to the script](/how-to/python-rule/#run-a-single-file-with-uv)
and set the worker command in the manifest. Make sure Git can find `uv` on `PATH`.
The hook can then run the rule without an active virtual environment.

The Python example uses `policy.json`. To use that file, add
`args: ["--config", "policy.json", "--"]` under `- id: omnicaliber`.
To use your existing configuration instead, copy the plugin and rule
entries into `omnicaliber.json` or `omnicaliber.json5` at the project root.

## Read the result

The hook stops the commit if there is an error finding or if a check fails.
Warning and info findings do not stop the commit. pre-commit does not show them
unless you set `verbose: true` for the hook.

The hook uses the configuration file in the root directory. Its `exclude`
array applies to individual files. A file-set rule can still require an
excluded file. To omit that file from a comparison, use the set's `exclude` array.

## Check a changed dependency

Use either hook at version 0.21.0. If you change only `uv.lock`,
a file-set rule can report a conflicting version in an unchanged Dockerfile.
Keep `--` last in custom arguments, for example `args: ["--no-env-file", "--"]`.

Stage only the lockfile and run the hook.

```sh
git add uv.lock
pre-commit run omnicaliber
```

The 0.11.0 hook skips this filename. Both 0.12.0 hooks accept
regular files and symbolic links. Leave the hook's `files` filter unset.
A broken link to a required file stops the commit. An unrelated binary
file does not start the comparison.

With `omnicaliber/sync` enabled, put this in `a.py`.

```python
# omnicaliber-sync: /b.json#B
A = 1
```

Set `b.json` to `{"B": 2}`. Run `omnicaliber check b.json`.
The finding points to the comment in `a.py`. Change `B` to 1 and repeat.

For a rename, pre-commit passes the new name. It can omit the old name
and deleted files. Run `omnicaliber check .` in continuous integration to
find references to missing files.

## Verify a file-set repair

Use CLI 0.12.0 or later.

Check out the tag that matches your CLI. Open `examples/file-sets`.
Its Python worker checks workflow versions and feature flags.

1. Run `omnicaliber check --save-run before.run .`. Expect two findings and exit code 1.
2. Change `actions/checkout@v4` to `actions/checkout@v5` in `workflows/release.yml`.
3. Run `omnicaliber check --save-run after.run workflows/release.yml`.
4. Run `omnicaliber run-diff before.run after.run`.

The version mismatch counts as resolved because the worker compared every workflow again.
The missing flag stays uncertain because the second run skipped the registry.
The worker declares that it reads no external inputs.
It calls `member.declare_dependencies({})` during collection and `sets.declare_dependencies({})` during comparison.

### Verify each subject

Suppose you fix a menu link and add a missing featured file in one edit.
The worker [declares the file lookup](/how-to/python-rule/#declare-inputs-for-each-subject) only for the featured file.
Run `omnicaliber run-diff before.run after.run` after both checks pass.

With matching shared evidence, the menu finding counts as resolved.
The featured file finding stays uncertain because the lookup changed from missing to present.
If either run declares inputs per subject, both runs need an entry for that subject.
A missing entry or an unknown value leaves that repair uncertain.

## Change the files that the hook checks

The 0.12.0 hooks pass filenames to the CLI before it selects files for ordinary checks.
A [file-set rule](#check-a-changed-dependency) can use files outside the following list.

The hook checks Markdown, MDX, HTML, JSON, JSONL, YAML, TOML, CSV, SVG, and EML
files. It also checks the comments in Rust, JavaScript, TypeScript, and Python
files. It does not check PDF, DOCX, image, and audio files, because these files can
require more programs.

The hook also checks hidden files, such as the files in `.github`.

<!-- TODO(release:0.22.0): Verify that staged checks accept exact text paths. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If your release skips these paths, [build the CLI from `main`](/how-to/build-cli/).

A rule can also specify the exact path of a text file.
For example, if an `omnicaliber/name-sets` comparison specifies `.env.example`, stage only that file.
The hook compares it with the unchanged file on the other side.
Exclusions still apply.
This exception does not change how the CLI searches directories.

The hook stops the commit if a rule applies to a file but the CLI cannot read the
file. For example, a rule that reads JSON data cannot read a file with comments,
such as `.vscode/settings.json`. A rule that reads YAML data cannot read a file with
more than one document. Add these files to the `exclude` array.

To ignore more files, add patterns to the `exclude` array.
[Configuration](/reference/configuration/) gives the pattern rules.

To limit the names that reach the CLI, set `files` in the hook configuration.
If the pattern excludes a lockfile, a change to that file alone cannot start a comparison.

## Check coverage in a staged hook

Suppose your hook runs only a Markdown heading rule and receives `guide.md` and `data.json`.
A clean guide can give exit code 0 even though the rule skips the JSON file.
Check the [coverage warning](/reference/command-line/#command-status-in-reports) for named files.
Use `--verbose` to see which rules skipped each file.

## Check overrides in the staged hook

If you run a second hook only to catch unused overrides, remove it.
[Use your own CLI](#use-your-own-cli) and set these arguments on the staged hook.

```yaml
hooks:
  - id: omnicaliber
    args: ["--error-on", "unmatched-override", "--"]
```

Each batch can cost a full scan of the configuration directory.
An unchanged guide can satisfy an override while the hook checks only the
staged `README.md`. The scan adds no fix targets. The hook uses `--force-exclude`
so the top-level `exclude` also applies to names from pre-commit.
See [which paths count](/reference/command-line/#fail-on-discovery-warnings)
and use `--verbose` to see the path count.

A broken ignore file outside the batch can fail the scan. The CLI reports
the error, keeps independent findings and skips the override warnings.
Either a failed search or an unmatched pattern gives exit code 2.
Keep a full check in continuous integration because a deletion alone can skip the hook.

## Check the full project

If your hook passes a directory such as `.`, override the hook entry.
With CLI 0.12.0, `--pre-commit` can skip the directory when you also pass a file.

CLI 0.13.0 reports each directory and exits with code 2.
It still shows findings for valid files.

Use these settings to check the full project on every commit.

```yaml
hooks:
  - id: omnicaliber
    entry: omnicaliber check --force-exclude
    args: ["."]
    pass_filenames: false
    always_run: true
```

To fail on unused overrides, set `args: ["--error-on", "unmatched-override", "."]`.
Run `omnicaliber check --force-exclude --error-on unmatched-override .` to test this configuration.

Starting with the 0.10.0 hook, staging the root `omnicaliber.json5` or
`omnicaliber.json` also checks unchanged files. The hook searches the project
directory for the text formats listed above. It respects ignore files and
configuration exclusions. An invalid configuration stops the commit.
The default hook skips other JSON5 files.

If you added `--fix`, the hook skips fixes for the batch that includes the
configuration. This keeps the hook from rewriting unchanged files.

For example, a new rule can stop a commit because an existing guide violates
it. With version 0.9.0, run `omnicaliber check .` yourself after a configuration
change. This command also checks files that need extractors.

A change to a heading can break a link in another file.
To check links across the project on every commit, follow these steps.

1. Configure the rules that compare files.
   [Check links to headings](/how-to/project-links/#check-links-to-headings)
   shows how to find a broken link to a heading. The default rules do not find it.

2. Use these settings for the hook. They check all the Markdown files in each commit:

   ```yaml
   hooks:
     - id: omnicaliber
       entry: omnicaliber check --force-exclude
       args: ["**/*.md"]
       pass_filenames: false
       always_run: true
   ```

The custom entry omits `--pre-commit` so that the CLI can expand the pattern.
Version 0.3.0 does not check hidden files with these settings.

Do not replace `**/*.md` with `.` before you do a test. The `.` argument also
checks HTML, data files, and source code. The check can take more time. It fails if a
rule applies to a file that the CLI cannot read.

## Use your own CLI

The main repository also has a hook. That hook runs the `omnicaliber` program on
your `PATH` and does not install it. Use it if you build the CLI from source or
control its version with a different tool.

1. [Install the CLI](/how-to/install/).

2. Use this entry in `.pre-commit-config.yaml`:

   ```yaml
   repos:
     - repo: https://github.com/omnicaliber/omnicaliber
       rev: vVERSION
       hooks:
         - id: omnicaliber
   ```

3. Replace `VERSION` with the version of your CLI. In this repository, `rev`
   selects the version of the hook. It does not select the version of the CLI.
