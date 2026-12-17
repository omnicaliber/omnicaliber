---
documentation-type: explanation
title: Terms in other tools
description: Which OmniCaliber terms agree with other linters, which terms differ, and why.
---

This page compares OmniCaliber terms with the terms of other linters and formats.
We compared the documentation of each tool on 2026-12-11.
[Terms](/omnicaliber/reference/terms/) gives our definitions.

We use the common term when its meaning agrees with ours.
We use a different term when the common term would hide a difference that affects a result.

## Terms that agree

- **rule**: [ESLint](https://eslint.org/docs/latest/use/core-concepts/glossary), [Semgrep](https://docs.semgrep.dev/writing-rules/glossary), [Vale](https://docs.vale.sh/topics/styles), and [Biome](https://biomejs.dev/linter/) use this term.
- **ruleset**: [Semgrep](https://docs.semgrep.dev/running-rules) uses this term.
- **finding**: [Semgrep](https://docs.semgrep.dev/writing-rules/glossary) uses this term.
- **suppression**: [Static Analysis Results Interchange Format (SARIF)](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html), [Biome](https://biomejs.dev/analyzer/suppressions/), and [Ruff](https://docs.astral.sh/ruff/linter/) use this term.
- **artifact**, **run**, and **fix**: [SARIF](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) uses these terms.
- **safe fix** and **unsafe fix**: [Ruff](https://docs.astral.sh/ruff/linter/) and [Biome](https://biomejs.dev/linter/) use these terms.
- **quality gate**: [SonarQube](https://docs.sonarsource.com/sonarqube-server/quality-standards-administration/managing-quality-gates/introduction-to-quality-gates) uses this term.

## Different terms for the same concept

- **rule**: CodeQL uses "query", and Checkov uses "check". Our rules are code, not queries. We use "check" for one evaluation of a rule.
- **finding**: ESLint uses "violation", CodeQL uses "alert", SonarQube uses "issue", and SARIF uses "result". A finding can be incorrect. "Violation" states that the problem is certain.
- **execution failure**: SARIF uses "tool execution notification". Our term shows that the check failed. "Error" is also a severity.
- **skipped rule**: SARIF has the result type `notApplicable`. Our report names each rule that did not check a file.
- **suppression**: Semgrep uses a `nosemgrep` comment, and Checkov uses a skip comment. "Skip" can mean that the rule did not run.
- **baseline**: ESLint uses "bulk suppressions" and records the number of violations for each file and rule. Our baseline records each accepted finding.
- **reporter**: ESLint uses "formatter". That term also names a tool that changes the style of source code.

## The same term with a different meaning

These terms can cause errors when you move from another tool.

- **check**: In [axe-core](https://github.com/dequelabs/axe-core/blob/develop/doc/API.md), a check is a part of a rule. In [Checkov](https://www.checkov.io/2.Basics/Suppressing%20and%20Skipping%20Policies.html), a check is the rule. Our check is one evaluation of one rule on one input.
- **incomplete**: In [axe-core](https://github.com/dequelabs/axe-core/blob/develop/doc/API.md), a person must review an incomplete result. We use "inconclusive" for insufficient evidence. An incomplete check can also be a check that failed or did not run.
- **skip**: In [Checkov](https://www.checkov.io/2.Basics/Suppressing%20and%20Skipping%20Policies.html), a skip comment suppresses a check for a resource. We skip a rule that cannot check a type of file.
- **severity**: In [ESLint](https://eslint.org/docs/latest/use/core-concepts/glossary), severity can also set a rule to `off`. Our severity is only the importance of a finding. The `enabled` setting controls the rule.
- **baseline**: In [Semgrep](https://docs.semgrep.dev/semgrep-ci/findings-ci), a baseline is a commit. The scan shows findings that are new after that commit. Our baseline is a file.
- **accepted**: In [SonarQube](https://docs.sonarsource.com/sonarqube-server/user-guide/issues/managing), a person gives this status to one issue. Our baseline records many accepted findings in one operation.
- **extractor**: In [CodeQL](https://codeql.github.com/docs/codeql-overview/codeql-glossary/), an extractor makes relational data from source files. Our extractor gets text or images from a file, for example from a PDF.
- **plugin**: In [ESLint](https://eslint.org/docs/latest/use/core-concepts/glossary), a plugin contains rules, configurations, and processors. ESLint loads it in its own process. OmniCaliber runs a worker in a separate process. It can also run a WebAssembly plugin in a sandbox.

CodeQL also has a term near our "confidence".
Its [precision](https://codeql.github.com/docs/writing-codeql-queries/metadata-for-codeql-queries/) applies to all the results of a query.
Our confidence applies to one finding.

## Severity levels

Our levels are `error`, `warning`, and `info`.
SARIF uses `error`, `warning`, and `note`, so a report in SARIF format contains `note` for `info`.
The Language Server Protocol has a fourth level, `Hint`. We do not use that level.

Semgrep has the levels `LOW`, `MEDIUM`, `HIGH`, and `CRITICAL`.
It maps its earlier levels `INFO`, `WARNING`, and `ERROR` to the first three.
Our levels agree with SARIF, and confidence is a separate value.
