---
status: accepted
date: 2026-12-11
visibility: public
---

# 0057: Hosts skip rules that can't check a file

## Context

[ADR 0047](0047-self-contained-rule-definitions.md) says that preflight rejects
an unsupported selection. `check` applied that to the whole run: one rule that
could not check one file stopped every other check. That suited a command that
named each file. With directory inputs, one configuration covers many formats,
and some rule has nothing to check in most projects. The default rules failed on
any directory with a `package.json`, because prose rules need field selectors
for JSON.

internal/552
tracks this work.

## Options

- **Keep rejecting.** ESLint does this. Every project then needs an override for
  each format that a rule doesn't support.
- **Skip only files found by discovery.** Pre-commit hooks pass changed files by
  name, so a commit that touches `package.json` would still fail.
- **Skip in the runners.** A library caller that passes one document and one
  rule would get an empty result, which looks like a pass.
- **Skip in the hosts, and report it.** The runners stay strict. A host that
  applies one configuration to many files leaves out the pairs that can't run.

## Decision

Hosts skip. Before any input is read, `check`, MCP, and the editor server ask
core which selected rules can't check each file's format, and leave those rules
out for that file. A rule's unsupported format and a prose rule with no selected
fields in structured data both count.

The skip is visible. The CLI prints a summary to standard error, JSON and SARIF
reports carry each skip, MCP returns them, and `describe` lists only the rules that would run. A skip doesn't
fail the run or make it incomplete.

Two cases still fail, because the caller asked for that check specifically: a
rule named with `--rule` that can check none of the inputs, and a rule whose
`derivations` list names a route from the file's format that can't run.

Core's document and file runners still reject an unsupported selection. A missing
service, credential, or extractor is also still a failure. The rule applies in
that case, and the host couldn't run it.

This supersedes ADR 0047's statement that preflight rejects unsupported
selections, for hosts that check files under one configuration.

## Consequences

A run can succeed when no rule checked a file, or when no rule checked any file.
Only the reported skips show that, so a configuration that
targets the wrong format no longer fails. Naming the rule with `--rule` restores
the failure.

The contract and the comparison with other tools are in
[rules that can't check a file](../requirements/rules.md#rules-that-cant-check-a-file).
