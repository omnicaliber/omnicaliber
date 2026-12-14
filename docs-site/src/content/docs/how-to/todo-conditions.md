---
documentation-type: how-to
title: Find TODO comments that you can do now
description: Find TODO comments with a date that is past or a GitHub issue that is closed.
---

The command-line interface, or CLI, is necessary for this procedure.
[Install the CLI](/omnicaliber/docs/how-to/install/) shows how to put
the `omnicaliber` program on your `PATH`. The issue check sends
requests to the GitHub API.

The rules read `TODO`, `FIXME`, and `HACK` comments in Rust, JavaScript,
TypeScript, TSX, Python, YAML, and TOML files.
They also read HTML comments in Markdown files and `{/* */}` comments in MDX files. They do not read strings or
Markdown text outside comments.

## Write the condition in the comment

1. To give a TODO a due date, put the date in parentheses after `TODO`:

   ```markdown
   <!-- TODO(2026-01-15): remove the beta warning. -->
   ```

2. To make a TODO wait for a GitHub issue, put the owner, the repository, and
   the issue number in parentheses:

   ```markdown
   <!-- TODO(golang/go#43651): use generics. -->
   ```

   A full GitHub issue or pull request URL in the comment text also works.

## Check the comments

1. Make `todo-rules.json` with this configuration:

   ```json
   {
     "rules": {
       "omnicaliber/todo-date": { "enabled": true },
       "omnicaliber/todo-issue": { "enabled": true }
     }
   }
   ```

2. Optional: to check private repositories or get a higher rate limit, set the
   `GITHUB_TOKEN` environment variable to a GitHub token.

3. Replace `notes.md` with the path to your file. Then run this command.
   To check all the files in a directory, write the name of the directory. This
   includes code files and hidden files, but not files that Git ignores.

   ```sh
   omnicaliber --config todo-rules.json notes.md
   ```

4. Read the warnings. A past date and a completed issue each give a warning.
   This example uses this `notes.md` file:

   ```markdown
   # Release notes

   <!-- TODO(2026-01-15): remove the beta warning. -->
   <!-- TODO(golang/go#43651): use generics. -->
   ```

   The command gives these warnings:

   ```text
   notes.md:3:6: warning: omnicaliber/todo-date: This TODO was due on 2026-01-15 and it is now 2026-12-11; do it or set a new date.
     "TODO(2026-01-15): remove the beta warning."
   notes.md:4:6: warning: omnicaliber/todo-issue: golang/go#43651 was closed as completed (GitHub, observed 2026-12-11); the blocker is resolved, so this TODO is ready to do.
     "TODO(golang/go#43651): use generics."
   ```

Each warning identifies a TODO that you can do now, or a TODO that you must
examine again. An issue that is closed as not planned gives a different warning.
An open issue gives no warning.

If GitHub does not supply the issue state, the rule does not check that TODO.
Network failures, rate limits, and issues that the token cannot see cause this
result. The run then shows an execution failure. The result is not a pass. The
CLI keeps issue states for 24 hours. Use `--no-cache` to get the current states.

The [rules reference](/omnicaliber/docs/reference/rules/) describes
`omnicaliber/todo-world-claim`. That rule checks TODO conditions about the world,
for example browser support. It uses a model provider and a web-grounded verifier.
