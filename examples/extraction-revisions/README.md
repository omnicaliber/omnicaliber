# Findings across extracted document revisions

These examples use one library capability across PDF, Markdown, HTML, SVG, email,
and [DOCX](../docx-revisions/README.md): **extraction → semantic overlay → rule →
grounded findings → revision comparison → baseline acceptance**.

The shared overlay links each `Requirement ID:` record to its `Verification ID:`
record. The rule reports `promptly` as a vague deadline and requires both passages
for matching. Extraction adapters supply locations; the rule knows nothing about
PDF pages, Word nodes, markup, or email headers.

## Run

From the repository root, with Poppler `pdftotext` installed for PDF:

```sh
cargo run --locked --example extraction-revisions -- \
  examples/extraction-revisions/before.pdf \
  examples/extraction-revisions/page-inserted.pdf > /tmp/pdf-revisions.json
```

Use the same command with `before` and `inserted`, `duplicate`, or `support-edited`
files ending in `.md`, `.html`, `.svg`, or `.eml`. For example:

```sh
cargo run --locked --example extraction-revisions -- \
  examples/extraction-revisions/before.html \
  examples/extraction-revisions/inserted.html
```

An optional third argument selects the `pdftotext` executable. The PDF example
records its reported version and extraction options in the compatibility contract.
No model credentials are required. Regenerate all fixtures with
`python3 examples/extraction-revisions/generate.py`.

## Affordances

| Revision                                      | Result                                                | What a caller can do                                                         |
| --------------------------------------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------- |
| Insert unrelated prose before the requirement | Exact, accepted                                       | Keep the exception while navigating to its new location.                     |
| Insert a PDF cover page                       | Exact, accepted; evidence now points to page 2        | Highlight current word rectangles without treating page numbers as identity. |
| Duplicate the requirement                     | Two ambiguous, unaccepted findings                    | Show both candidates and request a new acceptance decision.                  |
| Edit only the verification record             | Unmatched, unaccepted                                 | Revisit the exception when a required dependency changes.                    |
| Add a PDF page without usable native text     | Unassessed; valid finding retained alongside an error | Show useful evidence without claiming extraction or comparison completed.    |

`partial.pdf` demonstrates the last case. Its command emits JSON and exits with an
error. Other examples exit successfully when comparison completes, even when a
finding remains unaccepted; applications apply their own policy gate.

PDF locations remain `PdfText` word rectangles in rotated media-box points with a
top-left origin. Markdown, HTML, SVG, and email retain original source ranges.
DOCX retains `DerivedNode` locations. Derived transcript offsets never become
original binary-file byte ranges or edit permissions.

## Reuse the capability

[`execution::revision_capture::capture`](../../src/execution/revision_capture.rs)
accepts any `ProseArtifact`, captured original identity, logical document ID,
evaluation contract, semantic findings, and extraction failures. Each finding
supplies named operand ranges in decoded prose. The library then:

1. Maps every operand through the adapter's prose map and native evidence resolver.
2. Checks that the mapping belongs to the captured original snapshot.
3. Counts exact evidence across the full eligible prose, including overlapping
   matches and occurrences that produced no finding.
4. Produces grounded diagnostics and a `Revision` for the shared `Baseline` API.
5. Preserves valid findings alongside malformed-operand or extraction failures.

A host can attach that revision to its shared run report or use `Baseline` directly,
as these examples do. The existing CLI's format eligibility for baseline flags is
unchanged; these commands demonstrate the general library integration.

The same interface supports OCR pixel boxes and audio cue times. Their adapter
contracts are tested with deterministic provider responses in
[`tests/revision_capture.rs`](../../tests/revision_capture.rs); those tests do not
claim a live OCR or speech-recognition benchmark.

The examples use explicit logical identity to declare that each pair belongs to
one document. Extractor and rule revisions must change when their behavior changes.
They retain `absence_complete: false`: positive evidence does not prove complete
coverage of original content excluded by an adapter. See
[ADR 0040](../../docs/decisions/0040-revision-correspondence-and-acceptance.md).

## Tests

```sh
cargo test --locked --example extraction-revisions
cargo test --locked --example extraction-revisions -- --ignored
cargo test --locked --test revision_capture
```

The first command covers all four native text formats. The second exercises real
PDF extraction, page insertion, duplicate and supporting-evidence changes, and
partial extraction. The third covers decoded markup, failure preservation,
original-identity validation, audio timelines, and OCR pixels.
