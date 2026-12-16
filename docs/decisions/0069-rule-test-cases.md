---
status: accepted
date: 2026-12-15
visibility: public
---

# 0069: Select one rule per case and name the files it compares

## Context

A project with nine rules can need nine suite files for one configuration.
A test that replaces a single workflow also depends on every other workflow
in the checkout. Adding one can change which version wins a majority.

## Decision

This supersedes the suite shape and finding identity in
[0012](0012-rule-testing-harness.md). A suite shares a configuration.
Each case names one rule, and each rule needs a silent case. Running every
rule together would couple a test to unrelated findings and let a rule
skip a document without the author noticing.

A case may supply all files for set discovery in memory. Each expectation
then names the primary path alongside the rule and substring. Two workflows
can contain the same action reference, so the excerpt alone cannot tell
the author which workflow to fix.

## Consequences

Authors can still replace one member to test against a checkout. For a
repeatable comparison they supply all members and use the content the host
passes to the worker. Direct filesystem reads still see the checkout.
The [rules specification](../requirements/rules.md#rule-testing-harness-for-plugin-authors)
compares the alternatives.
