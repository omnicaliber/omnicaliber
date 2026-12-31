---
documentation-type: explanation
title: Code comments
description: Compare the time to find TODO comments in JavaScript and Python with OmniCaliber, Oxlint, ESLint and Ruff.
---

**A custom Python rule checked 57 Node.js files in 249 ms at the median.**
The native Rust rule took 70 ms. Both found the same 22 `TODO` markers.
These times include the entire command, from startup to the final report.

When you [write a rule in Python](/how-to/python-rule/), you can let Rust parse the files.
In this test, the worker received the comments and looked for one word.
Starting Python is a fixed cost per process. One worker can check many files.
In a [separate test](#what-does-another-file-cost), the worker added about 2 to 3 ms per additional code file.

## How fast are custom rules?

Across the code and [Markdown heading](/explanation/heading-benchmark/) checks, the native rules took 19 to 70 ms per collection at the median.
The custom Python rules took 84 to 261 ms.
Individual runs sometimes took longer. The slowest worker run took 753 ms.

OmniCaliber 0.22.0 was competitive with other Rust linters on these checks.
Its native rule finished ahead of Oxlint on Express and 5.7 ms behind it on Node.js.
Ruff finished 5 to 10 ms sooner on the Python projects.
For headings, native OmniCaliber and rumdl each led on one project.

The Python workers had lower median times than two JavaScript linters.
ESLint took 2.4 to 2.8 times as long to check comments.
For headings, markdownlint-cli took 13 to 28 times as long.
The test cannot isolate the effect of the programming language.

## JavaScript

The test used the `.js` files directly under `lib/` in Express and Node.js.
All four configurations reported 22 findings in Node.js and none in Express.

| Tool                      |      Express (6 files) |      Node.js (57 files) |
| ------------------------- | ---------------------: | ----------------------: |
| OmniCaliber native        |    18.6 (15.8 to 40.4) |     70.4 (58.4 to 98.2) |
| OmniCaliber Python worker |   94.1 (77.4 to 753.1) |  249.1 (192.5 to 424.6) |
| Oxlint 1.100.0            |   58.8 (50.2 to 142.7) |    64.7 (58.9 to 124.1) |
| ESLint 10.17.0            | 258.9 (185.4 to 652.2) | 591.6 (463.5 to 1587.7) |

Both tables show median milliseconds and the range across 12 runs.
On Node.js, the time ranges for native OmniCaliber and Oxlint overlap.
The test includes the time to start each command.
The npm commands for Oxlint and ESLint both start Node.js.

## Python

The test used the `.py` files directly under `src/requests/` in Requests and `src/flask/` in Flask.
All three configurations reported six findings in Requests and none in Flask.

| Tool                      |    Requests (19 files) |      Flask (18 files) |
| ------------------------- | ---------------------: | --------------------: |
| OmniCaliber native        |    30.8 (25.3 to 52.8) |   31.5 (22.7 to 57.0) |
| OmniCaliber Python worker | 188.3 (101.4 to 680.4) | 261.3 (96.3 to 437.1) |
| Ruff 0.17.8               |    25.8 (16.6 to 49.3) |   21.7 (14.8 to 32.6) |

## What does another file cost?

Starting the comment worker and importing its libraries took about 40 ms at the median.
The process stayed open for the entire batch.
For example, checking another Express file took an estimated 3.7 ms with the worker and 1.4 ms with the native rule.

| Check              | Files per batch | Native | Python worker | Extra time per file (range) |
| ------------------ | --------------: | -----: | ------------: | --------------------------: |
| Express comments   |             102 |   1.35 |          3.65 |         2.34 (2.04 to 2.62) |
| Node.js comments   |             114 |   1.97 |          4.83 |         2.86 (1.89 to 3.15) |
| Requests comments  |             114 |   1.36 |          3.59 |         2.22 (1.90 to 2.67) |
| Flask comments     |             108 |   1.19 |          3.23 |         1.99 (1.83 to 2.43) |
| Rust book headings |             112 |   0.23 |          0.79 |         0.56 (0.07 to 0.64) |
| Node.js headings   |             142 |   0.97 |          3.64 |         2.61 (2.05 to 3.11) |

Times are median milliseconds per additional file across eight trials.
The extra time was small in milliseconds but can add up across many files.
The worker took about 2.5 to 3.7 times as long per file as native Rust in this serial test.

Each batch contains copies of the same project files under different names.
The runner compares one batch with two in separate commands.
It subtracts the smaller run time from the larger and divides by the number of added files.
The last column compares the worker and native estimates within each trial before taking the median.
It includes the smallest and largest differences.

The runner varies the order after one warmup round.
It checks every finding, disables caches and uses `--jobs 1`.
Each worker command must start exactly one process.
Default runs can start several, so these figures cannot predict parallel run times.

The runner also starts each worker separately and records a timestamp after imports, before it checks any files.
This test used Python 3.15.2 on the same machine.
The [paired measurements](https://www.omnicaliber.com/benchmarks/worker.json) include startup samples and both command times for each trial.

## Where the rules differ

The native rule `omnicaliber/preferred-terms` looked for the whole word
`TODO` in comments regardless of case. The replacement was `issue`. No tool applied fixes.

The Python worker in `scripts/benchmark_todo_worker.py` uses the repository's Python worker library.
Rust extracts the comments. Python matches the same word without regard to case.
The worker reports one finding per matching comment. The native rule can report several.

In one Node.js file, the worker cited a five-line comment.
The runner locates the marker inside each reported comment before it compares line numbers.
It stops if the evidence contains zero or multiple markers.

[ESLint](https://eslint.org/docs/latest/rules/no-warning-comments) and
[Oxlint](https://oxc.rs/docs/guide/usage/linter/rules/eslint/no-warning-comments.html)
used `no-warning-comments` with `location` set to `anywhere`.
[Ruff](https://docs.astral.sh/ruff/rules/line-contains-todo/) used `FIX002`.

The runner first checks a temporary example for each filename.
All tools ignored the string `"TODO"` and flagged a comment that started with `todo(owner)`.
Ruff skipped `# later ToDo`, which OmniCaliber flagged.
The tools agreed on the project files despite this difference.

## How to read the results

The test ran on December 30, 2026, on an Apple M1 Max with macOS 27.3.1 and Node.js 24.12.0.
The worker used Python 3.15.2. Other builds could run on the same machine.

The main timing tables include worker startup and communication.

Each sample includes startup, configuration, reading the files, analysis and JSON output.
The operating system could keep files in memory. The tools used no persistent lint cache.

The runner checks file hashes and passes the same sorted filenames to each tool.
One untimed run compares findings by filename and line, including duplicates.
The comparison stops if the tools disagree or a command fails.
Each timed round changes which tool runs first and checks all results again.

The [raw results](https://www.omnicaliber.com/benchmarks/code.json) include every time and finding location.
This test measures one rule in selected directories.
It cannot predict how long a full project check or a type check takes.
For a separate measurement of worker startup on Markdown, see [heading checks](/explanation/heading-benchmark/).

## Reproduce

From the root of the [public repository](https://github.com/omnicaliber/omnicaliber), summarize the saved results offline.

```sh
python3 scripts/benchmark_code.py
python3 scripts/benchmark_worker.py
```

For a fresh run, [install](/how-to/install/) OmniCaliber 0.22.0.
Use Python 3.15.2, Node.js 24.12.0, npm, uv and curl.
These commands download the source archives and install the other linters under `target/code`.
The checks run locally.

```sh
mkdir -p target/code
fetch_source() {
  curl -fsSL "https://codeload.github.com/$1/tar.gz/$2" -o "target/code/$2.tgz"
}
fetch_source expressjs/express 2b40687138943154feb41dbf378b3c795db54c72
fetch_source nodejs/node 8dbf80d60e9a5bff29a0c535fd1a4112686454c9
fetch_source psf/requests c184a0aa7339f34552864ca8adcd1b9b5191e9ea
fetch_source pallets/flask 49943b5a94413a530761350f04e896f76e8d620e
npm install --prefix target/code eslint@10.17.0 oxlint@1.100.0
uv pip install --no-config --target target/code/deps ruff==0.17.8
export PATH="$PWD/target/code/node_modules/.bin:$PWD/target/code/deps/bin:$PATH"
python3 scripts/benchmark_code.py target/code > target/code/result.json
```

To repeat the serial test, add the Rust book archive to the same directory.
The script uses both benchmark runners and the same OmniCaliber release.

```sh
book=0dc9b6b273e51160f839868c1b8287a4e4221cec
curl -fsSL "https://codeload.github.com/rust-lang/book/tar.gz/$book" -o "target/code/$book.tgz"
python3 scripts/benchmark_worker.py target/code > target/code/worker.json
```
