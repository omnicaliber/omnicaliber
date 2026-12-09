# PDF publication preflight

These small PDFs are reproducible fixtures. Regenerate them with
`python3 examples/pdf/generate.py`; no Python packages are needed. From the
repository root, install Poppler with `brew install poppler` on macOS or
`apt install poppler-utils` on Debian/Ubuntu.

## Free local checks

```sh
cargo run --bin omnicaliber -- --no-env-file \
  --config examples/pdf/publication.json examples/pdf/unsafe-redaction.pdf
```

The black box in `unsafe-redaction.pdf` hides an account number visually but
leaves its text in the PDF. Two independent checks expose the mistake:

- `omnicaliber/pdf-covered-text` finds retained glyphs beneath a later opaque dark rectangle.
- `omnicaliber/preferred-terms` finds the retained `CONFIDENTIAL` marker in native text.

This is a demonstration policy for a known marker, not a general detector of
personal information. Findings from prose rules can quote extracted content;
handle output as sensitive when reviewing confidential documents. Native PDF
publishing findings remain content-free.

Run the same command on `removed-text.pdf`. It paints the same black rectangle
but omits the confidential text object. Neither check should flag that example.
This comparison does not certify secure redaction: revisions, attachments, and
other content require their own inspection.

```sh
cargo run --bin omnicaliber -- --no-env-file \
  --config examples/pdf/publication.json examples/pdf/release-draft.pdf
```

The release draft combines `omnicaliber/prose-placeholder` for unfinished copy,
`omnicaliber/preferred-terms` for "utilize", and `omnicaliber/repeated-sentence` for duplicated prose.
The confidential-marker policy is an error and gates publication. The prose
cleanup rules retain their configured severities.

Text findings include the original PDF identity and word rectangles in
Poppler's rotated media-box coordinates, measured in points from the top left.
JSON and SARIF carry this evidence without claiming PDF byte offsets or source
line numbers. Extracted text can include hidden content and does not establish
what a reader sees.

## Whole-page visual review with Jev

Rendering is local and free. The Jev call uses the configured model provider
and can incur charges. First plan the work without making model calls:

```sh
cargo run --bin omnicaliber -- --no-env-file --no-cache \
  --config examples/pdf/visual.json --pdf-image-mode pages \
  --budget examples/budget.json5 --plan examples/pdf/rendering-defects.pdf
```

To execute, supply `OPENROUTER_API_KEY` and remove `--plan`, keeping the budget.
`omnicaliber/image-visual-jev` reviews one complete rendered image per page for its existing
checks, including text overlap and clipping. The example has overlapping
headings and a sentence that extends beyond the page boundary. Results are
probabilistic and identify the page, not a fabricated box around the defect.
Small text may become unreadable at the 1568-pixel rendering limit.

The same config also runs `omnicaliber/pdf-covered-text`. A page-image judgment cannot
establish whether a black box still has text underneath it; that evidence comes
from native PDF inspection. No paid model calls are needed for the redaction
example above.

To combine text, native publishing, and visual checks, use the publication
and visual settings in `combined.json`:

```sh
cargo run --bin omnicaliber -- --no-env-file --no-cache \
  --config examples/pdf/combined.json \
  --pdf-image-mode pages --budget examples/budget.json5 --plan \
  examples/pdf/unsafe-redaction.pdf
```

The default image mode remains `embedded`. Select `pages` to include surrounding
text, vector charts, and page layout. No automatic OCR is performed in either
mode. `--pdftotext-command` and `--pdftoppm-command` select installed executables;
`--pdf-text-timeout-seconds` bounds extraction and
`--image-extraction-timeout-seconds` bounds each rendered page.

## Coverage fixtures

| File                    | Expected behavior                                                                                                                                            |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `rotated.pdf`           | Map word boxes and page dimensions into the rotated page frame.                                                                                              |
| `two-columns.pdf`       | Extract both columns with separate block text and word rectangles. Reading order remains Poppler's reconstruction.                                           |
| `no-native-text.pdf`    | Prose checks report incomplete coverage and exit 2. The page could be blank, scanned, or outlined; absence of native text proves none of those explanations. |
| `mixed-pages.pdf`       | Report the first page's unfinished copy and the second page's extraction gap; exit 2 while retaining valid findings.                                         |
| `rendering-defects.pdf` | Native text can be extracted, but overlap and off-page content need visual review.                                                                           |

Parser regression tests also cover invalid character mappings and malformed
rectangles. Missing executables, warnings, incomplete page inventories, and
failed page renders remain errors. A failed render cannot reuse the previous
page's pixels. OCR and figure-caption segmentation are future capabilities.

See [live Jev validation](validation.md) for measured scores, costs, and the
provider image-size limit found during validation.
