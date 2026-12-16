---
documentation-type: how-to
title: Build the CLI from source
description: Compile the command-line interface and put it on your PATH.
---

Build from source to try an unreleased feature on `main` or change the code.
You can also build the CLI if no release supports your computer.
Otherwise,
[install a release](/omnicaliber/how-to/install/) of the command-line
interface, or CLI.

These tools are necessary:

- Git.
- Rust with [rustup](https://rustup.rs/).
- A C compiler. On macOS, install the Xcode Command Line Tools. On Linux, install
  GCC or Clang. On Windows, install the Visual Studio C++ Build Tools.

## Build the program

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

4. Build the CLI and install it:

   ```sh
   cargo install --locked --path omnicaliber-cli
   ```

   Cargo puts the program in `~/.cargo/bin`. On Windows, the directory is
   `%USERPROFILE%\.cargo\bin`.

If you change the source, do step 4 again.

## Make sure that the CLI starts

Run this command:

```sh
omnicaliber --version
```

The result must show a version number. If you also installed a release, the
terminal uses the program that is first on your `PATH`.

The rustup installer usually puts the Cargo directory on your `PATH`. If the
terminal cannot find the program, add the directory:

- On Linux or macOS, run this command. For Bash, use `~/.bashrc`:

  ```sh
  echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> ~/.zshrc
  ```

- On Windows, run these commands in PowerShell:

  ```powershell
  $path = [Environment]::GetEnvironmentVariable("Path", "User")
  [Environment]::SetEnvironmentVariable("Path", "$path;$env:USERPROFILE\.cargo\bin", "User")
  ```

Then open a new terminal and run `omnicaliber --version` again.

When the CLI starts, [check a local file](/omnicaliber/how-to/check-local-files/).
