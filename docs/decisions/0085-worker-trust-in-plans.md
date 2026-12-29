---
status: accepted
date: 2026-12-29
visibility: public
---

# 0085: Apply worker trust policy to cost estimates

## Context

A worker can select inputs from a project or supply evidence for a model
request. Skipping it can hide a missing input until the paid run. A cost
estimate already runs local extractors.

## Options

A second permission for estimates would ask users to trust the same code
twice. Running a model check with invented answers could send the worker
down a branch it would never take with real answers.

## Decision

This supersedes the restriction on starting workers during estimates in
[0038](0038-host-managed-worker-decisions.md). Apply the same host policy
as a check. Run deterministic rules and prepare model inputs. Stop before
a worker check that requires model answers. Keep its cost unknown.

## Consequences

An estimate can run project code and incur local work. Command workers
retain the user's permissions. Only run trusted commands. The
[component sandbox](0010-sandboxed-plugin-tier.md) enforces grants for
components. Inspection remains available without executing workers.
See the [worker threat model](../requirements/rules.md#worker-threat-model).
