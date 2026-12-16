---
documentation-type: how-to
title: Install a sandboxed plugin
description: Check a GitHub release, select the plugin functions and use the same files in CI.
---

[Build the CLI from main](/omnicaliber/how-to/build-cli/).
Version 0.5.0 cannot load WebAssembly plugins.
Install the GitHub CLI with support for `gh attestation verify`.

The publisher must supply `manifest.json` and `guest.wasm` in one GitHub release.
Both files need attestations from the same release workflow.
The workflow must run on a GitHub-hosted runner for the release tag.
The CLI checks the repository, tag and workflow for each file.

## Set the host policy

1. Save this example as `$HOME/notes-policy.json` outside the project.

   ```json
   {
     "repository": "example/notes",
     "workflow": "example/notes/.github/workflows/release.yml",
     "cache": "/path/to/private/omnicaliber-plugins",
     "minimum_release_age_seconds": 604800,
     "sandbox_only": true,
     "allow_development": false
   }
   ```

2. Replace `example/notes` in both fields with the repository you trust.
   Set the workflow path to the file that signs the release.

3. Set `cache` to an absolute path outside the project.
   Give only the host account access to this directory.

4. Run this command in your shell.

   ```sh
   export OMNICALIBER_PLUGIN_POLICY="$HOME/notes-policy.json"
   ```

The release and both files must each be at least seven days old by default.
This limit also applies when you select a tag with `--tag`.

## Select the plugin functions

1. Go to the project root. Replace the example URL and export names with those of your plugin.
   In this example, `text` reads a notes file and `avoid` checks its prose.

   ```sh
   omnicaliber plugin add https://github.com/example/notes --export avoid,text
   ```

2. Examine the proposed lock file. Check the publisher, tag, file digests and resource limits.
   Select only functions that you trust with the requested data.
   This command does not write the lock file.

3. If you accept the proposal, replace `DIGEST` with the value after `Review SHA-256`.

   ```sh
   omnicaliber plugin add https://github.com/example/notes --export avoid,text --approve DIGEST
   ```

   If the proposal changes, the command fails. Examine the new proposal before you try again.

## Check the installation

Run this command in the same directory.

```sh
omnicaliber plugin inspect
```

Make sure that `verification` is `verified` and that `grants` lists the functions you selected.
This command does not run the plugin.
Commit `omnicaliber.plugins.lock` to the project.
To change the release, use `plugin update` in place of `plugin add` in both selection commands.

## Use the same release in CI

1. Put the host policy outside the checkout on the runner.
   Set `OMNICALIBER_PLUGIN_POLICY` to its absolute path.

2. Set `lock_sha256` in that policy to the digest you accepted.
   Keep this value in the trusted CI configuration.

3. Before you disconnect the runner from the network, run these commands in the project root.

   ```sh
   omnicaliber plugin fetch --locked
   omnicaliber plugin inspect
   ```

The cache lets the CLI use the release without a new download.
The CLI checks the host policy and the cached files again during each run.
If a file changes or is missing, the checks that need the plugin fail.
The [sandbox guide](https://github.com/omnicaliber/omnicaliber/blob/main/wasm-sandbox/README.md#install-and-replay-a-release)
also gives instructions for a runner without network access.

To compile the plugin only once, check all the files in one command.
For example, use `omnicaliber first.notes second.notes` for two notes.
Each new command that runs the plugin [compiles it again](/omnicaliber/explanation/design-choices/#extension-execution).

With `sandbox_only` or `--sandbox-only`, the CLI rejects command plugins, named sources and configured executable paths.
Built-in rules can still use host services.
For an untrusted checkout, use a trusted `PATH` and remove provider credentials.

## Test a local build

On a development machine, set `allow_development` to `true` in the host policy.
Keep it disabled in CI.
Put `guest.wasm` beside `manifest.json` in `dist`. Supply a test file explicitly.

```sh
omnicaliber plugin test dist/manifest.json -- fixtures/sample.notes
```

Check the digest on standard error. The CLI identifies the local build as unverified.
It ignores project configuration and leaves the lock file and cache unchanged.
To test the build with the project settings, use
`omnicaliber --plugin-override notes-phrases=dist/manifest.json fixtures/sample.notes`.
Replace `notes-phrases` with the installed plugin ID.
The same exports and limits must apply.

To try the [sample plugin](https://github.com/omnicaliber/omnicaliber/blob/main/wasm-sandbox/README.md#test-a-local-build), use its build instructions and test file.
Expect exit code 1 and a finding for `tea` on line 2.
