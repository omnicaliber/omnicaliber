---
status: accepted
date: 2026-12-14
visibility: public
---

# 0065: Put the whole run in core, as a plan and a run

## Context

Checking one file has one owner, core's `lint_file`
([ADR 0055](0055-core-owned-format-views.md)). A run over several files has none. The
command line, watch mode, MCP `lint`, and MCP `fix` each select rules, connect models, fill
in a `FileContext`, run the [file-set rules](0064-worker-rules-over-file-sets.md), check each
file, and add the files that only a file-set rule reported. Core has another version of
this sequence, `Host::run`, for rule tests.

`FileContext` starts with empty fields, so a host that forgets a step still compiles. The
copies have drifted, and these differences remain at `7ea0b123`:

- `--fix` checks `a.md` before it fixes `b.md`. If `a.md` links to a heading that the fix
  renames, `--fix a.md b.md` exits with 0 and leaves a broken link. With `b.md` first, it
  reports the link. `--fix-dry-run` and MCP `fix` miss it in either order, because they
  look for the heading in the file on disk.
- When an override turns a file-set rule off for the only named file, the command line
  still runs the rule, as the
  [specification](../requirements/rules.md#rules-over-file-sets) says. Rule tests don't.
- Rule tests supply no project references or linked files, so a rule that reads either one
  can't run there as it does on the command line.

internal/706 asks for one
owner that every host uses.

## Options

- **Keep the sequence in each host, and share more helpers.** This is the smallest change.
  The order of the calls would still be copied, and the order is what drifts.
- **Put the run in the command-line crate.** Project references, linked files, and the
  model connections are already there. Rule tests run in core, so they would keep their own
  version.
- **Put the run in core.** Every host and rule tests can use it. More code has to move.

For the interface, we considered one type, two types, and a builder with a type for each
step. One type can't take its models in the constructor, because the rules decide which
models to connect. A builder would make each step's order a compile-time check, but two
types already leave only one step for the host to do between them.

## Decision

Put the run in core, behind two types. They replace `FileContext`, `Host::run`,
`run_content`, and `fix_content`.

**`RunPlan` decides what will run.** Its constructor takes the plugin host, the files to
check, the arguments before any filtering, the rules that the caller named, and the services
that the host offers. It needs the arguments because a directory can reach a file-set rule
even when it has no file to check. The plan holds:

- each input's rules, or the reason that it has none
- the file-set rules that the arguments reach
- each skipped rule, with the reason
- the services that the remaining rules need, with the decision model for built-in rules
  separate from the one for worker rules, which also needs a budget

It fails when a rule that the caller named can check nothing, so no host can forget that
check. It can list directories to find a set's members. It reads no checked content, starts no
program, and opens no connection.

**`Run` does it.** Its constructor takes the plan, the connected services, and the settings,
and fails if the plan needs a service that it wasn't given. Its fields are private. It has
two operations, `check` and `fix`. Each consumes the run, so file-set rules can't run twice.

Between the two, the host connects the models that the plan needs. Credentials, the
decision cache, and the spending account therefore stay with the host.

One need can't be in the plan. Only a file's content shows whether a model must
[decide its type](../requirements/rules.md#when-classification-needs-a-model). The host can
give the run a classifier that connects on first use, and the run reports the rules that it
leaves out once it knows a file's type.

These choices follow from that split:

- **The run passes each file's result to the host in input order**, as soon as that file
  and those before it finish. The command line can print while later files are running.
- **The run applies severity, confidence, and baseline matching. The host renders.**
  Execution can't import reporting, and that rule stays.
- **`fix` fixes every file before it checks any.** The checks, and each rule that reads
  other files, see the fixed text of all of them, whether or not the host wrote it to disk.
- **The host writes files.** The run calls the host before it reads a file and again with
  the fixed text. The first call lets the command line record the file's identity, which the
  [writeback check](../requirements/cli.md#fix-writeback) needs.
- **The run has one set of texts by path, which core reads before it looks on disk.** It holds
  the fixed text of each file. A host can also supply texts: rule tests check text for a path
  that needn't exist, and the language server supplies every open buffer, because a checked
  file can link to another one.
- **`fix` validates the project inputs file before it fixes anything, and builds the inventory
  after it has fixed every file.** An invalid file then fails the run with nothing written. The
  inventory includes records' front matter, which a fix can change.
- **Nothing carries over between runs.** Each watch cycle makes a new plan and a new run. The
  host passes in what it keeps, such as the decision cache and the log of files read.

The code that reads project references, linked files, and website captures moves to core,
with the read log and the Git comparison that `--plan` uses. The browser build leaves it
out, as it does the plugin host. Each has one implementation, so none needs a trait.

This refines three records. In ADR 0055, hosts supply a file's bytes. The run now reads
them, unless the host supplied the content. In
[ADR 0050](0050-host-assembled-project-relationships.md) and
[ADR 0052](0052-linked-source-stage.md), the host assembles the inventory and resolves linked
files. It still decides where they are, and core's code reads them.

### What stays in the hosts

Hosts keep what differs between them: arguments and file discovery, the configuration's
location, which folders are trusted, credentials, writing fixes and baselines, rendering,
debouncing, and the decision to cancel.

Two entry points stay outside the run. The SDKs' `check_file` checks one file and
[fails a rule that can't check it](0057-hosts-skip-inapplicable-rules.md), where a run skips
the rule. It does share `lint_file`. The browser engine has no files or programs, and calls
lower-level functions in core.

### Comparable tools

We read each tool's source at the linked commit. This table covers who owns a run. The
[specification](../requirements/cli.md#how-other-tools-do-it) compares the behavior, such
as the order of fixes.

| Tool                                                                                                                            | What we follow                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | What we reject, and why                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [ESLint](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/eslint/eslint.js#L759)              | One library class takes its options in the constructor and keeps its state private. The [command line](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/cli.js#L430) and the [VS Code extension](https://github.com/microsoft/vscode-eslint/blob/564b3d3684858e1e99752fd57cceb6506e4906d7/server/src/eslint.ts#L1280) both create it. Writing fixes is a [separate call](https://github.com/eslint/eslint/blob/990a02259ff67868d8fa311ad58eb2a0bfed1040/lib/eslint/eslint.js#L846) that the caller makes. This is the closest match to our decision. | `lintFiles` also expands globs. Our hosts select files differently, and MCP takes no globs.                                                                                                                                                                                                                                                                                                                                                                        |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/runner.go#L36) | `NewRunner` takes every dependency and returns a runner that is ready to use. Its [command](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/commands/run.go#L369-L387) selects the linters, loads the context that they need, and then creates the runner. Our plan, connections, and run have the same order.                                                                                                                                                                                                                             | Comments such as ["Must be after Cgo"](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/lint/runner.go#L88) keep its steps in order. Ours are in one private function. Its runner returns issues and errors together, but the [command](https://github.com/golangci/golangci-lint/blob/d66f575fde87886a95500317dfffbc44fec76394/pkg/commands/run.go#L343-L346) drops the issues when there is an error. We report both. |
| [Biome](https://github.com/biomejs/biome/blob/480011558bf1b87f3a16b6df2d4728026ca05d88/crates/biome_cli/src/runner/mod.rs#L255) | One `run` method configures, checks, and reports for every command. Its [`Workspace`](https://github.com/biomejs/biome/blob/480011558bf1b87f3a16b6df2d4728026ca05d88/crates/biome_service/src/workspace.rs#L1-L52) is in a separate crate that the command line and the language server share.                                                                                                                                                                                                                                                                                         | That `run` method is in the command-line crate, where our rule tests couldn't use it. Commands supply a trait for each step, and ours don't vary enough to need that. `Workspace` keeps documents open between calls, but our runs read files afresh.                                                                                                                                                                                                              |
| [RuboCop](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L212)          | The runner finishes files in any order and reports them in input order. It [keeps the other cops' offenses](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/runner.rb#L586) when one cop fails. The language server reuses the runner.                                                                                                                                                                                                                                                                                                    | The language server reuses it through a [subclass](https://github.com/rubocop/rubocop/blob/d27a9d9c561ff6935ea25aac99632f86b2e4b030/lib/rubocop/lsp/stdin_runner.rb) that resets fields before each call. A field that someone forgets to reset has the same effect as one that a host forgets to set in `FileContext`.                                                                                                                                            |
| [Ruff](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_server/src/lint.rs#L228)     | The command line and the language server share `check_path`, which checks one file. Our equivalent is `lint_file`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | They share only functions for one file: this one, and [`lint_fix`](https://github.com/astral-sh/ruff/blob/56fa04b14a2e392f63f1e1fc52f45020d5b13ac9/crates/ruff_server/src/fix.rs#L76). File-set rules, budgets, and baselines belong to the whole run, and that is where our hosts drifted.                                                                                                                                                                        |

Two choices follow none of these tools. We found no spending limit in the code that we read, so
keeping the account with the host is our own design. None of them fixes every file before it
checks any, and the specification says why we do.

## Consequences

- A host can't skip a step or change the order. Only the run can start file-set rules, which
  visibility or `pup.ron` shall enforce.
- `--fix` without file-set rules now reports after it has fixed every file. A dry run prints
  every diff before the first finding. An interrupted run can have written files that it
  didn't check, as it already can with file-set rules.
- `fix` holds every file's text in memory until the checks finish. It already does so with
  file-set rules and in MCP.
- Rule tests use the same path as the command line, so they can test rules that read project
  references and linked files.
- A worker can open other files itself, and core can't give it fixed text for those. During a
  dry run or MCP `fix`, it reads the text on disk.
- Core gains code that runs Git and walks directories. It adds no dependency, because core
  already uses `ignore` outside the browser build.
- One parity test shall compare the hosts' findings, failures, and skipped rules.

The [CLI specification](../requirements/cli.md#one-owner-for-a-run) describes the behavior.
