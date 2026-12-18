# Share decision snapshots in GitHub Actions

Use this action when several runs check the same documents with the same
provider configuration. Install the OmniCaliber CLI separately. Pin the
action and CLI to a revision that supports the cache environment variables.
Replace `<commit-sha>` with the full SHA you reviewed.

```yaml
on: [push, pull_request]

permissions:
  contents: read
  actions: read
  checks: read

jobs:
  check:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      # Install the CLI before running the check.
      - uses: omnicaliber/omnicaliber/github/setup-cache@<commit-sha>
        id: decisions
        with:
          namespace: docs-route-1
          publish: true
      - run: omnicaliber check docs/
```

The first run starts cold. After a successful default-branch push, the action
uploads eligible decisions as a one-day artifact. Later branch pushes and
same-repository pull requests can reuse those decisions. Omit `publish` for
read-only access. Only enable publication in jobs where you trust every step
and the default branch. Pass provider credentials to the check step separately.

## Validate the workflow

Use the [workflow schema](../../docs-site/public/setup-cache.schema.json) for
editor completion and validation. It checks the `with` inputs of cache steps.
Use the fragment `#/definitions/inputs` to validate an input mapping separately.
The [setup guide](../../docs-site/src/content/docs/how-to/github-cache.md)
shows how to keep validation for other workflow steps.

## What readers can see

Anyone who can download the artifact can see request hashes, answer labels,
probabilities and timestamps. Labels can disclose sensitive information.
Review them before sharing. Public repositories require `allow-public: true`.
Fork repositories, fork pull requests and events other than branch pushes
and pull requests skip setup. These checks govern the action. They cannot
prevent users with repository access from downloading an artifact.

The action keeps each repository, workflow file, job ID and namespace
separate. Use a distinct namespace for each matrix job and change it when
provider routing changes. The namespace defaults to `default`. It provides
no access control.

## What happens on a miss

The action looks through the ten most recent successful default-branch push
runs of the same workflow. It verifies the full branch name and makes sure
the producer commit remains in the default branch history. It rejects tags
with the same name. It checks the GitHub archive digest and verifies
the [snapshot](../../docs/requirements/decisions.md#portable-decision-snapshots)
before creating a fresh database. Missing artifacts and expired decisions
produce a cold cache. Permission errors, malformed data and digest mismatches
fail setup. A job with no eligible decisions skips upload.

The `cache-hit` output tells you whether setup restored any rows. Each check
still tests its own request keys and lifetime limits. Setup preserves the
original expiration. Each check applies its own `--cache-ttl-seconds` limit.
The `cache-dir` output gives the temporary directory, or an empty string when setup skipped the job.
Setup sets `OMNICALIBER_CACHE_DIR` and `OMNICALIBER_CACHE_NAMESPACE` for
later steps. Explicit CLI flags override these values.

Use a GitHub-hosted Ubuntu runner on GitHub.com with Python 3.11 or newer
and the GitHub CLI. The `token` input defaults to `github.token`. Publishing
also needs npm registry access for the locked GitHub artifact client.
