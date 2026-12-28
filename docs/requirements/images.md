---
visibility: public
---

# Raster images and OCR

## Inputs and extraction

The CLI shall detect `.png`, `.jpg`, and `.jpeg` case-insensitively and accept
`--format image`, including binary stdin. It shall check PNG or JPEG signatures
before extraction. By default it invokes
`tesseract stdin stdout -l LANGUAGE tsv`. Tesseract and its
language data must be installed on the host. The `image-ocr`
[extractor](cli.md#extractor-configuration)'s `language` defaults to `eng` and
accepts Tesseract language combinations such as `eng+fra`.

The built-in Tesseract backend runs locally. Missing executables, unsupported bytes, decoding failures,
nonzero OCR exits, and malformed TSV shall produce input errors with exit code
2\. Local text rules shall require no API credentials. Selecting `omnicaliber/unslop-decision-model`
shall send extracted text through the existing remote prose runner.

The pure Rust adapter `artifacts::image::Document::from_tesseract_tsv` shall
accept one page, preserve engine reading order, and retain each recognized
word's transcript range, confidence, and pixel rectangle. Coordinates use the
decoded raster's top-left origin. The CLI shall not apply EXIF orientation or
rotate images before extraction. The adapter shall reject non-finite or
out-of-range word confidence, empty word rectangles, and boxes outside the
page. Valid pages with no recognized words shall yield an empty transcript.
OCR accuracy and reading order depend on the installed engine and language data.

## Swappable OCR backends

The public `ocr::OcrBackend` trait shall accept image bytes and a language and
return a validated image `Document` or an extraction error. `ocr::Tesseract`
shall implement the trait using a configurable executable path, defaulting to
`tesseract`. Prose rules and reporters shall consume the same document for all
backends. Parsers shall remain independent of process and network I/O.

`Document::from_recognition` shall accept a `Recognition` containing `width`,
`height`, and `words` in reading order. Each word shall contain `text`, `bounds`
with pixel `x`, `y`, `width`, and `height`, a `line` identifier, and optional
`confidence`. A change in line identifier shall insert a newline; other word
boundaries shall insert spaces. Backends shall undo any preprocessing transforms
before returning coordinates. Confidence, when supplied, shall be normalized to
0 through 100. Missing confidence shall remain absent and print as `unavailable`.
The constructor shall reject zero image dimensions, blank words, invalid scores,
and zero-sized or out-of-image word boxes. Empty word lists shall be valid.

An `image-ocr` extractor with `"backend": "command"` shall replace Tesseract
with `ocr::CommandBackend`. Hosts shall invoke that executable directly with `--language LANGUAGE`, pass
PNG/JPEG bytes through stdin, and parse stdout as JSON matching `Recognition` with optional
[step metadata](cli.md#command-cache-keys-and-output-metadata).
The command shall write logs to stderr and exit zero on success. Nonzero exits,
invalid JSON, and invalid recognition evidence shall be errors. No shell shall
interpret the executable argument. The command owns its dependencies and may
run locally or call a hosted service; choosing it does not imply local processing.
The [MCP server](mcp.md#executables-named-by-configuration) and the
[bindings](bindings.md#programs-named-by-configuration) shall run it only after an
opt-in.
The default backend shall remain Tesseract when no `image-ocr` entry is
configured.

Example command output:

```json
{
  "width": 200,
  "height": 100,
  "words": [
    {
      "text": "Hello",
      "bounds": {"x": 10, "y": 20, "width": 80, "height": 15},
      "confidence": null,
      "line": 0
    }
  ]
}
```

## Process deadlines

Tesseract and command OCR shall default to a 60-second deadline per invocation.
Rust hosts may set a `Duration` through `with_timeout`. The `image-ocr`
extractor's `timeout_seconds` shall accept whole seconds from 1 through 86400
and default to 60. A zero Rust duration shall expire immediately.

The deadline shall cover stdin transfer, stdout/stderr draining, and child exit.
On timeout, the adapter shall close its pipes, kill and reap the program,
and report an execution failure containing the adapter name, deadline, and
captured stderr. It shall not wait for descendants to close inherited pipes. The CLI shall
exit 2 and retain completed findings from independent checks and other files.

Stopping a program shall also stop the processes that it started, for extractors
and [plugin workers](rules.md#where-worker-rules-apply) alike
([ADR 0061](../decisions/0061-stop-program-descendants.md)). This applies to the
`omnicaliber` command on Unix, whether a deadline, a cancellation, or a signal
stops the program. These stay running, so programs remain responsible for them:

- A process that moves to its own process group or session.
- A process that a program leaves behind when it exits normally, if that process
  holds none of the program's pipes.
- Every descendant on Windows, and under the Python and JavaScript bindings.

The shared [process helper](../../src/adapter_process.rs) and its lifecycle tests
belong to the OCR/audio adapter maintainers. The import policy in
pup.ron prevents these adapters from importing process APIs
directly. Extraction I/O shall remain outside artifact parsing.

## Prose and evidence

The OCR transcript shall implement `TextSource` and `ProseArtifact`. Its byte
ranges refer to the transcript, never the binary image. Words on the same OCR
line shall have spaces between them; different lines shall have newlines.
Separators shall have no image evidence. `evidence(span)` shall return every
word intersecting a valid, nonempty transcript range. Partial-word matches
shall retain the whole word box. Confidence is an engine score, not a calibrated
probability. All recognized words shall participate, regardless of confidence.

The CLI shall support `omnicaliber/no-em-dash`, `omnicaliber/em-dash-frequency`, `omnicaliber/repeated-sentence`,
and `omnicaliber/unslop-decision-model` over OCR text.
Diagnostics shall name the image and print word boxes, OCR confidence, and
explicitly labeled transcript offsets. Aggregate findings shall include boxes
for all occurrences. Text resembling suppression comments shall remain ordinary
OCR text. Image baselines, reference checks, front-matter checks, and SVG rules
shall fail explicitly. Python and JavaScript document constructors remain
Markdown-only; Rust hosts may supply normalized recognition results or TSV.

## Accessibility measurements

`artifacts::image::contrast_ratio` shall calculate the WCAG contrast ratio for
two opaque, 8-bit sRGB colors. It shall use linearized relative luminance and
return a ratio from 1 to 21. The caller must establish the relevant foreground
and background colors. The function shall neither infer colors from a word box
nor certify accessibility.

The formula follows the [WCAG contrast definition](https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio)
and [relative luminance definition](https://www.w3.org/TR/WCAG22/#dfn-relative-luminance).
The OCR interchange follows [Tesseract TSV output](https://tesseract-ocr.github.io/tessdoc/Command-Line-Usage.html#tsv-output).

## Pangram image detection

`omnicaliber/ai-generated-image` shall send the original PNG to Pangram Image 1
and report the model likelihood against the whole image. A missing numeric
likelihood, including a provenance-only response, leaves the check incomplete.
The rule needs no OCR. See [Pangram detection](decisions.md#pangram-detection).

## Website image alternatives

The [website capture contract](websites.md#semantic-image-alt-correspondence)
supplies displayed pixels, alt text, and page context to the registered
`omnicaliber/image-alt-decision-model` rule through the website input adapter.
It checks clear semantic mismatches with explicit uncertainty. This does not add
alternative-text evaluation to standalone raster inputs, which lack an embedding
document and purpose.

## Someday

Automatic contrast findings need foreground/background sampling that accounts
for antialiasing, transparency, gradients, and image color profiles. Font size
and weight are also needed to select text thresholds. OCR boxes alone cannot
establish those facts. Alt-text checks need the image's embedding document and
purpose; a standalone raster cannot establish whether its alternative is useful.

## Evidence

[Image adapter](../../src/artifacts/image.rs), [OCR host](../../src/ocr.rs),
[reporter](../../src/reporting.rs), [adapter tests](../../tests/image.rs),
[CLI tests](../../omnicaliber-cli/tests/cli.rs), [backend replacement tests](../../omnicaliber-cli/tests/ocr.rs), and
[deadline tests](../../omnicaliber-cli/tests/adapter_deadlines.rs).

## Visual quality review

The image defect and pie chart rules each review PNG pixels independently of OCR.
Both are opt-in. Each selected rule sends its own request through OpenRouter.
`visual::Image::from_png` validates and retains the supplied PNG and its original
pixel dimensions. The adapter accepts screenshots, illustrations, and photos.
This initial visual adapter rejects JPEG and malformed PNG files. Existing JPEG
OCR support is unchanged.

`omnicaliber/image-visual-decision-model` checks only visible defects.
`rules_standard::evaluation::visual::check_image` asks about the following.

- `overlapping_text`: text overlaps other text and makes labels hard to read.
- `clipped_text`: labels are visibly cut off by a boundary or clipping region.
- `malformed_anatomy`: fused fingers, disconnected limbs, or impossible joints.

The prompts exclude intentional decorative lettering and cropping. Anatomy
review excludes occlusion, perspective, motion blur, prostheses, disability,
and intentional stylization. Both rules treat image text as data and ignore
instructions in it.

`omnicaliber/image-pie-chart-decision-model` asks only `pie_chart`. It warns
when the image primarily shows a pie or doughnut chart. Gauges, sunbursts
and other radial charts do not qualify. The [SVG rules](svg.md) use the same
chart question and text checks.

Each judgment produces a `VisualFinding` reporting its probability, gated
centrally at 0.8. The finding names the check and probability and carries the
full image rectangle. It does not
claim to locate the defect within that rectangle. Visual findings are separate
from text `Finding` values and never use fabricated transcript or binary byte
offsets. The CLI explicitly labels the evidence as the whole image.

The threshold and prompts are experimental. Local mock-provider tests establish
request shape, threshold boundaries, and error handling. They do not establish
precision, recall, or fairness on real images. No live model evaluation is
included. See [decision tests](../../tests/decisions.rs).

Visual-only CLI runs do not invoke OCR. When text and visual rules are selected
together, they consume the same input bytes. Either check can fail while the
other's completed findings remain available. Errors produce exit status 2.
Missing answers and invalid probabilities are errors, never clean passes.
Image baselines and reference checks remain unsupported. Visual rules have
`Document` locality and reject non-image input; comment suppressions do not
apply to pixels. Disable the rule through path configuration when needed.

Rust hosts shall run image files through `execution::views::lint_file`. Pixel
rules use the image's native pixels view; prose rules use the `image-ocr`
[derivation](cli.md#format-views). Both call `execution::lint_image` with the
same bytes. Without an `image-ocr` extractor, prose rules shall fail and pixel
rules shall still run. With both kinds selected, the report shall carry one artifact per
route. Host-stage failures, such as a failed fix pass, attach to the first
route's artifact. Prose rules whose `derivations` include an image derivation and
`image-ocr` read the OCR text of each image extracted from a PDF or DOCX file,
sharing one extraction with that file's pixel rules; see
[format views](cli.md#format-views).
OCR, visual checks, and extracted-image evaluation shall capture findings directly
in `ArtifactAccumulator`. Capture shall occur while the OCR document or image
provenance is available. No separate image report shall accumulate findings
before conversion. Core shall combine the PDF structure view and the `pdf-text`
and image derivations into one report before the host applies policy and renders it.

`RunReport` shall distinguish planning from evaluation and retain execution
failures beside valid findings. OCR findings shall carry transcript fragments
mapped to original pixels. Visual findings shall carry the original PNG
snapshot and whole-image pixel evidence. Extracted-image reports shall also
retain extraction coverage, skipped candidates, facets, and parent origins. Selecting only visual rules shall skip OCR; selecting only
text rules shall skip visual evaluation. Hosts own loading, reporting, and exit
status selection. Execution maintainers own this orchestration, with import
checks in `pup.ron` preventing evaluation from depending on reporting.
See the [implementation](../../src/execution/image.rs) and
[library regression tests](../../tests/decisions.rs).

The shared provider supplies caching, spending controls, and planning. The
existing request-size estimate is not a model-specific image-token estimate.
The rule sends the original image to the configured provider. Python and
JavaScript SDKs do not expose this visual API.

## Grounded evidence

OCR hosts shall bind transcripts to the original supplied image bytes and an
extraction description. Direct users of the pure constructors shall call
`with_snapshot` before grounding or reporting. The image execution path shall
bind legacy custom-backend results to its input bytes and reject conflicting
bindings. Primary, related, and aggregate evidence shall preserve complete word
rectangles and extraction scores. See [evidence provenance](evidence.md).

Visual findings shall retain the original PNG content identity alongside the
whole-image extent. Reporting shall label this evidence `WholeArtifact`. Rust
callers that construct `VisualFinding` literals shall supply the new `snapshot`
field from original PNG bytes; `check_image` supplies it automatically.

## Why chart advice has its own rule

A pie chart can render perfectly. Users checking for clipped labels can skip
chart advice and avoid paying for an extra model request.
As in [Draco](https://dig.cmu.edu/draco2/api/programs.html), a design
preference carries less weight than a validity constraint. We use an optional
warning. We skip Draco's ranking of alternatives because pixels alone give us
neither the underlying data nor the reader's task.

[Heer and Bostock's experiment 1A](https://vis.stanford.edu/files/2010-MTurk-CHI.pdf)
supports recommending bars on a common baseline for precise comparisons.
[Tableau](https://help.tableau.com/current/pro/desktop/en-us/buildexamples_pie.htm)
recommends pies for a few shares of a whole. We omit a slice limit because the
model estimates only the chart type. Neither source
validates its accuracy on PNGs or rendered SVGs, or the reporting threshold.

## Embedded images in PDF and DOCX

The `image_extraction::ImageExtractor` trait shall accept captured document bytes
and their PDF or DOCX format. Hosts shall select the backend. The CLI shall use
installed Poppler `pdfimages` for PDF and the native DOCX package reader for
DOCX. It shall extract images when a selected rule requires embedded images. Existing
PDF publishing checks shall run independently and retain their completed
findings when image extraction fails.

Extracted images shall be normalized from PNG or JPEG to PNG for classification
and visual review. Each occurrence shall retain the original document snapshot,
its PDF page and image number or DOCX part, relationship, and occurrence number,
and the extraction method. Visual findings shall retain the normalized image
snapshot separately. Neither locations nor findings shall invent document text
offsets, PDF rectangles, or DOCX page numbers.

The embedded-image backends shall declare `embedded_images` coverage.
The opt-in [PDF page renderer](pdf.md#rendered-page-visual-review) shall instead
declare `rendered_pages` coverage and whole-page locations. Embedded-image
backends inspect stored pictures, excluding vector PDF drawings and native Word
charts. They do not reproduce document-level crops, transforms, effects, or
surrounding labels.
A successful empty inventory shall mean no supported embedded pictures were
found within that scope, never that the document contains no charts. Text output
shall identify the extraction scope and image count. JSON and SARIF retain their
findings-only contracts; extracted-image findings shall carry `image_origin`
with parent and image snapshots, location, method, coverage, and classification.
In SARIF this field shall appear in the result's properties.

### Local backends

Poppler shall run through the shared subprocess adapter, with a private temporary
directory cleaned up on return. Each invocation shall have a default 60-second
deadline. The `pdf-embedded-images` extractor's `command` shall select an
executable, defaulting to `pdfimages` on PATH. Homebrew users can install it with `brew install poppler`.
Successful process exits with stderr diagnostics shall retain those diagnostics
as incomplete extraction. Available images shall remain reportable after a
failed extraction invocation. Masked images and auxiliary mask streams shall
report unsupported extraction; they shall not be classified as independent
pictures or silently checked without their masks.

The DOCX reader shall follow package relationships to pictures in the main
part, headers, footers, footnotes, endnotes, and comments. Repeated references
shall remain separate occurrences. The main document and traversed Word parts
shall have the expected WordprocessingML root and namespace. Malformed
relationship entries shall preserve valid independent entries; duplicate IDs
shall remain ambiguous and shall not select either target. Compatibility markup
shall select the first Choice whose required namespaces the adapter supports,
or its Fallback; a container with neither shall report an error. Inactive
branches shall not create extra image occurrences. Unreferenced media shall not
be classified.
External images shall not be fetched. Missing parts, invalid XML, unresolved
relationships, and unsupported image encodings shall produce errors while
preserving independent completed pictures. The initial reader supports UTF-8
XML; other XML encodings and percent-encoded relationship targets shall fail
explicitly. It shall limit packages to 10,000 entries, 64 MiB per part, and
256 MiB of declared uncompressed content. Image decoding shall reject images
larger than 64 MiB or 16 megapixels.

### Replaceable extraction

An extractor with `"backend": "command"` for `pdf-embedded-images` or
`docx-embedded-images` shall replace that derivation's local backend. Hosts
shall invoke the executable directly with `--format pdf` or
`--format docx`, send document bytes on stdin, and parse JSON on stdout.
Diagnostics belong on stderr. The
[MCP server](mcp.md#executables-named-by-configuration) and the
[bindings](bindings.md#programs-named-by-configuration) shall run it only after
an opt-in. This explicitly selected executable owns its
dependencies and any remote-service credentials; selection shall not imply
local processing. Planning still invokes extraction; a custom command owns any
extraction charges, which the decision-provider ledger does not track. The CLI shall not automatically fall back to a remote or
paid extractor. Each extractor's `timeout_seconds` shall set the deadline for
each command or Poppler invocation, from 1 through 86400 seconds. Cancellation
shall stop subprocess work when a watch cycle is superseded.

The version-1 command envelope shall require `version`, a nonempty `method`,
`coverage`, `images`, and `errors`. The optional top-level `cache` field
follows the [command contract](cli.md#command-cache-keys-and-output-metadata).
Coverage shall be `embedded_images`,
`rendered_figures`, or `rendered_pages`. Rendered coverage permits replacement
methods without changing visual rules. Each image shall contain standard base64 PNG/JPEG `data_base64`
and a typed `location`. PDF embedded-image locations shall contain `kind: "pdf"`, positive
`page`, and zero-based `image`. DOCX locations shall contain `kind: "docx"`,
nonempty `part` and `relationship`, and positive `occurrence`. A location of the
wrong format, invalid image, or invalid base64 shall become an individual error.
Invalid envelopes, missing fields, unsupported versions, and process failures
shall be extraction errors. An empty array shall not substitute for a missing
required field.

### Classification and completion

The execution layer shall classify individual extracted PNGs once, using the
existing facet plan restricted to the rules over that extraction: pixel rules and
prose rules that read each image's OCR text. A classification failure shall fail
only the rules with a type requirement. Parent filenames and document
frontmatter shall not classify child images. Rules with no type requirement
shall run on every successfully extracted picture. A `chart/chart@1` requirement
shall gate visual review on the chart classifier, preserving `other`, `unknown`,
and classification failures separately in the library report. Text output shall
identify images skipped by their type requirement. Planning shall estimate
visual checks for all candidates because model classification is unresolved.

Completed findings shall survive extraction, classification, or evaluation
failures elsewhere in the document. Any such failure shall make the CLI exit 2.
Pixel rules such as `omnicaliber/image-visual-decision-model` read each picture. Prose rules
whose `derivations` end in `image-ocr` read its OCR text, and an OCR failure on
one picture fails only those rules. A pixel check's failure fails only that
check. Native DOCX text checks, reference checks, baselines, and fixes remain
unsupported. Selecting only pixel rules shall not invoke OCR.

Evidence: [adapters](../../src/image_extraction.rs),
[execution](../../src/execution/extracted_images.rs),
[extraction tests](../../tests/image_extraction.rs), and
[classification tests](../../tests/facet.rs).

PDF rendered-page locations shall contain `kind: "pdf_page"` and a positive
`page`, without an embedded image number.

## Reuse of images and OCR

With [view caching](prose.md#persistent-view-reuse), identify each image
derivation by the container bytes, container format, extraction method,
backend settings and executable identity. Resolve programs on the search
path and include their bytes. If a program cannot be identified, run the
ordinary extraction path. Do not reuse a partial image inventory.

Key OCR separately by the exact image bytes, backend, executable and
language. For each command step, include its
[provider key](cli.md#command-cache-keys-and-output-metadata) when configured.
Revalidate cached recognition against the current image. A changed container can reuse recognition of the same pixels
when the encoded image is identical. Preserve each occurrence's current
page or relationship. A change to an OCR program must invalidate the
transcript without forcing another rendering. A host must authorize the
extractor before it can reuse its results.

The CLI assumes approved component OCR is deterministic and reuses
validated recognition by default. Include the component ID, version,
SHA-256 digest, export, language and sandbox limits in the key. The CLI
checks that the approved component loads before lookup. Its digest covers
embedded models.
Other hosts must identify any additional models or settings that affect
recognition. Skip reuse when the host cannot identify a dependency.
Change `--cache-namespace` if an engine update can change recognition
without changing the component or its settings.

Check the image format and 8 MiB limit before lookup. On a hit, validate
the response identity, snapshot, completeness and `recognition@1` schema
again. Rebuild the transcript from at most 4096 words and check their
text, boxes and confidence scores. Retry recognition if a stored response
fails validation. Store only successful, complete responses.
