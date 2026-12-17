---
status: accepted
date: 2026-12-15
visibility: public
---

# 0073: Release the Python worker SDK with the CLI

## Context

A rule author has CLI `0.6.0` in CI and wants to run a Python worker in a
separate environment. Which version of `omnicaliber-worker` should they pin?

The native bindings share the CLI version because they include the Rust core.
The standalone worker needs only the Python standard library for its default
transport. That makes a separate release schedule plausible. But the CLI
prepares the worker's inputs, and a change to those inputs can require changes
to the SDK even while the [protocol number](../requirements/rules.md#protocol-and-capabilities)
stays the same.

## Options

We compared PyPI releases and package metadata on 2026-12-15.

### Share the host version

[Dagster Pipes](https://pypi.org/project/dagster-pipes/1.13.33/) is the closest
match. It lets code in another process communicate with Dagster without
installing Dagster there. [Dagster](https://pypi.org/pypi/dagster/1.13.33/json)
pins the matching Pipes package. [SQLFluff's dbt templater](https://pypi.org/pypi/sqlfluff-templater-dbt/4.6.0/json)
also pins its host exactly.

For each host we checked the ten most recent final releases. Every companion
package appeared with the same number on the same UTC day. The samples cover
[Dagster](https://pypi.org/pypi/dagster/json) and
[Pipes](https://pypi.org/pypi/dagster-pipes/json) 1.13.24 through 1.13.33,
and [SQLFluff](https://pypi.org/pypi/sqlfluff/json) and its
[templater](https://pypi.org/pypi/sqlfluff-templater-dbt/json) 4.0.3 through 4.6.0.

We can follow that schedule. An exact Python dependency would make little
sense here. The CLI runs outside the worker environment, and installing the
native bindings would defeat the goal of a pure Python install.

### Coordinate releases with different numbers

[Dagster's dbt integration](https://pypi.org/pypi/dagster-dbt/0.29.33/json)
0.29.33 requires Dagster 1.13.33. Separate numbers let an integration signal
its own maturity. Our CLI and SDK are both experimental. Asking rule authors
to look up a second number would buy them no extra choice of release dates.

### Release independently

[dbt-postgres](https://pypi.org/pypi/dbt-postgres/1.11.0/json) 1.11.0 accepts
dbt Core versions from 1.8.0rc1 up to 2.0, exclusive.
[Pulumi AWS](https://pypi.org/pypi/pulumi-aws/7.58.0/json) 7.58.0 accepts
Pulumi versions from 3.269.0 up to 4.0, exclusive. This lets an adapter ship
fixes without a host release. We would have to establish which combinations
work and help users select them across two installation tools. We currently
change the host and worker together.

## Decision

Release `omnicaliber-worker` from every published CLI release tag once
standalone publication begins. Recommend the matching pin, such as
`omnicaliber-worker==0.6.0` for CLI `0.6.0`. Test that pair. Leave support for
other combinations unspecified. The
[current worker contract](../requirements/rules.md#protocol-and-capabilities)
keeps the protocol version independent, as proposed in
[ADR 0015](0015-protocol-version-negotiation.md).

Follow [Ruff](https://docs.astral.sh/ruff/versioning/) and
[uv](https://docs.astral.sh/uv/reference/policies/versioning/) in shipping
ordinary `0.x.y` versions while the API evolves. As in
Open Agent Guide, a tag
like `v0.9.0` yields `0.9.0` on PyPI. We also follow its use of
[Trusted Publishing](https://docs.pypi.org/trusted-publishers/) so the
workflow needs no stored PyPI token. We reject uploading on tag push.
At that point a maintainer still has to review the draft CLI release.

GitHub marks every release during alpha as a prerelease. Copying that flag
into the Python version could leave users on an older SDK because
[pip](https://pip.pypa.io/en/stable/cli/pip_install/#pre-release-versions)
and [uv](https://docs.astral.sh/uv/concepts/resolution/#pre-release-handling)
prefer final releases. Only an explicit release candidate tag produces a
[Python prerelease](https://packaging.python.org/en/latest/specifications/version-specifiers/).

## Consequences

A CLI-only fix produces another worker wheel and source distribution.
A worker-only fix also requires a shared release. During alpha, a fix that
can break existing Python rules bumps the minor version for every package
on the shared version. A nonbreaking fix bumps the patch version.

Revisit independent versions when one SDK needs to support several CLI
releases and we can test that range.
