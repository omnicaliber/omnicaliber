---
status: accepted
date: 2026-12-01
visibility: public
---

# 0008: Load local plugins through versioned workers

> [ADR 0058](0058-worker-plugins-in-the-main-run.md) replaces the separate plugin
> command in this record. Worker rules run in `omnicaliber FILE...`.
>
> [ADR 0062](0062-worker-protocol-2.md) replaces version 1 of the protocol. Worker
> processes now serve many requests, and a rule can read a file's path and source.

## Context

internal/80 requires local
rules, format adapters, and reporters that work without rebuilding the CLI.
The phrase rule in `examples/plugins` must inspect decoded prose in Markdown,
HTML, and a separately supplied `.notes` adapter. A reporter must consume the
completed run, including failures and unevaluated work.

[ADR 0004](0004-domain-extension-boundaries.md) deferred runtime loading while
establishing subsystem ownership. This record supersedes that deferral only.
Its ownership boundaries and the synchronous SDK contracts remain in force.

## Options

Rust library composition keeps borrowed artifacts and typed rules in one
process. It remains useful for embedding, but adding the example adapter would
require rebuilding a host. Python and JavaScript composition also requires a
host for those languages; it does not provide local loading in the Rust CLI.

Native shared libraries can avoid serialization, but require a deliberate ABI
and ownership policy. `abi_stable` supplies compatible types and load-time
checks. Using it would still require a new interface for our borrowed data,
panic handling, and plugin lifetime. Rust's ordinary ABI is not that contract.

Wasm offers portable binaries and a capability boundary. dprint and Extism show
how Rust hosts can use it. Our examples could exchange the same prose and
report payloads through Wasm, but the CLI would need a runtime, guest build
instructions, resource limits, and host-function policy.

A worker process can run the Rust phrase example or a Python script with the
same JSON messages. It adds process startup and copying, but keeps interpreter
selection and package installation outside the core. It also permits deadlines
around pipe I/O and contains worker crashes. See the
Rust comparison.

## Decision

Use one request and one response per worker process, with Plugin Communication Protocol
version 1.
The `plugins` CLI subcommand loads explicit JSON manifests and policies. Native
Rust executables and interpreter-based workers use the same contract. A process
must finish successfully before its response counts as completed work.

Adapters supply decoded fragments mapped to the captured original source.
Rules receive prose and return UTF-8 prose ranges. The host validates ranges
and captures original evidence. Execution assembles a whole-run report; text
and worker reporters consume it after the host computes completion and gate.

A manifest declares its identity, exact release version, protocol compatibility,
exports, capabilities, and option schemas. Policies pin versions and name every
enabled rule. Ordered path overrides replace individual rule options. No
implicit recommended bundle, package discovery, or upgrade-based activation
occurs. Installed packages use explicit manifest paths and their own lockfiles.

Workers may await asynchronous work internally. The host awaits process exit,
with a deadline covering pipe transfers. Cancellation stops pending work and
drops the active process future; completed results remain reportable. The CLI
handles Ctrl-C through the same cancellation token. Reporter failures return an
error status and fall back to text so completed findings remain visible.

Version 1 provides no host provider callbacks, paid-call budget, or edits.
Loaded code is trusted and inherits process permissions and environment.
A worker is not a sandbox. The host terminates its direct child; it does not
promise to terminate detached descendants or limit their memory or network use.

## Consequences

The existing CLI and SDK runners keep their contracts. The explicit plugin
subcommand has its own policy file; it rejects unrelated built-in flags rather
than ignoring baseline, provider, or budgeting settings. Combining built-in
and plugin policies is not part of version 1.

Process startup is paid per adapter, rule, and report invocation. No throughput
claim follows from this choice. Persistent workers or Wasm may use a future
protocol after measurements justify the added lifecycle requirements.

Version 1 covers UTF-8 prose only. New capabilities, host provider access,
and edits need a versioned design and contract tests. Breaking wire changes
require a new protocol number, migration documentation, and updated examples.
Hosts reject unsupported versions; they do not reinterpret old payloads.

## Ownership and enforcement

Plugin policies live in `config::plugins`. The `plugins` host owns manifest
loading, source reads, and worker transport. `execution::plugins` owns check
sequencing, evidence grounding, and completion; `finding_management` evaluates
gates from captured coverage and findings; `execution::plugin_results`
owns the whole-run data contract. `reporting` renders captured results. The CLI
handles signals during both execution and reporting and chooses output behavior.

The architecture boundaries describe permitted imports.
Cargo-pup prevents pure analysis, rules, finding management, and reporters from
importing the plugin host. It also guards declarative configuration, data-only
results, host-mediated execution I/O, and the shared process adapter. CI checks
both the library and separate fixtures that must fail on forbidden imports.

## Relation to established linters

ESLint loads plugins in-process as JavaScript and runs them synchronously; Oxc
runs native Rust rules with an experimental in-process JavaScript-plugin path;
Biome largely
forgoes third-party plugins. This record runs extensions out-of-process instead,
one request and one response over JSON on stdio. That buys a reliability
boundary (a worker crash cannot take down the host) and language-agnostic
authoring (the same contract serves Rust, Python, and shell workers), at the
cost of a process spawn per invocation that in-process models avoid. Built-in
rules stay a closed, typed set, as Ruff and Oxc keep their native rules; the
open extension surface here is the worker tier, not the built-ins.
