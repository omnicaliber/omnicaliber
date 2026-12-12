---
status: accepted
date: 2026-12-02
visibility: public
---

# 0020: Gate model-backed rules on the MCP surface behind an opt-in budget

> [ADR 0060](0060-mcp-matches-cli-without-a-budget.md) supersedes what this
> record says about a server without a budget. The session budget still applies.

## Context

[ADR 0017](0017-local-mcp-server.md) made the MCP `lint` tool **local-only by
default**: it strips every rule that needs a remote model, so an agent calling
`lint` in a tight self-check loop cannot spend. That kept the first cut safe but
left the model-backed rules (`unslop-jev`, `ubiquitous-language-jev`, the visual
rules) unreachable over MCP, and 0017 deferred the budget story to a follow-on.

Lifting the restriction changes an invariant 0017 locked in, so it needs its own
record. The design question is not whether to meter spend (the CLI already does,
through `accounting::Account`: reserve before dispatch, settle after, a
best-effort USD ceiling) but how to expose that safely on a surface an agent
drives in a loop. The comps and best practices are surveyed in
research/mcp-paid-operation-controls.md;
the recurring lessons are: default off with an explicit opt-in, a cumulative
ceiling across calls rather than per-call, fail closed on exhaustion, and make
incomplete coverage visible so a capped run is never read as clean.

## Options

- **Opt-in granularity: launch-time flag vs. per-call argument.** A launch flag
  makes the paid path a deliberate, auditable choice for the whole session; a
  per-call argument would let any single tool call widen reach, which defeats the
  default-safe posture.
- **Budget scope: per-process vs. per-call.** The loop is the threat, so a
  per-call cap does nothing. A per-process ceiling shared across every call is
  the only scope that bounds a loop.
- **Exhaustion behavior: fail closed vs. silently skip.** Silently dropping paid
  rules and returning the same empty finding list a clean run returns is the
  dangerous failure: the agent reads "no findings" as "passed."
- **Credential source: MCP vs. environment.** The MCP spec says stdio servers
  SHOULD NOT implement auth and SHOULD read credentials from the environment;
  carrying a key over the protocol would also break 0017's no-auth posture.

## Decision

Add an opt-in `--budget <FILE>` option to the `mcp` subcommand. It reads the same
JSON5 budget-assumptions file the top-level CLI `--budget` flag reads. Without it,
the surface stays exactly as 0017 shipped: local-only, provider rules stripped.

With it, the server builds **one** `accounting::Account` and one `OpenRouter`
provider at launch and reuses them across every `lint` call. The provider carries
the account, whose ledger is shared, so the USD ceiling is **cumulative across
the whole session**, not per call. Model-backed rules then run and are metered;
when the ceiling is reached, `Account::reserve` refuses further paid requests and
the run continues with the work it could afford. A per-call `rules` argument can
narrow what runs but cannot enable paid rules on a server launched without a
budget.

Exhaustion is **fail closed and visible**: the `lint` result gains an
`incomplete` flag and a `budget` object (configured limit, cumulative spend,
and the count of requests this call skipped). The tool description and the
server instructions state the paid path and its limits, in static,
human-authored text (no untrusted interpolation, per 0017's tool-poisoning
note). A decision cache is attached so repeated loops over unchanged content
reuse prior judgments instead of re-spending.

Credentials come from `OPENROUTER_API_KEY` in the environment or a `.env` in the
workspace root, matching the CLI; MCP never carries them. The server fails fast
at launch if the key is missing or the budget does not price the configured
model.

This extends ADR 0017; it does not supersede it. The stdio transport, read-only
tool surface, `rmcp` choice, and structured result shape all stand.

## Consequences

- The `mcp` subcommand gains a `--budget` option and a startup path that builds
  a provider, account, and decision cache. `run_structured_lint` takes an
  optional provider: absent means local-only (the `requires_provider` rules are
  dropped); present means paid rules run and are metered.
- The per-process ceiling is best-effort, as the accounting module already
  frames it: it cannot bound spend across multiple server processes or other
  clients sharing the same provider key. A provider-side key cap is the only
  cross-process backstop. This limit is documented, not fixed here.
- The provider's model and budget are fixed at launch; per-call config re-reads
  still govern rule selection and severity, but not the priced model. A budget
  file must price the configured provider model or the server refuses to start.
- Golden behavior lives in [the MCP server spec](../requirements/mcp.md); the
  budget wiring is in `src/mcp.rs` and `src/main.rs` (`build_budget_provider`,
  `run_structured_lint`).
