---
status: accepted
date: 2026-12-13
visibility: public
---

# 0061: Stopping a program also stops what it started

## Context

Plugin workers, format adapters, and command extractors run as child processes.
Cancelling a check or reaching a deadline killed only the program that core
started. [ADR 0011](0011-resident-core-cancellation.md) accepted that limit.

Many workers are launchers: a shell script, `uv run`, or `npx` starts the real
work in another process. Killing the launcher left that process running. In an
editor or watch session, each edit could leave one more behind, still using the
CPU or paying for requests.

## Options

- **Keep killing the direct child.** Every plugin author then has to forward the
  stop to descendants, which a killed launcher can't do.
- **Walk the process tree.** A process that starts during the walk is missed, and
  an orphan no longer names its ancestor.
- **Give each program a process group, and kill the group.** The operating system
  tracks membership. A terminal then stops sending its signals to those programs,
  so the host has to act on every signal that ends it.

## Decision

On Unix, a host that opts in starts each program in its own process group. To
stop a program, core kills the group. It reads the program's pipes to the end
before it reaps the program, because the group's number can't be reused until
then.

Only a host that owns its process opts in, with `process_groups::contain`. It
must call `process_groups::stop_all` when a signal ends it. The `omnicaliber`
command does both for every subcommand. The Python and JavaScript bindings don't,
because their host process decides how to handle signals. Their programs stay in
the host's group, so a terminal's Ctrl-C reaches them all.

A program that exits normally may leave a process running, if that process holds
none of the program's pipes. Core doesn't kill it.

Comparable tools, reviewed on 2026-12-13:

| Tool                                                                                                                          | Behavior                                                                                                                            | What we do                                                                                              |
| ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| [cargo-nextest](https://nexte.st/docs/design/architecture/signal-handling/)                                                   | One process group for each test. It sends `SIGTERM`, waits up to 10 seconds, then sends `SIGKILL`. On Windows it ends a job object. | Follow the group for each program. Depart on the grace period and on Windows.                           |
| [GNU `timeout`](https://www.gnu.org/software/coreutils/manual/html_node/timeout-invocation.html)                              | Runs the command in a background group and signals it. `--foreground` gives up on the command's children.                           | Follow the group.                                                                                       |
| [Bazel's process wrapper](https://raw.githubusercontent.com/bazelbuild/bazel/master/src/main/tools/process-wrapper-legacy.cc) | A new session for each action. It kills the group even after the action exits normally.                                             | Depart: keep what a successful program leaves, such as a compile server that makes the next run faster. |
| [Python `subprocess`](https://docs.python.org/3/library/subprocess.html)                                                      | Kills the direct child on a timeout. `process_group` and `start_new_session` are options for the caller.                            | Follow for the bindings, where the host owns its signals.                                               |
| [cargo-nextest leak detection](https://nexte.st/docs/features/leaky-tests/)                                                   | Reports a test whose child still holds its output. The test passes by default.                                                      | Depart: a held pipe runs out the deadline and fails, because the output might be incomplete.            |

We send no `SIGTERM` first. A worker reads one request and writes one answer, so
it has nothing to save, and a grace period would delay each edit in an editor.

## Consequences

- A descendant that starts its own session or group escapes. That takes a
  deliberate call, so containment isn't a sandbox.
- `SIGKILL` sent to `omnicaliber` itself can't be handled. Its programs then end
  when they read or write a closed pipe, or run to completion.
- A program can't read from the terminal, because it's in a background group. One
  that prompts for a password stops until its deadline.
- `SIGQUIT` ends `omnicaliber` without a core dump.
- A hangup leaves programs running when both output streams are redirected. Safe
  Rust can't tell whether `nohup` asked to ignore hangups, so a process with no
  terminal output keeps the system's handling.
- `SIGSTOP` from Ctrl-Z stops `omnicaliber` but not its programs.
- On Windows, only the direct child is killed. Job objects would fix that, but the
  workspace forbids `unsafe` code and has no tested dependency for them yet.
- Golden behavior is in the [image spec](../requirements/images.md#process-deadlines)
  and the [CLI spec](../requirements/cli.md#interrupting-a-run).

This supersedes ADR 0011's statement that containing descendants is no stronger
than `kill_on_drop`. Its cancellation contract is unchanged.
