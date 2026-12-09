---
status: accepted
date: 2026-12-01
visibility: public
---

# 0005: Expose prose separately from format syntax

## Context

HTML is the second prose format. Punctuation rules need the same decoded text
and source evidence in Markdown and HTML, while metadata and structural checks
still need format-specific inputs. Reporting and baseline matching need only
original source locations.

The comparison of rule interfaces
examines textlint, Vale, ESLint, Spectral, and unified. Shared execution APIs
support several languages without necessarily making individual rules portable.
Prose rules need a shared semantic input too.

## Options

Duplicate rules for each parser, require every format to implement one universal
syntax tree, or expose specific analysis capabilities alongside native format
APIs. Duplication makes policy drift likely. A universal tree would require
representing HTML and future non-text artifacts through abstractions that the
current rules do not need.

## Decision

Expose `TextSource` for immutable UTF-8 source and locations, and `ProseArtifact`
for decoded prose with mapped evidence and parsed comments. Keep common prose
measurements under `artifacts::prose`. Adapters own decoding, eligibility, and
source mapping; prose rules consume the capability without inspecting formats.

Retain the Markdown tree API and its existing exports. Format-specific checks
keep their own inputs. The runner must reject unsupported selected checks
explicitly. Reporting and baselines consume the narrower source capability.

## Consequences

New prose adapters can reuse the em-dash rules without modifying their policy.
Adapter tests must verify eligibility and exact source evidence, including
entities and text split across markup. Generic rules remain responsible for
stating whether their context uses decoded prose or original source.

This extends [ADR 0004](0004-domain-extension-boundaries.md). It does not define
a plugin ABI, a universal location type for binary artifacts, or automatic edit
semantics. The shared UTF-8 contract must be extended explicitly when an artifact
cannot supply it.

## Relation to established linters

ESLint gives every rule one shared ESTree syntax tree; textlint and Vale instead
separate format processing from prose rules so one rule runs across formats. This
record follows the textlint and Vale model: prose is exposed as a capability
(`ProseArtifact`) that Markdown and HTML both satisfy, so the em-dash rules run
over either without a universal tree and without per-format duplication. The
interface comparison this record
cites covers textlint, Vale, ESLint, Spectral, and unified.
