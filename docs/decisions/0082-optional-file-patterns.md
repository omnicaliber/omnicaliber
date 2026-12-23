---
status: accepted
date: 2026-12-22
visibility: public
---

# 0082: Allow individual file-set patterns to match no members

## Context

A worker can compare a required policy with settings that only some projects
have. Requiring every fixture to invent those settings prevents testing the
case where they are absent.

## Options

A switch for the whole run or set would also hide a misspelled policy path.
An explicit list lets the author identify which inputs can be absent.

## Decision

This supersedes only the ban on optional patterns in
[ADR 0064](0064-worker-rules-over-file-sets.md). Keep every pattern in
`files` strict. Compile `optional_files` alongside it and apply the distinction
only when [checking for empty matches](../../src/plugins/file_sets.rs).
The host still owns discovery on disk and in test fixtures.

## Consequences

A typo in an optional pattern can go unnoticed. Test both absence and
presence. Once a member appears, the same [completeness requirements](../requirements/rules.md#completeness)
apply to it. A worker can receive an empty set when another set triggers
the comparison. The protocol stays the same.
