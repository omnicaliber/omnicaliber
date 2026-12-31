---
documentation-type: explanation
title: Heading checks
description: Compare the time to check Markdown headings with a native Rust rule, a Python worker, rumdl and markdownlint.
---

**A custom Python rule checked all 112 Markdown files in the Rust book sample in 84 ms at the median.**
The native Rust rule took 24 ms.
On the Node.js documentation, the same checks took 157 ms and 42 ms respectively.
All four configurations flagged the same line in each project on every run.

You can [write a rule in Python](/how-to/python-rule/) and let Rust extract the headings.
The worker in this test compares heading levels without parsing Markdown.
Each process pays the startup cost once and can check many files.
The [code comment benchmark](/explanation/code-benchmark/) uses the same approach for JavaScript and Python files.

| Tool and rule             | Rust book (112 files, 1.22 megabytes) | Node.js API (71 files, 5.08 megabytes) |
| ------------------------- | ------------------------------------: | -------------------------------------: |
| OmniCaliber native        |                   24.0 (22.3 to 32.5) |                    42.2 (38.1 to 82.8) |
| OmniCaliber Python worker |                  84.1 (73.7 to 144.3) |                 157.0 (148.4 to 359.2) |
| rumdl                     |                   23.5 (20.2 to 38.2) |                    50.2 (41.8 to 56.6) |
| markdownlint-cli          |             1080.7 (1005.8 to 1224.1) |              4346.7 (3851.5 to 5113.4) |

Times are median milliseconds with the observed range across eight runs
on an Apple M1 Max running macOS 27.3.1 on December 30, 2026. The native rule and rumdl had overlapping time ranges.
Each was faster on one project. Even the slowest
worker run finished before the fastest markdownlint run on each project.
This comparison covers one rule, two findings and a single machine.
It tells us little about large rule sets or projects with many findings.

## What ran

[OmniCaliber 0.22.0](https://github.com/omnicaliber/omnicaliber/releases/tag/v0.22.0) ran once per sample with either its native Rust
`omnicaliber/heading-increment` rule or `facts/heading-increment`.
The Python worker in `examples/plugins/facts.py` validates the heading
facts that Rust extracts and compares consecutive levels in each scope.
Its time includes worker startup, communication and validation. The
difference between the medians measures the cost of choosing this worker
for the whole job. It cannot isolate the cost of Python.

The comparison used `MD001` in rumdl 0.4.5 and markdownlint-cli 0.50.1.
A separate Codex session suggested settings from the rule description without access to the pages.

The runner selects regular `.md` files directly under `src/` in `rust-lang/book` and `doc/api/` in `nodejs/node`.
It excludes files that start with `---` or `+++`. This avoids treating a frontmatter title as the first
heading. The runner reads local copies and records no upstream prose.

## What the clock includes

Timing starts when Python starts a new process. It ends when Python collects the JSON output. That includes startup, configuration, reading the files,
parsing Markdown and reporting findings.

Each tool received the same sorted filenames and checked only heading levels. No tool applied fixes. OmniCaliber
and rumdl ran with caching disabled. Markdownlint ran without a persistent
cache. The operating system could keep the files in memory.

The runner verifies the upstream file hashes. It checks
each filename with a temporary document before writing the original bytes.
One untimed pass records each tool's findings. Differences in file or line
stop the comparison. Eight timed passes rotate the starting tool. Each
tool must reproduce its findings, including duplicates.

The [raw results](https://www.omnicaliber.com/benchmarks/heading.json) include every input digest, finding and
time. Downloading and unpacking the archives, checking the results and
computing the medians take place outside the timer.

The rules differ on consecutive headings. Each test document contains `H3`, `H1`, `H3` and `H4`, in that order.
All four configurations flagged the second `H3`. Only rumdl also flagged `H4`. The coverage check expects this difference. Agreement
on real files does not establish that the rules always agree.

## How often did Python start?

In a [serial test](/explanation/code-benchmark/#what-does-another-file-cost), one Python worker checked an entire batch.
The median extra time per additional file was 0.56 ms for the Rust book and 2.61 ms for the Node.js documentation.

In 16 additional checks, the default settings started one worker 14 times.
Two Rust book checks started seven and eight workers respectively. With `--jobs 1`, all
16 checks started one worker. The [worker pool](https://github.com/omnicaliber/omnicaliber/blob/v0.22.0/src/plugins/pool.rs)
waits up to 50 ms for a busy process before it starts another.

The runner counted starts in a temporary copy of the worker.
Each process wrote one timestamp before it read its first request.
These checks took place separately from the timed comparison.

The runner also launched Python directly and measured the time until
the worker reached its input loop. The median was 35.6 ms in the Rust
book batch and 32.2 ms in the Node.js batch, with eight launches each.
These measurements exclude requests. Processes can start in parallel,
so these times cannot tell us exactly how much startup added to a check.

## Reproduce

Run this command from the root of the [public repository](https://github.com/omnicaliber/omnicaliber).
The script summarizes the saved results without network access.

```sh
python3 scripts/benchmark_heading.py
```

For a fresh run, [install](/how-to/install/) OmniCaliber 0.22.0.
The test used Python 3.15.3 and Node.js 24.15.0.
The commands below require `curl`, `npm` and `uv`.
They download the source archives and install the other tools under `target/md`.
The checks run locally.

```sh
mkdir -p target/md
book=0dc9b6b273e51160f839868c1b8287a4e4221cec
node=8dbf80d60e9a5bff29a0c535fd1a4112686454c9
curl -fsSL "https://codeload.github.com/rust-lang/book/tar.gz/$book" -o "target/md/$book.tgz"
curl -fsSL "https://codeload.github.com/nodejs/node/tar.gz/$node" -o "target/md/$node.tgz"
npm install --prefix target/md node@24.15.0 markdownlint-cli@0.50.1
uv pip install --no-config --target target/md/deps rumdl==0.4.5
export PATH="$PWD/target/md/node_modules/.bin:$PWD/target/md/deps/bin:$PATH"
python3 scripts/benchmark_heading.py target/md > target/md/result.json
```
