---
status: accepted
date: 2026-11-30
visibility: public
---

# 0001: Share a Rust core through native bindings

## Context

Python and JavaScript rule authors need the same Markdown interpretation,
source mappings, and word counts. Reimplementing those operations in each
language would make consistency depend on maintaining several implementations.

## Options

The alternatives are separate parsers and prose processing in each language,
a Rust subprocess with a serialized protocol, or an in-process Rust core with
native bindings.

## Decision

Keep parsing, prose extraction, source mapping, and frequency measurement in
Rust. Expose them in-process through PyO3 for Python and napi-rs for JavaScript.
Host-language rules supply detection and editorial policy. Rust also provides
built-in rules and its own CLI.

This shares the behavior that must agree across runtimes while allowing rules
in the language their author uses. The parser remains usable without either
host runtime.

## Consequences

Native builds and host-specific packaging are required. SDKs translate index
units at their boundaries and retain owned snapshots. The current bindings copy
node data; this decision makes no zero-copy or throughput guarantee.

The SDKs expose a subset of the Rust API and currently run synchronous rules.
Cross-runtime async callbacks remain outside this decision.

Evidence: [workspace](../../Cargo.toml), [Python binding](../../bindings/python/src/lib.rs),
[JavaScript binding](../../bindings/javascript/src/lib.rs), and
[SDK contract](../requirements/bindings.md).

## Relation to established linters

Ruff and Oxc also keep parsing and analysis in Rust for one consistent, fast
implementation, and both write their rules in Rust. This record keeps the Rust
core for the same reason but exposes it in-process through PyO3 and napi-rs so
rule authors work in Python or JavaScript, closer to ESLint's author-language
model. The result is a deliberate hybrid: a shared Rust core with host-language
rules, rather than Rust-only rules (Ruff, Oxc) or a pure host-language engine
(ESLint).

## Rationale clarification, 2026-12-07

The choice of Rust has three primary reasons: expected performance benefits,
memory safety, and compiler-enforced static types. This clarification records
those reasons without changing the shared-core decision above.

Parsing and repeated analysis can benefit from native execution and control over
memory allocation. Rust provides that control without requiring a garbage
collector. We expect this to benefit CPU-intensive checks compared with running
the same operations in Python or JavaScript. This is a design expectation, not
a measured performance claim for OmniCaliber.

Rust's ownership and type checks prevent classes of memory errors and data races
in safe Rust code. Compared with manually managed memory in C or C++, these
checks reduce the defects that tests and reviewers must catch. Incorrect rule
logic remains possible. Unsafe code and native dependencies still require
review of their safety assumptions. See
[Rust's performance and reliability rationale](https://rust-lang.org/#why-rust).

Rust's static type system also helps maintain the core's data contracts.
Enums represent distinct result states, and
[exhaustive matching](https://doc.rust-lang.org/book/ch06-02-match.html#matches-are-exhaustive) requires callers
to handle every variant. The compiler checks these contracts during normal
builds, including after changes to shared types.

[Python type annotations](https://docs.python.org/3/library/typing.html) depend
on a separate checker and permit dynamically typed code. Python does not enforce
these annotations at runtime.
For this core, we prefer Rust's compiler-enforced contracts to maintaining
equivalent guarantees through Python annotations, checker configuration, and
runtime validation. Static types still cannot establish that a rule's policy
logic is correct.

Sharing one implementation across language bindings is an additional benefit.
It keeps parsing and source mappings consistent while allowing custom rules in
other languages. Native compilation, binding maintenance, and host-specific
packaging remain costs of this choice. Performance evaluation must include
extraction, binding overhead, and remote calls, which can dominate a complete
check.
