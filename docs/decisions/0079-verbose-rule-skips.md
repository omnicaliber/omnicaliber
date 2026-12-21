---
status: accepted
date: 2026-12-21
visibility: public
---

# 0079: Show routine rule skips with `--verbose`

## Context

A hook names every changed file. Each JSON file can trigger a notice
about a Markdown rule, even when the hook found a heading error elsewhere.

## Options

A count still repeats on every run. Asking hook users to set `--quiet`
costs them warnings. Another switch would duplicate the existing way to
ask for execution details.

## Decision

This supersedes [ADR 0067](0067-cli-skip-output.md). Ordinary checks
omit routine skip notices and counts regardless of how the CLI received
the files. Use `--verbose` to see the reasons at any finding threshold.

## Consequences

A rule configured for the wrong format can go unnoticed. The CLI keeps
skip records for coverage and machine reports and still fails when an
explicit rule matches no input. See the [skip policy](../requirements/rules.md#rules-that-cant-check-a-file)
and [CLI reporting code](../../omnicaliber-cli/src/main.rs).
