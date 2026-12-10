---
status: accepted
date: 2026-12-03
visibility: public
---

# 0024: A `describe` command reporting the effective ruleset for agents

## Context

The tool is built for agent-generated content, but an agent discovers what is
enforced only reactively, when a finding fires. Hand-written agent guidance
(CLAUDE.md, AGENTS.md, Cursor rules) then drifts from what the tool enforces,
because nothing derives that guidance from the enforcement configuration. The
rule-introspection survey (internal/178)
found the fix in two conventions that recur across tools: an *effective
configuration* resolved for a target (ESLint `--print-config`, Ruff
`--show-settings`, the cloud "effective policy" APIs), and the agent-specific
precedent of commitlint, whose AI-agents guide frames the resolved config as "a
machine-readable contract: agents follow rules that are enforced and drift on
rules that are not."

OmniCaliber already had the *catalog* side of introspection (`--list-rules`,
`--explain`, the MCP `list_rules` tool, `BuiltinRule::docs`). What was missing is
the per-file *effective* projection: given files or globs, the rules that will
actually run against each, with configuration resolved to effective values.

The contract is agent-facing and the surface is a durable public one, so the
naming, the output shape, and the version discipline need a recorded decision
rather than an ad-hoc flag, the same reasoning that governs the findings
document ([ADR 0032](0032-machine-readable-output.md)).

## Options

- **Name it `print-config` / `show-settings` / `dump-config`.** Matches the
  surveyed tools exactly, so it is familiar. But each implies raw configuration,
  and this output is richer: resolved parameters, documentation, and an
  enforcement flag, not the config file echoed back.
- **Name it `describe`.** Stays in the same family while reading accurately for a
  projection that is more than the config. The survey reached the same
  conclusion.
- **Restate the rules in a parallel projection.** Simple to write, but it is a
  second description that drifts from enforcement, exactly the failure the
  feature exists to prevent.
- **Reuse the enforcement resolver in a read-only mode.** More plumbing to share,
  but the projection cannot disagree with what `check` runs, because it *is* what
  `check` runs.

## Decision

Add a `describe` subcommand and an MCP `describe` tool that report the effective
ruleset for files or globs. Both resolve through
`ScopedConfig::describe`, which reuses `select` (the rules `check` would run) and
`finding_policy` (the severity and confidence policy `check` gates on). The
projection reads no artifacts, calls no model, and spends no budget. With no path
given it reports the repository default set (base rules, no overrides); a given
path need not exist on disk, so an agent can read the rules before writing the
file.

Each rule entry reports values that are *effective*, not declared:

- Severity after configuration overrides, and a `blocks` boolean (true exactly
  when the effective severity is `error`), so an agent knows which findings fail
  the run. This is the Sentinel advisory/mandatory distinction from the survey.
  A low-confidence finding never gates regardless of `blocks`.
- The confidence threshold, including a rule's declared default (0.8 for the
  visual checks), resolved after any override.
- Parameters pulled off the compiled `Rule`: the frequency maximum, the HTML
  character limit, the glossary and its threshold, and the JSON Schema object.
  To report the schema the validator actually enforces rather than a parallel
  copy, `JsonSchema` now retains its source document.
- The rule's documentation from `BuiltinRule::docs`, so the output doubles as the
  rationale an agent reads.

Output is versioned JSON by default (following ADR 0032), with a human `text`
mode and a `markdown` mode that emits a fragment suitable to paste into an
agent-guidance file. The JSON document carries its own integer `version`
(currently `1`), treated as a public contract: a field rename or type change is
breaking and bumps it, exactly like the findings document's version.

## Consequences

- `describe` is a public CLI surface and the JSON `version 1` shape is a public
  contract; both are governed like the protocol, findings-document, and rule-API
  contracts. The MCP tool mirrors the same projection, so the server now exposes
  three read-only tools (`describe`, `lint`, `list_rules`).
- The drift-proofing rests on a single resolver shared with enforcement. A new
  rule parameter must be surfaced here deliberately; until then it is simply
  absent from the projection, never silently wrong.
- `describe` reports model-backed rules with `requires_remote_model: true` even
  on a local-only surface, because it is pure introspection; this differs from
  `lint`, which drops those rules when no budget is configured.
- The snapshot `--check` mode (fail when committed guidance diverges from the
  resolved set) and generating the guidance fragment into a file are deferred to
  follow-ups; this ADR governs the read-only projection only.
- Affected specs: [CLI](../requirements/cli.md#describe-the-effective-ruleset)
  and [MCP](../requirements/mcp.md). Implementation:
  [`src/describe.rs`](../../src/describe.rs),
  [`ScopedConfig::describe`](../../src/config.rs),
  [`src/describe_cli.rs`](../../omnicaliber-cli/src/describe_cli.rs), and the MCP `describe` tool
  in [`src/mcp.rs`](../../omnicaliber-cli/src/mcp.rs).
