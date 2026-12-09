---
status: accepted
date: 2026-12-08
visibility: public
---

# 0046: Apply shared reporting policy to browser results

## Context

[Issue #396](https://example.org/contribution) requires
browser and native runs to agree on confidence gating and accepted findings.
Browser-capable model rules previously offered only detection thresholds. The
language rule returns per-finding probabilities, while unslop findings aggregate
detectors and have no single confidence.

## Decision

Browser runners capture `RunReport` and use the native SDK's baseline finalization.
One browser serializer projects navigation offsets and presentation fields from
that report. The catalog owns browser availability; bindings do not list rule IDs.

This supersedes the final consequence of [ADR 0014](0014-finding-severity-and-confidence.md)
for `ubiquitous-language-jev`. Its glossary threshold still controls detection.
An optional `confidence_threshold` applies reporting policy to captured findings,
so a caller can inspect a finding without making it fail the gate. No reporting
threshold is added by default. Unslop retains its detector thresholds and rejects
a reporting threshold because its aggregate findings have no single probability.

## Alternatives and consequences

Keeping only the language detection threshold would erase findings below it before
reporting policy could classify them. Applying thresholds in the browser would
make the CLI and browser disagree. Shared policy preserves the distinction between
detection and reporting while allowing explicit inspection of low-confidence
findings. Hosts must retain both thresholds in configuration.

Browser callers supply a logical path and baseline data. Matching uses the same
artifact identity and configured rules as the CLI. The binding performs no file
I/O and cannot select a baseline implicitly.
