# Sandboxed plugin tier

A capability-sandboxed WebAssembly plugin tier for OmniCaliber, as described in
[ADR 0010](../docs/decisions/0010-sandboxed-plugin-tier.md). It
runs a rule and adapter as a WebAssembly component under Wasmtime, using
[Plugin Communication Protocol](../schemas/worker-protocol/README.md) version 2,
with every host capability denied unless the host explicitly grants it.

The native CLI links this crate. Core and the browser bindings do not.
Command workers still run with the user's permissions.

## What it demonstrates

- **Deny-by-default capabilities.** The guest gets an empty WASI context: no
  filesystem, no network, no environment. The [WIT world](wit/world.wit) exports
  `worker` and imports nothing of its own, so the guest cannot name a capability
  the host did not grant.
- **Parity.** The sandboxed guest produces equivalent protocol-2 output after matching plugin IDs to
  the trusted process workers in `../examples/plugins` on the same inputs.
- **Bounded resources.** CPU (epoch deadline and fuel), memory (a store resource limiter),
  and the per-call deadline each trap a pathological guest.
- **Supply chain.** The host verifies a pinned version plus a content checksum
  before trusting the component.

## Build and run

The guest bundles a CPython runtime via `componentize-py`, so it is a large
build product (about 17.6 MiB) and is never committed. Build it, then run the
demo:

```sh
uv run --no-project --python 3.13 --with componentize-py==0.25.1 ./build-guest.sh
cargo run                         # runs the demo
cargo test                        # parity, deny-by-default, and bound tests
```

Local tests skip guest calls when `guest/guest.wasm` is absent. CI checks that
the build produced a nonempty component before running the suite.

### Sample demo output

```text
== Supply chain (ADR 0010) ==
version 1.0.0 pinned; content checksum verified for .../guest/guest.wasm
cold start: compiled component in 7.18s

== Parity with trusted process workers ==
  check (phrase rule): EQUAL
  adapt (.notes adapter): EQUAL

== Capability bounds (deny-by-default) ==
  filesystem read (/etc/passwd): blocked -> denied (guest error)
  network connect: blocked -> denied (guest error)
  infinite loop vs 150ms deadline (epoch): blocked -> trapped (deadline)
  infinite loop vs fuel budget: blocked -> trapped (out of fuel)
  runaway allocation vs 64MiB memory cap: blocked -> denied (guest error)

== Timings: sandboxed Wasm vs trusted process (25 samples) ==
  check (phrase rule)
    wasm (warm instantiate+call): p50=2.0ms
    process (cold spawn):         p50=88ms
  adapt (.notes)
    wasm (warm instantiate+call): p50=2.1ms
    process (cold spawn):         p50=31ms
```

Numbers are from an Apple M-series laptop, Wasmtime 45.0.3, componentize-py
0.25.1. They predate the move to Wasmtime 51.0.0 and have not been re-measured.

The unoptimized native CLI on Apple Silicon took 88.4 seconds to start the
component host and compile the 17.6 MiB guest with Wasmtime 51. Across 20
calls per operation, median time including pipe transfer was 6.52 ms for
`adapt` and 6.55 ms for `check`. These calls reused the same process. A new
CLI invocation recompiles the component even with a populated download cache.

### Fresh CLI processes

The published 0.5.0 CLI cannot run sandboxed plugins.
For this comparison, we made two distribution builds from source after that release.
Both builds use the Python guest (18,442,966 bytes,
`componentize-py` 0.25.1), Wasmtime 51.0.0 and Rust 1.100.1 on a ten-core
Apple M1 Max running macOS 27.2.1 (arm64). The repository has no smaller
guest that implements the worker world.

The serial build spent 5.59 of 5.76 seconds compiling on a typical repeat
run. We set a target of under two seconds for the median repeat on this
fixture, roughly one third of the baseline. Both builds used the same guest
and source, apart from the Wasmtime feature and its dependencies.

| Compilation | Run                 | Startup (ms) | Compile (ms) | Total (ms) |
| ----------- | ------------------- | -----------: | -----------: | ---------: |
| Serial      | First               |          132 |         6113 |       6279 |
| Serial      | Median of next five |          112 |         5587 |       5756 |
| Parallel    | First               |           45 |         1314 |       1381 |
| Parallel    | Median of next five |           40 |          866 |        928 |

Each column has its own median. The builds ran in separate batches, so
we cannot attribute the startup difference to parallelism. Compilation
alone accounts for most of the 4.83 seconds saved. A host with fewer
available cores may see a smaller gain.

Run this manual experiment from a clean repository root in a dedicated
worktree. Build the guest once with the command above from `wasm-sandbox`.
For each distribution build, insert this temporary probe in
`omnicaliber-cli/src/sandbox/runtime.rs` immediately before the child writes
`ready`. Leave it out of shipped binaries.

```rust
eprintln!(
    "bench {} {}",
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos(),
    component.compile_time().as_nanos()
);
```

Use the same source for both builds. For the serial baseline remove
`"parallel-compilation"` from the Wasmtime features in
`wasm-sandbox/Cargo.toml` and refresh the root lockfile with
`cargo metadata --format-version 1 > /dev/null`. Restore the manifest and
lockfile for the parallel build. Retain both binaries.

```sh
mode=serial # then parallel
cargo build --locked --release -p omnicaliber-cli --bin omnicaliber
cp target/release/omnicaliber "target/omnicaliber-$mode"
python3 wasm-sandbox/tests/measure_startup.py "target/omnicaliber-$mode"
```

The [driver](tests/measure_startup.py) uses the replay test's synthetic GitHub
verifier to fetch once outside the timer. It removes the verifier and runs six
fresh processes on `examples/plugins/sample.notes`. Each must exit 1 with a
verified component and the same artifact report. Startup covers launch through
the start of compilation, including offline verification, pipe transfer and
engine setup. Compile includes linking and checking the worker interface.
Total includes both phases, guest calls, JSON reporting and exit. The probe
and driver use the system clock across processes. Keep the clock steady and
run without competing builds. Timing stays outside correctness CI.

## Test a local build

From the repository root, build the CLI and guest. Only authors need
`componentize-py`. The build writes both portable assets to `guest/dist`.

```sh
cargo build -p omnicaliber-cli --bin omnicaliber
wasm-sandbox/build-guest.sh
cli=target/debug/omnicaliber
bundle=wasm-sandbox/guest/dist
"$cli" plugin test-component "$bundle/manifest.json" -- examples/plugins/sample.notes
```

Expect exit 1 and a `notes-phrases/avoid` finding on “tea” on line 2.
The adapter skips the metadata line. Change the message in `guest/guest.py`,
rebuild and repeat. The message and reported digest should change without a
version bump. The CLI prints a JSON record on stderr identifying an unverified
local build. Add `--output-format json` before `--` to see the digest and
verification status under `component` in the report. It reads only `manifest.json` and its sibling `guest.wasm`.

Run `python3 wasm-sandbox/tests/test_cli.py -v` to compare that result with
locked replay, rebuild the guest with a different message and check that
the original result returns after an override. This test substitutes a
verifier that checks the GitHub CLI arguments against synthetic evidence.

The [worker interface](wit/world.wit) carries protocol-2 JSON. The sample
exports a phrase check, mapped prose and a one-glyph OCR fixture. The last
recognizes only its test raster and reports other images as incomplete.

## Install and replay a release

Build once. Have a tag-triggered GitHub-hosted workflow attest both
`manifest.json` and `guest.wasm` and upload the same files as release assets.
A second build can have a different digest. Consumers need the CLI and
[gh attestation verify](https://cli.github.com/manual/gh_attestation_verify).

Set `OMNICALIBER_PLUGIN_POLICY` in the host environment to an absolute path
outside the checkout. For example, this policy waits seven days after the
latest of publication and either asset update. Use zero for no waiting period.

```json
{
  "repository": "example/notes",
  "workflow": "example/notes/.github/workflows/release.yml",
  "cache": "/path/to/private/omnicaliber-plugins",
  "minimum_release_age_seconds": 604800,
  "sandbox_only": true,
  "allow_development": false
}
```

Keep the cache private to the host. From the project root, review the
publisher, tag, asset IDs, digests, requested inputs, limits and grants.

```sh
omnicaliber plugin add https://github.com/example/notes --export avoid,text
omnicaliber plugin add https://github.com/example/notes --export avoid,text --approve "$REVIEW_SHA256"
omnicaliber plugin inspect
omnicaliber check fixtures/sample.notes
```

Use `plugin update` to change the pin. Add `--tag v1.0.0` to both commands
to request an exact release. The cooldown still applies. Untagged resolution
examines up to 100 releases. The CLI uses `GH_TOKEN` for private downloads.
Commit `omnicaliber.plugins.lock` and set `lock_sha256` in the CI host policy
to the approved review digest. This binds CI to the exact lock even on a
fresh machine. Run `omnicaliber plugin fetch --locked` before disconnecting.

To rotate a CI pin, run `plugin update` on the approving machine with its
existing cache receipt and no `lock_sha256`. Review and approve the new
digest there. Commit the replacement lock and provision its digest through
the trusted CI configuration. A pinned runner rejects a different lock,
including during an update. Keep that restriction in place throughout rotation.

For [offline verification](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/verify-attestations-offline),
copy both assets and their respective attestation bundles named
`manifest.json.jsonl` and `guest.wasm.jsonl` into one directory. Set
`trusted_root` in host policy to an independently provisioned absolute path
to GitHub's trusted root file. Run `omnicaliber plugin fetch --locked --from DIR`.
Afterward linting rehashes the cached files without GitHub access. Revoke a
release by removing its approval or changing the external pin.

On a developer machine, set `allow_development` to true in the external policy
to try `omnicaliber check --plugin-override notes-phrases=dist/manifest.json fixtures/sample.notes`.
The next ordinary invocation uses the release. Keep development disabled in CI.
For untrusted checkouts use sandbox-only mode, a trusted PATH and no provider
credentials. This mode rejects command plugins, named sources and configured
executable paths. Built-in rules can still use host services.

## Layout

| Path                  | Role                                                            |
| --------------------- | --------------------------------------------------------------- |
| `wit/world.wit`       | The capability boundary: exports `worker`, imports nothing.     |
| `src/lib.rs`          | The host: deny-by-default WASI, epoch, fuel, `StoreLimits`.     |
| `src/harness.rs`      | Request builders, the process-worker baseline, checksum checks. |
| `src/bin/demo.rs`     | The runnable example and benchmark.                             |
| `guest/guest.py`      | The sandboxed guest: phrase rule and `.notes` adapter.          |
| `guest/manifest.json` | Identity, capability manifest, and checksum lock.               |
| `tests/sandbox.rs`    | Parity, deny-by-default, and resource-bound tests.              |
| `build-guest.sh`      | Builds the component and records its checksum.                  |
