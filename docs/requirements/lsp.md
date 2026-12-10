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
feed and a transport; it does not add rules. The first cut runs deterministic
rules only and makes no remote model call, so an editing session cannot spend.

## Invocation

- `omnicaliber server` shall speak JSON-RPC over stdio and run until the
  client sends `shutdown` followed by `exit`, or closes the pipe. stdout carries
  the protocol, so nothing else shall write to it; operational messages go to
  standard error.
- `--root DIR` shall set the workspace root used to discover configuration and
  resolve path-scoped overrides, defaulting to the current directory. The server
  shall resolve it to an absolute path once at startup without changing the
  process working directory.
- Shared cache and credential flags, including `--cache-dir`, `--env-file`,
  and `--no-env-file`, shall be accepted after `server`. Local-only
  diagnostics shall not read credentials or create a persistent cache.
- The server shall run only local, deterministic rules. A rule that needs a
  remote model shall be dropped from every file's effective selection rather
  than run, so no editing session spends. The opt-in paid path is out of scope
  for this server and tracked separately.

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

## Diagnostics

- The server shall serve pull diagnostics (`textDocument/diagnostic`, protocol
  3.17) and shall not push `publishDiagnostics`. A diagnostic result shall be a
  full report computed against the current cached buffer, so the result the
  client reconciles is always tied to a document it can name. A request for a
  document not in the cache shall return an empty full report.
- Each reportable finding shall map to one `Diagnostic`: the resolved display
  severity to `DiagnosticSeverity` (`error`, `warning`, `info` to `Error`,
  `Warning`, `Information`), the rule identifier to `code`, `omnicaliber` to
  `source`, and the finding message to `message`. A model confidence, when
  present, shall append a space and then `(confidence X.XX)` to the message,
  matching the CLI text diagnostic.
- The severity and confidence policy shall resolve exactly as it does for a
  check: a finding below its rule's confidence threshold shall be omitted, and
  resolved severity shall come from effective configuration. Diagnostics are a
  view, like the CLI's output formats; they shall not change which rules run.
- A per-file input or parse failure shall surface as a single `Diagnostic` of
  `Error` severity at the start of the document, so a malformed buffer is visible
  in the editor rather than silently empty, and shall also be logged to standard
  error.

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

- The server shall treat the discovered configuration, the selected rule set,
  and provider settings as part of its identity. Every diagnostic and code-action
  request shall resolve configuration afresh for the target path, so a change to
  the configuration file is reflected without restarting the server and a stale
  rule set is never served.

## Not in this server

- No remote model calls, budget, or spending; no `publishDiagnostics` push; no
  incremental document sync; no workspace diagnostics; no hover, completion, or
  go-to-definition. Image and other binary inputs are not served over a text
  buffer. These are deferred with the paid resident path, pending the edit-time
  latency measurement the watch-and-daemon study
  gates on.

## Evidence

[Server host](../../omnicaliber-cli/src/lsp.rs),
[buffer lint entry](../../omnicaliber-cli/src/server_context.rs), and
[LSP tests](../../omnicaliber-cli/src/lsp.rs). The protocol-and-implementation
rationale is the
language-server study.
