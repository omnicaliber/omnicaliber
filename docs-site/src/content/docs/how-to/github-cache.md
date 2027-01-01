---
documentation-type: how-to
title: Reuse model decisions in GitHub Actions
description: Save decisions on the default branch and use them again on pull requests.
---

OmniCaliber is experimental. Use this procedure if your workflow sends the same
requests to a model provider on different runs. For a new request, the check can
send document content to the provider and cause charges.

Use a GitHub-hosted Ubuntu runner on GitHub.com with Python 3.11 or later,
the GitHub CLI and npm. [Build the command-line interface (CLI)](/how-to/build-cli/)
from the same commit as the action. Make sure that `omnicaliber` is on the runner's
`PATH`.

## Set access for public repositories and decide whether to publish

Only use `publish: true` if you trust all steps on the default branch.
The default is `false`. Pull requests can only read snapshots.
The action skips forks and pull requests from forks.

Anyone with access to the artifact can read answer labels, probabilities,
request hashes and timestamps. Examine the labels for sensitive information.
Public repositories require `allow-public: true`. The default is `false`.

## Add the workflow

1. Select a workflow that runs on `push` and `pull_request`.

2. Give the job `contents: read`, `actions: read` and `checks: read` permissions.

3. Put this step after checkout and before `omnicaliber check`.

   ```yaml
   - uses: omnicaliber/omnicaliber/github/setup-cache@COMMIT
     id: decisions
     with:
       namespace: docs-route-1
       publish: true
   ```

4. Replace `COMMIT` with the full commit hash that you reviewed.

5. Select a different `namespace` for each provider route and each job in a matrix.

6. Give the provider credentials only to the step that runs the check.

The namespace defaults to `default`. The action sets `OMNICALIBER_CACHE_DIR` and
`OMNICALIBER_CACHE_NAMESPACE` for subsequent steps. Command-line options take
precedence. The `token` input defaults to `github.token`.

## Read the result

1. Run the workflow on the default branch with `publish: true`.
2. After a successful push, look for an artifact on the workflow run.
   The action saves eligible decisions for one day.
3. Open a pull request in the same repository.
4. Read the setup log. The output `steps.decisions.outputs.cache-hit` is
   `true` if the action loaded decisions. The output
   `steps.decisions.outputs.cache-dir` gives the local directory.

The action searches the last ten successful pushes to the default branch
for the same workflow, job and namespace. Missing or expired decisions cause
a cache miss. Each check can still require new model requests.
Permission errors or a failed integrity check stop setup.

## Measure reuse

Loading a snapshot does not guarantee that a request matched a saved decision.
In 0.10.0, read the summary on standard error when `check` opens the decision cache.
It shows hits, misses, the hit rate and estimated savings when prices are available.
A hit without a price still counts toward the hit rate.

Use `--verbose` to see how many distinct entries from the starting cache the run used.
This measure covers all namespaces. Reusing one decision ten times gives ten hits but uses only one starting entry.
For automation, read `cache_savings` and `decision_cache_utilization` in the accounting report.

## Use the schema in your editor

The [cache schema](https://www.omnicaliber.com/setup-cache.schema.json) applies to the `with` settings of
the cache step. It accepts GitHub expressions. It cannot verify their results.

To keep the other workflow checks, put these lines in `workflow.schema.json`
beside the workflow file.

```json
{
  "allOf": [
    { "$ref": "https://json.schemastore.org/github-workflow.json" },
    { "$ref": "https://www.omnicaliber.com/setup-cache.schema.json" }
  ]
}
```

For the [YAML language server](https://github.com/redhat-developer/yaml-language-server#using-inlined-schema),
put this comment at the top of the workflow file.

```yaml
# yaml-language-server: $schema=./workflow.schema.json
```
