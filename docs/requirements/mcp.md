---
visibility: public
---

# Local MCP server

A local [Model Context Protocol](https://modelcontextprotocol.io) server lets an
AI agent check documents it generates and act on the findings. See
[ADR 0017](../decisions/0017-local-mcp-server.md) for the architecture and
[ADR 0020](../decisions/0020-mcp-budget-gated-paid-rules.md) for the session
budget, and [ADR 0060](../decisions/0060-mcp-matches-cli-without-a-budget.md) for
what runs without one.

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
  budget paths shall resolve against the workspace root. The default cache
  shall follow the [CLI Git exclusions](cli.md#git-visibility) in that workspace.
  A call that needs no model shall not read credentials.
- The server shall find configuration with the CLI's
  [configuration search](cli.md#configuration-search), starting from the
  workspace root, so it can use a file above that root in the same Git work tree.
  If there is none at launch, it shall say on standard error that the default
  rules apply. `describe` reports the rules that each call uses. Configuration is re-read on each `lint`, `fix`, or `describe` call, so edits between calls
  take effect without restarting the server.
- `--budget FILE` shall meter model calls against the JSON5 budget assumptions in
  `FILE` (the format the CLI `--budget` flag reads).
  [Without it](#the-same-rules-as-the-command-line), model calls have no spending
  limit. Credentials shall come from `OPENROUTER_API_KEY` in the environment
  or a `.env` in the workspace root, never from the MCP connection. With a budget,
  the server shall fail to start if the key is absent or the budget does not price the
  configured model. The budget and provider are fixed at launch and shared
  across all calls, so the USD ceiling is cumulative over the session.

## Tools

- The server shall advertise the tools capability and expose exactly four
  tools: `lint`, `fix`, `list_rules`, and `describe`. None shall modify files,
  except through programs that the user allowed
  ([executables named by configuration](#executables-named-by-configuration)).

- Each tool and each tool parameter shall carry a static, human-authored
  description. Descriptions shall not interpolate file contents or other
  untrusted input.

- When the client cancels a `lint` or `fix` request, the server shall kill its
  running worker with the
  [processes that it started](images.md#process-deadlines), and start no more workers or model calls for it.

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
  shall not enable a rule.
- `lint` shall run the [rules that the command line would run](#the-same-rules-as-the-command-line).
  With `--budget`, model calls shall be metered against the session budget. When
  the budget is exhausted, further remote requests shall be refused (fail closed)
  and the run shall continue with the work it could afford; refused work shall
  not imply the files are clean.
- `lint` shall return structured content with `findings`, `errors`, `skipped`,
  `unread`, `blocking`, `incomplete`, and `budget`. Each finding shall carry `path`, `rule`,
  `severity`, `message`, optional one-based `line` and `column`, optional
  `confidence`, and `blocking` (whether the finding gates the run). `blocking`
  at the top level shall be true when any finding gates the run.
- `incomplete` shall be true when coverage may be partial: a per-file failure
  occurred or the budget skipped a model-backed request this call. An empty
  `findings` list with `incomplete` true shall not be read as a clean result.
- `budget` shall be present only on a budgeted server and shall report the
  configured `limit_usd` (when set), the cumulative session `spent_usd`, and the
  count of `skipped_requests` refused by the budget during this call.
- A per-file failure or unresolved target shall appear in `errors` and shall not imply the inspected
  files are clean. The failure of a [file-set rule](rules.md#rules-over-file-sets) shall appear
  there too, and its findings can be in files that the call didn't name.
- `skipped` shall [group the selected rules](#skipped-rules) that
  [can't check a file](rules.md#rules-that-cant-check-a-file). A skip shall not
  set `incomplete`. The call shall fail when a rule in `rules` can check none of
  the paths.
- `unread` shall list the `path`, `line`, `column`, and `reason` for each piece of
  [text that prose rules didn't read](prose.md#text-that-isnt-read). It shall not
  set `incomplete`.

### `fix`

- `fix` shall accept a non-empty `paths` list, validated lexically as for `lint`,
  optional `rules`, and `unsafe_fixes`, which defaults to false. All paths shall
  pass lexical validation before any input file is read.
- The tool shall return proposed content without writing files. It shall use the
  deterministic fix engine from [ADR 0019](../decisions/0019-fix-application-and-validation.md),
  selecting safe fixes by default and unsafe fixes only on opt-in. Display-only
  fixes shall never apply. Suppressions shall filter findings before fixing.
- Configuration and path overrides shall resolve as for `lint`. Model-backed
  rules shall run once after the deterministic fix loop against the proposed
  text, or the original file if the loop failed. With a budget, these calls shall
  share the session account with `lint`. No model shall run inside the fix loop.
- The result shall contain `files`, `findings`, `errors`, `skipped`, `unread`,
  `blocking`, `incomplete`, and `budget`. `skipped` and `unread` shall work as they do for `lint`. Each requested path shall have a `files` entry
  with `path` and `proposal`, in the order of the request. A proposal shall contain `original_content`,
  `proposed_content`, `passes`, and `stop`. Unchanged files shall still have a
  proposal. Clients shall compare the original snapshot with the current file
  before applying the proposed content, since another writer may have changed it.
- `stop` shall identify convergence, the ten-pass cap, a cycle, or incomplete
  evaluation as `converged`, `capped`, `cycle`, or `incomplete`. A cap or cycle
  shall set the top-level `incomplete` flag, even without execution failures.
- A file that cannot produce a proposal shall retain an entry with a null
  `proposal` and an error. A member of a [file set](rules.md#when-the-rule-runs) with an
  unknown extension shall have a null `proposal` and no error, and so shall a file that
  [every rule skipped](rules.md#rules-that-cant-check-a-file). Image, PDF, and DOCX inputs shall fail because they
  have no editable text source. Input, selection, and evaluation failures shall
  not discard successful proposals from other files. Invalid shared
  configuration shall fail the call.
- Findings shall describe the proposed content when a proposal exists. They shall also take
  the other proposals into account. If one renames a heading, a link to the old heading in
  another requested file shall be a finding, whatever the order of `paths`. If the
  fix loop fails, the tool shall re-check the original file and retain its valid
  findings alongside errors. Failed selection, unsupported formats, and
  [unknown extensions](cli.md#unknown-extensions) shall
  produce errors without findings. Validation errors shall not discard an
  already computed proposal.
- `blocking` shall reflect reported findings. `incomplete` shall also be true
  on any file error or budget skip. Budget accounting shall follow `lint`.
  Neither convergence nor an empty finding list establishes a clean result
  when evaluation is incomplete. The tool shall not read or write a baseline.

### `list_rules`

- `list_rules` shall return every built-in rule with its `id`,
  `default_severity`, `analysis` (the artifact type it inspects), `locality`
  ([which files can change its result](rules.md#rule-locality-and-incremental-execution)),
  `services` ([the host services it needs](rules.md#services-that-rules-need)),
  and its documentation: `summary` (what triggers a
  finding), `rationale` (why it matters), `fix` (how to address it), and
  `limitations` (omitted when the rule declares none). The
  documentation is the same catalog source the CLI `rule explain` renders (see the
  [rule-documentation contract](rules.md#rule-documentation)) and travels as tool
  output, not as an MCP resource, per
  [ADR 0017](../decisions/0017-local-mcp-server.md).

### `describe`

- `describe` shall report the effective ruleset for one or more paths, the
  read-only projection of what `lint` would enforce
  ([ADR 0024](../decisions/0024-describe-effective-ruleset.md)). It shall resolve
  through the same configuration path as `lint`, reading no file contents and
  calling no model.
- `describe` shall accept optional `paths`: workspace-relative file paths,
  validated exactly as `lint` validates them (absolute, `..`, and `-` rejected;
  globs not expanded). A path need not exist, so an agent may read the rules
  before writing the file. For missing paths, use the same file-set membership
  rules as [CLI describe](cli.md#describe-the-effective-ruleset).
  An omitted or empty list shall report the repository
  default set (base rules, no path overrides). It shall accept optional `rules`
  to restrict the reported rule IDs.
- `describe` shall return a `version` (the integer document-schema version, a
  public contract) and a `files` array, one entry per requested path (or a single
  entry with a null path for the default set). Each rule entry shall carry `id`,
  [`origin` and `configured_by`](cli.md#why-a-rule-is-on) as in the CLI,
  the effective `severity`, `blocks` (true exactly when that severity is
  `error`), `allow_inline_suppression`, `analysis`, `locality`,
  [`services`](rules.md#services-that-rules-need) (an empty list when the rule
  needs none), an optional
  `confidence_threshold` (including a rule's declared default), optional resolved
  `parameters`, and the `summary`, `rationale`, `fix`, and optional
  `limitations` documentation.
- A [worker rule](rules.md#worker-plugins)'s entry shall carry `plugin`, with the
  plugin's ID and version, and any configured `projections`. It shall omit
  `analysis` and the documentation fields, which a manifest doesn't supply.
- `describe` shall start no program. When
  [the server may not start](#executables-named-by-configuration) a plugin that a
  rule needs, or a worker rule calls models and the server has no budget, the
  entry shall carry the reason in `unavailable`. It shall give both reasons when
  both apply. `list_rules`
  shall list only built-in rules, because it reads no configuration.

## The same rules as the command line

The server shall run the rules that `omnicaliber check` would run on the same
files with the same configuration. A missing budget shall have the same effect on
both ([ADR 0060](../decisions/0060-mcp-matches-cli-without-a-budget.md)):

| Rule                                                             | Without `--budget`                                                            |
| ---------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| Calls no model, such as `url-reachability` or `references-exist` | Runs. It may use the network or read other project files.                     |
| Built-in and calls a model, such as `unslop-decision-model`      | Runs with no spending limit. It needs the provider's credential.              |
| [Worker rule](rules.md#worker-plugins) that calls models         | The call fails, because nothing else bounds the requests that a worker makes. |

- A missing credential shall fail the call with the CLI's message, but only when a
  selected rule that can check a requested file calls a model. The caller can name
  the other rules in `rules` to run them.
- Without a budget, the model that decides a
  [conceptual type](rules.md#when-classification-needs-a-model) shall connect when
  the first file needs it. If it can't, only the rules that need the type shall
  fail.
- Without a budget, each call shall use the provider that the configuration names
  at that time. With one, the decision provider and its credential shall stay as
  they were at launch, because the budget prices that model.
- Simultaneous calls that use the same provider and credential shall share its
  concurrency limit and its pauses after a rate limit.
- Both hosts shall connect an `omnicaliber/fact-check` rule that selects the
  `parallel` verifier to that verifier. Its missing credential or price shall fail
  the call that selects the rule, not the launch.
- Without a budget, the server instructions shall say that model-backed rules run
  with no spending limit. They shall tell the agent to report a missing credential
  or budget to the user, because another call gives the same result.
- Programs that a configuration names are the exception. The server starts them
  only from [trusted folders](#executables-named-by-configuration). A blocked
  worker rule shall be reported as blocked, whether or not it also needs a budget.
- `lint` shall check its files with core's plan and run
  ([ADR 0065](../decisions/0065-one-run-in-core.md)). The server decides which folders are
  trusted, connects the models that the plan's rules need, and turns the report into a tool
  result. The plan selects each file's rules. The run runs the file-set rules, checks each
  file, and adds the files that only a file-set rule reported.

To stop an agent from spending, start the server with a budget, disable the
model rules, or don't give the server a credential.

This table was checked on 2026-12-12:

| Tool                                                                                                                                       | What it does                                                                                                                                                                                                                                                           | What we follow                                                                                         | What we don't follow, and why |
| ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ | ----------------------------- |
| [ESLint MCP server](https://github.com/eslint/rewrite/blob/main/packages/mcp/src/mcp-server.js)                                            | It runs the same `lintFiles` call as the CLI with no restricted mode, so it drops no rules.                                                                                                                                                                            | One configuration gives the same result on the command line and through MCP.                           | Nothing                       |
| [typescript-eslint](https://github.com/typescript-eslint/typescript-eslint/blob/main/packages/utils/src/eslint-utils/getParserServices.ts) | A rule that needs type information throws when the configuration doesn't supply it. The error names the cause and links the fix. Its [project service](https://typescript-eslint.io/blog/project-service/) gives lint runs the same type information that editors use. | A missing credential is an error that says how to supply it.                                           | Nothing                       |
| [MCP specification](https://modelcontextprotocol.io/specification/2025-11-25/server/tools#error-handling)                                  | Errors that a model can correct belong in a tool result with `isError: true`.                                                                                                                                                                                          | A call that names a rule that can't check any file, or that lacks a credential, returns such an error. | Nothing                       |

Evidence: [shared model services](../../omnicaliber-cli/src/model_services.rs),
[the run](../../src/execution/run.rs), [its tests](../../tests/run.rs), and
[protocol tests](../../omnicaliber-cli/tests/mcp.rs), which compare the server
with the command line.

## Skipped rules

`skipped` shall be a list of groups. Each group shall have a `reason`, the
`rules` that were skipped, and the `paths` that they were skipped for. Every rule
in a group was skipped for every path in it. Files that skipped the same rules for
the same reason shall share a group, whatever their formats, so the result
doesn't repeat a reason for each file. The list is never truncated. `paths` shall be empty
for a [file-set rule](rules.md#when-the-rule-runs) that was skipped when no checked file
records it.

The groups shall cover both kinds of skip that the
[CLI reports](rules.md#rules-that-cant-check-a-file): a rule that doesn't support
the file's format, and a rule whose `requires` type the file doesn't have.

These comparisons were checked on 2026-12-12:

| Source                                                                                                                                                                                 | What it does                                                                                                                                                                                                     | What we follow                              | What we don't follow, and why                                                                                        |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| [Anthropic's tool guidance](https://www.anthropic.com/engineering/writing-tools-for-agents)                                                                                            | It recommends token-efficient results through pagination, filtering, truncation, or a `response_format` parameter.                                                                                               | A result that doesn't repeat text           | Truncation and a format parameter. Grouping loses nothing, so an agent needs no second call to see what was skipped. |
| [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html)                                                                                                  | It stores rule descriptions and message strings once, and results refer to them by ID or index.                                                                                                                  | Each shared string appears once             | Indexes into a second table. An agent would have to join them.                                                       |
| [Semgrep MCP server](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/mcp/models.py)                                                                                    | Its result model has a `skipped_rules` list beside `errors`, but the CLI's [output code](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/output.py) always sets that list to empty, with a TODO. | A list of skipped rules beside the findings | A bare list of rule names. Ours gives the files and the reason.                                                      |
| [SonarQube MCP server](https://github.com/SonarSource/sonarqube-mcp-server/blob/master/src/main/java/org/sonarsource/sonarqube/mcp/tools/analysis/AnalyzeCodeSnippetToolResponse.java) | `analyze_code_snippet` returns issues and their count. The response has no field for rules that didn't run.                                                                                                      | Nothing                                     | An agent can't tell a partial analysis from a clean one.                                                             |

Evidence: [grouping](../../src/execution/run/skips.rs) and
[protocol tests](../../omnicaliber-cli/tests/mcp.rs).

## Executables named by configuration

A workspace's configuration can name a program, such as an extractor's
`command`. The server shall run one only from a folder that the user trusted at
launch ([ADR 0058](../decisions/0058-worker-plugins-in-the-main-run.md)).

- `omnicaliber mcp --allow-config-commands DIR` shall let the server start
  programs that a configuration names when the workspace root, the directory where
  the search found the configuration, and the file itself are all in `DIR` or
  below it. Otherwise it shall start none.
  The flag shall be repeatable.
- `DIR` shall be an absolute path to an existing directory. A relative path, `.`,
  or an unexpanded `~` shall fail at launch. The server shall resolve symlinks
  before it compares whole path components. All three must be trusted because
  commands resolve against the configuration's directory, so an untrusted
  directory could otherwise link to a trusted configuration and supply its own
  program. The server shall decide
  whether the workspace is trusted once, at launch.
- The rule shall cover each `extractors` entry that sets `command`, whether a
  path or a bare name, and every [plugin](rules.md#worker-plugins) that supplies a
  worker rule or an adapter. Extractors that use their usual tool from `PATH` shall run
  without the flag.
- Only the launch command shall grant this. No configuration key, tool
  parameter, or tool result shall grant it or suggest that the agent can.
- When the configuration isn't trusted, `lint` shall run the remaining rules, add
  an entry to `errors` for each blocked rule, and set `incomplete`. The entry
  shall name the file, the rule, the configuration entry, and the flag. `fix`
  accepts only text formats, which need no extractor. Plugins follow the same
  rule there, and a blocked worker rule shall not stop other rules from proposing
  fixes.
- A worker rule that calls models shall also need `--budget`, as it does
  [on the command line](#the-same-rules-as-the-command-line). Built-in and worker
  rules shall share the session's ledger.
- The server shall not run a configured `reporter`.
- When the workspace is in a trusted folder, the server shall not describe
  itself as read-only. Its instructions and the `lint` and `fix` descriptions
  shall say that they may run programs named by the workspace configuration, and
  that those programs can modify files and use the network.
  OmniCaliber itself shall still write no files. The server shall select this
  text at launch, and no configuration content shall appear in it.
- Help text shall say that the flag lets anyone who can edit the folder,
  including the agent, run programs with the user's permissions, that it covers
  every repository below `DIR`, and that a launch configuration checked into a
  repository may already set it.

The scope follows tools that tie trust to a place. The ADR has the
[full comparison](../decisions/0058-worker-plugins-in-the-main-run.md#trust).

| Choice                                                 | Follows                                                                                                                                                                     | Rejected, and why                                                                                                                                                                       |
| ------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Trust names a folder and covers what's below it        | [VS Code](https://code.visualstudio.com/docs/editing/workspaces/workspace-trust) trusted folders and [direnv](https://direnv.net/man/direnv.toml.1.html) whitelist prefixes | An on/off flag. At user level it would trust every repository.                                                                                                                          |
| The user grants it at launch                           | [Deno](https://docs.deno.com/runtime/fundamentals/security/) permission flags                                                                                               | VS Code's prompt and stored list. A stdio server can't ask.                                                                                                                             |
| The repository can't grant it                          | [Claude Code](https://code.claude.com/docs/en/mcp), which ignores a project's committed approvals in an untrusted folder                                                    | A configuration key.                                                                                                                                                                    |
| Trust covers all programs that the configuration names | direnv prefixes, which apply whatever the file contains                                                                                                                     | Deno's list of programs, because allowing `python3` allows any script. Content digests, as in [mise](https://mise.jdx.dev/cli/trust.html) paranoid mode, because they miss the scripts. |
| Blocked by default                                     | VS Code's Restricted Mode                                                                                                                                                   | [rust-analyzer](https://rust-analyzer.github.io/book/security.html), which runs project code by default.                                                                                |

Evidence: [trusted folders](../../omnicaliber-cli/src/server_context.rs),
[extractor resolution](../../src/extractors.rs),
[adapter host](../../src/plugins/formats.rs), and
[protocol tests](../../omnicaliber-cli/tests/mcp.rs).

[ADR 0020](../decisions/0020-mcp-budget-gated-paid-rules.md) records the
original budget policy for model-backed rules
(internal/131).
The research notes compare
the alternatives.

## Someday

The server described in [ADR 0017](../decisions/0017-local-mcp-server.md)
could return SARIF results and expose `list_policies`. The existing `list_rules`
tool and CLI `rule explain` command already provide per-rule documentation.
