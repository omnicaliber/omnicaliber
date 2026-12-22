---
status: accepted
date: 2026-12-21
visibility: public
---

# 0080: Share selected processes across project policy cases

## Context

A project suite can start the same interpreter for every paragraph it tests.
Unlike a single-rule test, it can also run unrelated plugins from the project
configuration. The author may know that only one of them is stateless.

## Options

A fresh process per case isolates globals at the cost of repeated startup.
Sharing the entire run would also carry file selections and results across
cases. Even cases with the same path can supply different text. A global
worker pool would let one suite opt another into reuse.

## Decision

Extend [0078](0078-suite-workers.md) to project policy tests. This supersedes
the single-run lifetime in [0062](0062-worker-protocol-2.md) for process
plugins named by a project suite. Both harnesses pin the configuration once
and create a host per case. They share the same checks for eligibility and
retirement. The project runner still plans every rule for each fixture.

## Consequences

Authors must rerun the suite to pick up configuration edits. A worker that
remembers a path can still give a wrong answer. The
[isolation contract](../requirements/rules.md#worker-isolation-between-cases)
describes when to opt in. The
[CLI tests](../../omnicaliber-cli/tests/worker_run.rs) count launches and
check the results in both orders.

## Measurement

On macOS 27.3 (arm64), a local unoptimized CLI ran 20 Markdown cases
at `a.md`. Each text contained `bad —` followed by its case number.
Each case expected one finding from the [phrase worker](../../examples/plugins/rule.py)
configured for `bad` and one from the built-in em dash rule. A Python 3.15.2
launcher recorded one byte before running the worker with `runpy`.

| CLI                      | Starts | Median wall time |
| ------------------------ | -----: | ---------------: |
| Before this change       |     20 |           5.30 s |
| Fresh processes per case |     20 |           5.40 s |
| Reuse for `phrases`      |      1 |           4.54 s |

Each median covers three serial invocations after one warmup. Other builds
shared the machine. The fresh-process runs on the new CLI ranged from
4.80 to 9.14 seconds. Use launch counts for regression tests. The timings
include all policy checks and cannot isolate interpreter startup cost.
