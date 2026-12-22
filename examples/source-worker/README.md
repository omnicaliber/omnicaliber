# Check a ticket with a repository worker

Run these commands from the repository root with Python 3, Node.js and a
local build of the CLI. Serve the [sample ticket](ticket.json) in one terminal.

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory examples/source-worker
```

In another terminal, capture the ticket in a new directory and check it.

```sh
node javascript/src/remote-cli.mjs sample/ticket http://127.0.0.1:8000/ticket.json \
  --output ticket-run --lint target/debug/omnicaliber \
  --config examples/source-worker/source.json \
  --resource-policy examples/resource-policies/policies.json
```

[The policy](source.json) pins the version of [the plugin](plugin.json).
The CLI sends the URL to [the worker](fetch.py) on standard input. The worker
reads the ticket once. The host saves the kind and title in `source-metadata.json`,
the body in `source-body.md` and the resource ID, scope and hashes in
`manifest.json`. The sample passes. Remove the heading from the ticket body
and capture to a new directory to see the required section finding. Then
change `kind` to `enhancement` and capture again. The
[resource policy](../resource-policies/README.md) skips the heading check.

Remove `kind` entirely to simulate a missing field. The worker returns
the available title and body with a coverage error. The extra check is
incomplete and the host still reports any base findings.

## Check two tickets with one request

Keep the server running. Use Node.js 24.12 or later and install the worker
dependencies with `npm --prefix javascript ci`.

```sh
node javascript/src/remote-cli.mjs board/ticket http://127.0.0.1:8000/tickets.json \
  --enumerate --output tickets-run --lint target/debug/omnicaliber \
  --config examples/source-worker/source.json \
  --resource-policy examples/resource-policies/policies.json
```

Look for one `GET /tickets.json` in the server log. The
[TypeScript worker](../../javascript/examples/tickets.ts) reads the
[list](tickets.json) once. Its `enumerate` callback returns an `Enumerated`
result with a `ListedResource` for each ticket. Each entry includes the full
`Fetched` result in `evidence`, so the runner skips individual fetches.
Open `tickets-run/batch.json` to find the two captures.

The [manifest](tickets-plugin.json) also supports a single ticket.
For example, pass `http://127.0.0.1:8000/tickets/BUG-42` without
`--enumerate` and choose a fresh output directory. The worker looks up
that ID in the same list.

## Replay saved tickets

Stop the server. Replay the first capture with a policy that has no fetcher.

```sh
node javascript/src/remote-cli.mjs replay ticket-run \
  --lint target/debug/omnicaliber --config examples/resource-policies/base.json \
  --resource-policy examples/resource-policies/policies.json
```

To replay the batch, run the same command with `replay-batch tickets-run`
in place of `replay ticket-run`.

## Connect another service

Choose a plugin ID and list the export in `fetchers`. Set `command` to the
program and its arguments. The host resolves `./fetch.py` relative to the
manifest. Replace the Python program with any process that speaks the
[worker protocol](../../schemas/worker-protocol/README.md). To inspect one
reply without writing a capture, run this command while the server runs.

```sh
target/debug/omnicaliber plugin read-source --config examples/source-worker/source.json \
  sample/ticket http://127.0.0.1:8000/ticket.json
```

Only run reviewed configurations and programs. The worker has your process
permissions and environment. Limit the environment to the credentials it
needs. Validate the destination before sending credentials and reject
unexpected redirects. Keep secrets out of URLs, results, errors and logs.
Treat captures as private data.

Return a stable resource ID, describe which fields you checked in `scope`
and list missing fields or failed reads in `errors`. The host checks the
available files even when retrieval is incomplete. See the
[fetch contract](../../docs/requirements/rules.md#source-workers).
