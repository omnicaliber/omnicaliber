---
documentation-type: explanation
title: Check results and their limits
description: Why findings, failures, and incomplete checks have different meanings.
---

A run can finish with no findings even if a rule skipped your file.
Before you rely on a result, check which rules ran and which checks failed or had insufficient evidence.

## Evidence for a finding

A rule checks a specified requirement. A finding identifies a problem and its
source location. The location lets a reader examine the evidence.

A document can have no findings but contain problems. The selected rules
can only check their own requirements.

## Checks that do not complete

An execution failure means that a check did not complete successfully. It does not
mean that the document passed. It is also different from a finding with `error` severity.

Other checks can give correct findings. The result must keep those
findings and the failure information.

A check that has not run gives no information about its requirement. For example, deterministic checks can complete
before a model check starts. Coverage records this difference.

## Checks without a conclusion

Some checks read their input but do not have sufficient evidence for a conclusion.
The result can be inconclusive, and the run is then incomplete. It does not show that the document passed.

Some rules report insufficient evidence as a finding or as an execution failure.
Refer to the documentation of the rule.

## Why skipped files do not make a run incomplete

A rule can exclude a file because of its format or the rule selection.

For example, a heading rule can check Markdown and skip JSON in the same run.
Use `--rule-coverage` to see how many files each rule checked or skipped.
Use `--verbose` to find out why a rule skipped a file.

## Model checks have uncertainty

Deterministic checks apply specified logic. Model checks use judgments from a provider.
A model judgment can be incorrect. A confidence value does not prove that a claim is
correct.

## Browser requests and charges

The browser runs model checks only after an explicit user action. Those
checks send selected content to the provider and can cause charges.
