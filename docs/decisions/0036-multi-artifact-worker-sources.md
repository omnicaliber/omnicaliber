---
status: accepted
date: 2026-12-05
visibility: public
---

# 0036: Share owned source buffers within bounded concurrent evaluations

## Context

Offer approval needs independently captured offer, catalog, and cost records.
Named projections previously selected fields from one primary file. Combining
records outside the host lost their original paths and evidence locations.

A hash identifies bytes but does not preserve them. A worker may run after the
file changes, and a diagnostic must still quote the bytes used for its decision.
Keeping a separate copy for every rule would multiply memory use. Keeping every
project file alive until the run ends would also make large scans expensive.

This decision extends [ADR 0034](0034-named-worker-inputs.md) and
[ADR 0035](0035-bounded-worker-planning.md), superseding their restriction to one
source per evaluation. It retains their projection and result validation.

## Options

| Approach                              | Benefits                                                                         | Costs and reason for this choice                                                                                                                                                                             |
| ------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Shared owned buffers                  | Stable bytes, direct span lookup, cheap shared references, no snapshot directory | Retains source bytes in RAM while needed. Chosen for bounded local records and concurrent worker callbacks.                                                                                                  |
| Hash, then reopen the path            | Very little retained memory                                                      | A changed file cannot reproduce old excerpts. Rehashing detects the problem but cannot finish the original evaluation. Repeated reads also add I/O.                                                          |
| Memory-mapped files                   | Avoids an explicit full-file copy and lets the OS page data                      | Mapping a mutable file does not establish immutable contents. Truncation and concurrent writes need additional handling. Useful for a future large-file adapter with an explicit stability contract.         |
| Streaming extraction                  | Low retained memory for large inputs and sequential checks                       | Arbitrary selectors, repeated rule access, and original evidence require indexes, retained slices, or a spool. Better suited to a separate population/aggregate contract than these root-record projections. |
| Disk-backed content-addressed storage | Persistent replay, cross-run deduplication, eviction of RAM contents             | Adds disk I/O, retention/garbage collection, quotas, and cleanup. Worth considering when remote artifacts or replay become requirements.                                                                     |
| Persistent incremental query database | Reuses derived work across edits and runs                                        | Requires dependency invalidation, cache identity/versioning, and retention policy. Current callbacks include trusted arbitrary code, so caching verdicts would need a stronger contract.                     |

## Decision

Capture local UTF-8 files into owned buffers and share each capture through
`Arc`. A capture retains its resolved path, SHA-256 byte identity, text, and lazy
location index. Named source roles remain distinct even when their files contain
identical bytes. Projection identities include the source role and path along
with the snapshot, capability, selectors, and extracted facts.

Policy `sources` binds up to 31 auxiliary roles to local paths relative to the
policy file. `primary` names the selected artifact. Fixed and planned inputs
select a role; workers cannot request arbitrary filesystem paths through the
protocol. Both valid findings and clean results retain their input dependencies.
A failed capture remains an error, never a successful empty extraction.

Capture the shared reference files before workers start. Schedule primary files
lazily with an ordered, bounded async queue: `jobs` defaults to four and accepts
1–16. Each active artifact owns its temporary projection cache and shares the
reference captures. Release that artifact's primary buffer and facts when its
evaluation finishes. Workers within one artifact run sequentially; independent
artifacts overlap. Results retain caller input order. The source-memory budget also limits active
work; four available job slots do not imply enough memory for four large files.

The capture is stable after reading, but it is not an atomic filesystem
transaction. Primary files are captured when their slots start, not all at one
instant. Callers needing a coherent project revision must supply an immutable
checkout or exported dataset. Dates and business identifiers are rule operands;
a content digest does not establish freshness, approval, or authenticity.

## Comparisons behind the decision

[Clang's SourceManager](https://clang.llvm.org/doxygen/classclang_1_1SourceManager.html)
owns and caches loaded file buffers and maps diagnostic locations back to their
sources. This is the closest evidence-management comparison.
[LLVM MemoryBuffer](https://llvm.org/doxygen/classllvm_1_1MemoryBuffer.html) exposes
read-only memory backed by either allocation or mapping; that interface alone
does not make a changing backing file an immutable snapshot.

[rust-analyzer's architecture](https://rust-analyzer.github.io/book/contributing/architecture.html)
keeps its input state in memory and derives analysis from it. Its
[`Analysis::file_text`](https://rust-lang.github.io/rust-analyzer/ide/struct.Analysis.html#method.file_text)
returns `Arc<str>`, a direct comparison for shared source ownership. Its
[syntax design](https://rust-analyzer.github.io/book/contributing/syntax.html)
describes discarding most full syntax trees and retaining more compact derived
state. We borrow shared ownership and limited retention, without adopting its
incremental database. That syntax article explicitly describes a 2020 design;
it is rationale, not a claim about today's exact cache settings.

[Pants filesystem digests](https://www.pantsbuild.org/stable/docs/writing-plugins/the-rules-api/file-system)
reference immutable content in a content-addressed store. They support the
alternative of persistent captures, rather than proving our in-memory choice.
[Bazel Skyframe](https://bazel.build/reference/skyframe) motivates explicit
dependencies: untracked reads undermine reusable results. These workers remain
trusted executables, so declared protocol inputs are not a filesystem sandbox.

## Competitor limits informing this decision

| Comparison                                                               | Documented control                                                                                     | Interpretation here                                                                                                         |
| ------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------- |
| [Bazel](https://bazel.build/reference/command-line-reference)            | `--jobs` and named `--local_resources`, with expressions such as `memory=HOST_RAM*.5`                  | Admit work against resources as well as a job count. The expression is an example, not the default.                         |
| [Pants 2.33](https://www.pantsbuild.org/stable/reference/global-options) | 256,000,000,000-byte file store / 16 shards = 16,000,000,000-byte per-file ceiling; 4 GiB pantsd limit | Disk-store capacity and daemon memory are separate. Neither establishes a small universal input-file cutoff.                |
| [rust-analyzer](https://rust-analyzer.github.io/book/configuration.html) | 128 retained syntax trees by default; configurable per-query caches; automatic thread count            | Bound derived-state retention separately from source ownership.                                                             |
| [Biome](https://biomejs.dev/reference/configuration/#filesmaxsize)       | Configurable 1,048,576-byte `files.maxSize`; larger files skipped with warnings                        | We reject this as a fixed source cutoff for general artifacts. Keep small-projection limits independent of input-file size. |

The resource-budget research
records version scope, pooled-process limits, and distinctions between disk
capacity, source bytes, cache counts, estimates, and RSS. Our initial 256 MiB
source budget needs workload measurements; these comparisons support the control
mechanisms, not that particular number.

## Consequences and resource limits

These limits apply to active work, not cumulative project bytes:

- `source_memory_mib` defaults to 256 and is configurable. It bounds shared
  reference buffers plus active primary source contents, charged in whole MiB
  rounded up per distinct capture. Up to 31 reference roles remain shared across
  the run. A weighted semaphore admits primary buffers before reading them;
  their reservations remain held until the captures and facts are dropped.
  Large inputs reduce concurrency when necessary instead of hitting a fixed
  1 MiB source limit. Files that cannot fit even alone with the shared references
  fail explicitly; waiting cannot resolve that condition. Growth beyond a
  reservation during capture also fails. These limits do not count allocation
  overhead and do not cap cumulative project bytes.
- Each artifact evaluation retains at most 16 MiB of serialized fact payloads.
  Identical projections share an `Arc`, including cached extraction failures.
  Different projections may parse separately; parsed document trees are not
  retained across callbacks.
- Each scalar projection selects at most 1 MiB of source spans, counting repeated
  selections. This prevents aliases from multiplying a large scalar unchecked.
- Fact requests, stdout, and stderr each fit 8 MiB. Evidence excerpts are limited
  to 8 MiB per rule response. Callbacks retain the existing timeout/cancellation
  behavior. Exceeding a limit makes affected work incomplete with an error gate.

These are byte-accounting limits, not an RSS or worker-process memory sandbox.
Mutable fix text and fix history also allocate outside the source budget.
Fixes admit the initial file through bounded capture before creating edit copies.
JSON objects, parser allocations, line indexes, and interpreter processes add
memory. A small projection still requires a full JSON/YAML parse in this adapter.
JSON-LD uses ordinary JSON selectors without remote context expansion. A 3 MB
JSON or JSON-LD file can supply small facts under the default source budget.
PDF remains outside the named worker fact capabilities; native PDF inspection is
unaffected by this budget. The whole-run report retains findings, excerpts, and dependency metadata,
so output size still grows with results. A future streaming report API can reduce
that retention without changing source ownership. Increasing `jobs` trades memory
and subprocess load for overlap; it does not make synchronous parsing parallel.

There is no extra snapshot file or persistent verdict cache. Buffers disappear
when their owners finish; reports keep hashes and selected excerpts. Later replay
requires the original files. Within a capture cache, symlink aliases resolving to
the same path share a buffer; distinct paths and hard links are not
content-deduplicated. Adapter selection uses the declared path, so resolving a
symlink to an extensionless file does not change its parser.

See the [worker requirements](../requirements/rules.md#separate-local-sources),
[source capture implementation](../../src/plugins/sources.rs),
[evaluation scheduler](../../src/execution/plugins.rs), and
[contract tests](../../tests/worker_facts.rs). Tests cover buffer sharing and
release, concurrent workers, a project exceeding the working-set byte limit,
changed files after capture, and independent findings alongside failed inputs.
