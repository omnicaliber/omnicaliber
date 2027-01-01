---
documentation-type: how-to
title: Write a rule in Python
description: Write a project rule as a Python worker and run it with the CLI.
---

The OmniCaliber command-line interface, or CLI, must be on your `PATH`.
[Install the CLI](/how-to/install/) shows how to
install it.
Use Python 3.14 or later. The worker does not need Rust.
The worker package includes type information for tools such as mypy.

The examples use CLI 0.24.0 and `omnicaliber-worker` 0.24.0.
Use `omnicaliber --version` to check the CLI version.

A tag can appear before the packages.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
For ordinary releases, use the verified installer and worker versions together.
Keep the previous pair while verification is pending.
Release candidates have no installer tag. Keep the previous verified hook for those builds.

A rule can also use only the standard library of Python 3.10 or later.
[Read the status of an architecture decision record (ADR)](/how-to/spec-driven-development/#read-the-status-of-an-adr-from-its-text)
shows a rule that does not use the package.

A worker is a program that contains your rules. The CLI starts the worker and
sends each document to it. One worker process can check many documents. The worker
package reads the requests and writes the findings. This example rule finds each
`TODO` in the prose of a document.

You can also [create a Python plugin with Cookiecutter](/how-to/plugin-template/).

## Write the rule

1. Install the worker package in the virtual environment of your project.
   Select the [package version on PyPI](https://pypi.org/project/omnicaliber-worker/) that matches your CLI.
   For CLI 0.24.0, use one of these commands.

   ```sh
   python -m pip install "omnicaliber-worker==0.24.0"
   # Or, in a uv project
   uv add "omnicaliber-worker==0.24.0"
   ```

   For an unpublished version, run these commands with uv from the same
   source checkout as the CLI.

   ```sh
   python3 scripts/build_worker.py
   python -m pip install dist/worker/*.whl
   ```

   The native `omnicaliber` package is separate. Install both if you use
   the native API and write rules.

2. Write the worker in `no_todo.py`. Avoid the name `omnicaliber_worker.py`.
   Python finds that file before the installed package, so the script imports itself.
   If you rename an existing worker, update the script path in the manifest's `command` field.

   A rule is a function that gives
   findings. `prose_finding` uses the start and end of the text in `document.prose`.

   <!-- example: examples/docs/python-worker/no_todo.py -->

   ```python
   """Report each TODO in a document's prose."""

   from omnicaliber_worker import DocumentRule, Worker


   def no_todo(document, _options):
       start = document.prose.find("TODO")
       while start >= 0:
           end = start + len("TODO")
           yield document.prose_finding(start, end, "Resolve the TODO.")
           start = document.prose.find("TODO", end)
       document.report_targets(1)


   Worker("project", "1.0.0", {"no-todo": DocumentRule(no_todo)}).serve()
   ```

3. Write the manifest in `project.json`. The manifest gives the command that
   starts the worker and the rules that the worker supplies. The `prose`
   requirement tells the CLI to send the prose of the document.

   <!-- example: examples/docs/python-worker/project.json -->

   ```json
   {
     "protocol": 2,
     "id": "project",
     "version": "1.0.0",
     "command": ["python3", "./no_todo.py"],
     "rules": {
       "no-todo": {
         "guidance": "Resolve unfinished work and remove the TODO marker from prose.",
         "requires": ["prose"],
         "options_schema": {
           "type": "object",
           "additionalProperties": false
         }
       }
     }
   }
   ```

   An argument that starts with `./` is relative to the directory of the manifest.
   The CLI does not change other arguments. Without `./`, the worker looks for
   `no_todo.py` in the current directory. If you run the CLI from a different
   directory, the worker does not start.

   The path of the program is also relative to the directory of the manifest if it
   contains a slash.

   The command must start a Python that has the worker package. If you use a
   virtual environment, replace `python3` with its Python, for example
   `.venv/bin/python`.

4. Write the configuration in `policy.json`. The configuration selects the
   manifest and the rule:

   <!-- example: examples/docs/python-worker/policy.json -->

   ```json
   {
     "plugins": [
       {
         "manifest": "project.json",
         "version": "1.0.0"
       }
     ],
     "rules": {
       "project/no-todo": {}
     }
   }
   ```

The optional `guidance` field tells an agent how to prepare the file before
it runs the check. See [When to write custom guidance](/how-to/configure-rules/#when-to-write-custom-guidance).

## Run the rule

1. Put a document in `notes.md`. This example file has a `TODO` on line 3:

   <!-- example: examples/docs/python-worker/notes.md -->

   ```markdown
   # Notes

   Café. TODO: add the release date.
   ```

2. Run the rule on your files. Give the path of a file or a directory. In a
   directory, the CLI finds the documents and code files that Git does not ignore. It
   also obeys the [`exclude` array](/reference/configuration/#excluded-files).
   Use `--verbose` to see which files the rule skipped.

   ```sh
   omnicaliber check --config policy.json notes.md
   ```

3. Read the findings. The CLI writes each finding, followed by the text that caused it.
   Columns count UTF-8 bytes. The finding for the example file is:

   <!-- example: examples/docs/python-worker/output.txt -->

   ```text
   notes.md:3:8: error: project/no-todo: Resolve the TODO.
     "TODO"
   ```

   The exit code is 1 when there are error findings. The exit code is 2 when
   the worker or another part of the check fails.

   If the start and end of a finding contain no text, the rule fails for that file.
   The CLI then shows no findings from that rule for the file.

   If the worker fails, the message includes the text that the worker wrote to
   standard error. This text can come from a different rule in the same worker.

## Report rule coverage

This rule checks one document for unfinished work.
It calls `document.report_targets(1)` after the search, outside the loop.
Remove the `TODO` from `notes.md` and run this command.

```sh
omnicaliber check --config policy.json --rule project/no-todo --rule-coverage notes.md
```

Expect one completed check, one reported target and no findings.
The status stays `unknown` because the CLI cannot verify what the worker examined.
With `--rule`, the command exits 2 if no input qualifies.

Choose the unit that your rule checks. Call `report_targets` once per invocation.
For example, a heading rule that checks five headings and finds two problems calls `document.report_targets(5)`.
Call `document.report_targets(0)` if there are no headings.
Omit the call if the count is unknown. Report evaluation failures separately.

### Require the worker to check your files

<!-- TODO(release:0.25.0): Verify the completion and target requirements for the Python worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If necessary, [build the CLI from `main`](/how-to/build-cli/).

```sh
omnicaliber check --config policy.json --require-complete project/no-todo --min-worker-targets project/no-todo=1 notes.md
```

`--require-complete` requires the rule to complete on each selected file.
`--min-worker-targets` requires at least one reported target across all files.
Change the count to zero or omit the call. The command exits 2 even when the file passes.
Restore the call and run the command again. The corrected file passes with exit 0.

For a heading rule, one page with five headings can satisfy the minimum for a whole directory.
If every page needs a heading, check that condition inside the rule.
See [Require coverage in CI](/reference/command-line/#require-coverage-in-ci).

## Compare saved findings

This feature requires CLI 0.11.0 and `omnicaliber-worker` 0.11.0 or later.
If the rule uses only the document and its configured options, call `document.declare_dependencies({})` once inside `check`.
Make the call even when the rule finds nothing.

If a rule also reads an exception list, record the revision it used.

```python
document.declare_dependencies({"exceptions": revision})
```

Use a string for each value or `None` for an unknown value.
Include indirect inputs. Omit the call if you cannot identify all the dependencies.
Keep secrets out of these values because they appear in saved reports.

[`run-diff`](/reference/command-line/#save-and-compare-runs) trusts the declaration.
If you omit an input, it can report a fix when only that input changed.
A worker that supplies the prose must also declare its dependencies.

## Keep accepted findings when another rule changes

Keep one worker. Move each rule into a module and leave the imports and registration in the startup script.
In `project.json`, list the files each rule uses under `implementation_files` in its manifest entry.

```json
{
  "requires": ["prose"],
  "options_schema": { "type": "object" },
  "implementation_files": ["no_todo.py", "markers.py"]
}
```

Use paths relative to the manifest. Include indirect imports and data files that define the rule.
If another rule uses `markers.py`, list it there too.
Editing `no_todo.py` then preserves accepted findings for rules with separate declarations.
Editing `markers.py` affects both rules.

The CLI cannot trace Python imports. Without a list, a rule depends on every file the plugin declares.
Changes to the startup script or plugin version affect every rule.
Review existing findings when you first add the lists because they change the baseline identities.

Use CLI 0.12.0 or later.

Update the CLI and the exact `omnicaliber-worker` version in the script header together.
Run `omnicaliber check --baseline baseline.json .` with your usual inputs.
With CLI 0.12.0 on both runs, changing only the exact version below preserves accepted findings.
The script must be 1 MiB or smaller.

CLI 0.11.0 included the version in its comparison.
When you upgrade from 0.11.0, the same finding can appear again.
Compare the results without `--baseline` on the same files with both versions.
If the upgrade changes what a rule checks, change its module or the plugin version.
Review new findings before you replace the baseline.

## Run a single file with uv

To let uv install the worker for one script, add these lines at the start
of `no_todo.py`. Replace the example version with a published version that
matches your CLI.

```python
# /// script
# requires-python = ">=3.14"
# dependencies = ["omnicaliber-worker==0.24.0"]
# ///
```

In `project.json`, set `command` to `["uv", "run", "--script", "./no_todo.py"]`.
Run the same CLI check. The CLI starts uv, which reads the dependencies
from the script.

### Diagnose a missing worker method

Compare `omnicaliber --version` with the version of `omnicaliber-worker`.
For a virtual environment, run `python -m pip show omnicaliber-worker` with the worker's interpreter.
For a uv script, inspect the dependency in the script and its resolution in `no_todo.py.lock`.
A pin alone cannot identify the package that Python loaded.

For a missing file set method, check the version beside the method name.
If the message says `Worker version unknown`, inspect the command in `project.json`.
Check that it starts the intended interpreter or script.

For a locked script, align the pin with the CLI and refresh the lock.
Use `["uv", "run", "--locked", "--script", "./no_todo.py"]` in the manifest.

```sh
uv lock --script no_todo.py
omnicaliber check --config policy.json notes.md
```

The example should report the unfinished note and exit with code 1.
An incomplete check exits with code 2.
For a regression test, [run one policy case](/reference/command-line/#run-one-policy-case).

## Check the name, the source, or the frontmatter

A rule can also read the path, the full source, and the frontmatter of a file. Add
the names of the inputs to `requires` in the manifest:

- `source` gives the full text, which includes code blocks and comments.
- `front_matter` gives the values of the YAML fields. The CLI does not run this rule
  on files that are not Markdown or MDX.

The `skill-name` rule requires `front_matter`. It compares the `name` field of a
skill with its directory. The `not-empty` rule requires `source`. It gives an error
for an empty file:

```python
from pathlib import PurePosixPath

from omnicaliber_worker import DocumentRule, Worker


def skill_name(document, _options):
    if document.path is None:  # The text came from standard input.
        return
    directory = PurePosixPath(document.path).parent.name
    fields = document.front_matter or {}
    if "name" not in fields:
        yield document.file_finding("The skill has no name.")
    elif fields["name"] != directory:
        yield document.field_finding("/name", f"Use the name {directory}.")


def not_empty(document, _options):
    if not document.source.strip():
        yield document.file_finding("The file is empty.")


rules = {"skill-name": DocumentRule(skill_name), "not-empty": DocumentRule(not_empty)}
Worker("project", "1.0.0", rules).serve()
```

Use the method that agrees with the location of the error:

- `document.prose_finding` is for text in the prose.
- `document.source_finding` is for text in the source.
- `document.field_finding` is for a field in the frontmatter.
- `document.file_finding` is for the full file.

The start and end are string positions. The package converts them to byte offsets.

A field path starts with `/`, for example `/name` or `/tags/0`. If the frontmatter is
not correct YAML, the CLI does not run the rule and the exit code is 2.

A rule must give the same findings for a document each time. Do not keep results from
one document for the next document.

### Skip comments in source code

To skip comments, set `"requires": ["source", "comment_spans"]` in the rule manifest.
Read `document.comment_spans` for the comment ranges in `document.source`.
Each range includes the comment delimiters. Count positions in Python characters and exclude the end position.
A value of `None` means the parser does not support the format.
Check `document.comment_errors` before you assume the parser found every comment.

### Check Markdown headings

Set `"requires": ["source", "markdown_tree@1"]` in the rule manifest.
Replace `no_todo` in the first example with this function.
It reports the first `TODO` in each heading directly under the document root.

```python
def no_todo(document, _options):
    for node in document.markdown_tree:
        if node.kind != "heading" or node.parent != 0:
            continue
        start = document.source.find("TODO", node.start, node.end)
        if start >= 0:
            yield document.source_finding(start, start + 4, "Resolve the TODO.")
```

The first node in `document.markdown_tree` is the document root.
Each other node has a `parent` index into the same sequence.
For example, `# TODO` has parent index zero.
The heading in `> # TODO` has a block quote as its parent, so the rule skips it.

The range starts at `start` and excludes `end`.
Both positions count Python characters in `document.source`.
For a file-set rule, put the same requirements on the set.
Read `member.markdown_tree` when you collect facts.

### Read Markdown destinations

<!-- TODO(release:0.25.0): Breaking change. Verify Markdown node fields in the Python worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.

For links and images, read `node.destination` and `node.link_kind` in the same loop.
For example, `[page](a&amp;b)` gives `a&b` and `inline`.
Use `start` and `end` for the whole use.
References also supply `node.definition_span`, a pair of Python characters offsets covering the first matching definition.
The parser never checks whether the target exists.

Collapsed references like `[page][]` now include the trailing `[]` in the range.
Remove any adjustment that added those two characters.
If you construct Markdown nodes yourself, supply the new fields alongside the existing location and parent.
Update strict message validators from the protocol schema.
Check that `[page]` followed by a blank line and `[page]: a` yields destination `a`.

## Report a Python call

Python's abstract syntax tree (AST) gives a line number and a byte column for
each end of a call. Use `document.ast_span(node)` to get the character indexes
that `source_finding` and `Edit` take. Parse the exact text in `document.source`.
The slice `document.source[start:end]` includes the call's closing parenthesis.

Save this worker as `no_print.py`. In the manifest and policy above, replace
`no-todo` with `no-print`. In the manifest, change the script to `./no_print.py`
and set `requires` to `["source"]`. Remove the instruction about TODO markers
or replace it with guidance for the new rule.

```python
import ast

from omnicaliber_worker import DocumentRule, Worker


def no_print(document, _options):
    for node in ast.walk(ast.parse(document.source)):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
            if node.func.id == "print":
                start, end = document.ast_span(node)
                yield document.source_finding(start, end, "Use the logger.")


Worker("project", "1.0.0", {"no-print": DocumentRule(no_print)}).serve()
```

Run the worker on a Python file with an accent before the call.

```sh
echo 'café = 1; print("😀")' > demo.py
omnicaliber check --config policy.json demo.py
```

The finding covers `print("😀")`. A node with missing or invalid coordinates
raises `ValueError`. For example, the module that `ast.parse` returns has no
source range.

## Read an array in a TypeScript declaration

Use version 0.13.0 or later of both the CLI and the Python worker.

Use the [worker manifest](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/sensitive-actions.json) to request `omnicaliber/declarations@1`.
The [Python example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/sensitive_actions.py) compares the labels and descriptions in `SENSITIVE_ACTIONS` with a Python catalog.

Read `declaration.parts` to get the array and its elements.
Match each element's `parent` to the array's `id`.
Use the element's `evidence` to show the location of an incorrect label.
A spread such as `...otherActions` can add an unknown number of elements.
After a spread, report an incomplete comparison if you need the position of an element.

## Convert a regex match to bytes

If you build a protocol message yourself, use `LocatedText` on the exact string
you searched. Each `é` in `Résumé` takes two UTF-8 bytes, so `skill` starts at
string index 7 and byte 9.

```python
import re

from omnicaliber_worker import LocatedText

source = "Résumé skill"
located = LocatedText(source)
match = re.search(r"skill", source)
assert match is not None
span = located.byte_span(*match.span())
assert span == {"start": 9, "end": 14}
assert source.encode()[span["start"] : span["end"]].decode() == match.group()
```

Reuse one `LocatedText` for all matches in that string. Pass `byte_span` the
start and exclusive end in Unicode code points. An empty match gives two equal
byte offsets. Use `span` when a finding requires a nonempty match.
Document finding methods already convert string indexes for you.

## Check a YAML or JSON file

Set `"requires": ["data"]` in the manifest. The CLI decodes the file and keeps
the location of each key and value. For example, in `{"owner": ""}`, this rule
reports the key and the empty string separately.

```python
def check(document, _options):
    data = document.data
    if isinstance(data, dict) and "owner" in data:
        yield document.key_finding("/owner", "Rename owner to team.")
        if data["owner"] == "":
            yield document.field_finding("/owner", "Give the team name.")
```

The path is a JSON Pointer. Use `/teams/0` for the first item in `teams` and
`""` for the root. The CLI reports a skip for other formats. Invalid YAML or
JSON fails the rule.

## Ask a model about a whole file

<!-- TODO(release:0.25.0): Verify the source text input in the CLI and Python worker. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
Use the CLI and worker from the same source checkout.

A tutorial can show the expected output inside a code fence.
Use `omnicaliber/source-text@1` to read the entire file, including frontmatter and link destinations.
The [tutorial example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md#ask-about-a-whole-text-file)
runs with a local provider. It shows how to request a decision and report a finding on the original file.
Review the text for secrets before sending it to a remote provider.

The capability tells the host what the worker can read.
[Limit model calls to Markdown tutorials](/how-to/configure-rules/#limit-model-calls-to-markdown-tutorials)
with a `files` pattern such as `docs/tutorials/*.md`.
Then `invocation.source_text("tutorial")` can supply the full page to `invocation.decide`.
A data table beside the page never reaches this rule.

## Compare files

A rule can also compare files with each other. For example, all workflows must use the
same version of an action. Such a rule has two functions. The first function collects
facts from each file. The second function runs one time and compares all the facts.

1. In the manifest, replace `requires` with `sets`. Give each set a name and the inputs
   that the rule reads:

   ```json
   {
     "rules": {
       "one-action-version": {
         "guidance": "Use the same version of each GitHub Action across workflows.",
         "sets": { "workflows": { "requires": ["data"] } },
         "options_schema": { "type": "object", "additionalProperties": false }
       }
     }
   }
   ```

2. In the configuration, give the files of each set. The patterns are relative to the
   directory of the configuration:

   ```json
   {
     "rules": {
       "project/one-action-version": {
         "sets": { "workflows": { "files": [".github/workflows/*.yml"] } }
       }
     }
   }
   ```

3. Read the steps of each job. The rule ignores `uses:` inside a
   `run` string because it is part of a shell command.

   ```python
   from omnicaliber_worker import FileSetRule, Incomplete, Worker


   def collect(workflow, _options):
       workflow.declare_dependencies({})
       for name, job in workflow.data["jobs"].items():
           for index, step in enumerate(job.get("steps", [])):
               if "uses" not in step:
                   continue
               action, _, version = step["uses"].partition("@")
               if not version:
                   yield Incomplete(f"{action} has no version")
               else:
                   path = f"/jobs/{name}/steps/{index}/uses"
                   yield workflow.field_fact(path, [action, version])


   def compare(sets, _options):
       sets.declare_dependencies({})
       first = {}
       for use in sets["workflows"].facts:
           action, version = use.value
           example = first.setdefault(action, use)
           if version != example.value[1]:
               message = (
                   f"{action} is at {version} here and at {example.value[1]} elsewhere."
               )
               yield use.finding(message, related=[example], subject=action)
       sets.report_subjects(first.keys())


   rules = {"one-action-version": FileSetRule(collect, compare)}
   Worker("project", "1.0.0", rules).serve()
   ```

The CLI runs this rule if you give it a minimum of one file from a set. It always reads
all the files in the sets. Thus it can show findings in files that you did not name.

A file is incomplete if the CLI cannot read it, or if the rule gives `Incomplete` for
it. The CLI does not show findings that this file can change. The exit code is 2. To name the
sets that a finding needs, use `requires_complete`.

Both stages declare that they use no external inputs.
The comparison reports each action name once, including actions with no findings.
This lets [the comparison of saved runs](/how-to/pre-commit/#verify-a-file-set-repair) distinguish a version fix from removing every use of that action.

Do not keep data from `collect` for `compare`. The CLI can run them in different
processes.

The [file-set example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md)
also has a rule with two sets.

To check how a guide spells a path, set `"requires": ["references"]` on the Markdown or MDX set.
Pass `--project` a project file with `reference_types`. Each match includes
the full spelling, its UTF-8 byte range, the configured type and the result
of resolving the target. The [installation path example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#check-installation-paths)
shows how two commands can name the same file through different paths.

### Share a semantic view

The [browser tool example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#share-a-dependency-collector)
checks exact pins and compares versions across manifests.
The CLI reads each dependency once for both rules.

Publish occurrences with `FileSetRule(collect=collect)`.
Yield located facts such as `member.field_fact(pointer, value)`.
Use `FileSetRule(compare=compare)` in each consumer.
Declare external inputs with `member.declare_dependencies` and `sets.declare_dependencies`.
Pass an empty dictionary when a step has no external inputs.

Declare the occurrence schema once under `view_schemas["npm/dependencies@1"]` in each manifest.
Use `"provides": "npm/dependencies@1"` on the collector.
Each consumer requests `"sets": {"manifests": {"view": "npm/dependencies@1"}}`.

In your configuration, bind `semantic_views.tools` to the qualified provider and its options.
Set `roles.manifests.files` to the package files you want to read.
Each rule selects `"sets": {"manifests": {"view": "tools"}}`.
Run `omnicaliber plugin preview-view tools manifests` to inspect dependency values and byte ranges before writing a comparison.
See the [three-role example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#inspect-a-collector-before-writing-a-comparison) for different file lists.

To use the same collection in a later check, call `member.declare_dependencies({})` in the collector.
Do this only if the collector reads no external inputs.
Include helper files in `implementation_files` for the provider.
If the collector reads a registry, give its revision instead.
The CLI calls the collector again for each check in that case.
See [semantic view cache results](/reference/command-line/#semantic-view-cache-results).

### Check Python in a GitHub Actions step

A step title can contain a hook name after you remove the hook from a Python list.
Use the [snippet example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/snippets/README.md) to check the assignment that supplies the loop.
The rule reads the workflow without running its code.

1. Activate the environment with `omnicaliber-worker` from [Write the rule](#write-the-rule).
   Install the Markdown parser that the example imports.

   ```sh
   python -m pip install "markdown-it-py>=4.3.0"
   ```

2. Put copies of `plugin.json` and `snippets.py` from `examples/snippets/` in `tools/snippets/` in your project.
   Remove the `sys.path.insert` line from the copy to use the installed worker package.
   Examine the worker before you run it.
   For a test project, use a copy of `ci.yml` at `.github/workflows/ci.yml`.

3. In `snippets.py`, give `STEP` the same name as the workflow step.
   Change the job name `linter` in the job lookup and the evidence path together.
   The shell command must start with `python - <<'PYTHON'`.
   The Python list assignment must come immediately before `for hook in hooks:`.

4. Add these settings to `omnicaliber.json` at the project root.
   Set the workflow path and required names for your project.

   ```json
   {
     "plugins": [{ "manifest": "tools/snippets/plugin.json", "version": "1.0.0" }],
     "semantic_views": {
       "examples": {
         "provider": "snippets/extract",
         "options": {},
         "roles": { "workflow": { "files": [".github/workflows/ci.yml"] } }
       }
     },
     "rules": {
       "snippets/hooks": {
         "sets": { "workflow": { "view": "examples" } },
         "options": { "required": ["matching-names", "adr-index"] }
       }
     }
   }
   ```

5. Examine the code in the snippet before you check the list.

   ```sh
   omnicaliber plugin preview-view examples workflow
   omnicaliber check .github/workflows/ci.yml
   ```

   Make sure that the preview shows one Python snippet with the correct source and location.
   In a test copy, remove `matching-names` from the list.
   Keep that name in another step title.
   The check must report the missing hook at the selected `run` field.

#### Supply a value for a placeholder

A placeholder is text that another program replaces before it runs the code.
The example reports incomplete coverage for GitHub expressions in the script.
If your project needs substitutions, change the collector before you call `member.field_fact`.
The collector must identify the position and type of each expression.

- For a syntax check, replace an integer assignment such as `retries = ${{ inputs.retries }}` with `retries = 0`.
  This checks the surrounding code. It gives no evidence about the retry count at runtime.
  Only use this substitution if you know that the input must be an integer.
- For a hook name, replace the full string `"${{ inputs.hook }}"` with the Python expression `...`.
  For example, use `hooks = ["adr-index", ...]` if the input can supply only one name.
  This rule treats the second item as unknown. A quoted `"..."` would count as a real name.
- If a substitution can change the structure of the program, yield `Incomplete` instead.
  Keep the workflow field as evidence. A replacement can change character positions.

Add [test cases](#test-a-rule) for the initial value, the replacement and incorrect syntax.
Use the correct syntax for the language and the position.
For example, use `const RETRIES: u32 = 0;` in Rust or `const retries: number = 0;` in TypeScript.
Do not use a replacement to check the value at runtime.

For `hooks = ["adr-index", "adr-index", ...]`, the rule must report a duplicate and incomplete coverage.
The rule cannot determine whether `matching-names` is missing.

The same view can supply Python, Rust and TypeScript from Markdown code blocks.
For that check, [build the Rust helper](https://github.com/omnicaliber/omnicaliber/blob/main/examples/snippets/README.md) in the source checkout.
Each occurrence has a `language` and a `source`. The collector selects the blocks and the consumer selects the parser.

### Declare inputs for each subject

Suppose a rule checks menu links and the existence of a featured file.
Only the second check reads the file system.
Declare shared inputs with `sets.declare_dependencies`.
Give each check a stable name, such as `menu` or `artifact`.
Use the same name for the `subject` on each finding.

Call `sets.report_subjects(["menu", "artifact"], dependencies={"menu": {}, "artifact": {"exists": revision}})` even when both checks pass.
Set `revision` to `"present"` or `"missing"` for a known result.
For a failed lookup, use `None` and report the failure separately.
The empty map for `menu` means that the shared inputs cover that check.
If both checks need the lookup, declare it with the shared inputs.

See [how to verify each repair](/how-to/pre-commit/#verify-each-subject).

### Compare values in declarations

Use CLI 0.24.0 and the matching worker package.
Set `"requires": ["declarations"]` on each file set that needs declarations.
Read `member.declarations` during `collect`.
Use `member.declaration_fact(part.evidence, value)` to attach the location of a literal to a fact.

The [array and tuple example](https://github.com/omnicaliber/omnicaliber/blob/main/examples/file-sets/README.md#compare-an-array-and-a-tuple)
compares TypeScript and Python labels.
Change only the Python label. The finding points to the TypeScript label and quotes the Python label.

### Check Python updates to a name

Read all declarations for a name in source order.
For example, `MENU = ("Home",)` followed by `MENU += ("News",)` gives two declarations.
The second value is `not-evaluable` with reason `augmented assignment`.
Its span covers the right operand. It has no literal parts.

If your rule needs the final menu, report an incomplete check.
The first tuple alone cannot establish which links the menu contains.

A write inside an `if` block gives the reason `conditional assignment`.
A write to `POST["url"]` gives a declaration for `POST` with the reason `subscript assignment`.
Both values are `not-evaluable`. Both leave `parts` empty.

A separate statement such as `MENU.append(link)` gives another declaration for `MENU`.
Its value is `not-evaluable` with reason `possible mutating call`.
The same applies if you write `menu = MENU` and then `menu.append(link)` at module scope.
Assigning `menu = []` or `menu = MENU.copy()` before the call breaks that link.

Keep any findings from the initializer.
If the check needs the final menu, report it as incomplete when you see a possible write.

The reader does not trace arbitrary changes to a collection.
For example, it misses the link to `MENU` in `menu, other = MENU, []`.
It also skips an append inside a function, even if the module calls that function directly.

In either case, your worker can receive only the initializer for `MENU` without an extraction error.
A check can pass even if the added link is broken.
Put fixed links in the initializer or test the assembled menu after setup.
See [changes after initialization](/how-to/sync-values/#check-for-changes-after-initialization) for registry examples.

### Read an operand or a computed key

For `MENU += ("News",)`, check that `declaration.operator` is `"+="`.
Read `declaration.operand` for the tuple and its child string.
Use the child's `evidence` to cite `"News"`. The final menu remains unknown.

For `{ [AutomationReasons.OS_IDLE]: { weight: 0.5 } }`, find the object with `computed_key_reference` equal to `"AutomationReasons.OS_IDLE"`.
Its `computed_key_evidence` points to the name. Its child with `key` equal to `"weight"` holds the number.
For a dotted name in a value, read the leaf's `reference`.

### If a worker method is missing

If Python reports an `AttributeError` for `declare_dependencies` or `report_subjects`, check the worker version that the script uses.
For a [uv script](#run-a-single-file-with-uv), set the `omnicaliber-worker` version to match the CLI.
If the script has a lockfile, run `uv lock --script PATH` with the path to the script.

CLI 0.13.0 shows the missing methods and the CLI version with the original errors.
The message does not identify the installed worker version.
The check remains incomplete and the exit code is 2.

## Read shared data one time

Some rules compare each document with the same data, such as a list of decision
records. A worker process can check many documents, and it stops when the run ends.
Thus a rule can read the data one time and keep it in memory:

```python
from functools import cache
from pathlib import Path


@cache
def decision_records():
    files = sorted(Path(__file__).parent.glob("docs/adr/*.md"))
    if not files:
        raise ValueError("docs/adr has no decision records")
    return {path.name: path.read_text(encoding="utf-8") for path in files}
```

The CLI can start one process for each file that it checks at the same time. The
default maximum is eight files. Each process reads the data. Thus this method helps
most when a run contains many files. To change the maximum, use `--jobs`.

The data does not stay in memory for the next run:

- With `--fix`, the CLI starts new processes after it writes fixes. The rule then
  reads the data again.
- With `--watch`, each cycle is a new run. A change to an input, the configuration,
  the manifest, or the worker file starts a cycle. The CLI does not know
  which other files a rule reads. Thus it also starts a cycle after 30 seconds without
  a change. To change this time, use `--watch-refresh-seconds`.

## Test a rule

`omnicaliber plugin test-suite` runs a rule on example documents and compares the findings
with the findings that you expect.

In CLI 0.6.0 and later, each case selects its own `rule`. To update a 0.5.0
suite, move `rule` from the top level into every case.

1. Write the test cases in `no-todo.cases.json`. Give each rule at least
   one case that expects no findings.

   ```json
   {
     "config": "policy.json",
     "cases": [
       {
         "rule": "project/no-todo",
         "name": "no TODO",
         "path": "docs/release.md",
         "text": "The release date is 1 May.\n",
         "expect": []
       },
       {
         "rule": "project/no-todo",
         "name": "one TODO",
         "path": "docs/release.md",
         "text": "TODO: add the release date.\n",
         "expect": [{ "finding": "project/no-todo", "substring": "TODO" }]
       }
     ]
   }
   ```

   `path` is relative to the directory of the configuration. The rule and the
   `overrides` in the configuration use this path. The file does not have to exist,
   and the command does not write it. To test a rule that reads the path, such as
   `skill-name`, use a path such as `skills/a/SKILL.md`.

2. Run the tests:

   ```sh
   omnicaliber plugin test-suite no-todo.cases.json
   ```

The exit code is 1 when a case fails. A case also fails when the configuration does not
enable the rule for its path.

The suite runner does not load `.env`. Use `--no-cache` to bypass its network cache.

For a rule that compares files, supply a `files` array of objects with `path` and `text`.
Include the primary file's `path` in each expected finding.
See `examples/file-sets/rules.cases.json` in the [matching checkout](/reference/command-line/#find-a-case-and-inspect-declarations).

The [test reference](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md#test-a-rule)
shows how to use files as examples and how to test fixes.

For independent requests, you can [reuse workers between test cases](/reference/command-line/#reuse-workers-between-test-cases).

### Assert the location and reason

Each expected finding needs either a nonempty `substring` or `"whole_file": true`.
For example, `{"finding": "project/validate", "whole_file": true}` checks that
the rule reports the file itself. A span covering every character fails this test.

In 0.10.0, use `"substring": "later phase"` for a prose match across two comment lines.
Omit the comment prefixes. Inline formatting inside a word adds no space.

To distinguish two warnings on the same text, pass `code="unresolved"` to `prose_finding`.
Add `"code": "unresolved"` to the expected finding. The test will still pass
when you reword the warning.

For a validator that returns only fixed text,
use `"message": "Resolve the TODO."` to check the whole message instead.
Both comparisons are case-sensitive. If you supply both fields, they must
match the same finding. An unknown field in `expect` gives exit code 2.

### Test an incomplete comparison

Use CLI 0.24.0 with the examples from the same tag.
The suite uses [shared files](#share-a-file-between-cases).

Find this case in `examples/file-sets/rules.cases.json`.
Keep the case that expects no findings for the same rule.

```json
{
  "name": "missing action version",
  "rule": "project/one-action-version",
  "files": [
    { "path": "workflows/a.yml", "text": "jobs: {build: {uses: checkout@v5}}" },
    { "path": "workflows/b.yml", "text": "jobs: {build: {uses: broken}}" }
  ],
  "stop": {
    "rule": "project/one-action-version",
    "status": "incomplete",
    "set": "workflows",
    "member": "workflows/b.yml",
    "reason_contains": "has no version"
  }
}
```

Run `omnicaliber plugin test-suite examples/file-sets/rules.cases.json` from the repository root.
The case passes and shows the error. Replace `broken` with `checkout@v5`. The case now fails.
A different set, cause or second error also fails the case.

List all remaining findings in `expect`. You can add `"severity": "error"` to a finding.
A warning at the same location then fails the test.
If the comparison withholds findings, the command shows the count.
For one document, use the [worker failure assertion](/reference/command-line/#test-a-worker-failure).
Omit `fixed` when you use `stop`.

#### When every file loads

Use the suite from the same checkout. Find `keep a mismatch beside a version range`.
Both manifests load, but the worker cannot compare a TypeScript range with an exact version.
Omit both `set` and `member` to require an error from comparison.

```json
{
  "stop": {
    "rule": "project/align-browser-tools",
    "status": "incomplete",
    "reason_contains": "Cannot compare typescript"
  }
}
```

Keep the Playwright mismatch in `expect`. Replace `^7.0.1` with `7.0.1` and rerun the suite.
The mismatch remains, but the stop assertion fails. The same error during collection would also fail this assertion.

### Share a file between cases

Use the matching Python worker from the checkout.
In `files`, replace an entry's `text` with `"fixture": "actions.ts"`.
The suite reads that file from its own directory.
Keep `path` relative to the configuration.
[Run one case and preview its input](/reference/command-line/#find-a-case-and-inspect-declarations).

For an object, iterate over `declaration.parts[0].children` after you check the root kind.
Use `member.declaration_fact(part.key_evidence, part.key)` for a static key.
For a computed key, use `part.computed_key_evidence`.
Report `Incomplete` if a spread or unknown name prevents the comparison.

## Read large documents faster

The CLI and the worker exchange JSON by default. With MessagePack, a worker reads a
large document in less time. The rule does not change.

1. Install the worker package with its `msgpack` extra:

   ```sh
   python -m pip install "omnicaliber-worker[msgpack]==0.24.0"
   ```

   If you run a single file with uv, change the dependency in the script
   instead. Use the same version as before.

   ```python
   # dependencies = ["omnicaliber-worker[msgpack]==0.24.0"]
   ```

2. Add `encoding` to the manifest in `project.json`. Keep your existing
   `command` if you use uv.

   <!-- example: examples/docs/python-worker/project-msgpack.json -->

   ```json
   {
     "protocol": 2,
     "id": "project",
     "version": "1.0.0",
     "encoding": "msgpack",
     "command": ["python3", "./no_todo.py"],
     "rules": {
       "no-todo": {
         "guidance": "Resolve unfinished work and remove the TODO marker from prose.",
         "requires": ["prose"],
         "options_schema": {
           "type": "object",
           "additionalProperties": false
         }
       }
     }
   }
   ```

Rules that read many facts are also faster with MessagePack.

The [plugin examples](https://github.com/omnicaliber/omnicaliber/blob/main/examples/plugins/README.md)
show rule options, fixes, and rules over structured data.
