# Choose checks from a resource's metadata

Both an enhancement and a bug report have a `body.md`. Only a bug report
needs steps to reproduce. The first entry in [policies.json](policies.json)
reads the labels from the same capture as the body.

```json
{
  "id": "github-bug",
  "source": "github",
  "when": { "artifact": "issue.json", "pointer": "/labels", "contains": "bug" },
  "target": "body.md",
  "config": "reproduction.json"
}
```

Run this from the repository root with a local CLI build and a GitHub
issue you can read. Set `GITHUB_TOKEN` for private issues.

```sh
node javascript/src/remote-cli.mjs github https://github.com/OWNER/REPO/issues/123 \
  --output issue-run --lint target/debug/omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

The [base configuration](base.json) checks prose on every issue. If a label
equals `bug`, [the additional configuration](reproduction.json) requires
a level-two heading named "Steps to reproduce" in the body.
An empty label list skips this check. If the labels are unavailable,
the host reports an incomplete check and still checks the body for prose
findings.

Change the heading in `reproduction.json` and rerun against the same evidence.

```sh
node javascript/src/remote-cli.mjs replay issue-run \
  --lint target/debug/omnicaliber --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

To try both outcomes without an account, run the
[local ticket example](../source-worker/README.md). The `ticket-bug` policy
checks the ticket's `kind` field and reuses the same heading rule.

For a [Notion capture](../live-website/README.md), pass the same options
with the capture directory in place of `issue-run`. The `published-notes`
policy reads the `Published` checkbox. If checked, it runs the
[placeholder check](published.json) on all captured text blocks.
Use a page with that property or change the pointer to your checkbox name.

Keep the policy and configurations in trusted files. Resolve a configuration
relative to the policy file. Only verified files listed in the capture can
supply fields and targets. See the [selection and exit rules](../../docs/requirements/websites.md#resource-aware-policies).

## Check open issues

Replace `OWNER/REPO` with a repository you can read. Use a fresh directory
outside the checkout for private issue content. The first command checks
open issues and skips pull requests. The second uses the saved captures
after you edit a policy.

```sh
work=$(mktemp -d)
node javascript/src/remote-cli.mjs github-issues OWNER/REPO \
  --output "$work/issues" --lint target/debug/omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json

node javascript/src/remote-cli.mjs replay-batch "$work/issues" \
  --lint target/debug/omnicaliber --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

If discovery fails after the first page, the summary can say
`discovery incomplete, checked 3/3 discovered resources`. All three checks
finished, but more issues might exist. Both commands exit 2 in that case.
Run a new capture to retry discovery.
