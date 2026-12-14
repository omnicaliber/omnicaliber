---
documentation-type: reference
title: Command line
description: The exit codes, text output, and report status of the omnicaliber command.
---

This page gives the exit codes and the output of `omnicaliber` when it checks files. It does not
include watch mode or subcommands, such as `omnicaliber mcp`. To see all the
options, use `omnicaliber --help`.

## Exit codes

| Exit code | Meaning                                                                                           |
| --------- | ------------------------------------------------------------------------------------------------- |
| 0         | There are no findings, or only warning and info findings.                                         |
| 1         | There are one or more error findings.                                                             |
| 2         | An input, option, configuration, rule, provider, or output failed, or a check gave no conclusion. |

Exit code 2 has priority over exit code 1. With exit code 2, the result can be
incomplete. The output can contain findings from the checks that completed.

These conditions also apply:

- **Interrupted run.** If Ctrl+C stops the command, the exit code is 2.
- **Low confidence.** An error finding below the confidence threshold of its rule
  does not cause exit code 1. `--show-low-confidence` shows these findings, but it
  does not change the exit code.
- **Display options.** `--quiet` and `--min-severity` do not change the exit code.
- **Fixes.** With `--fix` or `--fix-dry-run`, only error findings that remain after
  the fixes cause exit code 1. Thus `--fix-dry-run` can give exit code 0 for a file
  that has errors. It does not change the file.
- **Comparison with a baseline.** With `--baseline`, only error findings that are
  not in the baseline cause exit code 1.
- **New baseline.** With `--write-baseline`, error findings do not cause exit
  code 1. If a check fails, the exit code is 2 and the CLI does not write the file.
- **Cost estimate.** With `--plan`, the CLI does not check the files. Exit code 0
  shows only that the CLI made the estimate.
- **Excluded files.** With `--force-exclude`, the configuration can exclude all the
  files in the command. The CLI then checks no files and gives exit code 0.
- **Overrides that match no file.** With `--error-on-unmatched-overrides`, a pattern
  in `overrides` that matches no checked file causes exit code 2.
- **Incorrect suppression comments.** A misspelled directive or an unknown rule ID in a
  [suppression comment](/omnicaliber/docs/reference/configuration/#suppression-comments)
  can cause exit code 2.

[Check results and their limits](/omnicaliber/docs/explanation/check-results/)
explains the difference between a finding and a check that does not complete.

## Text output

The CLI writes each finding on one line, followed by the text that caused it. It
changes some of this text to make the output safe to read:

- **Control characters.** The CLI shows them as escapes, such as `\n` and `\u{1b}`.
- **Long text.** If the text that caused a finding has more than 640 characters, the
  CLI shows the first 512 and the last 128. Between them, it writes the number of
  characters that it removed, such as `[characters left out: 361]`. `--verbose`
  shows all the text.
- **Failure messages.** These messages can have more than one line. The CLI adds two
  spaces before each subsequent line.

JSON and SARIF reports contain the full text without these changes.

## Command status in reports

A JSON or SARIF report tells you if the command failed. Thus a program that reads
only the report can find a failure that is not in the results for a file.

Some failures prevent a report. For example, the CLI writes no report if the
configuration is incorrect. Always read the exit code also.

| Information                          | JSON                    | SARIF                                                          |
| ------------------------------------ | ----------------------- | -------------------------------------------------------------- |
| Status of the command                | `command.outcome`       | `executionSuccessful`                                          |
| Conditions that apply to the command | `command.notifications` | `toolConfigurationNotifications`, `toolExecutionNotifications` |

The value of `command.outcome` is `failed` or `succeeded`. Error findings alone do
not change it to `failed`. Each notification has a `kind`:

- `unmatched_override`: A pattern in `overrides` matches no checked file.
- `interrupted`: Ctrl+C stopped the command.
- `baseline_not_generated`: The CLI could not make the baseline.

The CLI writes the baseline file after the report. If it cannot write the file, the
report does not show the failure. Standard error and the exit code show it. Reports from watch mode do not
contain `command`.
