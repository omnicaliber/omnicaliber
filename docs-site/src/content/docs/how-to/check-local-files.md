---
documentation-type: how-to
title: Check a local file
description: Build the CLI and check a file on your computer.
---

Git and Rust with rustup are necessary. To use a release without a build, refer to
[Install the CLI](/omnicaliber/docs/how-to/install/).

## Build the CLI

1. Clone the repository:

   ```sh
   git clone https://github.com/omnicaliber/omnicaliber.git
   ```

2. Open its directory:

   ```sh
   cd omnicaliber
   ```

3. Install the toolchain from `rust-toolchain.toml`:

   ```sh
   rustup show
   ```

4. Build the command-line interface, or CLI:

   ```sh
   cargo build --release -p omnicaliber-cli
   ```

## Check the file

1. Replace `document.md` with the path to your file. Then run this command.

   ```sh
   ./target/release/omnicaliber document.md
   ```

2. Read the findings and errors.

3. If a check fails, correct the cause before you use its result.

## Check a file with an unusual extension

The CLI uses the extension to select a format. If it does not know the extension,
or if the file has no extension, the check of that file fails.

To select the format, use `--format`. It applies to all the files in the command.

- For a file that contains Markdown:

  ```sh
  ./target/release/omnicaliber --format markdown page.mdx
  ```

- For all other text:

  ```sh
  ./target/release/omnicaliber --format text paper.tex
  ```

  The CLI then checks all the text in the file, which includes markup and code.

## Use a different configuration

The CLI uses the nearest configuration in the current directory or its parents. The repository has its
own configuration.

To use a different configuration, refer to
[Select rules for a file](/omnicaliber/docs/how-to/configure-rules/).
