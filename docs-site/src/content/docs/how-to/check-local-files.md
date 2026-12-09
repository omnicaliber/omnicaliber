---
documentation-type: how-to
title: Check a local file
description: Build the CLI and check a file on your computer.
---

Access to the private repository is necessary. Git and Rust with rustup are
also necessary.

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
   cargo build --release --bin omnicaliber
   ```

## Check the file

1. Replace `document.md` with the path to your file. Then run this command.

   ```sh
   ./target/release/omnicaliber document.md
   ```

2. Read the findings and errors.

3. If a check fails, correct the cause before you use its result.

The CLI uses the configuration in the current directory. The repository has its
own configuration.

To use a different configuration, refer to
[Select rules for a file](/omnicaliber/docs/how-to/configure-rules/).
