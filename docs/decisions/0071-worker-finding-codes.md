---
status: accepted
date: 2026-12-16
visibility: public
---

# 0071: Identify a worker finding by its code within the rule

## Context

A skill name can be reserved and disagree with its directory. Both warnings
point at the same characters. A test for either warning could pass when the
rule reported only the other one.

## Decision

This supersedes the finding selectors in [0069](0069-rule-test-cases.md)
and the restriction on message assertions in [0012](0012-rule-testing-harness.md).
A worker may assign a stable code to a kind of finding. A suite may require
that code, exact message text, or both, alongside the existing selectors.
The [rules specification](../requirements/rules.md#finding-codes-and-message-assertions)
compares these choices.

## Consequences

A rule author can revise a diagnostic without breaking tests that select its
code. A validator that supplies only text can still distinguish two errors,
at the cost of updating tests when the wording changes. Each expectation
needs a distinct finding, even when one expectation omits a code.
