---
visibility: public
---

# DOCX extraction

The native Rust `docx::Xberg` adapter shall invoke the Xberg 1.5.5 CLI on captured
DOCX bytes. It shall check the reported version and reject other releases. It
shall send bytes through stdin with a DOCX MIME hint, request JSON output, and
disable project/user configuration discovery. It shall not add a Rust parser
dependency. DOCX has two [derivations](cli.md#format-views),
`docx-embedded-images` and `docx-text`. `check`, MCP lint, and the plugin host
read the `docx-text` extractor from the same configuration. `--fix` and the LSP
server accept text inputs only.
`docx-text` has no default backend, so a DOCX prose rule fails as unavailable
until a configuration names the Xberg executable.

## Evidence and scope

Extraction shall retain the original digest and byte length, converter version,
explicit configuration, exact stdout and its digest, decoded result, and stderr
from successful commands. Provider warnings shall remain in the decoded result.
The envelope shall declare coverage unverified and locations derived. JSON
pointers and content offsets shall never be presented as original DOCX byte
spans, package selectors, or page coordinates.

The adapter shall request plain text and document structure, include headers,
footers, and footnotes, exclude hidden text and comments, and disable quality
processing, repeated-text stripping, cache reuse, and embedded-image OCR. Other
story traversal, fields, and revisions shall follow this pinned provider's
behavior. These policies do not establish complete original-document coverage.
Neither absent warnings nor an empty content string shall establish an absence
claim or complete heading sequence in the original document.

## Failures and limits

The adapter shall reject empty input or input over 64 MiB. Each subprocess shall
have a configurable deadline, defaulting to 60 seconds, covering execution and
pipe I/O. Each output pipe shall have a 64 MiB limit. Dropping the extraction
future shall kill the active child through the shared process runner.

Nonzero process exits, invalid UTF-8/JSON, duplicate JSON keys, missing or
non-string content, a non-DOCX MIME type, and non-array processing warnings shall
fail extraction. Successful output with warnings shall preserve usable text.
The example extractor shall emit that output and exit 2; consumers shall retain
extraction failure status alongside any findings from usable text.

The example prose configuration shall apply `omnicaliber/no-em-dash` and
`omnicaliber/repeated-sentence` to `result.content` through structured-input selection.
Diagnostic coordinates shall refer to the generated JSON file. Exact original DOCX ranges, fixes, complete heading extraction, and conversion
to PDF remain outside this adapter's contract.

## DOCX text in `check`

`execution::views::lint_file` shall run prose rules on a DOCX file over
`Extraction::mapped_text`, so findings carry `DerivedNode` evidence and
`derivations: ["docx-text"]`. Cancellation shall stop the extraction and fail
the route's rules; once mapping starts, prose rules run to completion, as for
PDF text. Mapping failures shall fail the route's rules by name.

`Extraction::gaps` shall list what every host reports beside those findings,
and the plugin host and `lint_file` shall both use it. Each rule shall carry an
inconclusive `coverage` outcome, and an inconclusive `content` outcome when no
node yields text. Each omitted node, stderr diagnostic, and provider processing
warning shall be a failed outcome, with targets `omission-N`, `diagnostic-N`,
and `warning-N`. An outcome leaves its rule incomplete and the run partial, so
a DOCX prose check never gates clean. Valid findings remain. A selection with
no prose rule, such as `omnicaliber/unused-suppression` alone, runs no
extraction and completes.

## Implementation and tests

- [Adapter](../../src/docx.rs)
- [Process integration tests](../../tests/docx.rs), including `lint_file` over
  DOCX text
- [Runnable example and fixture](../../examples/docx/README.md)
- [Evidence contract](evidence.md)

## Node-associated text and revision example

`Extraction::mapped_text` shall build a separate representation by emitting text
from ordered provider nodes, without searching flattened `result.content`.
Paragraph, heading, list-item, and code nodes shall emit their text; tables shall
emit their cells in provider order. Synthetic double-newline separators shall
have explicit segments without original locations. Unsupported node types shall
remain explicit omissions; missing structure and malformed supported nodes shall
fail mapping.

Fragments shall retain UTF-8 representation and node-relative ranges, operand
roles, excerpts, node context, provider IDs and pointers, story, node ordinal,
heading context, neighboring node text, table coordinates and cell extents,
and approximate page hints. Evidence spanning
nodes shall retain every intersected mapped fragment. Separator-only or invalid
UTF-8 ranges shall fail. These are derived locations, not original XML selectors.

The [revision example](../../examples/docx-revisions/README.md) shall demonstrate
extraction, a typed requirement/verification overlay, a two-passage rule, and
version-4 baseline comparison. Unrelated paragraph insertion shall retain a
unique exact match at its current location. Duplicates shall remain ambiguous;
changed support shall prevent transfer. The example's positive emitted-record
scope may complete, but `absence_complete` shall remain false because original
story coverage is unverified.
