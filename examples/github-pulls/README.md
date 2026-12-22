# Check verification notes on GitHub pull requests

This example checks the five newest pull requests by creation time across
all states. It checks titles and descriptions for em dashes. For open
pull requests ready for review and for merged changes, it also requires
a level-two "Verification" heading in the description when a changed
path ends in `.rs`, `.py`, `.ts`, `.js` or `.mjs`.

Run these commands from the repository root with Python 3.10 or later and Node.js.
Replace `OWNER/REPO` with a repository you can read. Set `GITHUB_TOKEN`
for private repositories. Keep the output private.

```sh
npm --prefix javascript ci
cargo build --locked --package omnicaliber-cli --bin omnicaliber
node javascript/src/remote-cli.mjs review/pull https://github.com/OWNER/REPO/pulls \
  --enumerate --output pull-run --lint ./target/debug/omnicaliber \
  --config examples/github-pulls/rules.json \
  --resource-policy examples/github-pulls/policy.json
```

[The Python worker](fetch.py) registers `Fetcher(fetch, enumerate=discover)`
under `pull`. The [manifest](plugin.json) lists `pull` in both `fetchers`
and `enumerators`. For a worker that reads one URL at a time, omit
`enumerate` and the manifest's `enumerators` field.

Open `pull-run/batch.json` to find each pull request's numbered directory.
The worker uses the [GitHub pull request API](https://docs.github.com/en/rest/pulls/pulls).
Drafts and closed, unmerged requests supply their text in the list response.
The worker attaches this text as `evidence` on each `ListedResource`.
If every entry qualifies, the list request supplies the whole batch.
Other entries trigger a detail request and one request for changed files.
An edit can occur between requests. Read the capture time and hashes
alongside the revision that discovery saw.

The worker compares the file count with the detail response. If the list
is incomplete or exceeds 100 files, the worker keeps the description and
reports a gap. The policy cannot certify the heading requirement in that case.
An incomplete audit exits 2. A complete audit with blocking findings exits 1.

Drop the heading policy and repeat the base checks without contacting GitHub.

```sh
node javascript/src/remote-cli.mjs replay-batch pull-run \
  --lint ./target/debug/omnicaliber --config examples/github-pulls/rules.json
```

Run the worker tests with `python3 -m unittest python.tests.test_pull_worker`.
They use local responses and need no credentials.
