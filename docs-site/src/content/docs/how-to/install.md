---
documentation-type: how-to
title: Install the CLI
description: Download a release of the command-line interface and make sure that it is complete.
---

The command-line interface, or CLI, is one program. Rust is not necessary to
install it.

The [releases page](https://github.com/omnicaliber/omnicaliber/releases)
lists the available versions. If the page is empty or has no archive for your computer,
[build the CLI from source](/how-to/build-cli/).

Each archive name contains a target. Find the target for your computer:

- Linux on x86-64: `x86_64-unknown-linux-gnu`
- Linux on ARM64: `aarch64-unknown-linux-gnu`
- macOS 11 or later on Apple silicon: `aarch64-apple-darwin`
- Windows on x86-64: `x86_64-pc-windows-msvc`

The Linux programs use glibc 2.28 or later. Debian 10, Ubuntu 20.04, and Red Hat
Enterprise Linux 8 have it. Alpine Linux does not. There is no archive for Mac
computers with Intel processors.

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

## Check a file

The CLI saves extracted text by default.
Before you check private files, [review the cache settings](/reference/configuration/#cache-settings).
[Check a local file](/how-to/check-local-files/) shows how to
do the first check.
