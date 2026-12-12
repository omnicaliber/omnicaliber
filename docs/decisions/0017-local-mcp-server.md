---
status: accepted
date: 2026-12-02
visibility: public
---

# 0017: Expose a local stdio MCP server for agent self-checking

## Context

AI coding agents increasingly lint, test, and scan their own output and loop
until it is clean. The Model Context Protocol (MCP) is the settled way to hand
an agent such a tool. Exposing OmniCaliber over MCP lets a desktop agent
(Claude Code, Cursor, VS Code, JetBrains) check documents it generates and act
on the findings. This choice constrains several components at once: a new
subprocess surface, a new wire dependency, and a structured result shape
distinct from the human-oriented reporter, so it needs a durable record.

The survey in the MCP spike
found every pure-linter comparable (ESLint, Semgrep OSS, Vale, MegaLinter) ships
its server as a local stdio subprocess the agent spawns, read-only, returning
structured results. Hosted HTTP plus OAuth is what SaaS platforms with a
server-side findings database use, not what a local linter needs. The entire
2025-2026 MCP CVE wave was local HTTP servers skipping an `Origin` check.

## Options

- **stdio subprocess vs. a localhost HTTP port.** stdio has no network surface
  and no auth to get wrong; HTTP would buy a shared deployment but opens the
  DNS-rebinding attack class and an auth burden a local tool should not carry.
- **Rust SDK: `rmcp` vs. community crates.** `rmcp` is the official,
  tokio-native SDK that dominates the ecosystem; the alternatives are stale,
  abandoned, or web-framework-bound.
- **Result shape: structured findings vs. the rendered text report.** The
  reporter is tuned for humans; an agent needs machine-readable fields it can
  branch on.
- **Rule docs: MCP resources vs. tool output.** Resources are
  application-controlled and unevenly supported by the clients we target; tool
  output is model-controlled and universal.
- **Paid checks: run remote rules vs. local-only.** An agent can call a tool in
  a tight loop, so a remote rule on this surface could spend budget unbidden.

## Decision

Add an `mcp` subcommand that runs an **`rmcp` stdio server** (features `server`
and `transport-io`; the Streamable-HTTP/axum transport is deliberately left out
and the legacy HTTP+SSE transport is skipped entirely). The binary stays a
single `omnicaliber` the agent launches with `args: ["mcp"]`.

Expose a small, read-only tool surface: `lint` (workspace-relative `paths` plus
optional `min_severity` and `rules`) returning **structured diagnostics** built
from the existing SARIF-aligned severity, and `list_rules` for discovery. Rule
documentation travels as **tool output**, not as MCP resources: the agent, not
the host, is what needs a rule's meaning mid-loop, every target client supports
tools, and no pure-linter comp ships docs as resources.

The surface is **local-only by default**: it runs only rules that need no remote
model, so an agent's self-check loop cannot spend budget. The lint pass runs
under `spawn_blocking` so the CPU work stays off the JSON-RPC reactor, all
logging goes to stderr because stdout is the protocol channel, and requested
paths are validated against the workspace root. Pin `rmcp` to a `3.x` patch; its
API churned across `1.x`/`2.x`/`3.x`.

Fixes stay out: `lint` is a pure read. Any future mutation tool is a separate,
explicitly-enabled capability, mirroring ast-grep's gated rewrites.

## Consequences

- A new `mcp` subcommand and the `rmcp`/`schemars` dependencies enter the core
  build graph. The server reuses the existing per-file lint runner through a
  structured-collector path on `FileContext`, so findings stay consistent with
  the CLI.
- Tool descriptions and parameter doc-comments are a model-facing, security-
  sensitive surface (tool poisoning); they must stay static and reviewed, never
  interpolating untrusted content.
- Local-only by default means an agent cannot reach model-backed rules
  (`unslop-jev`, `ubiquitous-language-jev`, the visual rules) through MCP yet.
  Lifting that needs a budget story (a conservative cap or explicit opt-in) and
  is deferred. (Update: lifted by [ADR 0020](0020-mcp-budget-gated-paid-rules.md),
  which adds an opt-in `--budget` path; the default stays local-only. Later,
  [ADR 0060](0060-mcp-matches-cli-without-a-budget.md) replaced the local-only
  default.)
- SARIF output and a richer `explain`/`list_policies` surface are deferred; the
  first cut keeps the tool set small and workflow-shaped.
- Golden behavior lives in [the MCP server spec](../requirements/mcp.md). Server
  wiring is in `src/mcp.rs`; the structured-collector path is in `src/main.rs`.
