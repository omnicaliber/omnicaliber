---
status: accepted
date: 2026-12-16
visibility: public
---

# 0072: Reuse decisions across provider key rotations

## Context

Rotating a CI token forced the next run to pay for unchanged judgments.
Developers also needed the recording token to replay a cassette, even
though replay never contacts the provider. Keeping the token digest in
the key separated accounts, but it could neither detect a deployment
change behind the same token nor protect a readable SQLite file.

## Decision

This supersedes the credential partition in [0006](0006-persistent-decisions.md)
and [0013](0013-decision-record-replay.md). The persistent cache, pending
requests and cassettes share the `decision-cache-v2` key. Hash the namespace,
endpoint and full canonical request, including model and dialect, under
that version. Exclude provider credentials and their digests. A host that
supplies its own transport identifies the deployment through its cache
identity.

## Consequences

A hit reuses a previous sample without calling the provider. Live calls
still authenticate. If two accounts route the same model to different
deployments or draw on different private data, use distinct namespaces.
Control access to the files themselves. Anyone who can read them can see
stored answers and citations.

The first lookup after the change misses old entries and may incur a
charge. Re-record old cassettes before replay. Proposal caching keeps
its separate [credential policy](../requirements/accounting.md).

See the [decision contract](../requirements/decisions.md#persistent-decision-cache)
and [rotation tests](../../tests/decisions.rs).
