---
visibility: public
---

# Language server

`omnicaliber server` runs a Language Server Protocol server over stdio so an
editor sees the same findings the CLI produces, as diagnostics on the live
buffer. The transport, protocol floor, and position-encoding placement are fixed
by [ADR 0027](../decisions/0027-language-server-transport.md); this spec is the
observable contract.

The server is a resident host over the built analysis core, like the
[watch loop](cli.md#watch-mode) and the [MCP server](mcp.md). It adds a change
feed and a transport; it does not add rules. It runs no rule that calls a model,
so an editing session cannot spend.

## Invocation

- `omnicaliber server` shall speak JSON-RPC over stdio and run until the
  client sends `shutdown` followed by `exit`, or closes the pipe. stdout carries
  the protocol, so nothing else shall write to it; operational messages go to
  standard error.
- `--root DIR` shall set the workspace root, defaulting to the current directory.
  The CLI's [configuration search](cli.md#configuration-search) shall start there.
  If it finds nothing at launch, the server shall say on standard error that the
  default rules apply. The server
  shall resolve it to an absolute path once at startup without changing the
  process working directory.
- The local server shall reject cache and credential options. It shall neither
  read credentials nor create a persistent cache.
- The server shall run only rules that need no model, network, or other project
  files, so no editing session spends. It shall
  [name the others once](#rules-that-need-a-service). The opt-in paid path is out
  of scope for this server and tracked separately.

## Initialization and position encoding

- On `initialize` the server shall negotiate `positionEncoding`. It shall
  advertise `utf-8` when the client lists it in `general.positionEncodings`, and
  otherwise `utf-16`, which every client supports. The negotiated encoding shall
  govern every `Position` the server emits and every `Position` it reads back,
  for the life of the session.
- The server shall convert between its internal UTF-8 byte spans and wire
  `Position` columns at one layer. A column shall be measured as code units in
  the negotiated encoding (UTF-8 bytes, UTF-16 code units, or UTF-32 scalar
  values) from the start of the line. No finding or fix shall reach the wire as a
  raw byte column. This is the defining correctness rule for prose and
  multilingual documents, where a line with a non-ASCII character before a span
  would otherwise misplace every column after it.
- The server shall advertise its capabilities on `initialize`: full-document
  text sync, pull diagnostics, and quick-fix code actions. It shall report its
  name and version in `serverInfo`.

## Document lifecycle

- The server shall maintain an in-memory document cache keyed by document URI.
  `textDocument/didOpen` shall insert the buffer and its version;
  `textDocument/didChange` shall replace it (full-document sync sends the whole
  buffer, so the last content change is the new text) and update the version;
  `textDocument/didClose` shall drop it.
- Analysis input shall be the in-memory buffer, never a re-read of the path from
  disk, so unsaved edits are linted. The buffer is fed through the same parse and
  eligibility pipeline the CLI feeds stdin.
- A `file://` document URI shall resolve to a filesystem path for format
  detection (by extension) and path-scoped configuration. The path identity does
  not require the file to exist on disk.
- A file with a missing or [unknown extension](cli.md#unknown-extensions) shall
  get one whole-document error unless a rule declares it as an
  [exact text input](rules.md#exact-text-inputs). An `untitled:` buffer with no extension was never
  saved, so it shall read as Markdown.
- [`omnicaliber/sync`](rules.md#synced-values) reads linked files from open
  buffers before the disk, so an unsaved edit to a target is compared. The
  checkout root is the Git work tree containing the workspace root, or the
  workspace root itself. The server takes no base revision, so the rule's
  [co-change](rules.md#co-change) check doesn't run, and the report records the
  omission.
- The server shall advertise `interFileDependencies: true`. When the client
  supports `workspace/diagnostic/refresh`, declared in
  `workspace.diagnostics.refreshSupport`, the server shall send it when a
  buffer opens, changes, or closes and another document's checks can read that
  file, so the client re-pulls every open document. Include plain text and
  unknown formats because another buffer can name them in a comparison.
  Refresh even in untrusted workspaces. Built-in comparisons need no
  external program.

## Diagnostics

- The server shall serve pull diagnostics (`textDocument/diagnostic`, protocol
  3.17) and shall not push `publishDiagnostics`. A diagnostic result shall be a
  full report computed against the current cached buffer, so the result the
  client reconciles is always tied to a document it can name. A request for a
  document not in the cache shall return an empty full report.
- Each reportable finding shall map to one `Diagnostic`: the resolved display
  severity to `DiagnosticSeverity` (`error`, `warning`, `info` to `Error`,
  `Warning`, `Information`), the rule identifier to `code`, a first-party rule's
  [documentation link](rules.md#links-to-rule-documentation) to
  `codeDescription.href`, `omnicaliber` to `source`, and the finding message to `message`. A model confidence, when
  present, shall append a space and then `(confidence X.XX)` to the message,
  matching the CLI text diagnostic.
- The severity and confidence policy shall resolve exactly as it does for a
  check: a finding below its rule's confidence threshold shall be omitted, and
  resolved severity shall come from effective configuration. Diagnostics are a
  view, like the CLI's output formats; they shall not change which rules run.
- Buffers shall run through the same [format views](cli.md#format-views) and
  finalization step as `check`, and the display filter shall omit findings
  below their confidence threshold. A rule that
  [can't check the file](rules.md#rules-that-cant-check-a-file) shall be skipped
  without a diagnostic. Each failure message shall name the failing
  rule or input stage.
- A per-file input or parse failure shall surface as a single `Diagnostic` of
  `Error` severity at the start of the document, so a malformed buffer is visible
  in the editor rather than silently empty, and shall also be logged to standard
  error. This includes a file whose rules are all skipped. The command line
  [passes such a file](rules.md#rules-that-cant-check-a-file) because it reports the skips,
  which the editor doesn't show. The editor also keeps the parse error when
  [linked-source rules report no targets](rules.md#scope-and-evidence)
  because it doesn't display rule coverage.
- A failure with a known location, such as a
  [mistake in a directive](finding-management.md#mistakes-in-directives), shall mark
  that location instead.

## Code actions

- The server shall answer `textDocument/codeAction` with quick-fix actions built
  from the shipped [fix engine](../decisions/0019-fix-application-and-validation.md).
  For each finding whose primary span intersects the requested range and that
  carries a fix, the server shall return a `CodeAction` of kind `quickfix` whose
  `WorkspaceEdit` replaces the fix's edit spans with their replacement text, with
  ranges in the negotiated encoding.
- A `safe` fix shall be marked `isPreferred`. An `unsafe` fix shall be offered
  with its title marked unsafe, applied only when the user selects it, never
  automatically. A `display`-tier fix is never applied and shall not be offered
  as a code action.
- A code action shall carry the diagnostic it resolves so the editor can
  associate the fix with its finding.

## Configuration as server identity

- The server shall treat the discovered configuration, the selected ruleset,
  and provider settings as part of its identity. Every diagnostic and code-action
  request shall resolve configuration afresh for the target path, so a change to
  the configuration file is reflected without restarting the server and a stale
  ruleset is never served.

## Rules that need a service

The server leaves out rules that need a model, the network, or other project
files, including worker rules that call models and
[file-set rules](rules.md#rules-over-file-sets). It also leaves out a rule when
only a model could decide whether the buffer has the
[type that the rule requires](rules.md#conceptual-types). The command line and the
[MCP server](mcp.md#the-same-rules-as-the-command-line) run them. An edit can
trigger a check at any time, and a paid call or a network request at that rate
isn't something the user asked for.

- When a check leaves out a rule that could check the open document, the server
  shall send one `window/showMessage` warning. It shall name each rule with the
  [services](rules.md#services-that-rules-need) that it needs, or say that a
  file-set rule compares several files. The server doesn't list the files of a set, so
  it names the rule for any document where the rule is on. It shall say
  that the `omnicaliber` command runs them.
- The server shall warn again only when a check leaves out a rule that no document
  left out before it, such as one that the user just enabled. The warning shall
  name the checked document's rules. Further edits shall send nothing.
- These rules shall add no diagnostic, and a directive that names one shall not be
  reported as unused.

These comparisons were checked on 2026-12-12:

| Tool                                                                                                                                                                                       | What it does                                                                                                                                                                                                                                                           | What we follow                                                                     | What we don't follow, and why                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [SonarQube for IDE](https://github.com/SonarSource/sonarlint-core/blob/master/backend/core/src/main/java/org/sonarsource/sonarlint/core/plugin/skipped/SkippedPluginsNotifierService.java) | After an analysis, it tells the editor once for each language plugin that it skipped because Java or Node.js is missing or too old.                                                                                                                                    | One message, only when an open file is affected, and no repeat for the same cause. | Its handling of single rules. Rules that run only on the server appear in a [debug log](https://github.com/SonarSource/sonarlint-core/blob/master/backend/core/src/main/java/org/sonarsource/sonarlint/core/active/rules/ActiveRulesService.java) and the [documentation](https://docs.sonarsource.com/sonarqube-for-vs-code/using/rules), where a user who sees no findings won't look. |
| [typescript-eslint](https://github.com/typescript-eslint/typescript-eslint/blob/main/packages/utils/src/eslint-utils/getParserServices.ts)                                                 | A rule that needs type information throws when the configuration doesn't supply it. The error names the cause and links the fix. Its [project service](https://typescript-eslint.io/blog/project-service/) gives lint runs the same type information that editors use. | A missing service is never silent, and the message says how to supply it.          | Stopping the run for an unnamed rule. One configuration serves the CLI and both servers, so the other rules' findings must survive.                                                                                                                                                                                                                                                      |
| [Ruff language server](https://github.com/astral-sh/ruff/blob/main/crates/ruff_server/src/session/index/ruff_settings.rs)                                                                  | It sends `window/showMessage` when it can't load settings, and tells the user to read the logs.                                                                                                                                                                        | `window/showMessage` for a problem that belongs to the session and not to a line   | Sending the user to the logs. Our message names the rules.                                                                                                                                                                                                                                                                                                                               |

## Executables named by configuration

Architecture: [ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md).

- `omnicaliber server --allow-config-commands DIR` shall let the server start
  [plugins](rules.md#worker-plugins), including adapters, that a configuration in
  `DIR` or below it names. Otherwise it shall start none and shall run the
  remaining rules. Only the launch command shall grant this. The path rules,
  help text, and [comparable tools](mcp.md#executables-named-by-configuration) are
  the same as for the MCP server's flag.
- A blocked rule is an enabled worker rule, or a built-in rule whose input comes
  from a blocked adapter. When a check finds a blocked rule, the server shall send
  one `window/showMessage` warning that names the blocked rules and the flag. It
  shall warn again only when a rule becomes blocked that no document had blocked
  before the check. Blocked rules shall not add a diagnostic to every document.
- A directive that names a blocked rule shall not be reported as unused.
- For a trusted configuration, worker rules shall read the open buffer, and
  named `sources` shall use an open buffer before the file on disk. A change to a
  named source shall send the same refresh as a change to a linked file.
- A finding whose position is in a named source shall appear at the start of the
  checked document, with that file, line, and column in its message.
  For a linked comparison, include the occurrence URI and range in
  `relatedInformation`. Encode the range from the peer text the rule read,
  including unsaved changes. A document diagnostic can only underline
  text in the requested buffer.
- Each check starts the [worker processes](rules.md#worker-processes) that it needs
  and ends them when it finishes. The server shall check at most four documents at
  once.

## Stopping work

- Requests shall run beside the receive loop, so a slow check of one document
  doesn't delay another, up to the limit above.
- An edit to a document, or closing it, shall stop the checks of that document
  and the worker processes that they started. A diagnostic request shall then fail with
  `ServerCancelled` and ask the client to pull again. A code-action request shall
  fail with `ContentModified`.
- `$/cancelRequest` shall stop a running request, which shall fail with
  `RequestCanceled`.
- `shutdown` shall cancel running requests and respond to each before it responds
  itself. `exit`, or a closed pipe, shall cancel them and end the process.

Evidence: [running requests](../../omnicaliber-cli/src/lsp/running.rs) and
[protocol tests](../../omnicaliber-cli/tests/server.rs).

## Not in this server

- No remote model calls, budget, or spending; no `publishDiagnostics` push; no
  incremental document sync; no workspace diagnostics; no hover, completion, or
  go-to-definition. Image and other binary inputs are not served over a text
  buffer: a buffer whose path selects a format other than a text document
  (PDF, DOCX, image, or audio) gets one whole-document error naming the
  format, and no extractor runs. These are deferred with the paid resident path, pending the edit-time
  latency measurement the watch-and-daemon study
  gates on.

## Evidence

[Server host](../../omnicaliber-cli/src/lsp.rs),
[buffer lint entry](../../omnicaliber-cli/src/server_context.rs), and
[LSP tests](../../omnicaliber-cli/src/lsp.rs). The protocol-and-implementation
rationale is the
language-server study.
