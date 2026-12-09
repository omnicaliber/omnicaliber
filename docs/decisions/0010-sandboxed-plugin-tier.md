---
status: accepted
date: 2026-12-02
visibility: public
---

# 0010: Add a capability-sandboxed WebAssembly plugin tier

## Context

[Issue #96](https://example.org/contribution) asks whether
OmniCaliber can run an untrusted, community-contributed plugin safely. The
trusted worker tier ([ADR 0008](0008-worker-plugins.md)) runs Plugin Communication
Protocol version 1 workers
as ordinary child processes: they inherit the host's permissions and
environment, and that ADR is explicit that "a worker is not a sandbox."

Process separation is a reliability boundary, not a security boundary.
Withholding host-granted capabilities (no provider callbacks, no budget, no
edits) limits the host's attack surface; it does nothing about the ambient
authority the operating system hands any child process. A trusted worker can
read `~/.ssh` and `.env`, open its own sockets, write the repository, or spin a
CPU. That is acceptable for local code the user already trusts. It is not
acceptable for a plugin a third party wrote.

A strict tier is unusually tractable here because the host already owns the
sensitive capabilities. Adapters receive host-decoded fragments rather than
reading bytes themselves, and model calls, budget, and cooldowns live in the
decision provider, not the plugin (ADR 0008). No plugin role needs a filesystem
or a socket of its own, so a deny-by-default tier is realistic rather than
aspirational. The sandboxing study
surveyed the options; its "Remaining research" section defines exactly the
prototype this record is built on.

## Options

**Per-OS primitives** (seccomp, Landlock, Seatbelt, pledge/unveil, AppContainer)
are mature but each covers one axis on one platform, and `sandbox-exec` on macOS
is long deprecated. They belong as optional defense-in-depth layered under a
portable boundary, not as the boundary itself.

**microVMs or gVisor** give strong isolation but assume a long-lived host and an
operations budget. They do not fit a solo-maintainer tool invoked per command.

**WebAssembly components under Wasmtime** are the only surveyed mechanism that is
both cross-platform and capability-based: a guest receives exactly the authority
the host adds to the component linker and nothing more. The host-function
boundary maps onto the existing version 1 prose, fact, and report payloads, so
moving a worker across it is a transport change, not a contract rewrite. dprint,
Zed, Zellij, Fermyon Spin, and Shopify Functions set the precedent.

## Decision

Add a capability-sandboxed WebAssembly tier that sits **alongside** the trusted
process tier. ADR 0008 remains the decision for the trusted tier and is
unchanged; this record adds a second tier, it does not supersede the first. A
Wasm tier is a real authoring regression for the Python and shell workers the
process tier supports today, so the process tier stays as the explicit
trusted/local option.

The prototype lives in the workspace-excluded [`wasm-sandbox`](../../wasm-sandbox)
crate and establishes:

- **Deny-by-default capabilities.** The host instantiates each guest with an
  empty WASI context: no preopened directory, no network, no environment. The
  [WIT world](../../wasm-sandbox/wit/world.wit) exports `worker` and imports
  nothing of its own, so a guest cannot even name a capability the host did not
  grant. Filesystem and socket attempts fail; both are tested.
- **Bounded resources.** CPU is bounded by epoch interruption (a wall-clock
  deadline) and, independently, by a deterministic fuel budget; memory by
  `StoreLimits`; each call by the existing version 1 deadline. All four are
  tested against a pathological infinite-loop and runaway-allocation guest.
- **The same contract.** Payloads stay version 1 JSON across the WIT boundary,
  so a sandboxed guest and a trusted process worker produce byte-identical
  responses on the same inputs. The prototype asserts this parity for a phrase
  rule and the `.notes` adapter against the existing process workers.
- **A minimal host loader.** The 2026 Fermyon Spin and Zed sandbox escapes were
  in host glue (archive unpacking) outside the Wasm boundary, not in the sandbox
  core. The loader compiles a component and verifies a checksum; it unpacks
  nothing.

Supply-chain posture is recorded as a property **separate** from isolation. A
version pin checks metadata; it is not a signature or content checksum. The tier
therefore requires a pinned version **plus** a content checksum, verified by
re-hashing the bytes at load time, and derives the runtime bounds from the
manifest's capability block, refusing a manifest that requests an ambient
capability the tier does not offer. In the prototype the checksum lock is
build-local, so it proves the mechanism but not provenance; a real pin needs an
author-published, committed expected hash a tampered rebuild cannot regenerate.
Sigstore-style provenance is a prerequisite before any registry, which is out of
scope here.

## Consequences

The two unknowns the study flagged are now measured on this codebase, not
assumed (Apple M-series, Wasmtime 45.0.3, componentize-py 0.25.1):

- **Python authoring works, at a size cost.** A Python guest built with
  `componentize-py` runs and matches the process worker exactly. The component
  bundles a CPython runtime and is about 17.6 MiB, which resolves the study's
  open question about the Python toolchain's module size with a primary number.
  The artifact is a build product rebuilt by `build-guest.sh`, never committed.
- **Async completion is realized on the host side.** The host awaits a guest's
  completion as a future under a deadline, exactly as the process-tier host
  awaits a child exit (ADR 0008). Guest-internal WIT-level async rides
  Wasmtime's in-flight component-model async support and is deferred; the
  prototype documents the gap rather than pretending it is closed.
- **Epoch versus fuel is settled by observation.** Epoch interruption traps a
  non-yielding guest at roughly deadline granularity; fuel traps deterministically
  regardless of wall-clock time. A normal check consumes about 300k fuel units,
  so a budget can be set from measurement. Both are enforced independently.

Measured cost against the process workers on the same inputs:

| Stage                                 | Sandboxed Wasm        | Trusted process     |
| ------------------------------------- | --------------------- | ------------------- |
| Cold start                            | ~7.2 s compile (once) | none                |
| Warm `check` (instantiate + run), p50 | ~2.0 ms               | ~88 ms (cold spawn) |
| Warm `adapt` (instantiate + run), p50 | ~2.1 ms               | ~31 ms (cold spawn) |

Warm Wasm execution is far cheaper than a process spawn, but pays a one-time
compile that dominates a single invocation; a real integration would cache the
compiled component (`Component::serialize`) to amortize it. The process `check`
baseline includes a deliberate 10 ms await inside `rule.py`; the `adapt`
baseline (~31 ms) isolates interpreter startup. The historical ATC'19 figure of
"45-55% slower than native" is a browser-engine number and did not inform this
decision.

Remaining limits: the fast Rust-guest tier (a component without a bundled
interpreter) is future work; this prototype characterizes the Python path, which
was the harder unknown. Several study caveats stay documented-only and out of
scope here because this prototype did not exercise them: intermediate Landlock
ABI versions, macOS Seatbelt sourcing, and the Figma runtime's current form.
Per-OS hardening (Landlock, seccomp, Seatbelt) is noted as optional layering,
not built.

Docs no longer imply that process separation is isolation: the
[CLI spec](../requirements/cli.md) now names the process boundary a reliability
boundary and points untrusted plugins at this tier. The prototype crate carries
the host, the WIT contract, the guest, parity and bound tests, a runnable
[example and authoring guide](../../wasm-sandbox/README.md), and its own lockfile
so the wasmtime dependency tree stays out of the core build graph. Promoting the
tier into the CLI would need a new protocol capability negotiation and the
compiled-artifact cache, and remains future work.

## Relation to established linters

Ruff, Oxc, and ESLint do not sandbox their plugins: rules run with the full
authority of the host process because the threat model is a configuration the
user already trusts. This record adds a capability-sandboxed tier because the
project's direction (third-party policy packs and paid model calls) introduces a
threat model those linters do not carry. The precedents for the mechanism are
Wasm hosts such as dprint, Zed, and Fermyon Spin, not the code linters, which is
why this tier follows their component model rather than any linter's plugin API.
