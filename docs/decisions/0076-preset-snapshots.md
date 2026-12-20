---
status: proposed
date: 2026-12-19
visibility: public
---

# 0076: Share policy data and pin executable approvals separately

## Context

A team wants to try another project's documentation rules on private files.
Reading a policy can expose those files if the policy can select a command,
a remote model or a plugin with access to source text.

## Options

A package manager can resolve dependencies but may load code. A registry
could index authors and versions but would need an operator and a policy
for removing releases. A file at a commit can travel through either channel
or directly between two projects.

## Decision

Use one JSON array containing every layer, including its attribution and
exact dependency IDs. The [preset example](../../examples/presets/preset.py)
accepts a small list of local rules and settings. No field causes a download.
Review the complete array and pin its contents. Keep the engine installation
separate so an engine update cannot select another preset version.

A component request describes what the author wants. Only the operator can
supply the corresponding lock under [0068](0068-cli-components.md). Store
its exact bytes with the reviewed layers so an update can replace both in
one rename. Keep the host approval and verified assets outside the project.

## Consequences

The [CLI example](../requirements/cli.md#sharing-documentation-presets)
works offline. A consumer who changes a dependency must republish the bundle.
A digest identifies content. A publisher name in JSON proves nothing about
who wrote it. Consumers still need to check the source and protect the pin.
