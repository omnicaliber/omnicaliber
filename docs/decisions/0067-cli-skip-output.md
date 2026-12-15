---
status: accepted
date: 2026-12-15
visibility: public
---

# 0067: Summarize skipped rules in CLI text output

## Context

A directory with Markdown, JSON and CSV files can produce four lines about
skipped rules on every run. Two come from rules the project never named.
Excluding those data files to silence the messages also prevents other
rules from checking them.

## Options

Printing every group makes a new skip hard to spot. Printing nothing can
hide a configuration mistake. Reporting only rules that checked no files
would let one Markdown file hide every skip on structured data.

## Decision

This supersedes the default CLI text reporting decisions in
[ADR 0057](0057-hosts-skip-inapplicable-rules.md) and
[ADR 0064](0064-worker-rules-over-file-sets.md). Keep details for named
files and count affected files from directories and globs once per run.
Omit unrequested defaults and file-set rules with no input in their sets
from both. Keep all skips available through `--verbose`.

## Consequences

A quiet run can leave files unchecked. The CLI keeps the same selection,
parsing and failure rules at every verbosity. JSON, SARIF and MCP keep
their skip records. The [rules spec](../requirements/rules.md#rules-that-cant-check-a-file)
gives the output policy and the comparison with other tools.
