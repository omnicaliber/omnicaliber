---
documentation-type: reference
title: Configuration
description: Configuration files, rule selection, and em dash settings.
---

The command-line interface, or CLI, accepts JSON and JSON5 configuration files.

## File selection

| Input                                      | Behavior                                                    |
| ------------------------------------------ | ----------------------------------------------------------- |
| `--config PATH`                            | The CLI uses the specified file.                            |
| `omnicaliber.json` or `omnicaliber.json5`  | The CLI uses the nearest file if no explicit path is given. |
| The two default filenames in one directory | The CLI fails unless `--config` selects a file.             |
| No default configuration file              | The CLI uses its default rules and writes a message.        |
| Missing or invalid explicit file           | The CLI gives an error.                                     |

The CLI looks for a default filename in the current directory. Then it looks in
each parent directory, up to the root of the Git work tree. Outside a Git work
tree, the CLI looks only in the current directory. Paths and patterns in the
file are relative to the directory that contains the file.

On macOS and Linux, the CLI uses a file from a parent directory only if one user
owns the file and all the directories. If the owners are different, the CLI gives
an error. Use `--config` to select the file.

The `.env` file and the cache directory are relative to the current directory.

Files with the `.json5` extension accept comments, trailing commas, and unquoted
keys. Other configuration files must use JSON syntax.

## Editor support

The `$schema` field tells an editor which schema describes the file. An editor
that supports JSON Schema can then complete rule names and show errors. The CLI
does not read the value.

```json
{
  "$schema": "https://omnicaliber.github.io/omnicaliber/schemas/omnicaliber.schema.json",
  "rules": {
    "omnicaliber/no-em-dash": { "enabled": true }
  }
}
```

This address gives the newest schema. Thus the schema can contain rules that
your version of the CLI does not have. The CLI gives an error for other fields
that it does not know.

## Excluded files

The `exclude` array contains patterns for files and directories. The CLI does not
check these files when the input is a directory or a pattern.

| Pattern or input               | Behavior                                             |
| ------------------------------ | ---------------------------------------------------- |
| `vendor`                       | The CLI does not check the directory or its content. |
| `**/*.generated.md`            | The CLI does not check files that match.             |
| A pattern that starts with `!` | The CLI gives an error.                              |
| The path of one file           | The CLI checks the file.                             |

Patterns are relative to the directory of the configuration file.

With the `--force-exclude` option, the CLI also ignores excluded files that you
give by name.

## Overrides that match no file

Each item in the `overrides` array has a `files` array of patterns. If you rename
a directory, a pattern can stop matching. The rules in that item then have no
effect.

When the input is a directory that contains the configuration file, the CLI
writes a warning for each item that has such a pattern:

```text
overrides[1] applies to no checked file: "old-docs/**" matches no file
```

The number is the position of the item. The first item is 0. The warning also
tells you if the pattern matches only files that the CLI skips.

Put each directory in its own pattern. The CLI does not find an old name in a
pattern such as `{docs,old-docs}/**` if `docs` matches.

The CLI also writes the warning if an item is only for files that it does not
find in a directory, such as hidden files. To prevent this, give these files by
name together with the directory.

The warning does not change the exit code. With the
`--error-on-unmatched-overrides` option, the exit code is 2. This option needs a
directory that contains the configuration file. You cannot use it with `--watch`.

## Rule selection

The `rules` object replaces the default ruleset. Rules that are not in this
object are disabled.

Some rules cannot check some types of file. The CLI skips such a rule for
such a file, and it reports the skip. If `--rule` selects a rule that cannot check
any of the files, the CLI gives an error.

## Em dash rules

| Rule                            | Setting                            | Behavior                                                         |
| ------------------------------- | ---------------------------------- | ---------------------------------------------------------------- |
| `omnicaliber/no-em-dash`        | `enabled: true`                    | Identifies each em dash in eligible prose.                       |
| `omnicaliber/em-dash-frequency` | `options: {max_per_1000_words: 5}` | Identifies a rate above five em dashes per 1,000 eligible words. |

These rules run locally. No model provider or API key is necessary.
This table gives information about only the two em dash rules.

[Select rules for a file](/omnicaliber/docs/how-to/configure-rules/) gives the
procedure. [Rules](/omnicaliber/docs/reference/rules/) gives the list of all
first-party rules. The
[rule specification](https://github.com/omnicaliber/omnicaliber/blob/main/docs/requirements/rules.md)
gives the full contract.
