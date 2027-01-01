# Check the CLI and documentation

Run these commands from the repository root with Rust, Node, Python and uv.
The checks use the checkout's CLI and the HTML that Astro builds.

```sh
export PYTHONPATH="$PWD/python:$PWD/scripts"
cargo build --locked -p omnicaliber-cli --bin omnicaliber
npm --prefix docs-site ci
npm --prefix docs-site run build
uv run --locked --only-group dev python scripts/project_checks/test_rules.py
uv run --locked --only-group dev python scripts/project_checks/report.py
```

Rebuild the site after changing a page or its navigation. The runner prepares
the command inventory and schema results under `target/project-checks` before it
runs the [worker](rules.py) with the [project policy](policy.json).

## Run a case

The [fixture script](test_rules.py) runs `omnicaliber test` on the
[policy cases](cases.json). It supplies temporary HTML, parser results and a
local decision endpoint. These fixed responses test the threshold and
coverage without paid requests. They do not measure model quality.

To isolate a case, append `--case "missing conflict"` to the fixture command.
The script also checks the runner's response to incomplete coverage and
compares evaluation identities across a source edit.

## Change one rule

The [launcher](rules.py) registers the rules. Each implementation has its
own Python file. List it and its dependencies in `implementation_files` for
that rule in the [manifest](plugin.json). The host hashes the launcher for
every rule. Changing a shared helper affects each rule that lists it.
The test suite edits a copy of the CLI design rule and checks that the option
reference rule keeps its evaluation identity.

## Try a change

In a shell block in a tutorial, change `omnicaliber check README.md` to
`omnicaliber check --old-flag README.md`. Run the checks again.
The CLI reports the example's line and the parser error. Remove the flag
and rerun the checks.

| Rule in the project checks plugin | What to correct                                                                                                                                                                                            |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cli-examples`                    | Use a command and values that Clap accepts. The worker checks shell fences and command lines in rendered help. It does not execute examples.                                                               |
| `cli-design`                      | Describe commands, long options and explicit conflicts. Use consistent units and value names. The plugin suite takes a selector where the project test takes a case name, so the policy exempts that pair. |
| `option-reference`                | Mention each public long option in the command reference. The check cannot tell if the explanation is correct.                                                                                             |
| `navigation`                      | Link each content page from the main sidebar. The home page is exempt.                                                                                                                                     |
| `fragments`                       | Point local fragment links to IDs in the built site. For generated links, inspect the page named in the finding.                                                                                           |
| `configuration`                   | Correct complete JSON policy examples against the repository schema. Manifest fragments and individual rule entries have different schemas.                                                                |

The runner reports unsupported shell expressions separately. It checks literal
commands at the start of a line. It does not expand variables or infer commands
from prose. The schema check selects JSON objects by their top-level policy
keys in any order. It reports JSON5 fences as skipped. The site checks
include Markdown and MDX. They cannot see links
that JavaScript adds after page load.

## Check tutorial outcomes

The [tutorial policy](../../tutorial-checks.json) enables the rule only for
`docs-site/src/content/docs/tutorials/*.md`. The runner lists the same pages
to verify coverage. A CSV file in that directory cannot trigger a model call.

Set `OPENROUTER_API_KEY` in the environment. This command sends the text of
each Markdown tutorial to the [configured model](../../tutorial-checks.json) on a cache
miss. It uses the [review budget](../../examples/plugins/review-budget.json5)
with a USD 0.10 limit.

```sh
uv run --locked --only-group dev python scripts/project_checks/report.py model
```

The `tutorial-outcome` rule asks whether readers can verify success.
For example, after "Run the check," tell readers which warning to expect.
A score of 0.85 or more for a missing outcome gives an advisory finding.
A lower score leaves the tutorial unflagged. Neither result proves that
the procedure works.

The CLI reuses decisions in `target/project-checks-cache`. A change to the text,
question or model requires a new decision. The run summary reports estimated
savings. The worker sends the original Markdown, including frontmatter,
links and fenced examples. Findings point to the tutorial itself.
