---
documentation-type: explanation
title: Check results and their limits
description: Why findings, errors, and incomplete checks have different meanings.
---

This page explains the evidence and limits of a check result.

## Evidence for a finding

A rule checks a specified requirement. A finding identifies a problem and its
source location. The location lets a reader examine the evidence.

A document can have no findings but contain problems. The selected rules
can only check their own requirements.

## Checks that do not complete

An execution error means that a check did not complete successfully. It does not
mean that the document passed.

Other checks can give correct findings. The result must keep those
findings and the failure information.

A check that has not run gives no information about its requirement. For example, local checks can complete
before a model check starts. Coverage records this difference.

## Model checks have uncertainty

Local rules apply specified logic. Model checks use judgments from a provider.
A model judgment can be incorrect. A confidence value does not prove that a claim is
correct.

The browser runs model checks only after an explicit user action. Those
checks send selected content to the provider and can cause charges.

These differences explain why a result must include findings, errors, and coverage.
A single pass or fail label cannot give all the information about a result.
