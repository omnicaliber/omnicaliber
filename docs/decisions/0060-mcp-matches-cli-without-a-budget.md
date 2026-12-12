---
status: accepted
date: 2026-12-12
visibility: public
---

# 0060: The MCP server runs the same rules as the command line

## Context

[ADR 0017](0017-local-mcp-server.md) made the MCP server local-only by default,
because an agent can call `lint` in a loop and spend money.
[ADR 0020](0020-mcp-budget-gated-paid-rules.md) let `--budget` lift that limit.
The limit also covered rules that cost nothing, such as
`omnicaliber/references-exist`, because the server filtered on whether a rule
needs any host service.

The command line has no such limit. Without `--budget` it runs rules that use the
network or other project files. It also runs built-in model rules, with no
spending limit, and rejects worker rules that call models. One configuration
therefore gave two results, and an agent that passed its own check could still
fail in CI.

## Options

- **Keep the limit and report it.** The server named each rule that it left out
  and marked the result incomplete. A project with one model rule then never got a
  complete result through MCP.
- **Run only the rules that cost nothing.** This closes most of the gap and can't
  spend. The two surfaces would still disagree about model rules.
- **Match the command line.** One configuration means the same thing on both. An
  agent can spend without a limit when the configuration enables a model rule and
  a credential is available.

## Decision

Match the command line. The MCP server runs the rules that the configuration
enables, and a missing budget, a missing credential, and a worker rule that calls
models have the same effect on both. One module connects models for both hosts, so
they can't drift apart.

`--budget` keeps its meaning from ADR 0020: one ceiling for the session, refused
requests that are visible, and a provider fixed at launch.

Two differences stay. The server starts programs that a configuration names only
from folders that the user trusted ([ADR 0058](0058-worker-plugins-in-the-main-run.md)),
because a program can do anything the user can. The language server still leaves
out rules that need a service ([ADR 0027](0027-language-server-transport.md)), because it
checks after every edit.

This supersedes ADR 0017's local-only default and ADR 0020's statement that a
server without a budget strips model rules.

## Consequences

- A server without a budget can spend with no limit. The decision cache avoids
  paying twice for unchanged text, but a loop that edits the text pays each time.
  The server instructions and the `--budget` help say so.
- A repository's configuration can enable a model rule and name the endpoint that
  receives document text and the credential, as it can on the command line. A user
  who opens untrusted repositories should not give the server a credential. With
  `--budget`, the endpoint is the one in the configuration at launch.
- A server that has no credential fails a call that selects a model rule. The agent
  can name the other rules.
- Golden behavior is in the
  [MCP spec](../requirements/mcp.md#the-same-rules-as-the-command-line). The shared
  code is in `omnicaliber-cli/src/model_services.rs`.
