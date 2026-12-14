---
documentation-type: how-to
title: Check a local file
description: Check a file on your computer and read the result.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`.

## Check the file

1. Open a terminal in the directory that contains your file. If you do not have
   a file, make `document.md` with this text:

   ```markdown
   # Release notes

   The new version is ready — download it.
   ```

2. Run this command. If your file has a different name, replace `document.md`:

   ```sh
   omnicaliber document.md
   ```

3. Read the findings and errors. With the default rules, the example file gives
   this warning:

   ```text
   document.md:3:26: warning: omnicaliber/no-em-dash: Avoid em dashes in prose; use a comma, colon, or parentheses.
     "—"
   ```

The CLI uses the configuration file of your project if there is one. The result
can then be different.
[Configuration](/omnicaliber/docs/reference/configuration/#file-selection)
gives the directories that the CLI examines. If there is no configuration file,
the CLI uses its default rules and writes a message.

## Read the exit code

The exit code gives the result of the command to scripts and other programs. The
example file gives exit code 0, because warnings alone do not cause exit code 1.
[Exit codes](/omnicaliber/docs/reference/command-line/#exit-codes)
gives the meaning of each code.

To show the exit code, run this command immediately after the check. In
PowerShell, use `$LASTEXITCODE`:

```sh
echo $?
```

If the exit code is 2, the result can be incomplete. Correct the cause before you
use the result. The CLI can also show findings from the checks that completed.

## Check a file with an unusual extension

The CLI uses the extension to select a format. If it does not know the extension,
or if the file has no extension, the check of that file fails.

To select the format, write the name of the file and use `--format`. The format
applies to all the files in the command.

- For a file that contains Markdown:

  ```sh
  omnicaliber --format markdown page.mkdn
  ```

- For all other text:

  ```sh
  omnicaliber --format text paper.tex
  ```

  The CLI then checks all the text in the file, which includes markup and code.

`--format` does not add files from a directory. If the command contains a directory,
the CLI ignores the files in it that have an unknown extension. Thus, the CLI does
not send a file such as `.env` to a model by accident.

## Select the rules

To use different rules, refer to
[Select rules for a file](/omnicaliber/docs/how-to/configure-rules/).
