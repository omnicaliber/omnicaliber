---
visibility: public
---

# Local MCP server

A local [Model Context Protocol](https://modelcontextprotocol.io) server lets an
AI agent check documents it generates and act on the findings. See
[ADR 0017](../decisions/0017-local-mcp-server.md) for the architecture and
[ADR 0020](../decisions/0020-mcp-budget-gated-paid-rules.md) for the opt-in
budget that admits model-backed rules.

## Transport and invocation

- `omnicaliber mcp` shall run a Model Context Protocol server over **stdio**:
  JSON-RPC on stdin and stdout, with no network port and no authentication.
- The server shall write only JSON-RPC protocol messages to stdout. All
  diagnostics shall go to stderr.
- The server shall run until its client disconnects (stdin reaches end of file),
  then exit successfully.
- `--root DIR` shall set the workspace root used to resolve relative paths and
  discover configuration; it shall default to the current directory. Loading a
  workspace shall not change the process working directory.
- Cache and credential options shall be accepted after `mcp`.
  `--env-file FILE` shall override the workspace `.env`; `--no-env-file` shall
  disable dotenv loading. Process environment credentials take precedence.
  `--cache-dir DIR`, `--cache-ttl-seconds`, `--cache-namespace`, and `--no-cache`
  shall govern decision caching as they do for CLI checks. URL caching shall
  share the selected directory and bypass setting. Relative cache, dotenv, and
  budget paths shall resolve against the workspace root. Local-only mode shall
  not read credentials.
- Configuration shall be discovered in the workspace root exactly as the CLI
  discovers it: `omnicaliber.json` or `omnicaliber.json5`, else the default
  rules. Configuration is re-read on each `lint`, `fix`, or `describe` call, so edits between calls
  take effect without restarting the server.
- `--budget FILE` shall opt the server into model-backed rules, metered against
  the JSON5 budget assumptions in `FILE` (the format the CLI `--budget` flag
  reads). Without it the server shall stay local-only and incur no remote spend.
  With it, credentials shall come from `OPENROUTER_API_KEY` in the environment
  or a `.env` in the workspace root, never from the MCP connection; the server
  shall fail to start if the key is absent or the budget does not price the
  configured model. The budget and provider are fixed at launch and shared
  across all calls, so the USD ceiling is cumulative over the session.

## Tools

- The server shall advertise the tools capability and expose exactly four
  read-only tools: `lint`, `fix`, `list_rules`, and `describe`. It shall expose no tool
  that modifies files.
- Each tool and each tool parameter shall carry a static, human-authored
  description. Descriptions shall not interpolate file contents or other
  untrusted input.

### `lint`

- `lint` shall accept `paths`: a non-empty list of workspace-relative file
  paths. An empty list shall fail. A path that is absolute, contains a `..`
  component, or equals `-` shall fail without reading any file. The check is
  lexical and does not resolve symlinks, matching how the core normalizes
  paths; a symlink inside the workspace that targets a file outside it is
  followed, which this local, read-only surface accepts.
- `lint` shall accept optional `min_severity` (`info`, `warning`, or `error`),
  a display filter that hides findings below the given level without changing
  which rules run or whether the run blocks. It shall default to `info`.
- `lint` shall accept optional `rules`: a list of rule IDs to run. When omitted
  or empty, every applicable rule shall run. This list narrows what runs; it
  shall not enable a model-backed rule on a server started without `--budget`.
- Without `--budget`, `lint` shall run only rules that need no remote model: a
  rule requiring a remote model shall never run, whatever `rules` requests, so a
  call cannot incur paid-check spending. With `--budget`, model-backed rules
  shall run and shall be metered against the session budget. When the budget is
  exhausted, further remote requests shall be refused (fail closed) and the run
  shall continue with the work it could afford; refused work shall not imply the
  files are clean.
- `lint` shall return structured content with `findings`, `errors`, `blocking`,
  `incomplete`, and `budget`. Each finding shall carry `path`, `rule`,
  `severity`, `message`, optional one-based `line` and `column`, optional
  `confidence`, and `blocking` (whether the finding gates the run). `blocking`
  at the top level shall be true when any finding gates the run.
- `incomplete` shall be true when coverage may be partial: a per-file failure
  occurred, or the budget skipped a model-backed request this call. An empty
  `findings` list with `incomplete` true shall not be read as a clean result.
- `budget` shall be present only on a budgeted server and shall report the
  configured `limit_usd` (when set), the cumulative session `spent_usd`, and the
  count of `skipped_requests` refused by the budget during this call.
- A per-file failure shall appear in `errors` and shall not imply the inspected
  files are clean.

### `fix`

- `fix` shall accept a non-empty `paths` list, validated lexically as for `lint`,
  optional `rules`, and `unsafe_fixes`, which defaults to false. All paths shall
  pass lexical validation before any input file is read.
- The tool shall return proposed content without writing files. It shall use the
  deterministic fix engine from [ADR 0019](../decisions/0019-fix-application-and-validation.md),
  selecting safe fixes by default and unsafe fixes only on opt-in. Display-only
  fixes shall never apply. Suppressions shall filter findings before fixing.
- Configuration and path overrides shall resolve as for `lint`. Without a
  launch budget, model-backed rules shall be omitted. With a budget, they shall
  run once after the deterministic fix loop against the proposed text, or the
  original file if the loop failed. These calls shall share the session account
  with `lint`. No model shall run inside the fix loop.
- The result shall contain `files`, `findings`, `errors`, `blocking`,
  `incomplete`, and `budget`. Each requested path shall have a `files` entry
  with `path` and `proposal`. A proposal shall contain `original_content`,
  `proposed_content`, `passes`, and `stop`. Unchanged files shall still have a
  proposal. Clients shall compare the original snapshot with the current file
  before applying the proposed content, since another writer may have changed it.
- `stop` shall identify convergence, the ten-pass cap, a cycle, or incomplete
  evaluation as `converged`, `capped`, `cycle`, or `incomplete`. A cap or cycle
  shall set the top-level `incomplete` flag, even without evaluation errors.
- A file that cannot produce a proposal shall retain an entry with a null
  `proposal` and an error. Image, PDF, and DOCX inputs shall fail because they
  have no editable text source. Input, selection, and evaluation failures shall
  not discard successful proposals from other files. Invalid shared
  configuration shall fail the call.
- Findings shall describe the proposed content when a proposal exists. If the
  fix loop fails, the tool shall re-check the original file and retain its valid
  findings alongside errors. Failed selection or unsupported formats shall
  produce errors without findings. Validation errors shall not discard an
  already computed proposal.
- `blocking` shall reflect reported findings. `incomplete` shall also be true
  on any file error or budget skip. Budget accounting shall follow `lint`.
  Neither convergence nor an empty finding list establishes a clean result
  when evaluation is incomplete. The tool shall not read or write a baseline.

### `list_rules`

- `list_rules` shall return every built-in rule with its `id`,
  `default_severity`, `analysis` (the artifact type it inspects),
  `requires_remote_model`, and its documentation: `summary` (what triggers a
  finding), `rationale` (why it matters), and `fix` (how to address it). The
  documentation is the same catalog source the CLI `--explain` renders (see the
  [rule-documentation contract](rules.md#rule-documentation)) and travels as tool
  output, not as an MCP resource, per
  [ADR 0017](../decisions/0017-local-mcp-server.md). Rules whose
  `requires_remote_model` is true are runnable by `lint` only when the server was
  started with `--budget`; otherwise they are listed for discovery but not run.

### `describe`

- `describe` shall report the effective ruleset for one or more paths, the
  read-only projection of what `lint` would enforce
  ([ADR 0024](../decisions/0024-describe-effective-ruleset.md)). It shall resolve
  through the same configuration path as `lint`, reading no file contents and
  calling no model.
- `describe` shall accept optional `paths`: workspace-relative file paths,
  validated exactly as `lint` validates them (absolute, `..`, and `-` rejected;
  globs not expanded). A path need not exist, so an agent may read the rules
  before writing the file. An omitted or empty list shall report the repository
  default set (base rules, no path overrides). It shall accept optional `rules`
  to restrict the reported rule IDs.
- `describe` shall return a `version` (the integer document-schema version, a
  public contract) and a `files` array, one entry per requested path (or a single
  entry with a null path for the default set). Each rule entry shall carry `id`,
  the effective `severity`, `blocks` (true exactly when that severity is
  `error`), `analysis`, `requires_remote_model`, an optional
  `confidence_threshold` (including a rule's declared default), optional resolved
  `parameters`, and the `summary`, `rationale`, and `fix` documentation. Unlike
  `lint`, `describe` shall report model-backed rules whatever the budget, because
  it is introspection and runs nothing.

## Draft

Deferred to a follow-up, tracked in
[ADR 0017](../decisions/0017-local-mcp-server.md):

- SARIF result output and a `list_policies` surface. Per-rule documentation now
  rides in `list_rules` output and the CLI `--explain` command; a dedicated MCP
  `explain` tool is unnecessary while `list_rules` carries the same text.

The budget-gated path for model-backed rules
(internal/131) is now
specified above; its comps and best practices are in
research/mcp-paid-operation-controls.md
and its decision in
[ADR 0020](../decisions/0020-mcp-budget-gated-paid-rules.md).
