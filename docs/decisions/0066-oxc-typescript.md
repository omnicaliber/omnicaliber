---
status: accepted
date: 2026-12-15
visibility: public
---

# 0066: Parse TypeScript and TSX with Oxc

## Context

Tree-sitter's TypeScript grammar 0.23.2 rejects valid generic calls, variance
annotations and tagged templates. Each rejected file leaves rules that read
its comments incomplete. The command line, bindings and browser need to agree
on which comments and declarations they can read.

## Options

A grammar fork keeps the existing extractor but makes us responsible for
grammar fixes if maintenance stops. The TypeScript compiler can serve as a
reference in tests. Using its JavaScript API at runtime would require a
JavaScript engine on native hosts. A fallback parser would let a single edit
change which parser assigns context to every comment in a file.

## Decision

[Oxc](https://oxc.rs/docs/guide/usage/parser) replaces the TypeScript and
TSX grammars selected by [ADR 0051](0051-shared-source-code-extraction.md).
This supersedes only that parser choice. Keep one linked implementation in
the shared [syntax crate](../../syntax/src/typescript.rs) for all hosts.
JavaScript, Rust and Python still use tree-sitter.

## Consequences

Oxc supplies UTF-8 spans directly. We associate its comments with syntax
nodes and read module-level declaration values. Declaration files need
their own parser mode. A syntax error can stop parsing before the last
comment, so [comment checks](../requirements/rules.md#code-comment-extraction)
keep the recovered evidence and report incomplete coverage.

The debug browser engine after wasm-bindgen grew from 9.17 to 9.63 MB
gzipped against revision `ccd7aba4`. Keep the Oxc crates on the same version
and check the Rust version they require before upgrading.
