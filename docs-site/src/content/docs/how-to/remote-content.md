---
documentation-type: how-to
title: Check remote content
description: Check GitHub issues, Notion pages and tickets. Repeat checks on saved files after you change a policy.
---

<!-- TODO(release:0.15.0): Verify that the capture and replay commands shipped. -->

**Unreleased.** [Build the CLI from `main`](/how-to/build-cli/) to use these commands.

Use Node.js 24.12 or later. Run the commands from the repository root.
Install the JavaScript dependencies with `npm --prefix javascript ci`.

Use a new directory for each capture. Keep it private because it can contain confidential text.
Use only trusted configurations, workers and captures.

## Check a GitHub issue

Replace `OWNER/REPO` and `123` with the repository and issue number.
For a private issue, set `GITHUB_TOKEN` in the environment.

```sh
node javascript/src/remote-cli.mjs github https://github.com/OWNER/REPO/issues/123 \
  --output issue-run --lint omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

Open `issue-run/issue.json` to see the title, state and labels.
The issue body is in `body.md`. The capture excludes comments and attachments.

The base configuration checks for em dashes.
The `github-bug` policy reads the labels from `issue.json`.
If a label equals `bug`, the policy requires a level-two heading named "Steps to reproduce" in `body.md`.
A missing labels field makes the check incomplete.

## Read the result

Check `manifest.json` in the capture directory for the scope, file hashes and errors.

- Exit code 0 means the checks finished without findings at the configured threshold or above.
- Exit code 1 means a finding reached the threshold.
- Exit code 2 means coverage was incomplete or a command failed. Review findings from the available files.

## Repeat a check after a policy change

Edit the configuration. Run the check again on the same issue text.

```sh
node javascript/src/remote-cli.mjs replay issue-run --lint omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

Replay verifies the saved files against their hashes. It does not contact GitHub.
Rules can still send content to a provider and incur charges.
To check the latest issue text, make a new capture.

## Check all open issues

Replace `OWNER/REPO` with the owner and repository name.

```sh
node javascript/src/remote-cli.mjs github-issues OWNER/REPO \
  --output issues-run --lint omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

Check `issues-run/batch.json` for discovery errors. The command excludes pull requests.
If GitHub stops the search after one page, every issue on that page can pass while discovery remains incomplete.
Repeat the capture to retry discovery.

To check only the saved issues, run the following command. Replay preserves any gaps in discovery.

```sh
node javascript/src/remote-cli.mjs replay-batch issues-run --lint omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

## Check recent pull requests

Use Python 3.10 or later. Set `GITHUB_TOKEN` for private repositories.
Replace `OWNER/REPO` with a repository you can read.

```sh
node javascript/src/remote-cli.mjs review/pull https://github.com/OWNER/REPO/pulls \
  --enumerate --output pull-run --lint omnicaliber \
  --config examples/github-pulls/rules.json \
  --resource-policy examples/github-pulls/policy.json
```

The worker selects the five newest pull requests across all states.
It reads changed paths for merged pull requests and open requests that are ready for review.
The policy requires a "Verification" heading for changes to selected source files.
Check `pull-run/batch.json` for gaps.
Use `replay-batch pull-run` with the same configuration to check the saved evidence again.

## Check a Notion page

Set `NOTION_TOKEN` for an integration with read access to the page.
Replace the example address with the page address.

```sh
node javascript/src/remote-cli.mjs notion https://www.notion.so/Notes-0123456789abcdef0123456789abcdef \
  --output page-run --lint omnicaliber --config examples/remote.json
```

Check `page.json` for the title and the number and checkbox properties.
Each text file uses the block ID as its name.
To find a block, append `#` and the filename without `.txt` to the page address.
Use `replay page-run` with the same `--lint` and `--config` options to repeat the check.

## Use a source worker for another service

A worker runs with your permissions. Give it only the credentials it needs.
Use Python 3.9 or later for the local test.
Start the sample ticket server in a separate terminal.

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory examples/source-worker
```

Use the plugin ID and export name from the sample configuration.

```sh
node javascript/src/remote-cli.mjs sample/ticket http://127.0.0.1:8000/ticket.json \
  --output ticket-run --lint omnicaliber \
  --config examples/source-worker/source.json \
  --resource-policy examples/resource-policies/policies.json
```

The sample ticket passes. Check `ticket-run/source-body.md` for the required heading.
To inspect a response without a capture, use [`plugin read-source`](/reference/command-line/#read-one-resource-with-a-worker).
Keep the server running to try a batch.

## Check a list with one request

The TypeScript worker in `javascript/examples/tickets.ts` reads two tickets from a single response.

```sh
node javascript/src/remote-cli.mjs board/ticket http://127.0.0.1:8000/tickets.json \
  --enumerate --output tickets-run --lint omnicaliber \
  --config examples/source-worker/source.json \
  --resource-policy examples/resource-policies/policies.json
```

Check the server log for one `GET /tickets.json`.
Each `ListedResource` includes its full `Fetched` result in `evidence`.
The runner checks both tickets without requesting individual records.
Stop the server and replay the saved batch.

```sh
node javascript/src/remote-cli.mjs replay-batch tickets-run --lint omnicaliber \
  --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

## Write a worker for a collection

Register a `Fetcher` under the same name in your worker and in both manifest
lists, `fetchers` and `enumerators`. For example, the pull request worker
in `examples/github-pulls/fetch.py` uses `Fetcher(fetch, enumerate=discover)`
from `omnicaliber_worker`. In JavaScript, import `Fetcher` from
`omnicaliber-javascript/worker` and use `new Fetcher({ fetch, enumerate: discover })`.

Run with `--enumerate` to call `discover(url)`. Return a `scope`, an array of
`items` and an array of `errors`. Give each item an `id`, a `url` and a `revision`.
When you already have the content, include the result of a fetch in `evidence`.

Otherwise the runner calls `fetch(url)` for that item. Return its `id`, `scope`,
`artifacts` and `errors`. Report gaps alongside the content you could read.
Keep credentials out of error messages.

## Check pages from a sitemap

Use a trusted sitemap (`.xml`) or an index of sitemaps.
Replace the URL below with the full address of your sitemap.
This example uses Google Chrome. Omit `--channel chrome` if you installed Chromium with Playwright.

```sh
node javascript/src/website-cli.mjs --sitemap https://example.org/sitemap.xml \
  --channel chrome --output site-run --lint omnicaliber \
  --config examples/live-website/prose.json
```

The runner checks up to 100 distinct pages.
The listed addresses must use the same scheme, host and port as the sitemap.
Open `site-run/batch.json` to see which lists and pages the runner could read.
If a child sitemap fails, the runner still reports findings from the other lists.

To check the saved HTML after you change the rules, run this command.

```sh
node javascript/src/website-cli.mjs --replay-batch site-run \
  --lint omnicaliber --config examples/live-website/prose.json
```

Replay keeps any gaps in the original list. Run a new capture to retry a failed sitemap.

## Repeat a website check

For a browser capture, use `website-cli.mjs`.
Replace `website-mixed` with the directory of a saved website capture.

```sh
node javascript/src/website-cli.mjs --replay website-mixed \
  --lint omnicaliber --config examples/live-website/prose.json
```

This configuration checks the saved HTML without a browser.
If you select rules that require a live browser, replay names them and exits with code 2.
It still reports findings from the other checks.
