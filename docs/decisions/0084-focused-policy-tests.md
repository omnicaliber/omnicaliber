---
status: accepted
date: 2026-12-28
visibility: public
---

# 0084: Select rules before planning a policy case

## Context

A project can require workflows in one directory and compare names in
another. Testing the names in memory would then require an unrelated
workflow. Filtering findings after the run still incurs that cost.

## Options

The plugin harness isolates one rule but cannot exercise an interaction.
Inferring the selection from assertions makes deleting an assertion change
which workers run. An explicit list repeats IDs but keeps those decisions
independent.

## Decision

This supersedes the requirement in [0080](0080-policy-workers.md) to plan
every rule for every case. Keep its configuration and worker lifetimes.
Pass an optional list of IDs to the shared planner before file discovery.
Retain the effective settings so a case can assert that an override
disabled a selected rule. Omission preserves full policy execution.

## Consequences

A [focused case](../requirements/rules.md#focus-a-policy-case) can miss a
failure in another rule. Keep full cases for interactions. The
[CLI tests](../../omnicaliber-cli/tests/worker_run.rs) exercise both modes
against the same policy.
