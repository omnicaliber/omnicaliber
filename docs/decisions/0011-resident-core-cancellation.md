---
status: accepted
date: 2026-12-02
visibility: public
---

# 0011: Cancel in-flight work through a shared cancellation signal

> [ADR 0061](0061-stop-program-descendants.md) supersedes what this record says
> about descendants. The cancellation signal still applies.

## Context

Watch mode ([cli.md](../requirements/cli.md)) re-runs the per-file pipeline on
every edit. A superseding edit must cancel the cycle it supersedes so no work
runs against stale input and no paid work is billed for an answer no one reads.
The remote decision request was already cancelled by dropping the cycle future
at the [async-decision](0003-async-decisions.md) boundary, but local extraction
was not: an OCR subprocess (Tesseract or an external `--ocr-command`) or
in-process PDF parsing ran to its deadline on the watcher's single runtime
thread, deferring both the superseding edit and Ctrl-C until it returned
(internal/99).

Fixing this means running each file's check off the watcher thread and
signalling cancellation into work that sits *before* the async-decision
boundary. That signal crosses contracts the one-shot runner also uses (the
`OcrBackend` trait, `adapter_process`, and the `OpenRouter` client), and must
behave the same whether an extractor can stop early or not, so it is recorded
here rather than folded silently into a feature. The same model is what a future
resident core or LSP server would reuse, which is why the signal is a contract
and not a watch-local detail.

## Options

Per-call cancellation parameters threaded through every async entry point
(`lint_image`, `lint_structured`, `lint_prose_async`, and the decision calls)
would make the signal explicit at each boundary, but they touch a wide, shared
call tree for a concern only two leaf operations act on.

Relying on future-drop alone, the mechanism the decision path used, stops
working once checks move onto blocking workers: dropping the watcher's driver
future no longer unwinds a check running on another thread, and a synchronous
extraction wrapper exposes no drop point at all.

A single cooperative cancellation signal, held by the harness and observed by
the two operations that can act on it, carries the same contract across both
paths. The project already has one: `Cancellation`, the worker-plugin host's
cancel flag ([ADR 0008](0008-worker-plugins.md)).

## Decision

Promote `Cancellation` to a shared `cancellation` module and thread one
per-cycle instance through both cancellable operations. The harness constructs
the cycle's OCR backend and decision client bound to that signal; raising it
cancels every operation the clones reach.

The contract is uniform regardless of whether an operation can stop early:

- **Cancellation-aware work aborts.** A subprocess-backed extraction is killed
  (the child is spawned `kill_on_drop`, so dropping its future kills it); an
  in-flight decision request is abandoned.
- **Work that cannot cancel runs to completion, and its result is discarded.**
  In-process PDF parsing has no cancellation point, so the watcher drains it and
  drops the findings. From the harness's view the cycle was still cancelled.
- **Spend already incurred is retained, not erased.** A cancelled decision keeps
  the charge reserved for its dispatched attempt on the account, matching the
  [accounting contract](../requirements/accounting.md); a killed subprocess is
  billed for nothing because it never finished. Cancellation reports cost; it
  does not refund it.

Checks run on blocking workers (as the one-shot runner already does) so a
synchronous extraction cannot block the watcher, which stays free to observe the
superseding edit and raise the signal. The signal is attached only when a host
supplies one: the one-shot runner attaches none, so its extraction and decision
behavior, `--jobs` semantics, and OCR/PDF evidence are unchanged.

## Consequences

`Cancellation` is the cross-component cancellation contract. `adapter_process`
gains an optional signal; `OcrBackend` implementations and `OpenRouter` carry an
optional signal set by a builder, so a host opts in without changing the trait
or the async call tree. The worker-plugin host keeps its existing use through a
re-export.

The signal is observed by a 10 ms poll, well under the edit cadence it gates and
only active while a cancellation is attached, so the one-shot hot path adds no
polling. The kill is cooperative at the process boundary: descendant process
containment is no stronger than `kill_on_drop` already provides.

Audio adapters share `adapter_process` but are not yet reachable from watch, so
they pass no signal and are unchanged; wiring their cancellation is a later
extension. A paid extractor cannot yet *report* a partial charge back to the
account (the subprocess protocol has no cost field), so the retained-spend rule
covers the decision client today and leaves a typed seam (the optional signal on
the backend) for an extraction-cost protocol later.

Evidence: [shared signal](../../src/cancellation.rs),
[subprocess kill](../../src/adapter_process.rs), [OCR backends](../../src/ocr.rs),
[decision client](../../src/decisions.rs), [watch loop](../../omnicaliber-cli/src/watch.rs),
and the [watch mode spec](../requirements/cli.md).
