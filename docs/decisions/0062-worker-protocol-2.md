---
status: accepted
date: 2026-12-13
visibility: public
---

# 0062: Reuse worker processes, and send a file once for all its rules

> [ADR 0063](0063-messagepack-for-workers.md) settles the decision below about JSON
> for every message. A plugin can now select MessagePack.

## Context

internal/631 reports
what stopped people from writing project rules as worker plugins:

- A rule got the decoded prose and nothing else. It couldn't check a file's name,
  its front matter, or the text of a code block.
- A finding needed a nonempty span of prose, so a rule couldn't report an empty
  file or a missing section.
- Each rule started a process for each file. Five Python rules that did nothing
  took about 1.5 seconds on 67 files.

We want projects to write rules in ordinary code instead of a pattern language.
The protocol therefore has to carry what such a rule needs, and stay cheap when
many rules run on many files.

[ADR 0008](0008-worker-plugins.md) chose one request and one response for each
process. It left long-lived workers for a later protocol, once measurements
justified them.

## Options

**How long a process lives.** One process per call keeps rules apart and needs no
lifecycle. One process per file would serve each file's rules together. A process
that lives for the whole run starts once, but one rule's state can reach the next
request.

**What one request covers.** A request for each rule and file is the simplest.
One request for a file can carry a list of rules, so the document is serialized
once.

**How a finding names its place.** The span could become optional, with no span
meaning the whole file. Or each finding could name the kind of place it reports.

## Decision

Version 2 of the [Plugin Communication Protocol](../../UBIQUITOUS_LANGUAGE.md#extension-vocabulary)
replaces version 1. The host speaks only version 2.

### Processes

A worker answers requests until the host closes its standard input. The host
starts a process when a plugin is first needed and reuses it for that plugin's
rules, adapters, extractors, and reporters. Each process handles one request at a
time. A request waits up to 50 ms for a busy process before the host starts
another, so fast rules share a process and slow rules run in parallel.

Processes live for one run. In a watch, the host starts new ones for each cycle.
It also replaces a process when the plugin's files change.

`timeout_seconds` limits each answer. When a process crashes, runs out of time, or
writes something that isn't a response, the host stops it. The rule that hadn't
answered fails by name on that file. A new process gets the remaining rules, and
the rules that had answered keep their findings. If a reused process ends before
it answers anything, the host asks a new one once, because the cause might be an
earlier request.

### Requests

A document request carries the file once, with a list of the rules to check. Each
rule gets its own response as soon as it finishes. Every response repeats the
request's number and the rule's export, so a late or stray answer can't count for
another file.

A request has the path relative to the configuration's directory, with `/`
separators. A file outside that directory has an absolute path, and standard input
has none. The host doesn't resolve symbolic links, because a rule about names has
to see the name that the user gave. The path is part of the rule's evaluation
identity, so a renamed file is checked again.

A rule's manifest entry asks for `prose`, `source`, or both. `source` is the exact
text of any text file. It's opt-in, because most prose rules don't need a second
copy of the document.

### Findings

Every finding names its location: a span of `prose`, a span of `source`, or the
`file`. The host checks each span against the snapshot it sent. A finding with no
location is invalid.

A whole-file finding has an empty span at the start of the file. Text reports
show line 1 with no excerpt, and JSON reports keep the empty span. Editors need a
range, and that's one. A baseline identifies the finding by its message, because no
text shows it, so a message that changes makes a new finding. An inline
suppression on line 1 hides it in Markdown, MDX, and HTML. In other formats, use a
path override or a baseline.

### Comparable tools

We reviewed these on 2026-12-13.

| Tool                                                                                                                                                                                                                                     | Behavior                                                                                                                              | What we do                                                                                                                                                        |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Bazel persistent workers](https://bazel.build/remote/persistent)                                                                                                                                                                        | Long-lived processes, one request at a time, for a build tool that runs compilers.                                                    | Follow. It's the closest match to rules in any language.                                                                                                          |
| [Bazel's worker rules](https://bazel.build/remote/creating)                                                                                                                                                                              | Only responses go to standard output. A bad response discards the worker. Changed worker files start a new one.                       | Follow all three. Our SDKs also send a rule's own output to standard error, so a `print` can't break the messages.                                                |
| Bazel keeps workers after a build by default                                                                                                                                                                                             | The next build starts warm.                                                                                                           | Reject. A process left behind surprises the user of a command-line linter, and startup is now a small part of a run.                                              |
| [Bazel multiplex workers](https://bazel.build/remote/multiplex)                                                                                                                                                                          | Several requests at once in one process.                                                                                              | Reject. Every rule author would need thread-safe code, and one crash would fail several files.                                                                    |
| [Nushell plugins](https://github.com/nushell/nushell/pull/12064)                                                                                                                                                                         | Moved from a process for each call to a process that stays up until it's idle.                                                        | Follow the move. Reject the idle timer, because our processes end with the run.                                                                                   |
| [RuboCop server](https://docs.rubocop.org/rubocop/usage/server.html)                                                                                                                                                                     | A daemon shared by later commands.                                                                                                    | Reject, for the same reason as Bazel's default.                                                                                                                   |
| [Oxlint JavaScript plugins](https://github.com/oxc-project/oxc/blob/main/apps/oxlint/src-js/plugins/lint.ts)                                                                                                                             | One call for each file, with the IDs of all its rules. One result or one error for the whole call.                                    | Follow the single call. Reject the single result, because a crash would lose findings from rules that had finished.                                               |
| [ESLint](https://eslint.org/docs/latest/extend/custom-rules) and Oxlint                                                                                                                                                                  | Rules run inside the linter's own JavaScript process.                                                                                 | Reject. Rules here can be in any language, and a crash must not end the run.                                                                                      |
| [ESLint](https://eslint.org/docs/latest/extend/custom-rules)                                                                                                                                                                             | Every rule can read the path and the source.                                                                                          | Follow for the path. Depart for the source, which a rule requests.                                                                                                |
| [dprint process plugins](https://github.com/dprint/dprint/blob/main/docs/process-plugin-development.md)                                                                                                                                  | A binary message format.                                                                                                              | Reject. A script can read a line of JSON with no library, and most of the time goes to the rules.                                                                 |
| [Bazel](https://bazel.build/remote/creating) and [Nushell](https://www.nushell.sh/contributor-book/plugin_protocol_reference.html) message formats                                                                                       | Bazel uses Protocol Buffers unless a worker asks for JSON. Nushell accepts JSON or MessagePack, and recommends MessagePack for speed. | Depart for now. We have only JSON, so a worker needs no library and a person can read the messages. It's the [second decision to revisit](#decisions-to-revisit). |
| [pre-commit](https://pre-commit.com/)                                                                                                                                                                                                    | Passes batches of paths, and the tool reads the files.                                                                                | Reject. The host may be checking standard input or an unsaved editor buffer, and the file could change after the host reads it.                                   |
| [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html) and [SonarQube](https://docs.sonarsource.com/sonarqube-server/latest/analyzing-source-code/importing-external-issues/generic-issue-import-format/) | A finding with no region is about the whole file.                                                                                     | Follow the meaning. Depart on the default, because a rule has to ask for it.                                                                                      |
| [RuboCop's `add_global_offense`](https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/base.rb)                                                                                                                                 | A separate call for a problem with "no particular location". It allows no correction.                                                 | Follow the explicit call. Depart on corrections: a rule can insert the missing text.                                                                              |
| [Semgrep](https://docs.semgrep.dev/cli-reference)                                                                                                                                                                                        | Stops a rule on a file after 5 seconds, and skips the file after three timeouts.                                                      | Follow a limit for each rule and file. Reject the skip, because each skipped rule would be a check that didn't run.                                               |

The research has more tools and the
evidence for each row.

## Measurements

Median times for a whole run on a 10-core Apple laptop with debug builds. The rules
do nothing, so these are the costs of the protocol and the host. The files average
8 KB.

| Run                                           | Version 1 | Version 2 |
| --------------------------------------------- | --------- | --------- |
| 67 files, no rules                            | 37 ms     | 38 ms     |
| 67 files, 1 Python rule                       | 354 ms    | 90 ms     |
| 67 files, 5 Python rules                      | 1,473 ms  | 103 ms    |
| 67 files, 5 Python rules that use the SDK     |           | 120 ms    |
| 67 files, 20 Python rules                     |           | 135 ms    |
| 67 files, 1 Python rule that waits 100 ms     | 1,333 ms  | 1,126 ms  |
| 67 files, 5 rules in `/bin/sh`                | 611 ms    | 759 ms    |
| 2,010 files, no rules                         | 682 ms    | 369 ms    |
| 2,010 files, 1 Python rule                    | 9.2 s     | 1.0 s     |
| 2,010 files, 5 Python rules                   | 45.5 s    | 1.4 s     |
| 2,010 files, 20 Python rules that use the SDK |           | 2.5 s     |

Five rules now cost less than one did. Another rule adds about 0.05 ms for each file.

Shell rules got slower. The shell starts faster than Python, so reuse saves less, and
its `read` takes one byte at a time from a pipe. A rule that starts quickly and reads
little of a large file gains nothing from version 2.

The large runs also needed two fixes in the host. It combined reports one file at a
time, which took quadratic time, and it identified a plugin's programs again for
each rule.

## Decisions to revisit

Each of these was the simplest choice that met today's measurements. The list is in
the order that we expect to need it.

| Decision                                              | What it costs                                                                                                                                                                             | Revisit when                                                                                          | What we'd try                                                                                                                                                                                                                                                                                                                                                                                       |
| ----------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Processes end with each run                           | An editor check or a pre-commit hook starts the language runtime and the plugin's imports every time.                                                                                     | Startup is most of an editor check, or a plugin imports something slow, such as a language model.     | Keep processes for the life of the language server and of a watch, where the user has already started something that stays up.                                                                                                                                                                                                                                                                      |
| JSON for every message                                | Python takes 0.06 ms to parse a 10 KB file sent as both prose and source. One regular expression over the same file takes 0.12 ms. Facts are worse: 7.6 MiB of small records takes 47 ms. | Encoding and parsing take more than a fifth of a run in a profile, or fact requests often pass 1 MiB. | For documents, a JSON header followed by the raw text, which needs no library. For facts, a binary format. Protocol Buffers has a schema and generated code. MessagePack has the same data model as JSON, so it needs neither. Either one adds a library to each worker, so JSON would stay for scripts. internal/638 tracks this. |
| One file in each request                              | Each file waits for a round trip through a pipe.                                                                                                                                          | A run over thousands of small files spends more time waiting than checking.                           | Send the next request before the last answer arrives. The request numbers already allow it.                                                                                                                                                                                                                                                                                                         |
| A separate request for each set of inputs             | A plugin with rules for `prose`, for `source`, and for both sends the file three times. Rules with named inputs get one request each.                                                     | A plugin has many rules with named inputs, or files are large.                                        | One request with every input that the plugin's rules need. The SDK would then have to hide the inputs that a rule didn't ask for.                                                                                                                                                                                                                                                                   |
| Rules from one plugin run one after another on a file | One slow rule delays the others in its plugin.                                                                                                                                            | Authors split plugins only to get parallel rules.                                                     | Split one file's rules between processes when some are slow.                                                                                                                                                                                                                                                                                                                                        |
| A request waits 50 ms before another process starts   | The number came from Python's startup time on one laptop. It's too long for a compiled worker, and too short for one with slow imports.                                                   | Runs use too few or too many processes on real plugins.                                               | Measure each plugin's startup and wait for about that long.                                                                                                                                                                                                                                                                                                                                         |
| The host can't see what a rule reads or remembers     | A watch finds changes to other files late, results can't be cached, and a rule that keeps state between files can give wrong findings.                                                    | We cache results between runs, or someone reports findings that depend on the order of files.         | Let a manifest declare the files that a rule reads. Add a test mode that checks files in two orders and compares the findings.                                                                                                                                                                                                                                                                      |

The JSON times are for Python 3.15 on an Apple laptop. At least 0.01 ms of the 0.06 ms
is decoding UTF-8, which any format has to do for Python.

## Consequences

- A worker that handled one request and stopped still works, because the host
  starts another. It just doesn't get faster. A worker that reads its standard
  input to the end before it answers now runs out of time.
- A rule's module-level state stays between files. A rule has to give the same
  findings whatever it checked before. The host can't detect one that doesn't.
- Several rules from one plugin run one after another on a file. A slow rule
  delays the others, so put it in its own plugin. Different files still run in
  parallel.
- Rules that take [named inputs](0034-named-worker-inputs.md) use the same
  processes, but still get one request for each rule. Their findings still cite
  facts. Each fact already named its file's path.
- Workers still can't receive some views that built-in rules use: PDF structure,
  image pixels, website captures, and the parsed structure of HTML and email.
- The host doesn't know which other files a rule reads, so a watch finds changes
  to them only at its next timed refresh. [ADR 0059](0059-project-rule-locality.md) covers how other
  tools declare this.
- Golden behavior is in the [rules spec](../requirements/rules.md#worker-plugins).

This supersedes ADR 0008's use of one process for each request and its limit to
prose spans. Its trust model, manifests, and version pins are unchanged.
