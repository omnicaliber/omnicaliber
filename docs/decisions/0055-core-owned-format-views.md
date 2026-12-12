---
status: accepted
date: 2026-12-11
visibility: public
---

# 0055: Route files through a core registry of views and derivations

## Context

internal/521
found that the CLI decided how each file type was visited. It parsed text
formats itself, composed PDF structure, native text, and embedded images in its
own module, and routed images and DOCX through separate code paths. The LSP
server applied finding policy and filtered low-confidence findings separately
from `check`. Behavior drifted between hosts and was fixed one host at a time.

[ADR 0045](0045-canonical-rust-entry-points.md) gave each subsystem one
canonical Rust entry point. Format dispatch had none.
The format views research
compares Vale's views, veraPDF's layered model, and lychee's per-format
extractors. Each tool keeps routing in its core or configuration.

## Options

- **Host dispatch.** Each host keeps choosing parsers and composing reports.
  This is what LanguageTool and Acrolinx integrations do, and every host repeats
  extraction and offset mapping.
- **One flattened text stream per file.** This is simple, but PDF structure and
  pixels have no text form, and the flattening loses provenance.
- **A fixed list of views per format.** This centralizes routing, but each new
  pairing, such as OCR over an embedded figure, needs a new hand-written view.
- **A registry of native views and named derivations.** Each format declares
  the analyses of its own content, and each derivation is an extractor edge
  from one format to another. A media type alone can't identify a derived
  artifact: a rendered PDF page and an embedded chart are both PNG images with
  different provenance and different applicable rules. So each edge has a name.

## Decision

Use a registry of native views and named derivations in `formats`.

- Each `Format` lists its media types and its native `View`s: the parsed
  document of a text format, PDF structure, mapped prose, pixels, or a website
  capture.
- `DERIVATIONS` lists the extractor edges, each with a name, a source and
  target format, and the host `Service` it needs: `pdf-text`,
  `pdf-embedded-images`, `pdf-rendered-pages`, `docx-embedded-images`, and
  `image-ocr`. Several edges may join the same two formats.
- `Format::route` finds the shortest chain of derivations that reaches a
  native view providing a rule's analysis. A host may name derivations to
  prefer among equally short routes. `--pdf-image-mode pages` prefers
  `pdf-rendered-pages`.
- `execution::views::lint_file` takes a format, the file's bytes, the selected
  rules, and `HostServices`. It groups rules by route, runs each route once,
  and returns one `RunReport`. `execution::views::validate` rejects rules that
  no route reaches before any input loads.
- Core runs native views and one-hop routes. A two-hop route, such as OCR over
  a DOCX's embedded images, is rejected by name until evidence can chain
  through both extractions.
- A route whose service is absent, or whose input fails to load, fails only its
  own rules. Findings from other routes stay in the report. A text format's
  parse failure fails the file, as before, because no route could run without it.
- Evidence stays in original-file terms. Derived locations keep the
  extractor's provenance: PDF words keep their page, an embedded figure keeps
  its page and image number, and a rendered page keeps its page number.
  Failure messages name the derivation chain. Findings don't yet record the
  derivation name; that comes with rule-selected derivations.
- Hosts supply bytes, services, and project inventory. They finalize reports
  through one policy step. Hosts don't choose a pipeline by format or filter
  findings themselves. A CLI source test enforces this.

This refines one detail of [ADR 0050](0050-host-assembled-project-relationships.md).
The host still assembles the inventory, the document's project identity, and
supersession edges. Core now extracts the document's references from its Markdown
view, because core parses the document.

## Consequences

The CLI `check`, `--fix`, LSP, and MCP paths share one dispatch. Adding a format
or extractor adds registry entries and an adapter in core, not host code.
Images with both OCR and pixel rules report one artifact per route.

Follow-up work extends the same registry. Extractor configuration replaces the
per-extractor CLI options and lets a rule choose its derivations, such as
embedded figures rather than rendered pages. DOCX text through Xberg becomes a
`docx-text` derivation. Chained routes and Python and JavaScript bindings for
binary inputs come later. Until then, the plugin host still configures extracted
prose separately from `check`. Specs:
[CLI format views](../requirements/cli.md#format-views),
[PDF](../requirements/pdf.md), [images](../requirements/images.md),
[DOCX](../requirements/docx.md), and [LSP](../requirements/lsp.md).

## Update: configured extractors and chained routes

Added 2026-12-11. [ADR 0056](0056-configured-extractors-and-rule-derivations.md)
refines this decision. Hosts no longer prefer derivations or pick backends:
configuration names each derivation's extractor, and each rule lists the
derivations it runs over. Core now runs OCR over extracted or rendered images,
the two-hop route this record rejected, and routes that start from the same
image derivation share one extraction and one artifact instead of running once
per route.
