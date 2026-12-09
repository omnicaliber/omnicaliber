---
status: accepted
date: 2026-11-30
visibility: public
---

# 0004: Align Rust extension boundaries with domain ownership

## Context

The Rust crate now includes parsing, rules, remote judgments, and reference
resolution. The CLI also owns reporting and finding-management orchestration.
Future artifact support needs boundaries that preserve snapshot provenance and
execution failures without requiring every artifact to look like Markdown.
The architecture review maps
current dependencies and compares ESLint, Spectral, Biome, and Ruff.

## Options

Keep growing the current flat modules; organize a modular core around domain
ownership with explicit extension contracts; or introduce a general runtime
plugin system and universal artifact representation now. The first leaves
integration behavior in the CLI. The last requires serialization, compatibility,
and lifecycle decisions without multiple artifact implementations to test them.

## Decision

Use a modular core aligned with the glossary's existing contexts. Artifact
adapters own representations and location mappings; reference resolvers provide
analysis facts; rules evaluate policy; execution owns results; finding management
owns suppressions, baselines, and gates. Reporters translate completed results
for hosts. Parsers, resolvers, and reporters are extension roles, not separate
bounded contexts.

Start with in-process composition and module extraction, preserving public
imports through re-exports. Keep the existing resolver trait. Extract report
rendering before introducing interchangeable reporter implementations. Retain
the concrete borrowed Markdown API; design broader parser contracts against
additional artifact implementations. Keep loading and provider I/O outside
pure parsing and inventory lookup.

This proposal supplements ADRs 0001-0003 and does not supersede their decisions.
It does not authorize a runtime plugin ABI or change SDK guarantees.

## Consequences

Shared result contracts must stop depending on concrete built-in rules and
provider implementations. A later non-text adapter needs snapshot-aware
locations and evidence beyond Markdown frequency results. Those changes need
explicit compatibility handling; they are not mechanical file moves.

Follow the review's staged migration and acceptance checks. Update affected
golden specs alongside any implementation that
changes behavior. The initial implementation extracts Markdown analysis, shared execution results,
text reporting, reference extraction and policy, and baseline matching. Existing
public paths remain available. Crate separation and runtime plugin loading remain
deferred.

Cargo-pup 0.1.9 enforces the module import policies in `pup.ron` using its required
nightly-2026-01-22 compiler in a separate CI job. Normal builds retain the stable
project toolchain. This is an import guardrail: fully qualified expressions and
alternate re-export paths still need review. Each policy names its subsystem
owner and reason. Tool and nightly upgrades must be validated together.

## Relation to established linters

Ruff (one Python AST), Oxc (one JavaScript and TypeScript AST), and the
TypeScript-native compiler port all center on a single language's syntax tree,
with rules written as visitors over that tree. This record rejects a universal
tree for the opposite reason: OmniCaliber spans heterogeneous artifacts
(prose, PDF, pixels, structured records) that share no common syntax, so a
single AST would be a wrong abstraction rather than a unifying one. The modular
core unifies them through domain ownership and a common finding contract instead
of a shared tree. The Rust extension review
this record cites compares ESLint, Spectral, Biome, and Ruff in more detail.
