---
status: proposed
date: 2026-12-15
visibility: public
---

# 0068: Keep component approval outside the checkout

## Context

A checkout can replace both a file and the checksum beside it. A plugin author
also needs to try a new build before anyone signs it. Both cases need the
isolation in [0010](0010-sandboxed-plugin-tier.md).

## Decision

The CLI owns release resolution and the decision to run a component. A host
policy names the repository, signing workflow and private cache. An operator
approves a digest covering the selected exports and both release assets.
CI pins that same digest outside the checkout. The lock contains the reviewed
metadata so core can plan checks even when the component is unavailable.

Like [Bun](https://bun.sh/docs/pm/cli/install#minimum-release-age), the
resolver filters recent releases before selecting a version. We follow
[uv](https://docs.astral.sh/uv/concepts/resolution/#reproducible-resolutions)
in checking individual assets. Otherwise replacing a component on an old
release could bypass the waiting period. An exact tag names a candidate and
still has to clear the cooldown. Replaying a reviewed lock selects no new
version, so it needs no clock or registry lookup.

Only an explicit invocation selects an unsigned build. Core accepts a transport
from the host in memory. It keeps the routing and evidence checks in
[0055](0055-core-owned-format-views.md) and the worker checks in
[0062](0062-worker-protocol-2.md). The transport has no command to fall back to.

The CLI starts a copy of itself to put a deadline around compilation. That
process keeps one compiled component for the run and creates a fresh store for
each request. Storing compiled code on disk would speed up later invocations
but would require trusting native code and validating engine and target
compatibility. We store only portable bytes.

## Consequences

Consumers need the GitHub CLI when verifying attestations. Linting works
without it. Each new lint invocation pays the compile cost. Offline trust
lasts until the operator changes the pin, policy or trusted cache. A local
run cannot learn that the publisher withdrew a release yesterday.
