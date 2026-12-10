---
status: accepted
date: 2026-12-03
visibility: public
---

# 0025: Compiled-in first-party rule crates behind a core registry seam

## Context

The default/recommended ruleset survey
settled the intended shape: a **thin core** that owns the clean-run contract
(gate, baseline, suppressions) and the one contract rule `unused-suppression`,
plus a **first-party plugin suite** that owns the content rules. The survey's
conclusion #6 predicted that the first-party plugins should be "compiled into the
binary as crates, with the [Plugin Communication Protocol] reserved for third-party or
untrusted
rules," because routing first-party rules through the out-of-process worker tier
([ADR 0008](0008-worker-plugins.md)) or the sandboxed Wasm tier
([ADR 0010](0010-sandboxed-plugin-tier.md)) pays per-finding IPC for no isolation
benefit we need from code we maintain.

This records the first step: moving the deterministic anti-slop content rules
(`no-em-dash`, `em-dash-frequency`, `repeated-sentence`) out of the core crate
into a compiled-in first-party crate, `rules-unslop`, without changing their
behavior. The cross-component constraint that needs a durable record is the
**dependency direction and dispatch seam**: the rules need the core's shared
types (`ProseView`, `Finding`, `Suppressions`, `Occurrence`, `BuiltinRule`),
while the core's prose dispatch needs to reach their evaluation, a cycle unless
the boundary is drawn deliberately.

## Options

- **Foundation crate (types move down).** Extract a shared crate holding
  `Finding`/`ProseView`/`Suppressions`/`fix`/`Severity` and their transitive
  types; the core and `rules-unslop` both depend on it, and the core depends on
  `rules-unslop`. Cleanest conceptually, but it migrates a large, interconnected
  subgraph (prose, evidence, results, accounting, suppressions, the
  `FixSafety`-via-`plugins::protocol` edge) and rewrites `use` paths across the
  whole library.
- **Registry seam (dispatch moves up).** `rules-unslop` depends on the core
  library for types, one direction only. The core exposes a `ProseEvaluator`
  trait and a process-wide registry and never names `rules-unslop`; a
  composition root installs the providers at startup. Keeps every shared type
  where it is.
- **Out-of-process worker.** Make the rules ADR 0008 workers. Rejected by the
  survey for first-party rules: IPC and serialization cost without a trust
  benefit.

## Decision

Adopt the **registry seam**. Concretely:

- The core library defines `registry::ProseEvaluator` and a
  `OnceLock`-backed registry keyed by `BuiltinRule` (`src/registry.rs`).
  `Rule::evaluate_prose` delegates its `no-em-dash | repeated-sentence | em-dash-frequency` arm to the installed evaluator, returning no findings if
  none is installed. The arm stays enumerated, not a catch-all, so adding a rule
  still forces a compile-time prose/non-prose decision (internal/161).
- `rules-unslop` is a workspace member that depends on `omnicaliber-core`
  and implements the three evaluators. It exposes an idempotent `install()`.
- Because the binary must call `install()` while `rules-unslop` depends on the
  library, the binary cannot live in the same package as the library (that is a
  Cargo package cycle). The CLI moved to its own crate, `omnicaliber-cli`,
  which depends on both the library and `rules-unslop` and is the single
  composition root that installs the providers. The library keeps
  `rules-unslop` as a **dev-dependency** so in-process tests can install the
  providers (a dev-dependency cycle, which Cargo permits).
- Rule **identity and documentation stay in the core catalog**
  (`src/rules/catalog.rs`); only evaluation moved. This keeps `BuiltinRule::ALL`,
  the configuration schema, `--list-rules`, and the documentation self-check
  authoritative in one place and unchanged.

## Consequences

- The worker (ADR 0008) and Wasm (ADR 0010) tiers remain for third-party and
  untrusted rules; this is a third, trusted, in-binary tier for code we maintain.
- The registry seam trades away one compile-time guarantee for the moved rules:
  an evaluator is looked up by `BuiltinRule` at runtime, so the compiler no
  longer forces a prose/non-prose decision for a registry-dispatched rule the
  way an exhaustive `match` arm did. Keeping identity and docs catalog-owned, and
  keeping the delegation arm enumerated, confines the loss to the evaluator body.
- An embedder that links the library without a composition root (or a test that
  forgets to call `rules_unslop::install()`) observes the moved rules producing
  no findings. The CLI always installs them; in-process library tests call the
  idempotent `install()`. This is the main ergonomic cost of the direction.
- **Update (internal/183): the missing-provider path now fails loud.** The
  silent-empty behavior recorded above was the direction's main ergonomic cost:
  an unprovisioned run looked identical to a clean one, against the project's
  "surface the failure and coverage gap rather than reporting a clean check"
  principle (ruleset survey,
  thin-core risk #1). Selecting a registry-dispatched rule with no installed
  provider now returns a `ProseError` instead of `Ok(vec![])`
  (`registry::require_prose_evaluator`, dispatched from `Rule::evaluate_prose`).
  Production is unchanged (the CLI installs before any lint), but an embedder
  that skips the composition root, or a test that forgets `install()`, now gets
  a loud error rather than a false clean run. This supersedes the silent-empty
  clause above; the earlier text is retained as the record of the trade-off at
  acceptance. The library's integration tests install through a single shared
  path (`tests/common`) so the loud error cannot flake on test ordering, and
  `tests/registry.rs` pins the contract in an install-free binary.
- The default/recommended set is now assembled from the first-party suite plus
  `unused-suppression`; see the [rules requirements](../requirements/rules.md)
  and the ruleset survey.
  `pup.ron` gains a boundary (`registry_is_a_dispatch_seam`) keeping the seam a
  data-and-dispatch layer, not a policy or reporting one.
- Evidence: `src/registry.rs` (seam and the loud `require_prose_evaluator`),
  `rules-unslop/`, `omnicaliber-cli/`, `src/rules.rs` (delegation), `pup.ron`,
  and for the internal/183 contract `tests/common/mod.rs` and `tests/registry.rs`.
