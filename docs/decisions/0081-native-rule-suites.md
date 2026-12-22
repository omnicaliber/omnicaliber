---
status: accepted
date: 2026-12-22
visibility: public
---

# 0081: Group native rules by purpose and review defaults separately

## Context

A contributor can supply a general check. A maintainer can supply one that
only makes sense for teams that follow a particular standard. Users need
to know both what a rule checks and who will maintain it.

## Options

Grouping rules by author makes a transfer of responsibility a package move.
Putting all contributed rules in plugins would also exclude checks from
hosts that cannot run those plugins. Compiling a suite into each host costs
space, but lets a project share one policy across hosts.

## Decision

Extend [0047](0047-self-contained-rule-definitions.md). Each native suite
owns a family of checks. The generator records the suite at registration.
The definition supplies attribution, maintainer and maturity. Moving a rule
between suites preserves its ID and the baselines and suppressions that use it.

Ship the suites together. A new rule starts in preview. Registry construction
rejects preview rules and specialized contrib rules marked on by default.
A stable rule needs a separate decision to become a default.

This supersedes the default selection of `omnicaliber/no-em-dash` described
in the consequences of [0014](0014-finding-severity-and-confidence.md).
Its warning severity still applies when enabled. A project that prohibits
em dashes can opt in without imposing its style on other projects.

## Consequences

Hosts must register new suites explicitly and verify their catalogs.
The [rule specification](../requirements/rules.md#where-a-rule-belongs)
sets admission criteria. The [registry](../../src/rule_definition.rs)
enforces eligibility for defaults. Independent authors can release workers
on their own schedule. A policy pack can share settings without a new rule.
