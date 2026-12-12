---
status: accepted
date: 2026-12-11
visibility: public
---

# 0056: Configure extractors per derivation and let rules choose derivations

## Context

[ADR 0055](0055-core-owned-format-views.md) moved routing into a core registry
of views and derivations, but hosts still made two extraction choices.

- **Backends.** `check` picked extractors with ten CLI options, such as
  `--pdftotext-command` and `--ocr-timeout-seconds`. The plugin host configured
  PDF, DOCX, and audio text separately through its policy's `prose_extractors`.
  PDF text had two configurations, and DOCX text reached only the plugin host.
- **Derivation choice.** `--pdf-image-mode` preferred embedded figures or
  rendered pages for every PDF pixel rule in a run. A run couldn't check
  figures and pages together.

internal/535
tracks this work.

## Options

- **Keep per-host options.** Each host names its own executables. Every new
  derivation adds options to each host, and the hosts drift.
- **A run-wide route preference in configuration.** This moves
  `--pdf-image-mode` into the configuration file but still gives every rule the
  same route.
- **Extractors keyed by derivation, and derivations listed per rule.** One
  configuration block names each derivation's backend for every host. A rule
  lists the derivations it runs over, so routes are chosen per rule.

## Decision

- A configuration's `extractors` block maps a derivation name to a backend
  (`poppler`, `tesseract`, `xberg`, `builtin`, or `command`), an optional
  executable, a deadline, an output limit, and a language. `null` disables a
  derivation. `check`, `--fix`, the LSP server, MCP, and the plugin host build
  backends from `extractors::Extractors`, so each derivation has one
  implementation. The extractor CLI options and `prose_extractors` are removed.
- Defaults cover what `check` assumed before: Poppler for PDF text, embedded
  images, and rendered pages; Tesseract with `eng` for OCR; built-in DOCX media.
  `docx-text` and `audio-transcript` have no default. A bare executable name is
  looked up on `PATH`, and a path resolves against the configuration's
  directory.
- `formats::DERIVATIONS` gains `docx-text` and `audio-transcript`, so every
  configurable extractor is a registered edge. Core has no view adapter for
  these two yet, and validation rejects routes through them.
- A rule's `derivations` setting lists the derivations it runs over. On a
  format that some listed derivation starts from, the rule runs on every route
  built only from those derivations, and a native view always counts. On other
  formats, and without the setting, the rule runs on its analysis's default
  route: the shortest, then table order. A PDF-only list therefore leaves DOCX
  and image files as they were, like the removed `--pdf-image-mode`. Route
  preference is removed.
- Each finding from a derived route records its derivations in order. A rule's
  `derivations` list is part of its evaluation identity.
- `HostServices` carries extractors instead of individual backends. A host
  that passes no extractors makes every derived route unavailable, and only
  those routes fail.

This refines ADR 0055's host contract: hosts supply bytes, extractors from
configuration, and project inventory, and no longer choose backends or routes.

## Consequences

Adding a derivation takes one registry entry, one extractor contract, and one
core adapter. Hosts need no new options. One run can check a PDF's figures and pages, with
one rule or two. Configurations that relied on bare names resolving against the
policy directory must write `./name`.

Core runs each extraction at most once per file. Routes that start from the
same image derivation share one extraction, and prose rules can read each
image's OCR text through `image-ocr`, so OCR over rendered pages or embedded
figures works in one run with pixel review. A finding over that text keeps word
boxes in the image as evidence and the image's place in the document as its
origin, and records both derivations. A `docx-text` adapter for `check` remains
open in internal/521.
Specs: [extractor configuration](../requirements/cli.md#extractor-configuration),
[rule derivations](../requirements/cli.md#rule-derivations),
[format views](../requirements/cli.md#format-views),
[PDF](../requirements/pdf.md), [images](../requirements/images.md),
[DOCX](../requirements/docx.md), and [mapped prose](../requirements/rules.md).
