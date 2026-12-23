---
visibility: public
---

# PDF inspection

## Input and execution

`artifacts::pdf::Document::parse` shall inspect binary PDF bytes in Rust using
Hayro's parser and content interpreter. The CLI shall infer `.pdf`
case-insensitively and accept `--format pdf`, including binary stdin. PDF
inspection shall require no Python interpreter, external executable, installed
font, network access, or source-file modification.

Parser failures, password failures, and empty page inventories shall prevent
opening. When covered-text inspection is requested, interpreter warnings,
undefined font or XObject references, unreadable Form XObjects, nesting of 32
Form XObjects, and Type 3 glyphs shall produce errors rather than clean results. Hayro may
recover damaged structure and skip unsupported constructs. Successful parsing
shall not imply complete PDF syntax or standards validation. Native inspection
runs in process and has no subprocess deadline. Before interpreting each page,
validation shall reject expansion beyond 100,000 operations or 4,096 Form
invocations, counting repeated references. Invoked Forms shall have a readable,
finite four-coordinate `BBox`.

Embedded-file inventory shall visit nested direct dictionaries and arrays as
well as indirect objects. Indirect references shall not be followed again during
that scan, preventing cycles. The scan shall reject more than 100,000 visited
objects or 64 levels of direct-object nesting.

PDF rules shall be opt-in and use ordinary per-file configuration. PDF publishing rules and `omnicaliber/image-visual-decision-model` over
[embedded images](images.md#embedded-images-in-pdf-and-docx) shall accept PDF input.
The native PDF runner remains restricted to publishing rules; the CLI composes
it with native prose extraction and image extraction or page rendering.
Reference checks, inline suppressions, automatic fixes, and baselines are
unsupported for PDF inputs. Python and JavaScript SDKs
do not yet expose PDF-specific entry points.

## Selected analysis and completion

Execution shall map selected rules to metadata, embedded-file inventory,
redaction annotations, or covered-text inspection. Artifact analysis shall own
these capabilities and their failures without depending on rule identifiers.
Each requested capability shall run once, even for duplicate selections.
`execution::lint_pdf` shall capture each completed rule directly through
`ArtifactAccumulator` and return `RunReport`. Failed capabilities shall leave
only their affected rules incomplete. Preparation and evaluation shall both
validate selections because callers can evaluate a prepared document with a
different selection.

The CLI shall combine publishing and native-text runs before applying finding
policy and rendering. Extraction warnings shall remain failures alongside usable
text findings.

Opening failures, including invalid or password-protected input and an empty
page inventory, shall prevent all checks. After opening, each capability shall
complete independently. A failed capability shall contribute no findings;
completed independent capabilities shall retain theirs. Every affected selected
rule shall be attributed to the failure. Any failure shall make the CLI exit 2,
even when another check reports findings. Unrequested or failed capabilities
shall never be interpreted as successful checks.

For an openable PDF with a missing title and an undefined page font:

- Selecting only `omnicaliber/pdf-title-required` shall report the missing title and exit 1.
- Selecting only that rule with a nonblank title shall exit 0.
- Selecting title and cover checks shall retain the title finding, report the
  cover failure, and exit 2.
- Invalid PDF bytes shall produce an opening error and no metadata result.

Only covered-text inspection shall interpret page content. Its existing warning
handling and work limits shall remain unchanged. Embedded-file inventory limits
shall apply only when that capability is requested. Evidence from completed
checks shall remain bound to the original bytes and the applicable page, region,
or document fact. Hayro may recover structure internally; the representation
shall identify Hayro inspection as its derivation and shall not claim PDF byte
coordinates or certify that no recovery occurred.

`Document::parse` shall retain its full-inspection compatibility
contract, returning an error if any capability fails. Selected execution shall use `Document::inspect` instead.

## Rules

| ID                                    | Behavior                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `omnicaliber/pdf-covered-text`        | Report a filled rectangle with converted RGB components at most 0.05 and opacity at least 0.99 that contains the bounds of an earlier retained glyph outline. Honor transforms, drawing order, rectangular clips, normal blending, and opaque unmasked groups. Skip covers under nonrectangular clips, soft masks, or other blend modes. Findings identify possible unsafe redaction for review. |
| `omnicaliber/pdf-unapplied-redaction` | Report each redaction annotation still present on a page. Marking a redaction does not apply it. Reject redaction annotations without usable rectangles.                                                                                                                                                                                                                                         |
| `omnicaliber/pdf-no-embedded-files`   | Report embedded-file streams or dictionaries with embedded-file references in the parsed object inventory, including direct Filespec dictionaries inside name trees, and each page file-attachment annotation. This is an opt-in publishing policy, not a claim that attachments are malicious.                                                                                                  |
| `omnicaliber/pdf-title-required`      | Require a nonblank title in the document Info metadata, including UTF-16BE titles. XMP-only titles do not satisfy this rule.                                                                                                                                                                                                                                                                     |

Embedded-file inventory shall own file-attachment annotations. A malformed
redaction rectangle shall not block attachment-only checks.

Duplicate rule selections shall run once. Findings shall put document-level
metadata before embedded-file facts, followed by pages in ascending order.
Within a page, redactions shall precede attachment annotations and covered text;
facts of the same kind shall retain discovery order. Reordering rule selections
shall not change this order. Rules shall reject unsupported configuration options.

## Evidence and limits

The snapshot's `TextSource` shall be a generated, content-free evidence inventory.
UTF-8 offsets and diagnostic lines refer to that inventory, never PDF byte
offsets or page numbers. Page-specific messages shall carry one-based page
numbers. Rectangles use unrotated PDF user-space coordinates, normally with the
origin at the bottom left. Coordinates precede page rotation and `UserUnit`
scaling. Native publishing diagnostics shall not include extracted text, attachment
names, or metadata values. Native prose diagnostics may quote extracted text.

The cover check shall be documented as a heuristic. It compares transformed
glyph outline bounds with subsequent rectangle fills, including content inside
Form XObjects. Standard fonts use bundled substitutes; geometry can differ from
other viewers. Fonts without outlines, unrecognized glyphs, or parser recovery
can limit coverage. Empty outlines do not count as retained glyphs.

The check does not detect all covers, inspect old revisions, recover spacing
leaks, validate signatures, scan for malware, perform OCR, or certify PDF/A,
PDF/UA, accessibility, or safe publication. It may flag intentional design
elements. It excludes nonrectangular paths, images, annotation appearance covers,
and partially contained glyphs. Optional-content visibility follows Hayro.

Implementation: [snapshot](../../src/artifacts/pdf.rs),
[inspection device](../../src/artifacts/pdf/device.rs),
[runner](../../src/execution/pdf.rs),
[selected execution](../../src/execution/pdf.rs).
Tests: [native fixtures and CLI regressions](../../omnicaliber-cli/tests/pdf.rs).
Run `cargo test --test pdf`; all PDF tests run without external tools.
Research: comparison.

## Grounded evidence

Parsing shall retain original PDF content identity separately from the generated
inventory identity. Reporting shall serialize the original identity and typed
page/rectangle or document-level observation. It shall never label inventory
offsets as original PDF bytes. Native publishing evidence shall contain no extracted text or
attachment contents. See [evidence provenance](evidence.md).

## Native prose extraction

When prose rules are selected, hosts shall invoke installed Poppler
`pdftotext -bbox-layout -enc UTF-8` on the captured PDF bytes through the
`pdf-text` [extractor](cli.md#extractor-configuration). The default executable
shall be `pdftotext`; the extractor's `command` shall override it. Its
`timeout_seconds` shall default to 60 and bound process execution and pipe
transfer. `check` and the plugin host shall use the same extractor. Watch cancellation shall stop the subprocess. No OCR or remote
fallback shall occur. Native publishing-only selections shall require no
external text executable.

The extractor shall validate the returned page count against the original PDF
inventory. Malformed XML or a mismatched inventory shall fail extraction.
Malformed word geometry, invalid page dimensions, replacement characters, and
pages without usable native text shall produce explicit errors. Valid pages
shall retain their text and findings alongside failed-page errors; any failure
shall produce exit 2. No-text pages shall be described as requiring separate
review, without claiming that they are blank or scanned.

The transcript shall retain Poppler word order, joining words with spaces,
lines with newlines, and blocks/pages with blank lines. It shall not
interpret Markdown, remove hidden text, dehyphenate words, or promise correct
reading order. Shared local and asynchronous prose rules shall consume this
representation. Suppression-looking text shall remain ordinary prose.

`PdfText` evidence shall bind the original PDF bytes separately from transcript
bytes. Each mapped word shall carry a one-based page, a rectangle, and page
width/height. Coordinates shall be Poppler's rotated media-box points with a
top-left origin, distinct from native publishing-check coordinates. Findings
shall not offer edits to the binary PDF. JSON and SARIF PDF findings shall
carry grounded evidence and omit fabricated source lines, PDF byte spans, and
baseline fingerprints. Related and frequency evidence shall retain their word
mappings. The general semantic revision capture API shall accept this prose adapter
and preserve its word rectangles in explicit revision contracts. The
[revision examples](../../examples/extraction-revisions/README.md) shall exercise
page insertion, duplicates, changed supporting evidence, and partial extraction.
This library capability does not change the CLI baseline flag restrictions. See the [publication examples](../../examples/pdf/README.md).

## Rendered-page visual review

The `pdf-rendered-pages` derivation shall use installed Poppler `pdftoppm`. A
pixel rule such as `omnicaliber/image-visual-decision-model` runs over rendered pages when
its [`derivations`](cli.md#rule-derivations) include `pdf-rendered-pages`;
without that setting it reviews embedded images. Listing both derivations
reviews figures and pages in one run, and each finding records which one it
came from. The `pdf-rendered-pages` extractor's `command` shall override the
page renderer.

Each original page shall render independently as PNG with its longest edge at
1568 pixels, preserving aspect ratio. Rendering shall use the full media box
and Poppler's default annotation/layer visibility. The extractor's
`timeout_seconds` shall apply per page. Warnings and failed renders shall remain errors while
other completed page findings survive. Watch cancellation shall stop remaining
page work. Temporary output shall not be reused across pages.

Results shall declare `rendered_pages` coverage and `pdf_page` locations with
one-based pages. Visual findings shall preserve both PDF and rendered-image
identities and identify the complete page. They shall not claim localized defect
rectangles or infer retained text beneath a cover. Existing decision model checks, provider
planning, caching, confidence policy, and budget controls shall apply. Native
publishing, prose, and visual checks shall compose independently over the same
captured bytes, including binary stdin. They are the PDF structure view and the
`pdf-text`, `pdf-embedded-images`, and `pdf-rendered-pages`
[derivations](cli.md#format-views), which core runs and combines. See
[format view limitations](cli.md#format-view-limitations).
