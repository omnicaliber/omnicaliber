# OmniCaliber

> [!WARNING]
> OmniCaliber is alpha software. Some features are not hardened yet, and
> commands, configuration, APIs, and plugin protocols can change in breaking ways
> between revisions.

OmniCaliber checks documents with deterministic checks and optional model checks.
This mirror contains the Rust core and CLI, Python and JavaScript
bindings, browser bindings, example rules, and developer documentation.

Open the [documentation](https://www.omnicaliber.com/) and
select **Browser playground** to try OmniCaliber without installing it.

## Give feedback

Which checks did you keep? If you stopped during setup, where did you stop?
Send a short report to [feedback@omnicaliber.com](mailto:feedback@omnicaliber.com)
or [open a public issue on GitHub](https://github.com/omnicaliber/omnicaliber/issues/new).
See [an example report](docs-site/src/content/docs/how-to/give-feedback.md).
For security problems, follow the [security policy](SECURITY.md).

## Install

Download a prebuilt CLI from the [releases page](https://github.com/omnicaliber/omnicaliber/releases).
The [installation guide](docs-site/src/content/docs/how-to/install.md) covers
supported platforms, checksums, and what a version number promises. To run
OmniCaliber before each commit, use the
[pre-commit hook](docs-site/src/content/docs/how-to/pre-commit.md), which installs the CLI.

## Keep local caches out of Git

CLI 0.14.0 writes a `.gitignore` file inside the default cache directory
if the file does not exist. For CLI 0.12.0 and earlier, add this line to the
`.gitignore` file at the repository root.

```gitignore
.omnicaliber-cache/
```

The pattern covers the default cache in the root and in subdirectories.
If you set `--cache-dir` or `OMNICALIBER_CACHE_DIR` to another directory
inside the repository, ignore that path too. See the
[local check guide](docs-site/src/content/docs/how-to/check-local-files.md).

## Write a Python rule

A tag can appear before the packages.
Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
For ordinary releases, use the verified installer and worker versions together.
Keep the previous pair while verification is pending.
Release candidates have no installer tag. Keep the previous verified hook for those builds.

Install the CLI and Python 3.14 or later. For CLI 0.24.0, run this command
in the virtual environment of your project.

```sh
python -m pip install "omnicaliber-worker==0.24.0"
```

The [Python worker](https://pypi.org/project/omnicaliber-worker/) runs rules
for the CLI without a Rust build. [Write a rule in Python](docs-site/src/content/docs/how-to/python-rule.md)
shows how to configure and test the rule.

## Check remote content and proposals

Use CLI 0.24.0 and the examples in this repository.

- [Check remote content](docs-site/src/content/docs/how-to/remote-content.md) from GitHub, Notion or a website sitemap. Save the files to compare policies on the same content.
- [Check a proposal against a contract](docs-site/src/content/docs/reference/command-line.md#check-a-proposal-against-a-contract). Estimate the cost of selecting sentences before you send text to OpenRouter.

## Add skills to your agent

Install the CLI for skills that run OmniCaliber.
The [history skill](skills/omnicaliber-history/SKILL.md)
finds repeated corrections. The [policy skill](skills/omnicaliber-policy/SKILL.md)
checks existing tools first. The [audit skill](skills/omnicaliber-policy-audit/SKILL.md)
ranks instructions by the harm a mistake could cause and estimates the work to enforce each one.
The [coverage skill](skills/omnicaliber-coverage/SKILL.md) compares what you
publish with what you check and ranks missing sources using existing records alone.
Use the [regression skill](skills/omnicaliber-regression/SKILL.md) to turn
a finding into a test and a closely related example that should pass.
Use the [calibration skill](skills/omnicaliber-calibrate/SKILL.md) to compare
glossary thresholds and batch sizes on your own documents.

With Git and Node.js installed, run this command in your project.

```sh
npx skills add omnicaliber/omnicaliber --project --agent codex --skill 'omnicaliber-*'
```

The [agent guide](docs-site/src/content/docs/how-to/agent-skills.md)
shows how to select one skill, use another agent, check for updates,
restore project skills and remove a skill.

Start a new Codex session in your project. Try this request to check existing rules.

> $omnicaliber-policy-audit Audit our billing and support guides.
> Rank instructions by business impact. Show XS to XL effort, recurring costs
> and easy wins. Check for conflicting rules. Leave the files unchanged.

To find recurring mistakes, try this request.

> $omnicaliber-history Inspect the last 100 commits for recurring fixes to our
> guides. Use Git alone. Implement and test well-supported checks locally.
> Show me the evidence and exceptions.

If you have GitHub access, ask it to include related PR reviews. The
[worked example](skills/omnicaliber-history/SKILL.md#example-from-a-billing-guide)
shows why a billing correction should leave support pages alone. If you
already know the requirement, go straight to the policy skill.

> $omnicaliber-policy Use "invoice" in billing pages. Support can use "ticket".
> Test the correction and the exception. Try the check on our documents and
> recommend when to block a change.

See the [trial](skills/omnicaliber-policy/trial.md) for a Python worker and a baseline example.
To require explicit review of exceptions, use the [local approval gate](scripts/approvals/README.md)
with a separate JSON file in Git.

## Build and test

Install the Rust toolchain specified in `rust-toolchain.toml`, Node.js, and uv.
Run these commands from the repository root:

```sh
cargo test --locked --workspace
uv build --config-setting=build-args="--profile dev"
python3 scripts/build_worker.py
uv sync --locked
uv run --locked --with dist/worker/*.whl python -m unittest discover -s python/tests -v
npm --prefix javascript ci
npm --prefix javascript run build
npm --prefix javascript test
npm --prefix docs-site ci
npm --prefix docs-site run build
```

See the [documentation source](docs-site/src/content/docs/index.md) and
[plugin examples](examples/plugins/README.md) for usage instructions.
Checks that call a model require separate configuration and can incur charges.
Ordinary local tests do not require model credentials.

For rule changes, run `bash tools/rule-codegen/generate.sh`, then
`bash tools/rule-codegen/generate.sh --check`. Commit the generated registrations,
schemas, catalogs, and [rule reference](docs-site/src/content/docs/reference/rules.md) with your changes.
See the [rule authoring guide](tools/rule-codegen/README.md).

## Contributions

Open a pull request against this mirror. Maintainers import the change into the
authoritative development repository, test it, and merge it there. An export
then brings the accepted change back here with contributor attribution.
Maintainers link the mirror pull request to that exported commit.
Do not merge contributions directly into this mirror.

Every commit needs a Developer Certificate of Origin sign-off (`git commit -s`).
See the [contribution guide](CONTRIBUTING.md) for details.

The mirror omits internal planning documents. Its ordinary development commands
must work without access to those documents or the development repository.

## License

OmniCaliber is licensed under the [Apache License, Version 2.0](LICENSE).
See [NOTICE](NOTICE) for copyright information.
