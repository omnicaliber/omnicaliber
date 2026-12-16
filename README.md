# OmniCaliber

> [!WARNING]
> OmniCaliber is alpha software. Some features are not hardened yet, and
> commands, configuration, APIs, and plugin protocols can change in breaking ways
> between revisions.

OmniCaliber checks documents with deterministic checks and optional model checks.
This mirror contains the Rust core and CLI, Python and JavaScript
bindings, browser bindings, example rules, and developer documentation.

Open the [documentation](https://omnicaliber.github.io/omnicaliber/) and
select **Browser playground** to try OmniCaliber without installing it.

## Install

Download a prebuilt CLI from the [releases page](https://github.com/omnicaliber/omnicaliber/releases).
The [installation guide](docs-site/src/content/docs/how-to/install.md) covers
supported platforms, checksums, and what a version number promises. To run
OmniCaliber before each commit, use the
[pre-commit hook](docs-site/src/content/docs/how-to/pre-commit.md), which installs the CLI.

## Build and test

Install the Rust toolchain specified in `rust-toolchain.toml`, Node.js, and uv.
Run these commands from the repository root:

```sh
cargo test --locked --workspace
uv build --config-setting=build-args="--profile dev"
uv sync --locked
uv run --locked python -m unittest discover -s python/tests -v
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
