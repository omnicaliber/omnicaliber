---
status: accepted
date: 2026-12-08
visibility: public
---

# 0047: Self-contained rule definitions and explicit suite composition

## Context

[Issue #414](https://example.org/contribution)
tracks this decision, its specifications, and implementation. This record
supersedes ADR 0025's ownership of identities and documentation,
enumerated rule configuration, and process-wide provider installation. It retains
the compiled-in first-party tier and the acyclic dependency direction. The accompanying implementation replaces those contracts together.

Adding a rule currently changes the core catalog, `Rule` enum, configuration
builders, description rendering, and several execution matches. `rules-unslop`
owns evaluation, but core owns its `PreferredTerms` options. The evaluator
receives the entire `Rule` enum and recompiles terminology patterns during
evaluation. Rule authors cannot change their own contract without editing core.

The [comparative research in PR #413](https://example.org/contribution)
compares contribution paths, naming, Rust registration, and migration failures.
The choices below select specific patterns from those projects.

Public identity also varies by entry point: native configuration uses bare rule
names and captured reports use `builtin/<name>`. The agreed first-party scope
is `omnicaliber/`, regardless of package, suite, or loading mechanism.

## Options

| Option                                                                       | Benefit                                                              | Cost                                                                                                |
| ---------------------------------------------------------------------------- | -------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Keep core enums and move only options parsing                                | Small change; retains current exhaustive matches                     | Authors still edit core metadata and dispatch for every rule                                        |
| Extract a foundation crate and let core import rule suites                   | Direct static calls and one dependency entry point                   | Moves a large shared type graph and makes core choose the installed policy suite                    |
| Rule-owned definitions with generated registrations and explicit composition | Typed options, one metadata authority, independently assembled hosts | Requires adapters, generation checks, and runtime registration validation                           |
| Distributed registration through linker sections or constructors             | Fewer explicit lists                                                 | Platform/startup constraints; linked code still needs compilation; host composition is less visible |
| Load every rule through workers, Wasm, or native shared libraries            | Independent executable distribution                                  | Adds serialization or ABI obligations to trusted first-party execution                              |

Choose rule-owned definitions and explicit composition. Keep a small set of
typed execution interfaces in core, rather than a central enum with a variant
for every rule.

## Comparisons adopted and rejected

These are choices for OmniCaliber's multi-format native and browser hosts.
Rejecting a pattern here does not mean it is wrong for the upstream project.

| Comparison                                                                                                                                                                                   | What we follow and how                                                                                                                                                                                                                  | What we reject and why                                                                                                                                                                                                                                                                                                      |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Biome's analyzer contracts](https://github.com/biomejs/biome/blob/main/crates/biome_analyze/CONTRIBUTING.md)                                                                                | Follow typed rule options, declared query requirements, and generated registration. Our definitions declare typed execution stages and required analysis; generated adapters connect them to shared core preparation.                   | Do not copy a language AST query system wholesale. Prose, records, pixels, remote services, and suppression finalization need different input and completion contracts. Do not put category or maturity in canonical identity, because regrouping must preserve suppressions and baselines.                                 |
| [Oxlint's rule contributions](https://oxc.rs/docs/contribute/linter/adding-rules) and [generated registrations](https://github.com/oxc-project/oxc/blob/main/crates/oxc_linter/src/rules.rs) | Follow typed Rust evaluators, declaration metadata, generated dispatch plumbing, and rule fixtures. Generate package descriptors and capability adapters, then test the intended catalog in each host.                                  | Do not use a central per-rule enum as OmniCaliber's public configuration model. It would retain the core edits that #398 aims to remove. Do not introduce an ESLint-compatible JavaScript runtime for first-party rules; our existing extension protocols already provide independent loading.                              |
| [ESLint's rule API](https://eslint.org/docs/latest/extend/custom-rules) and [plugin identity](https://eslint.org/docs/latest/extend/plugins)                                                 | Follow rule-owned documentation, option schemas, fix metadata, and construction from configuration. Keep serialized options at the boundary and use typed prepared settings inside evaluators. Adopt qualified owner/name syntax.       | Reject bare core IDs and configurable aliases as canonical stored identity. Use `omnicaliber/<name>` consistently so configuration, suppressions, and acceptance records refer to the same rule. Reject runtime JavaScript discovery for compiled-in Rust packages; generated references make target availability explicit. |
| [Clippy's declarations and lint passes](https://doc.rust-lang.org/stable/clippy/development/adding_lints.html)                                                                               | Follow declaration-owned lint documentation, shared analysis passes, and a tool namespace separate from lint groups. Core prepares compatible analysis once; first-party definitions use the `omnicaliber` scope regardless of package. | Reject central rule-specific configuration and registration edits as the contribution contract. Shared engine controls remain in core, but rule options and validators belong to their package. Clippy's compiler-specific pass model also does not cover our non-code inputs or async services.                            |
| [Ruff's contribution model](https://docs.astral.sh/ruff/contributing/)                                                                                                                       | Follow shared traversal and semantic preparation, generated metadata projections, and representative fixtures. Keep shared analysis preparation in core and require rule packages to supply behavior tests alongside definitions.       | Reject adding a handwritten checker call for every rule with an existing capability; generated stage adapters supply that connection. Reject legacy linter code allocation as our identity scheme: descriptive owner/name IDs fit the existing manifest model and need no numeric-code registry.                            |
| [RuboCop's cop development model](https://docs.rubocop.org/rubocop/latest/development.html)                                                                                                  | Follow rule-local behavior, valid/invalid examples, and scaffolding that creates the registration and documentation obligations together. Make each definition the source for generated configuration documentation.                    | Reject Ruby class loading and a separate hand-maintained default-config catalog for first-party Rust rules. Rust implementations must be linked for their target, and duplicate metadata authorities can drift. Reject department/name as ownership: departments classify behavior and may span packages.                   |

### Release lessons that constrain this design

[ESLint's formatting retrospective](https://eslint.org/blog/2023/10/deprecating-formatting-rules/)
describes fixes needing information held by other rules. Its
[v9 migration](https://eslint.org/docs/latest/use/migrate-to-9.0.0) also changed
which warning-level rules execute under `--quiet`. We reject hidden dependencies
on another rule's execution or mutable state. Definitions declare shared analysis;
the fix engine coordinates edits, and selection cannot remove a required fact
producer silently.

[RuboCop's v1 upgrade](https://docs.rubocop.org/rubocop/latest/v1_upgrade_notes.html)
changed cop lifetime and made reuse explicit. We retain immutable prepared
settings but allocate mutable state per invocation. Package registration and
metadata queries must not initialize an evaluator or consume artifact state.

[Ruff v0.2.0](https://github.com/astral-sh/ruff/releases/tag/v0.2.0) remapped codes
and removed `NURSERY` selection;
[Biome 2.0](https://biomejs.dev/internals/changelog/version/2-0-0/) changed groups,
recommended membership, and default severities. Those changes show why identity,
maturity, selection, and severity need separate contracts. Package moves must
not rename rules. Tests must cover effective selection and gate behavior, and
obsolete first-party IDs must fail explicitly during our coordinated cutover.
These releases document migration costs, not a claim that their original
architectures were mistakes.

## Decision

### Definition ownership

Each rule owns its canonical ID, documentation, options type and defaults,
options schema, semantic validation, factory, analysis requirements, locality,
default severity, confidence policy, and fix declarations. A definition also
supplies its contribution to the existing evaluation-semantics identity used
for caching and baseline compatibility. Schema generation derives structural
constraints from the options type; rule-specific semantic validation remains
explicit and fallible. Target-neutral validation and normalization remain
available even when a target cannot compile the evaluator. Executable preparation
is a separate adapter used only for selected runnable rules.

Content definitions live with their evaluators in first-party suite crates.
Related rules may share types and prepared analysis. Suite membership does not
change rule identity. Core retains the contract rule
`omnicaliber/unused-suppression` and its finalization hook because suppression
consumption belongs to the engine. Register that hook explicitly; do not disguise
it as a prose evaluator that returns no findings.

Core owns validated identity types, definition interfaces, configuration
composition, analysis preparation, scheduling, evidence capture, completion,
and result policy. Rule crates depend on core. CLI and binding composition roots
depend on core and the suites they expose. No dependency from core back to a
content-rule crate is introduced.

### Registry construction and generation

Each suite exports a generated collection of descriptors and typed factories.
A composition root builds and validates an immutable registry before compiling
configuration. Pass that registry through configuration, introspection, and
execution. Replace the process-global `OnceLock` installation contract. Hosts
may cache a completed immutable registry, but two independent hosts must be able
to assemble different suites in the same process without installation races.

Use an explicit repository generator over rule declarations and suite modules.
The generator emits registration adapters, catalog/schema projections, and
documentation from authoritative definitions. The composition root explicitly
lists suites. Neither generation nor startup scans arbitrary installed packages.
Prefer ordinary generated Rust references over linker discovery, including for
browser builds. Generation runs as a host tool and never executes a target
binary during cross-compilation.

Construction rejects duplicate IDs, invalid metadata, inconsistent evaluator
requirements, and undeclared missing implementations atomically. A descriptor
may declare an evaluator unavailable on a target with a reason; such a rule
remains describable but cannot be selected there. Completeness checks discover
source declarations independently of the generated registry and verify each
composition root against its declared suites. Generation alone cannot prove
that an author included every intended rule.

### Configuration and execution

Keep common controls in core and place native rule-specific settings in an
`options` object. A typed factory validates effective options and prepares an
immutable configured evaluator once per distinct effective configuration.
Rust callers retain typed constructors in the owning suite. Serialized options
are confined to configuration and introspection boundaries.

The registry erases the concrete rule type through generated, capability-specific
adapters. Core dispatches a finite set of input shapes and execution stages;
adding a rule for an existing shape requires no rule-name match in core.
Asynchronous execution, host services, locality, and input completeness are
separate requirements. Requiring URL fetch is not the same as requiring a
decision model or a paid budget.

Core prepares shared analysis once for compatible consumers and accounts for
its full dependency scope. A rule cannot rely on another rule executing first
or producing hidden mutable facts. Configured evaluators contain immutable
prepared settings; per-artifact mutable state belongs to the invocation. Async
adapters expose their future and target-specific thread requirements explicitly.
Browser-local futures are not required to satisfy native cross-thread bounds.

Preflight rejects unsupported selections before extraction, OCR, worker startup,
or remote requests. Evaluation uses the existing captured result and completion
contracts. A failed rule retains valid findings already produced by independent
checks. Missing providers, unavailable prerequisites, or unmapped evidence never
become a successful empty evaluation.

### Canonical rule identity

Use `omnicaliber/<descriptive-kebab-name>` for every rule we contribute, including
the engine's suppression rule. Reserve that scope in manifests, registration,
and SDK callback maps. Third-party rules retain their own manifest or caller
scope. Suite, Cargo package, provider implementation, category, maturity, and
loading mechanism remain separate metadata.

Use the same qualified ID in configuration, selections, diagnostics, error
contexts, coverage, suppressions, baselines, fixes, and introspection. Change
bare first-party IDs and `builtin/` consumers together. Remove old spellings
without compatibility aliases or automatic baseline conversion. Historical
acceptance records must never be silently reinterpreted under a new identity.

## Consequences

The compiler still checks options and evaluator interfaces. It no longer proves
that a central per-rule match covers all installed definitions. Independent
inventory checks, generated-file drift checks, and registry validation replace
that guarantee. The cost includes moving rule-specific builders and describing
configuration through factories rather than matching enum variants.

This decision deliberately changes registry lifetime and native configuration
shape as well as naming. It requires updating embedders, examples, SDK adapters,
suppression fixtures, and stored project baselines. Default rule selection and
detection semantics stay unchanged except for qualified identities. Reorganized
rules must retain existing source mappings, fix safety, and accounting.

There is no stable native Rust plugin ABI in this design. First-party rules
compile for the application target; independently loaded extensions continue
through the existing worker/Wasm contracts. Before stabilization, review rule
semantics, host capabilities, and protocol versions separately. This change adds
no compatibility layer or parallel protocol.

Contracts: [rules](../requirements/rules.md#self-contained-rule-definitions),
[bindings](../requirements/bindings.md#composed-rule-registries),
[finding management](../requirements/finding-management.md#canonical-first-party-rule-identities),
and [CLI](../requirements/cli.md#canonical-rule-selection-and-description).
The implementation sketch
maps these decisions to current code and verification steps.

Current evidence: [registry](../../src/registry.rs),
[catalog](../../src/rules/catalog.rs), [configuration](../../src/config.rs),
[semantic dispatch](../../src/semantic.rs), and
[first-party evaluator](../../rules-unslop/src/preferred_terms.rs).
This record supersedes the relevant decisions in
[ADR 0025](0025-compiled-in-first-party-rule-crate.md); that historical record is
unchanged.
