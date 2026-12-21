---
status: accepted
date: 2026-12-21
visibility: public
---

# 0078: Let a rule suite share selected worker processes

## Context

Small cases can spend more time importing a worker SDK than checking text.
Two cases can give the same path different contents.

## Options

Starting every interpreter again clears its globals. Sharing every process
would let a plugin that remembers the first file answer for the second.
A reset message would require each SDK and custom worker to implement it,
and the host still couldn't verify that a plugin cleared its state.

## Decision

This supersedes the one-run lifetime in
[0062](0062-worker-protocol-2.md) only for process plugins named in a
rule suite's `reuse_workers`. The suite pins one configuration. A new host
for each case shares only the worker pool and compiled configuration.
The author must know that each listed plugin can handle independent requests.

## Consequences

Suites can save startup time without coupling other plugins to that choice.
A mistaken opt-in can hide failures. The
[rules specification](../requirements/rules.md#worker-isolation-between-cases)
defines retirement and recovery. The [harness tests](../../tests/harness.rs)
exercise both orders and a worker that retains a path.

## Measurement

The [benchmark](../../tests/suite_benchmark.rs) checks 100 short Markdown
texts at one path. Run it on the base revision with just the benchmark
file copied in. On the new revision set `BENCH_REUSE=1` for the same command.

```sh
cargo test --locked -p omnicaliber-core --test suite_benchmark -- --ignored --nocapture
```

On an Apple M1 Max running macOS 27.3, Rust 1.100.1 and Python 3.15.3,
both builds used the unoptimized test profile. Each row gives medians
of three serial runs after one warmup, with warm filesystem caches and
no persistent result cache. Other builds shared the machine.

The wall clock covers the full suite run. We measured one configuration
load separately by averaging 100 calls to `Host::load` before each run.
The old harness loaded it 101 times and the new one once. Worker CPU
time sums Python's process clock through SDK setup and the time spent
in the rule body separately. It excludes host work, pipe transfers and
shutdown. The control uses the built-in em dash rule.

| Suite             |     Wall | Launches | One load | Startup CPU | Rule CPU |
| ----------------- | -------: | -------: | -------: | ----------: | -------: |
| Python before     | 9,028 ms |      100 |   207 us |    5,148 ms |   368 us |
| Python with reuse |   512 ms |        1 |   231 us |       53 ms |   619 us |
| Built-in before   |   271 ms |        0 |    98 us |         n/a |      n/a |
| Built-in after    |    90 ms |        0 |   106 us |         n/a |      n/a |

Interpreter startup cost far exceeded configuration loading for this
worker. The built-in control also ran faster, though the sampled load
times alone don't explain that difference. These synthetic cases cannot
identify the cause of a slowdown in another project's suite.
