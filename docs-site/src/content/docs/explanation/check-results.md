---
documentation-type: explanation
title: Check results and their limits
description: Why findings, failures, and incomplete checks have different meanings.
---

This page explains the evidence and limits of a check result.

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

## Rules that cannot check a file

Some rules cannot check some types of file. For rules you configure, the CLI
shows details for files you name and a count for files it finds in directories
or through globs. Use `--verbose` to see all skips, including default rules you
did not request and file sets with no matching inputs.

A skip is not a failure, and the run can still be complete.
A run with no findings can therefore contain files that a rule did not check.

## Model checks have uncertainty

Deterministic checks apply specified logic. Model checks use judgments from a provider.
A model judgment can be incorrect. A confidence value does not prove that a claim is
correct.

The browser runs model checks only after an explicit user action. Those
checks send selected content to the provider and can cause charges.

These differences explain why a result must include findings, execution failures, and coverage.
A single pass or fail label cannot give all the information about a result.
