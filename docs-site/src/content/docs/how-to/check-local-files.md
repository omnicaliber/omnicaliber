---
documentation-type: how-to
title: Check a local file
description: Check a file on your computer and read the result.
---

Use the command-line interface (CLI) to check a file for punctuation errors.
[Install the CLI](/how-to/install/) if `omnicaliber` is missing from your `PATH`.

The CLI can save readable text in `.omnicaliber-cache/views`.
Use `--no-cache` to prevent this. With CLI 0.12.0 or earlier,
[exclude the cache from Git](#keep-the-cache-out-of-git) before you start.

## Check the file

1. Open a terminal in the directory that contains your file. If you do not have
   a file, make `document.md` with this text:

   ```markdown
   # Release notes

   The new version is ready — download it.
   ```

2. Save this example in `punctuation.json`.

   ```json
   { "rules": { "omnicaliber/no-em-dash": {} } }
   ```

3. Run this command. If your file has a different name, replace `document.md`:

   ```sh
   omnicaliber check --config punctuation.json document.md
   ```

4. Read the findings and errors. With this configuration, the example file gives
   this warning:

   ```text
   document.md:3:26: warning: omnicaliber/no-em-dash: Avoid em dashes in prose; use a comma, colon, or parentheses.
     "—"
   ```

Without `--config`, the CLI uses the configuration file of your project if there is one. The result
can then be different.
[Configuration](/reference/configuration/#file-selection)
gives the directories that the CLI examines. If there is no configuration file,
the CLI uses its default rules and writes a message.

## Read the exit code

The exit code gives the result of the command to scripts and other programs. The
example file gives exit code 0, because warnings alone do not cause exit code 1.
[Exit codes](/reference/command-line/#exit-codes)
gives the meaning of each code.

In PowerShell, read `$LASTEXITCODE` immediately after the check.
In Bash, run this command immediately after the check:

```sh
echo $?
```

If the exit code is 2, the result can be incomplete. Correct the cause before you
use the result. The CLI can also show findings from the checks that completed.

## Check local reuse

Run the check twice from the same directory. Keep the file unchanged.

```sh
omnicaliber check --verbose document.md
omnicaliber check --verbose document.md
```

Look for a hit in the second `View cache` message.
The CLI can reuse the extracted text and still report the same warning.
A view hit does not tell you if the CLI reused a model decision.
See [cache settings](/reference/configuration/#cache-settings) for storage locations and time limits.

## Check a file with an unusual extension

The CLI uses the extension to select a format. If it does not know the extension,
or if the file has no extension, the check of that file fails.

To select the format, write the name of the file and use `--format`. The format
applies to all the files in the command.

- For a file that contains Markdown:

  ```sh
  omnicaliber check --format markdown page.mkdn
  ```

- For all other text:

  ```sh
  omnicaliber check --format text paper.tex
  ```

  The CLI then checks all the text in the file, which includes markup and code.

`--format` does not add files from a directory. If the command contains a directory,
the CLI ignores the files in it that have an unknown extension. Thus, the CLI does
not send a file such as `.env` to a model by accident.

## Select the rules

To use different rules, refer to
[Select rules for a file](/how-to/configure-rules/).

## Keep the cache out of Git

For CLI 0.12.0 and earlier, add this line to the `.gitignore` file at the repository root.

```text
.omnicaliber-cache/
```

The pattern matches cache directories at any depth because it has no leading slash.
Git continues to track files that you committed earlier.

CLI 0.13.0 writes `.omnicaliber-cache/.gitignore` if the file does not exist.
The rules exclude the files that the CLI writes to the cache.

Use `omnicaliber check --no-cache document.md` to skip both saved views and model decisions.
A provider can charge for the same request again.
See [how to check cache reuse](/how-to/pangram/#verify-reuse-after-a-markup-change).

If you set `--cache-dir` or `OMNICALIBER_CACHE_DIR`, check the location of the new directory.
If it is inside your repository, add its path to `.gitignore`.
For example, use `/build/lint-cache/` for `--cache-dir build/lint-cache` when you run the CLI from the repository root.
