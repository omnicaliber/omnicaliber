---
documentation-type: how-to
title: Install the CLI
description: Download a release of the command-line interface and make sure that it is complete.
---

Install the command-line interface (CLI) with uv or download an archive. Neither method requires Rust.

The [releases page](https://github.com/omnicaliber/omnicaliber/releases)
lists the available versions. If the page is empty or has no archive for your computer,
[build the CLI from source](/how-to/build-cli/).

## Choose a target

Find the target for your computer in the archive name:

- Linux on x86-64: `x86_64-unknown-linux-gnu`
- Linux on ARM64: `aarch64-unknown-linux-gnu`
- macOS 11 or later on Apple silicon: `aarch64-apple-darwin`
- Windows on x86-64: `x86_64-pc-windows-msvc`

The Linux programs use glibc 2.28 or later. Debian 10, Ubuntu 20.04, and Red Hat
Enterprise Linux 8 have it. Alpine Linux does not. There is no archive for Mac
computers with Intel processors.

## Select a version

OmniCaliber is alpha software. Its versions have the form `0.MINOR.PATCH`, and
GitHub shows each release as a prerelease:

- A new minor version, such as `0.2.0`, can break your configuration, scripts,
  or plugins. It can also change the default rules. Read the
  [release notes on GitHub](https://github.com/omnicaliber/omnicaliber/releases) first.
- A new patch version, such as `0.1.1`, has corrections and additions. A
  corrected rule can give different findings.

A version that ends in `-rc.1` or a higher number is a test build of the next
release. Use it only to test that release.

For [Python rules](/how-to/python-rule/), install `omnicaliber-worker` from PyPI.
Select the version that matches your CLI. The worker package does not install the CLI.
The native Python and npm packages use the same version number and require a source build.
The Obsidian plugin has its own version number.

Use an exact version in continuous integration, or CI. The GitHub address
`releases/latest` does not include prereleases.

## Install with uv

If you have [uv](https://docs.astral.sh/uv/), one command installs the CLI on each
of these targets. Git, Python 3.10 or later, and access to GitHub and PyPI are
necessary. Replace `VERSION` with a
version from the
[list of tags](https://github.com/omnicaliber/omnicaliber-pre-commit/tags):

```sh
uv tool install git+https://github.com/omnicaliber/omnicaliber-pre-commit@vVERSION
```

The command downloads the archive and compares it with a SHA-256 hash. If your
terminal does not find `omnicaliber`, run `uv tool update-shell` and open a new
terminal. Then [make sure that the CLI starts](#make-sure-that-the-cli-starts).

## Install on Linux or macOS

1. Set the version and the target. Replace `VERSION` with a version from the
   releases page, without the `v`:

   ```sh
   version=VERSION
   target=x86_64-unknown-linux-gnu
   ```

2. Download the archive and the checksums:

   ```sh
   url="https://github.com/omnicaliber/omnicaliber/releases/download/v$version"
   curl -fLO "$url/omnicaliber-$version-$target.tar.gz"
   curl -fLO "$url/SHA256SUMS"
   ```

3. Compare the archive with its checksum:

   ```sh
   shasum -a 256 --check --ignore-missing SHA256SUMS
   ```

   The result must be `OK`. If it is not, delete the archive and download it
   again. If `shasum` is not available, use `sha256sum` without `-a 256`.

4. Extract the program and move it to `~/.local/bin`:

   ```sh
   tar -xzf "omnicaliber-$version-$target.tar.gz"
   mkdir -p ~/.local/bin
   mv "omnicaliber-$version-$target/omnicaliber" ~/.local/bin/
   ```

5. Make sure that the directory is on your `PATH`. macOS does not include it.
   For zsh, run this command. For Bash, use `~/.bashrc`:

   ```sh
   echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc
   ```

6. Open a new terminal.

## Install on Windows

1. Download the archive and the checksums in PowerShell. Replace `VERSION` with a
   version from the releases page, without the `v`:

   ```powershell
   $version = "VERSION"
   $name = "omnicaliber-$version-x86_64-pc-windows-msvc"
   $url = "https://github.com/omnicaliber/omnicaliber/releases/download/v$version"
   Invoke-WebRequest -UseBasicParsing "$url/$name.zip" -OutFile "$name.zip"
   Invoke-WebRequest -UseBasicParsing "$url/SHA256SUMS" -OutFile SHA256SUMS
   ```

2. Compare the archive with its checksum:

   ```powershell
   $hash = (Get-FileHash "$name.zip").Hash.ToLower()
   Select-String -Path SHA256SUMS -Pattern "$hash  $name.zip" -SimpleMatch -Quiet
   ```

   The result must be `True`.

3. Extract the program and move it to a directory for your programs:

   ```powershell
   Expand-Archive "$name.zip" -DestinationPath .
   $bin = "$env:LOCALAPPDATA\Programs\omnicaliber"
   New-Item -ItemType Directory -Force $bin
   Move-Item -Force "$name\omnicaliber.exe" $bin
   ```

4. Add that directory to your `PATH`:

   ```powershell
   $path = [Environment]::GetEnvironmentVariable("Path", "User")
   [Environment]::SetEnvironmentVariable("Path", "$path;$bin", "User")
   ```

5. Open a new terminal.

## Make sure that the CLI starts

Run this command:

```sh
omnicaliber --version
```

The result must show the version that you downloaded.

The checksum shows that the download is complete. It does not show who made the
archive, because the two files come from the same release.

The programs do not have an Apple or Microsoft signature. If you download the
archive with a browser, macOS can prevent the program from starting. `curl` does
not cause this problem. If you trust the download, remove the mark that the
browser added:

```sh
xattr -d com.apple.quarantine ~/.local/bin/omnicaliber
```

Windows SmartScreen can also show a warning for a program without a signature.

## Check a file

The CLI saves extracted text by default.
Before you check private files, [review the cache settings](/reference/configuration/#cache-settings).
[Check a local file](/how-to/check-local-files/) shows how to
do the first check.

## Try a policy pack

Use this pack for architecture decision records (ADRs) such as
`docs/decisions/0001-storage.md`. From the repository root, examine the
settings and run a check without changing project files.

```sh
omnicaliber pack list
omnicaliber pack inspect adr@1
omnicaliber pack try adr@1
```

The pack checks link labels, replacement identifiers and section headings.
For records in `doc/adr`, add `--records doc/adr` to each command after
`list`. To change the required headings, add one `--section` option for
each heading. Exit code 1 indicates findings. Exit code 2 indicates
a problem such as missing records.

Only bundled `adr@1` accepts `--records` and `--section`.
Omit `--approve` and `--tag` for this pack.
To save the default settings, run these commands.

```sh
omnicaliber pack init adr@1
omnicaliber check '**/*.md' 'docs/decisions/[0-9][0-9][0-9][0-9]-*.md'
```

If you changed the settings, use the same options with `init`.
Use both file patterns from `inspect` with `check`.
The CLI keeps existing files and reports a conflict.
Review and commit `omnicaliber.json` and `omnicaliber-project.json`.
Use the same CLI version in continuous integration.

### Preview the rules as text

For records in `decisions` with a `Decision Outcome` heading, run this command.

```sh
omnicaliber pack try adr@1 --records decisions --section "Decision Outcome" --text
```

Check the coverage for `omnicaliber/required-sections`.
For a missing section, open the reported file and check the heading level and spelling.
Correct the file or the section name and repeat the command.
If the preview is incomplete, check the records directory before you save the pack.

Replace `--text` with `--summary` to see the selected excerpts.
See the [preview reference](/reference/command-line/#read-a-compact-preview) for the output formats.

## Try a local pack

Install jq. From the OmniCaliber source directory, run this example with the debug build.

```sh
PATH="$PWD/target/debug:$PATH" bash examples/presets/try-pack.sh
```

The example finds a missing heading in a temporary directory.
It adds the heading and checks the file again.
For your own file, inspect the rules and file patterns offline.

```sh
omnicaliber pack inspect ./team.json
```

Set `DIGEST` to the reviewed `source.sha256` value.
Local files and GitHub releases both use the publisher's settings.
For both sources, `--approve` is optional for `inspect` and `try` and required for `init`.
Use it to check that the policy still matches the bytes you reviewed.

```sh
omnicaliber pack try ./team.json --approve "$DIGEST"
omnicaliber pack init ./team.json --approve "$DIGEST"
```

## Use a pack from GitHub

Ask the publisher for a repository with an `omnicaliber.pack.json` release asset.
Set `REPO` to its GitHub address and `TAG` to the release tag.
Only GitHub accepts `--tag`. Omit it to use the latest stable release.
A tag selects a release. The digest detects changes to the policy file.

```sh
omnicaliber pack inspect "$REPO" --tag "$TAG"
```

Review the rules and file patterns. Set `DIGEST` to the value of `source.sha256` in the report.

```sh
omnicaliber pack try "$REPO" --tag "$TAG" --approve "$DIGEST"
omnicaliber pack init "$REPO" --tag "$TAG" --approve "$DIGEST"
```

For GitHub releases, `--approve` is optional for inspection and trial. Initialization requires it.
Approval applies only to the policy file. Review executable plugins separately with `plugin add`.

For either source, review and commit the files that `init` creates.
It refuses to overwrite existing configuration.
Run `omnicaliber check` offline with the file patterns from `inspect`.
