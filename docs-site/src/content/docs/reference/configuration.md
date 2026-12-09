---
documentation-type: reference
title: Configuration
description: Configuration files, rule selection, and em dash settings.
---

The command-line interface, or CLI, accepts JSON and JSON5 configuration files.

## File selection

| Input                                        | Behavior                                             |
| -------------------------------------------- | ---------------------------------------------------- |
| `--config PATH`                              | The CLI uses the specified file.                     |
| `omnicaliber.json` in the current directory  | The CLI uses this file if no explicit path is given. |
| `omnicaliber.json5` in the current directory | The CLI uses this file if no explicit path is given. |
| The two default filenames                    | The CLI fails unless `--config` selects a file.      |
| No default configuration file                | The CLI uses its default rules.                      |
| Missing or invalid explicit file             | The CLI gives an error.                              |

Files with the `.json5` extension accept comments, trailing commas, and unquoted
keys. Other configuration files must use JSON syntax.

## Rule selection

The `rules` object replaces the default rule set. Rules that are not in this
object are disabled.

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
