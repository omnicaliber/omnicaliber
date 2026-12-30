---
documentation-type: how-to
title: Create a rule plugin with Cookiecutter
description: Create a command worker or a sandboxed WebAssembly rule and test it with OmniCaliber.
---

[Install the command-line interface (CLI)](/how-to/install/) and [uv](https://docs.astral.sh/uv/).
You also need Git and the tools for your language.
The templates require Cookiecutter 2.6.0 or later. The examples use CLI 0.22.0.

## Create the project

Run one command in the parent directory of your new project.
[Cookiecutter](https://cookiecutter.readthedocs.io/) gets the template from the public repository on `main`.

### Python

Use Python 3.14 or later.

```sh
uvx cookiecutter gh:omnicaliber/omnicaliber --directory templates/python-plugin
```

### TypeScript

Use Node.js 24.12 or later and npm.

```sh
uvx cookiecutter gh:omnicaliber/omnicaliber --directory templates/typescript-plugin
```

### Rust command worker

Install Rust and Cargo.

```sh
uvx cookiecutter gh:omnicaliber/omnicaliber --directory templates/rust-plugin
```

### Rust WebAssembly component

Use rustup and Python 3.11 or later. The CLI runs this rule in the WebAssembly sandbox.
The component has no access to files, the network or environment variables.

```sh
uvx cookiecutter gh:omnicaliber/omnicaliber --directory templates/rust-wasm-plugin
```

## Test the rule

1. Accept the default name `review` or enter a name for your plugin.
   Cookiecutter adds the prefix `omnicaliber-`.

2. Open the project directory. For the default name, run `cd omnicaliber-review`.

3. For WebAssembly, follow [Test the component](#test-the-component).
   For a command worker, follow [Test the command worker](#test-the-command-worker).

### Test the component

1. Build the component in the project directory.
   The Python script writes the manifest with the digest of the build.

   ```sh
   cargo build --target wasm32-wasip2
   python3 package.py
   ```

2. Run the local component on each example.
   If you use a host policy, it must [permit local builds](/how-to/sandboxed-plugin/#test-a-local-build).

   ```sh
   omnicaliber plugin test-component target/dist/manifest.json -- fixtures/clean.md
   omnicaliber plugin test-component target/dist/manifest.json -- fixtures/violation.md
   ```

The CLI identifies the local build as unverified.
The first command exits 0. The second reports two findings and exits 1.
After you change `src/lib.rs`, repeat both steps.

### Test the command worker

1. Follow the instructions in `README.md` to prepare the worker.
   For TypeScript, link the package from a local clone of
   [OmniCaliber](https://github.com/omnicaliber/omnicaliber) at the tag for your CLI.

2. Review the command in `plugin.json`. The CLI runs it with your permissions.

3. Run the cases from the project directory.

   ```sh
   omnicaliber plugin test-suite rule.cases.json
   ```

Both cases should pass. The rule ignores `TODO` in inline code.
It reports both occurrences in the prose example.

Edit the worker and the cases together. The manifest in `plugin.json` declares the rule.
The configuration in `omnicaliber.json` enables it.
