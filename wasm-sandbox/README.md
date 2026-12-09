# Sandboxed plugin tier (prototype)

A capability-sandboxed WebAssembly plugin tier for OmniCaliber, the measured
prototype behind [ADR 0010](../docs/decisions/0010-sandboxed-plugin-tier.md). It
runs a rule and adapter as a WebAssembly component under Wasmtime, using
[Plugin Communication Protocol](../schemas/worker-protocol/README.md) version 1,
with every host capability denied unless the host explicitly grants it.

It sits **alongside** the trusted process-worker tier
([ADR 0008](../docs/decisions/0008-worker-plugins.md)), not in place of it. The
process tier is for local code you already trust; this tier is for a plugin a
third party wrote. It is a prototype: self-contained, with its own lockfile, and
excluded from the core workspace so the wasmtime dependency tree stays out of
the main build.

## What it demonstrates

- **Deny-by-default capabilities.** The guest gets an empty WASI context: no
  filesystem, no network, no environment. The [WIT world](wit/world.wit) exports
  `worker` and imports nothing of its own, so the guest cannot name a capability
  the host did not grant.
- **Parity.** The sandboxed guest produces byte-identical version 1 output to
  the trusted process workers in `../examples/plugins` on the same inputs.
- **Bounded resources.** CPU (epoch deadline and fuel), memory (`StoreLimits`),
  and the per-call deadline each trap a pathological guest.
- **Supply chain.** The host verifies a pinned version plus a content checksum
  before trusting the component.

## Build and run

The guest bundles a CPython runtime via `componentize-py`, so it is a large
build product (about 17.6 MiB) and is never committed. Build it, then run the
demo:

```sh
uv tool install componentize-py   # one-time
./build-guest.sh                  # produces guest/guest.wasm and guest/guest.sha256
cargo run --release               # runs the demo
cargo test --release              # parity, deny-by-default, and bound tests
```

The tests skip rather than fail when `guest/guest.wasm` is absent, so a checkout
without the toolchain still passes `cargo test`.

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
0.25.1. They predate the move to Wasmtime 51.0.0 and have not been re-measured. Warm Wasm execution is far cheaper than a process spawn, but pays a
one-time compile that a real integration would cache with
`Component::serialize`.

## Authoring a sandboxed plugin

A plugin is a WebAssembly component that exports the [`worker`](wit/world.wit)
interface. Each export takes and returns a version 1 JSON string, exactly the
message a process worker reads on stdin and writes on stdout, so an existing
worker's logic ports directly.

1. **Implement the exports.** See [`guest/guest.py`](guest/guest.py). `check`
   runs a rule over decoded prose and returns findings; `adapt` decodes a source
   document into mapped prose fragments. Offsets on the wire are UTF-8 bytes. A
   returned string is success; raising `Err(message)` is a guest error, the
   sandbox equivalent of a worker exiting non-zero.
2. **Declare capabilities and identity.** See [`guest/manifest.json`](guest/manifest.json).
   It pins an exact version, declares the deny-by-default capability bounds
   (filesystem, network, environment all off; memory, fuel, and deadline bounds),
   and records where the content checksum is locked.
3. **Build and pin.** `./build-guest.sh` compiles the component and writes its
   SHA-256 to the checksum lock. In a real policy the pinned version and that
   checksum would live beside each other, so a mismatched artifact is refused
   before it runs.

A guest does not need to be Python. Any language that compiles to a WebAssembly
component implementing the `worker` world works; a guest without a bundled
interpreter (for example Rust) would be far smaller and skip the compile cost,
and is the natural next step.

## Supply chain

Isolation and provenance are separate properties. The sandbox stops a plugin
from doing harm at runtime; it says nothing about whether you are running the
plugin you think you are. This tier therefore requires, and the host enforces:

- **A pinned version plus a content checksum.** A version pin checks metadata;
  it is not a signature or a content checksum. The host re-hashes the component
  bytes at load time and refuses a mismatch (`harness::verify_supply_chain`).
  In this prototype the checksum lock is build-local: `build-guest.sh` writes it
  from the bytes it just built, so it demonstrates the mechanism but cannot
  detect substitution on its own. A real pin needs an author-published, committed
  (and ideally signed) expected hash that a tampered rebuild cannot regenerate.
- **The capability manifest at runtime.** The host derives the runtime bounds
  from the manifest's `capabilities` block (`Manifest::capabilities`) and refuses
  a manifest that requests filesystem, network, or environment access, which the
  tier does not offer. There is no path to widen a bound from inside the guest.

Sigstore-style provenance is a prerequisite before any plugin registry, and is
out of scope for this prototype. There is no marketplace, registry, or signing
pipeline here; those controls are documented, not built.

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
